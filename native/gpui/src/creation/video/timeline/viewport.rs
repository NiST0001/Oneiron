//! Timeline scrolling, pointer anchoring and zoom share the measured viewport.
use super::*;
use gpui::ScrollEvent;

impl layout::Desk {
    pub(super) fn lane_height(&self) -> f32 { LANE + 8. * self.lane_zoom as f32 }

    fn zoom_tracks(&mut self, step: i32, y: Pixels, window: &Window) {
        let old = window.pixel_snap(px(self.lane_height()));
        self.lane_zoom = (self.lane_zoom + step).clamp(-3, 12);
        let height = window.pixel_snap(px(self.lane_height()));
        // Preserve the fractional row under the pointer. The scroll range is
        // recomputed at the new pitch on the next prepaint.
        let port = self.tracks.bounds();
        let anchor = (y - port.top()).clamp(px(0.), port.size.height);
        let row = (anchor - self.tracks.offset().y) / old;
        self.tracks.set_offset(point(px(0.), (anchor - height * row).min(px(0.))));
    }

    pub(super) fn scroll_tracks(&self, delta: Pixels) {
        let y = (self.tracks.offset().y + delta).clamp(-self.tracks.max_offset().y, px(0.));
        self.tracks.set_offset(point(px(0.), y));
    }
}

// WheelAxis settles in pixel units. Scale log2 zoom so even a fine step eases.
const ZOOM_UNITS: f32 = 1024.;
const ZOOM_STEP: f32 = ZOOM_UNITS / 8.;

#[derive(Clone, Copy)]
pub(super) enum Zoom { Step(i32), Fine(f64), Fit, Frame }

impl VideoState {
    pub(super) fn pixels_per_second(&self) -> f64 { 48. * 2.0f64.powf(self.zoom) }

    // Captured drags may cross frame zero: a ripple head can reveal earlier
    // source frames while its timeline start stays at zero.
    pub(super) fn time_at(&self, x: Pixels, rate: f64) -> i64 {
        let distance = x.as_f32() as f64 - self.timeline_origin().as_f32() as f64;
        (distance * rate / self.pixels_per_second()).round() as i64
    }

    pub(super) fn timeline_origin(&self) -> Pixels {
        self.lanes.as_ref().map(|v| v.grid.bounds(0).left())
            .unwrap_or_else(|| self.timeline.bounds().left() + self.timeline.offset().x)
    }

    pub(super) fn width(&self, length: i64, rate: f64) -> f32 {
        let pps = self.pixels_per_second();
        (length.max(self.cursor) as f64 * (pps / rate) + pps * 4.).max(pps * 20.).max(800.) as f32
    }

    fn zoom_at(&mut self, zoom: Zoom, pointer: Option<Pixels>, length: i64, rate: f64) {
        let viewport = self.timeline.bounds().size.width.as_f32() as f64;
        let old = self.pixels_per_second();
        let offset = self.timeline.offset().x.as_f32() as f64;
        let cursor = offset + self.cursor as f64 * (old / rate);
        let x = pointer.map(|p| (p - self.timeline.bounds().left()).as_f32().max(0.) as f64)
            .unwrap_or(if (0.0..viewport).contains(&cursor) { cursor } else { viewport * 0.5 });
        let frame_zoom = rate.log2().ceil() as i32; // At least 48 px per frame, also at high rates.
        self.zoom = match zoom {
            Zoom::Fit if length == 0 => 0.,
            Zoom::Fit => (viewport * 0.95 * rate / (length as f64 * 48.)).log2().floor(),
            Zoom::Step(step) => self.zoom + step as f64,
            Zoom::Fine(level) => level,
            Zoom::Frame => frame_zoom as f64,
        }.clamp(-12., frame_zoom.max(5) as f64);
        // The ScrollHandle still reports the previous layout's range while zooming in.
        let next = match zoom {
            Zoom::Fit => 0.,
            Zoom::Frame => x - self.cursor as f64 * (self.pixels_per_second() / rate),
            Zoom::Step(_) | Zoom::Fine(_) => x - (x - offset) * self.pixels_per_second() / old,
        };
        let min = (viewport - self.width(length, rate) as f64).min(0.);
        self.timeline.set_offset(point(px(next.clamp(min, 0.) as f32), px(0.)));
    }

    // Hold the cut steady within the viewport; page only on a crossing or loop.
    pub(in crate::creation::video) fn reveal_cursor(&self, rate: f64) {
        let width = self.timeline.bounds().size.width.as_f32();
        let left = x_at(self.cursor, self.pixels_per_second() / rate);
        if self.assist.follow && self.playback.playing() {
            self.pan(width*0.5-left);
        } else if !(0.0..width).contains(&(left + self.timeline.offset().x.as_f32())) {
            self.timeline.set_offset(point(px((width * 0.5 - left).min(0.)), px(0.)));
        }
    }

