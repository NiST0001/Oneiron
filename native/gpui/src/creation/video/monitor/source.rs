//! Match stills and playback recipes to the current seek, revision and display quality.
use super::*;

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

    pub(in crate::creation::video) fn preview_file<'a>(&self, data: &'a Value) -> Option<&'a str> {
        if self.program_frame() != self.cursor || self.preview_revision? != data["project"]["revision"].as_u64()?
            || data["preview"]["frame"].as_i64()? != self.cursor {
            return None;
        }
        self.source(data, "preview")?["file"].as_str()
    }
}

impl CreationPanel {
    // Transport uses the independent live channel. Keep editing on the normal writer.
    pub(in crate::creation) fn transport_ready(&self) -> bool {
        self.ready() || self.enabled && self.wire.scope().active && self.opening.is_none()
            && ["generate.confirm", "generate.status", "open"].iter().any(|op|
                self.wire.pending_args(op).is_some_and(|args| args["projectId"] == self.video.project))
    }

    pub(super) fn request_monitor_source(&mut self, cx: &mut Context<Self>) {
        if let Some(owner) = self.live_owner() { self.request_live(owner, cx); }
    }

    // Still and play share a recipe at the same frame. Later seeks supersede an in-flight read.
    pub(super) fn live_owner(&self) -> Option<Value> {
        if !self.transport_ready() || self.wire.pending_args("open").is_some() || self.page != CreationPage::Video {
            return None;
        }
        let resize = self.video.quality.pending.filter(|_| self.video.playback.running_live());
        let (start, side) = match resize {
            Some(pending) => pending,
            None => (self.video.playback.requested_start()?, self.video.quality.max_side()),
        };
        let proxies = self.form["useProxies"] == true;
        (resize.is_some() || self.video.movie(&self.data, proxies).is_none()).then(|| {
            let mut owner = json!({"projectId":self.video.project, "revision":self.data["project"]["revision"],
                "sequenceId":self.video.sequence, "useProxies":proxies, "start":start, "maxSide":side});
            if !self.video.switcher.is_empty() { owner["compositionId"] = json!(self.video.switcher); }
            else if self.video.quality.gpu { owner["gpu"] = json!(true); }
            owner
        })
    }

    pub(in crate::creation) fn live_reply(&mut self, owner: &Value, mut payload: Value) {
        if self.live_owner().as_ref() != Some(owner) { return; }
        let resizing = self.video.quality.pending.take().is_some() && self.video.playback.running_live();
        if payload["playback"].is_object() {
            payload["playback"]["maxSide"] = owner["maxSide"].clone();
            if owner["gpu"] == true { payload["playback"]["gpu"] = json!(true); }
            if resizing {
                if !self.video.playback.replace_picture(payload["playback"].take()) {
                    self.video.quality.failed = owner["maxSide"].as_u64();
                }
                return;
            }
            self.data["playback"] = payload["playback"].take();
        } else {
            if !resizing {
                self.video.shuttle = None;
                self.video.playback.stop();
            } else {
                self.video.quality.failed = owner["maxSide"].as_u64();
            }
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

}
