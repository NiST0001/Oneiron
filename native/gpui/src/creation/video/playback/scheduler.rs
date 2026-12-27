//! Decode, synchronize and publish one pass or loop of the current visit.
use super::*;

// Register under the same lock as the pause flag so an immediate resume or
// shutdown cannot be lost between the transport tick and the await.
async fn wait_for_resume(output: &Visit) {
    std::future::poll_fn(|cx| {
        let mut slot = output.lock().unwrap();
        if !slot.paused || slot.stop || slot.step_to.is_some() { return std::task::Poll::Ready(()); }
        slot.resume_waker = Some(cx.waker().clone());
        std::task::Poll::Pending
    }).await
}

pub(super) async fn play<F: Future>(movie: &Movie, target: Target, rate: f64, output: &Visit, wait: impl Fn(Duration) -> F) -> Result<(), String> {
    let (mut first, repeat) = match target {
        Target::Still(frame) => (frame, None),
        Target::Play { first, repeat, .. } => (first, repeat),
    };
    let mut current = None;
    let mut trial: Option<(Movie, u64)> = None;
    while !output.lock().unwrap().stop {
        let active = current.as_ref().unwrap_or(movie);
        let source = trial.as_ref().map_or(active, |(movie, _)| movie);
        let mut staged = Staged { adoption: trial.as_ref().map(|(_, key)| *key), ..Default::default() };
        let result = match preview::Frames::open(source, first, repeat, rate, output) {
            Ok(mut frames) => {
                let result = play_pass(source, target, first, rate, output, &mut frames, &mut staged, &wait).await;
                staged.retire(frames);
                result
            }
            Err(error) => Err(error),
        };
        if let Some((candidate, _)) = staged.next.take() { staged.retire(candidate); }
        staged.reap(output, true)?;
        // At a loop boundary keep the last usable recipe until the first new
        // picture is published, even when both passes start at the same frame.
        if staged.adoption.is_some() && result.is_err() {
            staged.reject(output);
        } else {
            result?;
            if let Some((accepted, _)) = trial.take() { current = Some(accepted); }
        }
        let Some(range) = repeat else { break };
        first = range.first;
        let mut slot = output.lock().unwrap();
        trial = slot.replacement.take();
        if trial.is_none() && matches!(current.as_ref().unwrap_or(movie), Movie::Composite { live } if first < live.start) {
            slot.next = Some(Target::Play { first, repeat });
            break;
        }
    }
    Ok(())
}

fn finish(mut decoder: VideoSource, output: &Visit) -> Result<(), String> {
    if let Err(error) = decoder.finish_blocking() {
        output.lock().unwrap().retained.lock().unwrap().video.push(decoder);
        return Err(error);
    }
    Ok(())
}

#[derive(Default)]
struct Staged {
    adoption: Option<u64>,
    next: Option<(preview::Frames, u64)>,
    retiring: Vec<VideoSource>,
}

impl Staged {
    // Disconnect immediately. Existing decoder workers exit concurrently with
    // playback; the visit owns all joins, including the last one on shutdown.
    fn retire(&mut self, frames: preview::Frames) {
        if let Some(mut decoder) = frames.decoder {
            decoder.request_stop();
            self.retiring.push(decoder);
        }
    }

    fn reap(&mut self, output: &Visit, drain: bool) -> Result<(), String> {
        let mut result = Ok(());
        for i in (0..self.retiring.len()).rev() {
            if drain || self.retiring[i].worker_finished() {
                result = result.and(finish(self.retiring.swap_remove(i), output));
            }
        }
        result
    }

    fn reject(&mut self, output: &Visit) {
        if let Some((next, _)) = self.next.take() { self.retire(next); }
        let mut slot = output.lock().unwrap();
        slot.rejected = true;
        slot.publish();
    }
}

