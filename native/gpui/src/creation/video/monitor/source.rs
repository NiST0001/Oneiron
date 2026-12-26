//! Match stills and playback recipes to the current seek, revision and display quality.
use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Mode { #[default] Auto, Limit(u64), Original }

#[derive(Default)]
pub(in crate::creation::video) struct Quality {
    pub(super) mode: Mode,
    measured: Rc<Cell<Option<u64>>>,
    applied: Option<u64>,
    gpu: bool,
}

impl Quality {
    fn max_side(&self) -> u64 { self.applied.unwrap_or(960) }

    fn target(&self, seq: &Value) -> u64 {
        match self.mode {
            Mode::Auto => self.measured.get().unwrap_or(960),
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

impl VideoState {
    fn source<'a>(&self, data: &'a Value, key: &str) -> Option<&'a Value> {
        let project = &data["project"];
        let source = &data[key];
        if source["revision"].as_u64()? != project["revision"].as_u64()? || self.project != id(project)
            || source["projectId"] != self.project || source["sequenceId"] != self.sequence { return None; }
        Some(source)
    }

    pub(super) fn movie<'a>(&self, data: &'a Value, use_proxies: bool) -> Option<&'a Value> {
        self.source(data, "playback").filter(|s| (s["useProxies"] == true) == use_proxies
            && label(&s["compositionId"]) == self.switcher
            && (!s["live"].is_object() || (s["maxSide"] == self.quality.max_side()
                && (s["gpu"] == true) == (self.quality.gpu && self.switcher.is_empty())
                && self.playback.requested_start().is_none_or(|at| frame(&s["live"]["start"]) == at))))
    }

    pub(super) fn preview_file<'a>(&self, data: &'a Value) -> Option<&'a str> {
        if self.preview_revision? != data["project"]["revision"].as_u64()? || data["preview"]["frame"].as_i64()? != self.cursor {
            return None;
        }
        self.source(data, "preview")?["file"].as_str()
    }
}

impl CreationPanel {
    // Transport uses the independent live channel. Keep editing on the normal writer.
    pub(in crate::creation::video) fn transport_ready(&self) -> bool {
        self.ready() || self.enabled && self.wire.scope().active && self.opening.is_none()
            && ["generate.confirm", "generate.status", "open"].iter().any(|op|
                self.wire.pending_args(op).is_some_and(|args| args["projectId"] == self.video.project))
    }

    pub(super) fn request_monitor_source(&mut self, cx: &mut Context<Self>) {
        if let Some(owner) = self.live_owner() { self.request_live(owner, cx); }
    }

    // Still and play share a recipe at the same frame. Later seeks supersede an in-flight read.
    pub(super) fn live_owner(&self) -> Option<Value> {
        let start = self.video.playback.requested_start()?;
        let proxies = self.form["useProxies"] == true;
        (self.transport_ready() && self.wire.pending_args("open").is_none() && self.page == CreationPage::Video && self.video.movie(&self.data, proxies).is_none()).then(|| {
            let mut owner = json!({"projectId":self.video.project, "revision":self.data["project"]["revision"],
                "sequenceId":self.video.sequence, "useProxies":proxies, "start":start, "maxSide":self.video.quality.max_side()});
            if !self.video.switcher.is_empty() { owner["compositionId"] = json!(self.video.switcher); }
            else if self.video.quality.gpu { owner["gpu"] = json!(true); }
            owner
        })
    }

    pub(in crate::creation) fn live_reply(&mut self, owner: &Value, mut payload: Value) {
        if self.live_owner().as_ref() != Some(owner) { return; }
        if payload["playback"].is_object() {
            payload["playback"]["maxSide"] = owner["maxSide"].clone();
            if owner["gpu"] == true { payload["playback"]["gpu"] = json!(true); }
            self.data["playback"] = payload["playback"].take();
        } else {
            self.video.shuttle = None;
            self.video.playback.stop();
            self.error = Some(payload["error"].as_str().unwrap_or(crate::i18n::tr("读取播放数据失败")).to_owned());
        }
    }

    fn playhead_args(&self) -> Value {
        json!({"sequenceId":self.video.sequence, "frame":self.video.cursor})
    }

    pub(super) fn capture_program_frame(&mut self, as_reference: bool, cx: &mut Context<Self>) {
        self.video.stop();
        let mut args = self.playhead_args();
        if as_reference { args["trackId"] = json!(self.video.track); }
        self.send("frames.capture", args, cx);
    }

    pub(super) fn preview_playhead(&mut self, cx: &mut Context<Self>) {
        self.video.stop();
        self.video.preview_revision = self.data["project"]["revision"].as_u64();
        self.data["preview"] = Value::Null;
        self.send("preview", self.playhead_args(), cx);
    }

    pub(super) fn prerender(&mut self, cx: &mut Context<Self>) {
        self.video.stop();
        self.video.switcher.clear();
        self.data["playback"] = Value::Null;
        self.send("playback", json!({"sequenceId":self.video.sequence,"useProxies":self.form["useProxies"] == true}), cx);
    }

    pub(super) fn apply_quality(&mut self, seq: &Value) {
        let side = self.video.quality.target(seq);
        // Let the shuttle finish its current strip before changing the recipe.
        if self.video.shuttle.is_some() { return; }
        let changed = self.video.quality.gpu != self.video.gpu_composite
            && self.video.switcher.is_empty() && self.video.playing.is_none();
        if !changed && side == self.video.quality.max_side() { return; }
        self.video.quality.applied = Some(side);
        let playing = self.video.playback.playing();
        if changed {
            self.video.quality.gpu = self.video.gpu_composite;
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
        let at = self.video.cursor;
        let repeat = self.loop_interval(extent(seq));
        self.video.playback.stop();
        if playing { self.video.playback.start(at, repeat); }
        else { self.video.playback.seek_still(at); }
    }
}
