//! Paused complex shots borrow their existing decoder. The lead is a queue of
//! shared pictures, not a second movie or an alternative composition graph.
use super::*;
use std::{collections::VecDeque, task::Poll};

#[derive(Deserialize)]
pub(super) struct Span {
    key: String,
    sources: Vec<PathBuf>,
    end: i64,
    length: i64,
}

pub(super) type Cache = Arc<Mutex<StillCache>>;

struct Region {
    cache: Cache,
    key: u64,
    end: i64,
    ahead: usize,
}

pub(super) struct Frames {
    pub(super) decoder: Option<VideoSource>,
    output: Visit,
    lead: VecDeque<FrameViews>,
    region: Option<Region>,
    height: Option<u32>,
}

impl Frames {
    pub(super) fn open(movie: &Movie, first: i64, repeat: Option<Interval>, rate: f64, output: &Visit) -> Result<Self, String> {
        let mut lead = VecDeque::new();
        let mut region = None;
        let mut height = None;
        let mut complete = false;
        if let Movie::Composite { live } = movie {
            height = live.view_height;
            if let Some(span) = &live.preview && first < span.end
                && let Some(key) = crate::background_video::preview_key(&span.key, &span.sources) {
                let cache = output.lock().unwrap().preview.clone();
                let stop = repeat.map_or(span.length, |range| range.last + 1);
                let end = stop.min(span.end);
                let mut entries = cache.lock().unwrap();
                for at in first..end {
                    let Some(hit) = entries.get(key, at) else { break };
                    lead.push_back(hit);
                }
                drop(entries);
                complete = first + lead.len() as i64 == stop;
                let ahead = (rate * 0.5).ceil() as usize;
                let bytes = live.width as usize * live.height as usize * 4;
                region = Some(Region { cache, key, end, ahead: ahead.min((STILL_CACHE_BYTES / bytes).saturating_sub(1)) });
            }
        }
        let decoder = if complete { None } else { Some(movie.video(first + lead.len() as i64, rate)?) };
        Ok(Self { decoder, output: output.clone(), lead, region, height })
    }

    pub(super) fn pending(&self) -> bool {
        !self.lead.is_empty() || self.decoder.as_ref().is_some_and(|video| video.needs_tick(true))
    }

    pub(super) fn error(&self) -> Option<String> { self.decoder.as_ref().and_then(VideoSource::error) }

    pub(super) fn next_pts(&self) -> Option<f64> {
        self.lead.front().map(|views| views.frame.pts_seconds)
            .or_else(|| self.decoder.as_ref()?.next_pts())
    }

    pub(super) fn data_ready(&mut self, waker: &std::task::Waker) -> bool {
        self.decoder.as_mut().is_none_or(|video| video.data_ready(waker))
    }

    pub(super) fn poll(&mut self, clock: Option<(f64, Duration)>, rate: f64) -> Result<Option<FrameViews>, String> {
        // A jog primes every intervening PTS. Keep those frames in the same
        // recent-picture budget so reversing across skipped frames is local.
        let views = self.poll_inner(clock, rate)?;
        if clock.is_none() && let Some(views) = &views
            && let Some((key, cache)) = &mut self.output.lock().unwrap().recent {
            let at = (views.frame.pts_seconds * rate).round() as i64;
            cache.remember(*key, at, views);
        }
        Ok(views)
    }

    fn poll_inner(&mut self, clock: Option<(f64, Duration)>, rate: f64) -> Result<Option<FrameViews>, String> {
        let mut due = None;
        while let Some(views) = self.lead.front() {
            let pts = views.frame.pts_seconds;
            if let Some((origin, elapsed)) = clock {
                if pts - origin > elapsed.as_secs_f64() { return Ok(due); }
            } else {
                if let Some(video) = &mut self.decoder { video.anchor_cached(pts)?; }
                return Ok(self.lead.pop_front());
            }
            due = self.lead.pop_front();
        }
        let Some(video) = &mut self.decoder else { return Ok(due) };
        let frame = match clock {
            Some((_, elapsed)) => video.poll_latest_due(elapsed, true)?,
            None => video.poll_prime()?,
        };
        if let Some(frame) = frame {
            let views = frame_views(frame, self.height)?;
            if let Some(region) = &self.region { region.remember(&views, rate); }
            return Ok(Some(views));
        }
        Ok(due)
    }

    // Neither the idle delay nor a blocked pipe owns the player: controls
    // interrupt both waits. Never advance the audio clock or publish a frame.
    pub(super) async fn warm<F: Future>(&mut self, output: &Visit, next: i64, rate: f64,
        wait: &impl Fn(Duration) -> F) -> Result<(), String> {
        let (Some(region), Some(video)) = (&self.region, &mut self.decoder) else { return Ok(()) };
        let count = region.ahead.min((region.end - next).max(0) as usize);
        if self.lead.len() >= count { return Ok(()); }
        let mut delay = std::pin::pin!(wait(Duration::from_millis(250)));
        let mut idle = false;
        std::future::poll_fn(|cx| {
            loop {
                let mut slot = output.lock().unwrap();
                if !slot.paused || slot.stop || slot.step_to.is_some() || self.lead.len() >= count {
                    return Poll::Ready(Ok(()));
                }
                slot.resume_waker = Some(cx.waker().clone());
                drop(slot);
                if !idle {
                    if delay.as_mut().poll(cx).is_pending() { return Poll::Pending; }
                    idle = true;
                }
                if let Some(frame) = video.take_ready() {
                    let views = frame_views(frame, self.height)?;
                    region.remember(&views, rate);
                    self.lead.push_back(views);
                } else if !video.needs_tick(true) { return Poll::Ready(Ok(())); }
                else if !video.data_ready(cx.waker()) { return Poll::Pending; }
            }
        }).await
    }
}

impl Region {
    fn remember(&self, views: &FrameViews, rate: f64) {
        let at = (views.frame.pts_seconds * rate).round() as i64;
        if at < self.end {
            self.cache.lock().unwrap().remember(self.key, at, views);
        }
    }
}