// Keep presenting the current decoder until a replacement has a due picture.
// Both use the same absolute PTS origin and a single uninterrupted audio transport.
fn switch_picture(video: &mut preview::Frames, staged: &mut Staged, output: &Visit,
    request: Option<(Movie, u64)>, origin: f64, elapsed: Duration, end: f64, rate: f64) -> Result<Option<FrameViews>, String> {
    let position = origin + elapsed.as_secs_f64();
    if let Some((movie, key)) = request {
        if let Some((old, _)) = staged.next.take() { staged.retire(old); }
        // Let the replacement prime while the previous picture stream is still live.
        let at = ((position + 0.25) * rate).ceil() as i64;
        if let Ok(mut next) = preview::Frames::open(&movie, at, None, rate, output) {
            if next.decoder.as_mut().is_some_and(|decoder| decoder.anchor_cached(origin).is_err()) {
                staged.retire(next);
            } else { staged.next = Some((next, key)); }
        }
        if staged.next.is_none() { staged.reject(output); }
    }
    let Some((next, key)) = &mut staged.next else { return Ok(None) };
    match next.poll(Some((origin, elapsed)), rate) {
        Ok(Some(frame)) if frame.frame.pts_seconds + 0.5/rate >= end
            && frame.frame.pts_seconds + 1./rate >= position => {
            let key = *key;
            let (ready, _) = staged.next.take().unwrap();
            staged.retire(std::mem::replace(video, ready));
            staged.adoption = Some(key);
            Ok(Some(frame))
        }
        Ok(_) if next.pending() => Ok(None),
        _ => {
            staged.reject(output);
            Ok(None)
        }
    }
}

// A starved stream has no deadline of its own. A queued replacement still
// needs a wake at its PTS even if neither decoder produces another event.
fn wake_delay(due: Option<f64>, replacement: Option<f64>, position: f64, audio: bool) -> Duration {
    let next = due.into_iter().chain(replacement).reduce(f64::min);
    match next {
        Some(pts) => {
            let delay = Duration::from_secs_f64((pts - position).max(0.0001));
            if audio { delay.min(Duration::from_millis(20)) } else { delay }
        }
        None if audio => Duration::from_millis(20),
        None => Duration::ZERO,
    }
}

#[test]
fn queued_replacement_wakes_a_starved_silent_player() {
    assert_eq!(wake_delay(None, None, 2., false), Duration::ZERO);
    assert_eq!(wake_delay(None, Some(2.125), 2., false), Duration::from_millis(125));
    assert_eq!(wake_delay(Some(2.5), Some(2.125), 2., false), Duration::from_millis(125));
    assert_eq!(wake_delay(Some(2.125), Some(2.5), 2., true), Duration::from_millis(20));
}

