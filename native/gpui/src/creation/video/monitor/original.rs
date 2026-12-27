//! One original-file decoder per source monitor or trim endpoint.
use super::*;

#[derive(Default)]
pub(in crate::creation::video) struct Original {
    pub(in crate::creation::video) player: ResultPlayer,
    pub(in crate::creation::video) error: Option<String>,
    // Keep the requested position until the new visit delivers its first picture.
    // The previous texture and PTS may still be visible during a seek or restart.
    pub(in crate::creation::video) still: Option<i64>,
}

impl Original {
    pub(in crate::creation::video) fn seek(&mut self, at: i64) {
        self.error = None;
        self.still = Some(at);
        self.player.seek_still(at);
    }

    pub(in crate::creation::video) fn delivered(&mut self, rate: f64) {
        // A frame already queued at pause can arrive on the next paint.
        self.still = (!self.player.playing()).then(|| (self.player.result_pts * rate).round() as i64);
    }

    pub(in crate::creation::video) fn picture(&mut self, asset: &Value, path: &Path,
        window: &mut Window, cx: &mut App) -> Option<VideoPicture> {
        let previous = self.still.and_then(|_| self.player.surface(0));
        let frame = self.player.result_frame(asset, path, &mut self.error, window, cx);
        if self.still.is_some() && frame.is_some() && frame != previous {
            self.delivered(asset["fps"].as_f64().unwrap_or(30.));
        }
        frame
    }
}
