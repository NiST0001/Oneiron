//! Viewport limits and load feedback for the program monitor.
use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Mode { #[default] Auto, Limit(u64), Original }

#[derive(Default)]
pub(in crate::creation::video) struct Quality {
    pub(super) mode: Mode,
    measured: Rc<Cell<Option<u64>>>,
    pub(super) applied: Option<u64>,
    pub(super) gpu: bool,
    pub(super) pending: Option<(i64, u64)>,
    pub(super) failed: Option<u64>,
    load: Load,
}

#[derive(Default)]
struct Load {
    since: Option<(Instant,i64)>,
    cap: Option<u64>,
    healthy: u8,
}

impl Load {
    fn sample(&mut self, now: Instant, side: u64, expected: f64, (rate, drops): (Option<f64>, i64)) {
        let (start, last) = *self.since.get_or_insert((now, drops));
        if drops < last {
            self.since = None;
            self.healthy = 0;
            return;
        }
        let seconds = now.duration_since(start).as_secs_f64();
        if seconds < 2. { return; }
        self.since = Some((now, drops));
        let Some(fps) = rate else { self.healthy = 0; return };
        let lost = (drops - last) as f64 / (seconds * expected);
        if lost > 0.08 || fps < expected * 0.82 {
            self.healthy = 0;
            self.cap = Some(if side > 960 { 960 } else { 480 });
        } else if lost == 0. && fps >= expected * 0.97 {
            self.healthy += 1;
            if self.healthy >= 5 {
                self.healthy = 0;
                self.cap = match self.cap { Some(480) => Some(960), _ => None };
            }
        } else {
            self.healthy = 0;
        }
    }
}

#[test]
fn adaptive_quality_needs_sustained_recovery() {
    let mut load=Load::default();
    let now=Instant::now();
    for n in 0..=6 {
        load.sample(now+std::time::Duration::from_secs(n*2),1920,30.,(Some(30.),if n==0 {0}else{12}));
        assert_eq!(load.cap,if n==0 || n==6 {None}else{Some(960)});
    }
}

impl Quality {
    pub(super) fn max_side(&self) -> u64 { self.applied.unwrap_or(960) }

    fn target(&self, seq: &Value) -> u64 {
        match self.mode {
            Mode::Auto => self.measured.get().unwrap_or(960).min(self.load.cap.unwrap_or(1920)),
            Mode::Limit(side) => side,
            Mode::Original => frame(&seq["width"]).max(frame(&seq["height"])).max(1) as u64,
        }
    }

    pub(super) fn measure(&self, seq: &Value) -> impl IntoElement + use<> {
        let resolution = program_resolution(seq);
        let measured = self.measured.clone();
        canvas(|_, _, _| (), move |screen, _, window, _| {
            let picture = ObjectFit::Contain.get_bounds(screen, resolution).size;
            let side = f32::from(picture.width.max(picture.height)) * window.scale_factor();
            let tier = if side <= 480. { 480 } else if side <= 960. { 960 } else { 1920 };
            if side > 0. && measured.replace(Some(tier)) != Some(tier) { window.request_animation_frame(); }
        }).absolute().inset_0().size_full()
    }
}

impl CreationPanel {
    pub(super) fn collect_quality(&mut self) {
        match self.video.playback.picture_reply.take() {
            Some(Ok(source)) if source["projectId"] == self.video.project
                && source["sequenceId"] == self.video.sequence
                && source["revision"] == self.data["project"]["revision"]
                && (source["useProxies"] == true) == (self.form["useProxies"] == true)
                && label(&source["compositionId"]) == self.video.switcher => {
                self.video.quality.applied = source["maxSide"].as_u64();
                self.data["playback"] = source;
            }
            Some(Err(side)) => self.video.quality.failed = Some(side),
            _ => {}
        }
    }

    pub(super) fn apply_quality(&mut self, seq: &Value) {
        if self.video.playback.switching_picture() {
            if self.video.playback.playing() { return; }
            // A suspended decoder waits for resume. Reissue the visible still
            // with the latest controls rather than waiting on its candidate.
            self.video.playback.restart_still(self.video.program_frame());
        }
        let active = self.video.playback.running_live() && self.video.shuttle.is_none()
            && self.video.movie(&self.data, self.form["useProxies"] == true).is_some_and(|m| m["live"].is_object());
        let quality = &mut self.video.quality;
        if !active {
            quality.pending = None;
            quality.failed = None;
        }
        if quality.mode != Mode::Auto {
            quality.load = Load::default();
        } else if active {
            quality.load.sample(Instant::now(), quality.max_side(), fps(seq), self.video.playback.statistics());
        } else {
            quality.load.since = None;
            quality.load.healthy = 0;
        }
        if self.video.shuttle.is_some() { return; }
        let side = quality.target(seq);
        let changed = quality.gpu != self.video.gpu_composite
            && self.video.switcher.is_empty() && self.video.playing.is_none();
        if !changed && quality.failed == Some(side) { return; }
        quality.failed = None;
        if !changed && side == quality.max_side() {
            quality.pending = None;
            return;
        }
        if active && !changed {
            // Freeze one request position; the audio clock keeps moving while Node composes.
            if quality.pending.is_none_or(|(_, size)| size != side) {
                quality.pending = Some((self.video.playback.resize_start(self.video.cursor), side));
            }
            return;
        }
        quality.pending = None;
        quality.applied = Some(side);
        let playing = self.video.playback.playing();
        if changed {
            quality.gpu = self.video.gpu_composite;
            self.data["playback"] = Value::Null;
            self.video.playback.reset_preview();
            if extent(seq) == 0 { return; }
            self.video.preview_revision = None;
        } else {
            // Resolution alone leaves pre-rendered movies and precise stills alone.
            let player = &self.video.playback;
            if !self.data["playback"]["live"].is_object()
                || !playing && (player.needs_source() || player.surface(0).is_none()) { return; }
        }
        let at = self.video.program_frame();
        let repeat = self.loop_interval(extent(seq));
        self.video.playback.stop();
        if playing { self.video.playback.start(at, repeat); }
        else { self.video.playback.seek_still(at); }
    }
}