async fn play_pass<F: Future>(movie: &Movie, target: Target, first: i64, rate: f64,
    output: &Visit, video: &mut preview::Frames, staged: &mut Staged, wait: &impl Fn(Duration) -> F) -> Result<(), String> {
    let mut transport: Option<Transport> = None;
    let mut origin = 0.;
    let mut end = 0.;
    let mut has_first = false;
    let mut prime_still = matches!(target, Target::Still(_));
    let mut first = first;
    let mut stepping = false;
    let until = match target {
        Target::Play { repeat: Some(range), .. } => Some((range.last + 1) as f64 / rate),
        _ => None,
    };
    // A monotonic playback clock that stops while paused so both video and audio
    // resume at the exact position instead of counting the idle time.
    let mut active = Duration::ZERO;
    let mut segment: Option<Instant> = None;
    loop {
        let (paused, sound, step, request, cached) = {
            let mut slot = output.lock().unwrap();
            if slot.stop { break; }
            let request = has_first && until.is_none() && !slot.paused && slot.step_to.is_none()
                && slot.replacement.is_some();
            (slot.paused, !slot.muted, slot.step_to.take(), request, slot.cached_start)
        };
        if let Some(at) = step {
            first = at;
            stepping = true;
            prime_still = true;
            has_first = false;
            active = Duration::ZERO;
            segment = None;
            transport = None;
        }
        // A seek primes exactly one frame on this decoder. Keep its PTS
        // anchor and the next queued frame for Space, with no idle timer.
        if paused && (has_first || cached && !prime_still) {
            if let Some(start) = segment.take() {
                active += start.elapsed();
                if let Some(bus) = &mut transport { bus.pause(active); }
            }
            if has_first { video.warm(output, (end * rate).round() as i64, rate, wait).await?; }
            wait_for_resume(output).await;
            continue;
        }
        // A pause before the first picture still has to display that frame.
        // Resume its clock from zero, excluding the decoder startup wait.
        if paused { segment = None; }
        let now = if paused { active } else { active + segment.get_or_insert_with(Instant::now).elapsed() };
        let elapsed = if let Some(bus) = &mut transport {
            let position = match movie.tick(bus, now, sound, until) {
                Ok(pts) => pts,
                Err(error) => {
                    let mut slot = output.lock().unwrap();
                    slot.error = Some(crate::tr_format!("{error}，已静音", "{error}, muted"));
                    slot.muted = true;
                    slot.publish();
                    continue;
                }
            };
            if until.is_some_and(|limit| position >= limit) { break; }
            if !video.pending() && position >= end {
                if let Some(error) = video.error() { return Err(error); }
                break;
            }
            Duration::from_secs_f64((position - origin).max(0.))
        } else { Duration::ZERO };
        // Loops take the new recipe at their next in-point.
        if !staged.retiring.is_empty() { staged.reap(output, false)?; }
        let switched = if !paused && (request || staged.next.is_some()) {
            // Leave the request queued if the audio clock had to switch to silent playback.
            let request = if request { output.lock().unwrap().replacement.take() } else { None };
            switch_picture(video, staged, output, request, origin, elapsed, end, rate)?
        } else { None };
        let views = match switched {
            Some(frame) => Some(frame),
            None => video.poll(has_first.then_some((origin, elapsed)), rate)?,
        };
        if let Some(views) = views {
            let pts = views.frame.pts_seconds;
            if !has_first {
                let at = (pts * rate).round() as i64;
                if stepping && at < first { continue; }
                if at != first { return Err(crate::tr_format!("未找到第 {first} 帧", "Frame {first} not found")); }
                origin = pts;
                has_first = true;
                transport = Some(Transport::new(pts, now, output.lock().unwrap().retained.clone()));
            }
            end = pts + 1. / rate;
            let mut slot = output.lock().unwrap();
            if slot.stop { break; }
            if prime_still { slot.jog_head = Some((pts * rate).round() as i64); }
            if slot.step_to.is_some() { continue; }
            if let Some(key) = staged.adoption.take() {
                slot.adopted = Some(key);
                if let Some((source, cache)) = &mut slot.recent {
                    *source = key;
                    cache.clear();
                }
            }
            slot.peaks = transport.as_mut().and_then(Transport::peaks);
            slot.frame = Some((pts, views));
            slot.publish();
            if paused { continue; }
        } else if transport.is_none() && !video.pending() {
            return Err(video.error().unwrap_or_else(|| crate::tr_format!("未找到第 {first} 帧", "Frame {first} not found")));
        }
        // Sleep to the next known PTS. A starved decoder wakes this task on
        // data/EOF, independently of the screen refresh rate. Sound needs a
        // periodic clock sample while ffplay is starting up or ahead of video.
        let next = video.next_pts();
        let awaiting = next.is_none() && video.pending();
        let position = origin + elapsed.as_secs_f64();
        let due = (!awaiting).then_some(next.unwrap_or(end).min(until.unwrap_or(f64::INFINITY)));
        let replacement = staged.next.as_ref().and_then(|(frames, _)| frames.next_pts());
        let audio_clock = sound && matches!(movie, Movie::Cached { audio: true, .. } | Movie::Composite { live: Plan { audio: Some(_), .. } });
        let delay = wake_delay(due, replacement, position, audio_clock && has_first);
        let mut timer = std::pin::pin!(wait(delay));
        std::future::poll_fn(|cx| {
            let mut slot = output.lock().unwrap();
            if slot.stop || slot.step_to.is_some() || slot.paused != paused || slot.muted == sound
                || has_first && until.is_none() && slot.replacement.is_some() {
                return std::task::Poll::Ready(());
            }
            slot.resume_waker = Some(cx.waker().clone());
            drop(slot);
            if let Some((next, _)) = &mut staged.next && next.next_pts().is_none() && next.data_ready(cx.waker()) {
                return std::task::Poll::Ready(());
            }
            if awaiting {
                if video.data_ready(cx.waker()) { return std::task::Poll::Ready(()); }
                if delay.is_zero() { return std::task::Poll::Pending; }
            }
            timer.as_mut().poll(cx).map(|_| ())
        }).await;
    }
    Ok(())
}
