use super::*;
use crate::i18n::tr;
use gpui::Div;
use panel_style::{settings_hint as hint, settings_row as row};

pub(super) const START: usize = SPEECH_START + SPEECH.len();
pub(super) const FIELDS: [(&str, &str); 4] = [
    ("provider", "提供商 ID"),
    ("model", "模型 ID"),
    ("frames", "视频抽帧数（1–32）"),
    ("pdfPages", "PDF 最大页数（1–100）"),
];
pub(super) const SWITCHES: [(&str, &str); 2] = [
    ("preferNative", "优先使用模型原生输入"),
    ("autoConvert", "自动转换"),
];

#[derive(Default)]
pub(super) struct Form {
    pub(super) config: Value,
    pub(super) saved: bool,
    pub(super) open: bool,
    edits: [Option<bool>; 2],
}

impl Form {
    pub(super) fn values(&self) -> [String; 4] {
        FIELDS.map(|(key, _)| match &self.config[key] {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        })
    }

    fn flag(&self, index: usize) -> bool {
        self.edits[index].unwrap_or(self.config[SWITCHES[index].0] == true)
    }

    fn args(&self, [provider, model, frames, pages]: [&str; 4]) -> Result<Value, &'static str> {
        if provider.is_empty() != model.is_empty() {
            return Err(tr("请填写提供商和模型 ID，或同时留空。"));
        }
        let frames = data::number(frames, 1, 32).ok_or(tr("请输入 1 至 32 的整数"))?;
        let pages = data::number(pages, 1, 100).ok_or(tr("请输入 1 至 100 的整数"))?;
        Ok(json!({
            "preferNative": self.flag(0), "autoConvert": self.flag(1),
            "provider": provider, "model": model, "frames": frames, "pdfPages": pages,
        }))
    }
}

impl PreferencesPanel {
    fn multimodal_args(&self, cx: &gpui::App) -> Result<Value, &'static str> {
        let values: [_; 4] = std::array::from_fn(|i| self.editors[START + i].input.read(cx).value());
        self.multimodal.args(values.each_ref().map(|s| s.trim()))
    }

    pub(super) fn adopt_multimodal(&mut self, payload: Value, cx: &mut Context<Self>) -> bool {
        if !payload.is_object() { return false; }
        self.multimodal.config = payload;
        self.multimodal.edits = [None; 2];
        let unchanged = self.multimodal_args(cx).as_ref() == Ok(&self.multimodal.config);
        for (editor, value) in self.editors[START..].iter_mut().zip(self.multimodal.values()) {
            editor.baseline = value;
            editor.dirty = !unchanged && editor.input.read(cx).value().trim() != editor.baseline;
        }
        self.multimodal.saved = true;
        true
    }

    pub(super) fn multimodal_settings(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let form = &self.multimodal;
        let title = format!("{}  {}", if form.open { "▾" } else { "▸" }, tr("多模态输入"));
        let mut section = panel_style::settings_surface(p, cx).child(self.action(
            "multimodal-toggle", title, true, form.open, |panel, window, cx| {
                if panel.settings_composing(window, cx) { return; }
                panel.multimodal.open = !panel.multimodal.open;
                cx.notify();
            }, window, cx,
        ));
        if !form.open { return section; }
        if form.config["error"] == true {
            return section.child(hint(tr("多模态输入设置读取失败，请刷新重试。"), p));
        }
        for (i, (key, label)) in SWITCHES.into_iter().enumerate() {
            let on = form.flag(i);
            section = section.child(row(tr(label), "", p).child(self.action(
                ("multimodal-switch", i), if on { tr("开启") } else { tr("关闭") }, self.enabled(), on,
                move |panel, window, cx| {
                    if panel.settings_composing(window, cx) { return; }
                    let form = &mut panel.multimodal;
                    let next = !form.flag(i);
                    form.edits[i] = (form.config[key] != next).then_some(next);
                    form.saved = false;
                    cx.notify();
                }, window, cx,
            )));
        }
        section = section
            .child(hint(tr("自动转换使用本机 FFmpeg 抽帧、Poppler 读取 PDF，并使用语音服务中配置的本机识别模型转写音频。"), p))
            .child(hint(tr("指定视觉理解模型后，调用时会上传图片或视频帧，可能产生费用。两项均可留空。"), p));
        let fields = &self.editors[START..];
        for ((_, label), editor) in FIELDS.iter().zip(fields) {
            section = section.child(row(tr(label), "", p).child(
                div().w(px(360.)).max_w_full().min_w_0().child(panel_style::input(&editor.input, p, cx)),
            ));
        }
        let args = self.multimodal_args(cx);
        if let Err(error) = &args { section = section.child(hint(error, p)); }
        let dirty = fields.iter().any(|e| e.dirty) || form.edits.iter().any(Option::is_some);
        panel_style::notifications::sync("multimodal-saved", (form.saved && !dirty).then_some(tr("多模态输入设置已保存")), window, cx);
        section.child(self.action("save-multimodal", tr("保存多模态设置"), self.enabled() && dirty && args.is_ok(), false,
            |panel, window, cx| {
                if panel.settings_composing(window, cx) { return; }
                if let Ok(args) = panel.multimodal_args(cx) {
                    panel.submit("multimodal.set", args, cx);
                }
            }, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multimodal_preserves_false_and_numeric_limits() {
        let form = Form { config: json!({"preferNative":true}), edits: [Some(false), Some(true)], ..Default::default() };
        assert_eq!(form.args(["", "", "32", "100"]).unwrap(), json!({
            "preferNative":false, "autoConvert":true, "provider":"", "model":"", "frames":32, "pdfPages":100,
        }));
        assert!(form.args(["p", "m", "1", "1"]).is_ok());
        assert!(form.args(["p", "", "1", "1"]).is_err());
        for (frames, pages) in [("0", "1"), ("33", "1"), ("1", "0"), ("1", "101")] {
            assert!(form.args(["", "", frames, pages]).is_err());
        }
    }
}
