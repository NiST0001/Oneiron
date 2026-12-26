use super::*;
use gpui_base::input::InputEvent;

mod actions;
mod format;
mod presets;
mod queue;

const OUTPUT: [(&str, &str); 4] = [("width", "宽度"), ("height", "高度"), ("fps", "帧率分子"), ("fpsDen", "帧率分母")];
const CODECS: &[(&str, &str)] = &[
    ("libx264", "H.264"), ("libx265", "H.265"), ("mpeg4", "MPEG-4"),
    ("h264_nvenc", "H.264 · NVIDIA NVENC"), ("h264_qsv", "H.264 · Intel QSV"),
    ("h264_amf", "H.264 · AMD AMF"), ("h264_videotoolbox", "H.264 · Apple VideoToolbox"),
    ("prores_ks", "ProRes 422 · MOV"), ("prores_4444", "ProRes 4444 · MOV"),
    ("gif", "GIF"), ("webp", "WebP"), ("png_sequence", "PNG · RGBA"), ("wav", "WAV"),
];

fn supports_color(codec: &str) -> bool {
    !matches!(codec, "gif" | "webp" | "png_sequence" | "wav")
}

fn supports_bitrate(codec: &str) -> bool {
    supports_color(codec) && !matches!(codec, "prores_ks" | "prores_4444")
}

impl CreationPanel {
    fn export_input(&mut self, name: &str, initial: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let new = !self.fields.contains_key(name);
        let field = self.line_state(name, initial, window, cx).clone();
        if new {
            cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) { cx.notify(); }
            }).detach();
        }
        field
    }

    fn export_field(&mut self, name: &str, title: &str, initial: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.fields.contains_key(name) { self.export_input(name, initial, window, cx); }
        self.field(name, title, initial, window, cx)
    }

    fn resolution_presets(&self, key: &str, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut row = style::actions().child(studio::caption(crate::i18n::tr("分辨率"), self.palette));
        let original = crate::tr_format!("原始尺寸", "Original size");
        let width = &self.fields[&format!("{key}width")];
        let height = &self.fields[&format!("{key}height")];
        for (title, w, h) in [
            (original.as_str(), frame(&seq["width"]), frame(&seq["height"])),
            ("720p", 1280, 720), ("1080p", 1920, 1080), ("1440p", 2560, 1440), ("4K", 3840, 2160),
            ("1080×1920", 1080, 1920), ("1080×1080", 1080, 1080),
        ] {
            let width = width.clone();
            let height = height.clone();
            row = row.child(style::action(format!("video-size-{title}"), title.to_owned(), self.ready(), self.wire.scope().epoch,
                self.palette, window, cx).px_2().text_size(type_px(15.)).on_click(cx.listener(move |this, _, window, cx| {
                if !this.ready() { return; }
                for (field, n) in [(&width, w), (&height, h)] {
                    field.update(cx, |input, cx| input.set_value(n.to_string(), window, cx));
                }
                cx.stop_propagation();
                cx.notify();
            })));
        }
        row
    }

    pub(super) fn export_controls(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let key = format!("export:{}:{}:", self.video.project, id(seq));
        let mut body = pane(self.palette, cx).child(studio::heading(crate::i18n::tr("导出成片")));
        let portion = self.form[&key]["portion"] == true;
        let length = extent(seq);
        let range = monitor::Interval::read(self.monitor_marks(), length);
        let selected = crate::tr_format!("入点至出点 · {}–{} 帧", "In to out · Frames {}–{}", range.first, range.last);
        let mut span = style::actions().child(studio::caption(crate::i18n::tr("范围"), self.palette));
        for (only, title) in [(false, crate::i18n::tr("完整视频")), (true, selected.as_str())] {
            let owner = key.clone();
            span = span.child(studio::active(self.action(format!("video-range-{only}"), title, window, cx,
                move |this, _| this.form[&owner]["portion"] = json!(only)), only == portion, self.palette, window, cx));
        }
        let (codec, title) = CODECS.iter().copied().find(|&(value, _)| self.form[&key]["codec"] == value).unwrap_or(CODECS[0]);
        let choices = CODECS.iter().map(|&(value, name)| style::PickerChoice {
            value: value.to_owned(), label: if value == codec { format!("✓  {name}") } else { name.to_owned() },
        }).collect();
        let owner = key.clone();
        body = body.child(span).child(style::actions().child(studio::caption(crate::i18n::tr("编码"), self.palette))
            .child(self.studio_picker("video-export-codec", title, choices, window, cx,
                move |this, value, _| this.form[&owner]["codec"] = json!(value))));
        if codec == "wav" {
            let choices = queue::audio_choices(seq);
            let selected = label(&self.form[&key]["audioTrackId"]);
            let title = choices.iter().find(|c| c.value == selected).map_or(selected, |c| c.label.as_str()).to_owned();
            let owner = key.clone();
            body = body.child(style::actions().child(studio::caption(&crate::tr_format!("音轨", "Audio track"), self.palette))
                .child(self.studio_picker("video-export-track", &title, choices.into(), window, cx,
                    move |this, value, _| this.form[&owner]["audioTrackId"] = json!(value))));
        }
        if supports_color(codec) {
            let mut colors = style::actions().child(studio::caption(crate::i18n::tr("色彩"), self.palette));
            let bt709 = self.form[&key]["colorSpace"] == "bt709";
            for (value, label) in [("default", crate::i18n::tr("默认色彩")), ("bt709", "SDR · BT.709")] {
                let owner = key.clone();
                colors = colors.child(studio::active(self.action(format!("video-output-{value}"), label, window, cx,
                    move |this, _| this.form[&owner]["colorSpace"] = json!(value)), bt709 == (value == "bt709"), self.palette, window, cx));
            }
            body = body.child(colors);
        }
        if codec != "wav" {
            let mut format = style::actions().items_end();
            for (field, title) in OUTPUT {
                let name = format!("{key}{field}");
                format = format.child(self.export_field(&name, crate::i18n::tr(title), &seq[field].to_string(), window, cx).w(px(120.)));
            }
            if supports_bitrate(codec) {
                format = format.child(self.export_field(&format!("{key}bitrateKbps"), &crate::tr_format!("码率 kbps（留空自动）", "kbps (blank: auto)"), "", window, cx).w(px(200.)));
            }
            body = body.child(self.resolution_presets(&key, seq, window, cx)).child(format);
        }
        if length > 0 && let Ok(format) = self.export_parameters(&key, codec, cx) {
            let frames = if portion { range.last + 1 - range.first } else { length };
            body = body.child(studio::caption(&format.size_hint(seq, frames), self.palette));
        }
        body = body.child(self.named_export_presets(&key, codec, window, cx));
        let queue = queue::current(&self.video.project, window, cx);
        body = body.child(self.export_actions(&key, codec, portion.then_some(range), &queue, window, cx));
        if !queue.borrow().is_empty() { body = body.child(self.export_list(queue, window, cx)); }
        body = body.child(self.export_reports(range, length, window, cx));
        let report = &self.data["videoReport"];
        if let Some(summary) = report["summary"].as_str()
            && report["mode"].as_str().is_none_or(|m| matches!(m, "preflight" | "usage" | "cache" | "prerender"))
            && report["projectId"].as_str().is_none_or(|p| p == self.video.project)
            && report["sequenceId"].as_str().is_none_or(|s| s == id(seq))
            && (report["revision"].is_null() || report["revision"] == self.data["project"]["revision"]) {
            body = body.child(studio::caption(summary, self.palette));
        }
        body
    }
}