    pub(super) fn pan(&self, x: f32) {
        self.timeline.set_offset(point(px(x).clamp(-self.timeline.max_offset().x, px(0.)), px(0.)));
    }
}

impl CreationPanel {
    pub(super) fn timeline_zoom(&mut self, step: Zoom, at: Option<Pixels>) {
        let Some(seq) = self.sequence() else { return };
        let (length, rate) = (extent(seq), fps(seq));
        self.video.zoom_wheel.cancel();
        self.video.pan_wheel.cancel();
        self.video.zoom_at(step, at, length, rate);
    }

    pub(in crate::creation::video) fn timeline_seek(&mut self, frame: i64) {
        let Some(rate) = self.sequence().map(fps) else { return };
        self.video.seek(frame);
        self.video.reveal_cursor(rate);
    }

    pub(super) fn timeline_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.prevent_default();
        cx.stop_propagation();
        if !self.ready() || self.video.drag.is_some() { return; }
        let d = event.delta.pixel_delta(window.line_height());
        // Some platforms already rotate Shift+wheel onto X.
        let dominant = if d.x.abs() > d.y.abs() { d.x } else { d.y };
        let mods = event.modifiers;
        let immediate = cx.reduce_motion() || self.palette == NativePalette::Contrast || crate::controls::precise_scroll(event);
        if !mods.control { self.video.zoom_wheel.cancel(); }
        if mods.control {
            if dominant == px(0.) { return; }
            self.video.pan_wheel.cancel();
            self.video.track_wheel.cancel();
            let Some(seq) = self.sequence() else { return };
            let (length, rate) = (extent(seq), fps(seq));
            let video = &mut self.video;
            video.zoom_anchor = event.position.x;
            let step = if dominant > px(0.) { ZOOM_STEP } else { -ZOOM_STEP };
            let level = video.zoom_wheel.wheel(video.zoom as f32 * ZOOM_UNITS, step,
                (-12. * ZOOM_UNITS, rate.log2().ceil().max(5.) as f32 * ZOOM_UNITS), immediate);
            if immediate {
                video.zoom_at(Zoom::Fine((level / ZOOM_UNITS).into()), Some(video.zoom_anchor), length, rate);
            }
        } else if mods.alt {
            if dominant == px(0.) { return; }
            self.video.pan_wheel.cancel();
            self.video.track_wheel.cancel();
            let step = if dominant > px(0.) { 1 } else { -1 };
            self.video.desk.zoom_tracks(step, event.position.y, window);
        } else if mods.shift {
            if dominant == px(0.) { return; }
            self.video.track_wheel.cancel();
            let timeline = &self.video.timeline;
            let next = self.video.pan_wheel.wheel(timeline.offset().x.as_f32(), dominant.as_f32(),
                (-timeline.max_offset().x.as_f32(), 0.), immediate);
            self.video.pan(next);
        } else {
            if d.y == px(0.) { return; }
            self.video.pan_wheel.cancel();
            let tracks = &self.video.desk.tracks;
            let y = tracks.offset().y;
            let next = self.video.track_wheel.wheel(y.as_f32(), d.y.as_f32(), (-tracks.max_offset().y.as_f32(), 0.), immediate);
            tracks.set_offset(point(px(0.), px(next)));
        }
        cx.notify();
    }
}

impl VideoState {
    pub(in crate::creation::video) fn cancel_timeline_wheels(&mut self) {
        self.zoom_wheel.cancel();
        self.pan_wheel.cancel();
        self.track_wheel.cancel();
    }

    pub(super) fn advance_timeline(&mut self, seq: &Value, window: &mut Window) {
        if self.drag.is_some() { self.cancel_timeline_wheels(); return; }
        if let Some(level) = self.zoom_wheel.advance(self.zoom as f32 * ZOOM_UNITS, false, window) {
            self.zoom_at(Zoom::Fine((level / ZOOM_UNITS).into()), Some(self.zoom_anchor), extent(seq), fps(seq));
        }
        if let Some(x) = self.pan_wheel.advance(self.timeline.offset().x.as_f32(), false, window) {
            self.pan(x);
        }
        let y = self.desk.tracks.offset().y;
        if let Some(next) = self.track_wheel.advance(y.as_f32(), false, window) {
            self.desk.tracks.set_offset(point(px(0.), px(next)));
        }
    }
}

#[cfg(test)]
#[test]
fn frame_zoom_keeps_adjacent_ticks_addressable_at_fractional_and_high_rates() {
    for rate in [24000. / 1001., 30000. / 1001., 120000. / 1001., 240.] {
        let mut ui = VideoState { cursor: 107892, ..Default::default() };
        ui.zoom_at(Zoom::Frame, None, 200000, rate);
        let scale = ui.pixels_per_second() / rate;
        assert!((48.0..96.0).contains(&scale));
        for n in [ui.cursor - 1, ui.cursor, ui.cursor + 1] {
            let at = ui.timeline.offset().x + px(x_at(n, scale));
            assert_eq!(ui.time_at(at, rate), n);
        }
    }
}
