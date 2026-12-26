use super::*;

#[derive(Clone, Copy, PartialEq)]
enum ExportAction { Preflight, Enqueue, Render }

impl ExportAction {
    fn request(self, mut args: Value, sequence: &str, track: &str, range: Option<monitor::Interval>,
        file: impl FnOnce() -> String) -> Result<Value, String> {
        args["sequenceId"] = json!(sequence);
        if args["codec"] == "wav" && !track.is_empty() { args["audioTrackId"] = json!(track); }
        if let Some(range) = range {
            args["start"] = json!(range.first);
            args["end"] = json!(range.last + 1);
        }
        if self == Self::Preflight {
            args["mode"] = json!("preflight");
        } else {
            let file = file();
            if self == Self::Enqueue && file.trim().is_empty() {
                return Err(crate::tr_format!("请填写导出文件路径", "Enter an output file path"));
            }
            args["file"] = Value::String(file);
        }
        Ok(args)
    }
}

impl CreationPanel {
    pub(super) fn export_actions(&mut self, key: &str, codec: &'static str, range: Option<monitor::Interval>, queue: &queue::Queue,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let target = if codec == "png_sequence" { crate::tr_format!("PNG 序列的新目录路径", "New directory for PNG sequence") }
            else { crate::i18n::tr("新文件的完整路径").to_owned() };
        let path = self.field(&format!("{key}file"), &target, "", window, cx).flex_1().min_w(px(200.));
        let mut actions = style::actions().items_end().child(path);
        for (action, button, name) in [
            (ExportAction::Preflight, "video-preflight", crate::tr_format!("导出检查", "Preflight")),
            (ExportAction::Enqueue, "video-batch-add", crate::tr_format!("加入导出列表", "Add to export list")),
            (ExportAction::Render, "video-export", crate::i18n::tr("导出").to_owned()),
        ] {
            let key = key.to_owned();
            let pending = queue.clone();
            actions = actions.child(self.action(button, &name, window, cx, move |this, cx| {
                // Read current inputs on click: the user may still be editing after the last estimate.
                let request = this.export_parameters(&key, codec, cx).and_then(|format| {
                    action.request(format.parameters(), &this.video.sequence, label(&this.form[&key]["audioTrackId"]),
                        range, || this.value(&format!("{key}file"), cx))
                });
                let args = match request {
                    Ok(args) => args,
                    Err(message) => { this.error = Some(message); return; }
                };
                match action {
                    ExportAction::Preflight => this.inspect_export(args, cx),
                    ExportAction::Enqueue => {
                        pending.borrow_mut().push(args);
                        this.error = None;
                    }
                    ExportAction::Render => { this.send("render", args, cx); }
                }
            }));
        }
        actions
    }

    fn inspect_export(&mut self, args: Value, cx: &mut Context<Self>) {
        self.data["videoReport"] = Value::Null;
        self.send("video.inspect", args, cx);
    }

    pub(super) fn export_reports(&self, range: monitor::Interval, length: i64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut reports = style::actions();
        for (mode, title) in [("usage", crate::tr_format!("素材引用", "Asset usage")), ("cache", crate::tr_format!("缓存统计", "Cache usage"))] {
            reports = reports.child(self.action(format!("video-report-{mode}"), &title, window, cx, move |this, cx| {
                this.inspect_export(json!({"sequenceId":this.video.sequence, "mode":mode}), cx);
            }));
        }
        if length > 0 {
            reports = reports.child(self.action("video-cache-range", &crate::tr_format!("缓存所选区间", "Cache range"), window, cx, move |this, cx| {
                this.send("video.prerender", json!({"sequenceId":this.video.sequence,"start":range.first,"end":range.last + 1}), cx);
            }));
        }
        reports
    }
}

#[cfg(test)]
#[test]
fn actions_keep_the_last_frame_and_only_require_a_path_for_the_list() {
    let range = Some(monitor::Interval { first: 7, last: 7 });
    let wav = json!({"codec":"wav"});
    let check = ExportAction::Preflight.request(wav.clone(), "seq", "track", range, || unreachable!()).unwrap();
    assert_eq!(check, json!({"codec":"wav", "sequenceId":"seq", "audioTrackId":"track", "start":7, "end":8, "mode":"preflight"}));
    assert!(ExportAction::Enqueue.request(wav.clone(), "seq", "", None, || " ".into()).is_err());
    assert_eq!(ExportAction::Render.request(wav, "seq", "", None, String::new).unwrap(),
        json!({"codec":"wav", "sequenceId":"seq", "file":""}));
    let video = |action: ExportAction| action.request(json!({"codec":"gif"}), "seq", "track", range, || "export.gif".into()).unwrap();
    let item = video(ExportAction::Enqueue);
    assert_eq!(item, video(ExportAction::Render));
    assert!(item.get("audioTrackId").is_none());
}
