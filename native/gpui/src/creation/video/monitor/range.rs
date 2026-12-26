//! Inclusive program marks and loop boundaries shared with the timeline.
use super::*;

// Both marks name visible frames. The out point stays on screen for a full frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::creation::video) struct Interval {
    pub(in crate::creation::video) first: i64,
    pub(in crate::creation::video) last: i64,
}

#[derive(Clone, Copy)]
pub(in crate::creation::video) enum Mark { In, Out, Loop, Clear }

impl Interval {
    pub(in crate::creation::video) fn read(marks: &Value, length: i64) -> Self {
        let end = (length - 1).max(0);
        let first = frame(&marks["in"]).min(end);
        Self { first, last: marks["out"].as_i64().unwrap_or(end).clamp(first, end) }
    }

    fn edit(marks: &mut Value, action: Mark, cursor: i64, length: i64) {
        let at = cursor.min((length - 1).max(0));
        let old = Self::read(marks, length);
        match action {
            Mark::In => {
                marks["in"] = json!(at);
                if at > old.last { marks["out"] = Value::Null; }
            }
            Mark::Out => {
                marks["out"] = json!(at);
                if at < old.first { marks["in"] = Value::Null; }
            }
            Mark::Loop => marks["loop"] = json!(marks["loop"] != true),
            Mark::Clear => *marks = Value::Null,
        }
    }

    pub(in crate::creation::video) fn wrap(self, at: i64) -> i64 {
        self.first + (at - self.first).rem_euclid(self.last - self.first + 1)
    }
}


impl CreationPanel {
    pub(in crate::creation::video) fn monitor_marks(&self) -> &Value {
        &self.form["videoRange"][&self.video.project][&self.video.sequence]
    }

    pub(in crate::creation::video) fn marked_interval(&self, length: i64) -> Option<Interval> {
        let marks = self.monitor_marks();
        (marks["loop"] == true || marks["in"].is_i64() || marks["out"].is_i64())
            .then(|| Interval::read(marks, length))
    }

    pub(in crate::creation::video) fn set_mark(&mut self, mark: Mark, cx: &mut Context<Self>) {
        let Some(length) = self.sequence().map(extent) else { return };
        let before = self.loop_interval(length);
        let marks = &mut self.form["videoRange"][&self.video.project][&self.video.sequence];
        Interval::edit(marks, mark, self.video.cursor, length);
        if before == self.loop_interval(length) { return; }
        let range = self.shuttle_range(length);
        if let Some(shuttle) = &mut self.video.shuttle {
            shuttle.rebase(cx.background_executor().now(), self.video.cursor, range, shuttle.speed);
        } else if self.video.playback.playing() {
            self.video.playback.pause();
            self.toggle_monitor(cx);
        } else if self.video.playing.take().is_some() {
            self.toggle_storyboard(cx);
        }
    }

    pub(in crate::creation::video) fn loop_interval(&self, length: i64) -> Option<Interval> {
        let marks = self.monitor_marks();
        (marks["loop"] == true).then(|| Interval::read(marks, length))
    }

    pub(super) fn playback_start(&self) -> Option<(i64, Option<Interval>)> {
        let length = extent(self.sequence()?);
        if length == 0 { return None; }
        let at = self.video.cursor;
        if let Some(range) = self.loop_interval(length) {
            let first = if (range.first..=range.last).contains(&at) { at } else { range.first };
            Some((first, Some(range)))
        } else { Some((if at >= length - 1 { 0 } else { at }, None)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_marks_include_both_frames_and_wrap_elapsed_time_without_drift() {
        let mut marks = Value::Null;
        Interval::edit(&mut marks, Mark::In, 24, 120);
        Interval::edit(&mut marks, Mark::Out, 59, 120);
        Interval::edit(&mut marks, Mark::Loop, 30, 120);
        let range = Interval::read(&marks, 120);
        assert_eq!((range.wrap(59), range.wrap(60), range.wrap(60 + 36 * 11 + 3)), (59, 24, 27));
        assert_eq!(Interval::read(&marks, 32).last, 31);
        Interval::edit(&mut marks, Mark::In, 85, 120);
        assert_eq!(Interval::read(&marks, 120), Interval { first: 85, last: 119 });
        Interval::edit(&mut marks, Mark::Clear, 85, 120);
        assert_eq!(Interval::read(&marks, 120), Interval { first: 0, last: 119 });
    }
}
