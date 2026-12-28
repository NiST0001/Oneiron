//! Shuttle uses the paused jog decoder. Only +1 runs the audio transport.
use super::*;
use monitor::Interval;
use playback::Playback;
use std::time::Duration;

pub(super) struct Shuttle {
    pub(super) speed: i8,
    origin: Instant,
    first: i64,
    // Keep the requested still stable while the recipe and first picture arrive.
    target: i64,
    segment: Segment,
    previous: Option<Playback>,
    next_open: Instant,
}

enum Segment { Waiting, Opening(i64), Priming, Ready }

fn next_speed(speed: i8, direction: i8) -> i8 {
    if speed.signum() == direction { (speed * 2).clamp(-8, 8) } else { direction }
}

fn copy_controls(from: &Playback, to: &mut Playback) {
    to.muted = from.muted;
    to.safe_areas = from.safe_areas;
    to.thirds = from.thirds;
    to.show_stats = from.show_stats;
}

impl Shuttle {
    // Rebase transport time only. The decoder may still be opening a strip
    // while previous owns the sole visible picture.
    pub(super) fn rebase(&mut self, now: Instant, cursor: i64, range: Interval, speed: i8) {
        self.speed = speed;
        self.origin = now;
        self.first = if (range.first..=range.last).contains(&cursor) { cursor }
            else if self.speed < 0 { range.last } else { range.first };
    }

    fn position(&self, now: Instant, rate: f64, range: Interval, repeat: bool) -> (i64, bool) {
        let elapsed = now.saturating_duration_since(self.origin).as_secs_f64();
        let steps = (elapsed * rate * f64::from(self.speed.abs())).floor() as i64;
        let at = self.first + steps * i64::from(self.speed.signum());
        if repeat { return (range.wrap(at), range.first == range.last); }
        let done = if self.speed < 0 { at <= range.first } else { at >= range.last };
        (at.clamp(range.first, range.last), done)
    }

    pub(super) fn previous(&self, angle: usize) -> Option<VideoPicture> {
        self.previous.as_ref()?.surface(angle)
    }

    fn advance(&mut self, player: &mut Playback, at: i64, rate: f64, range: Interval, now: Instant) {
        if matches!(self.segment, Segment::Ready) && at != self.target {
            self.target = at;
            player.seek_still(at);
            if player.needs_source() {
                player.pause();
                self.segment = Segment::Waiting;
            }
        }
        if !matches!(self.segment, Segment::Waiting) || now < self.next_open { return; }
        // A reverse visit decodes forward over half a second into the existing
        // recent-frame cache. Preserve the last surface until the new strip arrives.
        if player.surface(0).is_some() {
            let mut fresh = Playback::default();
            copy_controls(player, &mut fresh);
            self.previous = Some(std::mem::replace(player, fresh));
        }
        let lead = if self.speed < 0 { (rate * 0.5).ceil() as i64 } else { 0 };
        self.target = (at - lead).max(range.first);
        player.seek_still(self.target);
        self.segment = Segment::Opening(at);
        // High speeds and large frames can outrun the cache. Coalesce misses
        // instead of opening a new process for every display tick.
        self.next_open = now + Duration::from_millis(200);
    }

    pub(super) fn update(&mut self, player: &mut Playback, movie: Option<&Value>, seq: &Value, length: i64,
        error: &mut Option<String>, window: &mut Window, cx: &mut App) {
        let mut decoded = self.target;
        player.update(movie, seq, length, &mut decoded, error, window, cx);
        if let Segment::Opening(end) = self.segment && movie.is_some() && !player.needs_source() {
            // Issue the end jog immediately after launch, before the UI can
            // collect the strip's first frame. Intermediate PTS stay in cache.
            if self.target != end { player.seek_still(end); }
            self.target = end;
            self.segment = Segment::Priming;
        }
        if matches!(self.segment, Segment::Priming) && player.surface(0).is_some() {
            self.previous = None;
            self.segment = Segment::Ready;
        }
    }
}

impl VideoState {
    fn leave_shuttle(&mut self) {
        if let Some(mut previous) = self.shuttle.take().and_then(|s| s.previous) {
            // Retarget the displayed player before +1 can resume a parked visit.
            previous.seek_still(self.cursor);
            copy_controls(&self.playback, &mut previous);
            self.playback = previous;
        }
    }
}

impl CreationPanel {
    pub(super) fn shuttle_key(&mut self, direction: i8, cx: &mut Context<Self>) {
        if direction == 0 {
            if self.video.shuttle.is_some() {
                self.video.leave_shuttle();
                self.timeline_seek(self.video.cursor);
            }
            else if self.video.playback.playing() || self.video.playing.is_some() { self.toggle_program(cx); }
            return;
        }
        let current = self.video.shuttle.as_ref().map_or(i8::from(self.video.playback.playing()), |s| s.speed);
        let speed = next_speed(current, direction);
        if speed == current { return; }
        if speed == 1 {
            self.video.leave_shuttle();
            self.toggle_monitor(cx);
            return;
        }
        let Some(length) = self.sequence().map(extent).filter(|&n| n > 0) else { return };
        let range = self.shuttle_range(length);
        let now = cx.background_executor().now();
        if let Some(shuttle) = &mut self.video.shuttle {
            shuttle.rebase(now, self.video.cursor, range, speed);
            return;
        }
        let mut first = self.video.cursor;
        if !(range.first..=range.last).contains(&first) || (first == range.first && speed < 0) {
            first = if speed < 0 { range.last } else { range.first };
        }
        self.video.playing = None;
        self.video.playback.pause();
        self.video.preview_revision = None;
        self.error = None;
        self.video.shuttle = Some(Shuttle { speed, origin: now, first, target: first,
            segment: Segment::Waiting, previous: None, next_open: now });
    }

    pub(super) fn shuttle_range(&self, length: i64) -> Interval {
        self.loop_interval(length).unwrap_or(Interval { first: 0, last: (length - 1).max(0) })
    }

    pub(super) fn advance_shuttle(&mut self, rate: f64, length: i64, window: &mut Window, cx: &App) {
        if self.video.shuttle.is_none() { return; }
        let range = self.shuttle_range(length);
        let repeat = self.monitor_marks()["loop"] == true;
        let now = cx.background_executor().now();
        let Some(shuttle) = &mut self.video.shuttle else { return };
        let (at, done) = shuttle.position(now, rate, range, repeat);
        if done {
            self.video.leave_shuttle();
            self.timeline_seek(at);
            return;
        }
        self.video.cursor = at;
        shuttle.advance(&mut self.video.playback, at, rate, range, now);
        window.request_animation_frame();
    }
}

#[cfg(test)]
mod tests;
