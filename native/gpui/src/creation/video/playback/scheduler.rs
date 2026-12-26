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
    while !output.lock().unwrap().stop {
        let mut frames = preview::Frames::open(movie, first, repeat, rate, output)?;
        let result = play_pass(movie, target, first, rate, output, &mut frames, &wait).await;
        if let Some(mut video) = frames.decoder && let Err(error) = video.finish_blocking() {
            output.lock().unwrap().retained.lock().unwrap().video.push(video);
            return Err(error);
        }
        result?;
        let Some(range) = repeat else { break };
        if matches!(movie, Movie::Composite { live } if range.first < live.start) {
            output.lock().unwrap().next = Some(Target::Play { first: range.first, repeat });
            break;
        }
        first = range.first;
    }
    Ok(())
}

async fn play_pass<F: Future>(movie: &Movie, target: Target, first: i64, rate: f64,
    output: &Visit, video: &mut preview::Frames, wait: &impl Fn(Duration) -> F) -> Result<(), String> {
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
        let (paused, sound, step) = {
            let mut slot = output.lock().unwrap();
            if slot.stop { break; }
            (slot.paused, !slot.muted, slot.step_to.take())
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
        if paused && (!prime_still || has_first) {
            if let Some(start) = segment.take() {
                active += start.elapsed();
                if let Some(bus) = &mut transport { bus.pause(active); }
            }
            if has_first { video.warm(output, (end * rate).round() as i64, rate, wait).await?; }
            wait_for_resume(output).await;
            continue;
        }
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
        if let Some(views) = video.poll(has_first.then_some((origin, elapsed)), rate)? {
            let pts = views[0].frame.pts_seconds;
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
        let due = next.unwrap_or(end).min(until.unwrap_or(f64::INFINITY));
        let audio_clock = sound && matches!(movie, Movie::Cached { audio: true, .. } | Movie::Composite { live: Plan { audio: Some(_), .. } });
        let delay = if awaiting && (!audio_clock || !has_first) { Duration::ZERO }
            else if awaiting { Duration::from_millis(20) }
            else { Duration::from_secs_f64((due - position).max(0.0001)) };
        let mut timer = std::pin::pin!(wait(if audio_clock { delay.min(Duration::from_millis(20)) } else { delay }));
        std::future::poll_fn(|cx| {
            let mut slot = output.lock().unwrap();
            if slot.stop || slot.step_to.is_some() || slot.paused != paused || slot.muted == sound { return std::task::Poll::Ready(()); }
            slot.resume_waker = Some(cx.waker().clone());
            drop(slot);
            if awaiting {
                if video.data_ready(cx.waker()) { return std::task::Poll::Ready(()); }
                if delay.is_zero() { return std::task::Poll::Pending; }
            }
            timer.as_mut().poll(cx).map(|_| ())
        }).await;
    }
    Ok(())
}
