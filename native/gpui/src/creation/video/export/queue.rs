use super::*;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

// The panel form is reset on page changes. Keep pending deliveries with the window instead.
pub(super) type Queue = Rc<RefCell<Vec<Value>>>;
#[derive(Default)]
struct Exports(HashMap<(gpui::WindowId, String), Queue>);
impl gpui::Global for Exports {}

pub(super) fn current(project: &str, window: &Window, cx: &mut App) -> Queue {
    if !cx.has_global::<Exports>() {
        cx.set_global(Exports::default());
        cx.on_window_closed(|cx, closed| {
            cx.global_mut::<Exports>().0.retain(|(window, _), _| *window != closed);
        }).detach();
    }
    let key = (window.window_handle().window_id(), project.to_owned());
    if let Some(queue) = cx.global::<Exports>().0.get(&key) { return queue.clone(); }
    cx.global_mut::<Exports>().0.entry(key).or_default().clone()
}

pub(super) fn audio_choices(seq: &Value) -> Vec<style::PickerChoice<String>> {
    let mut choices = vec![style::PickerChoice { value: String::new(), label: crate::tr_format!("完整混音", "Full mix") }];
    for track in rows(&seq["tracks"]).iter().filter(|t| audio(t)) {
        let name = track["name"].as_str().unwrap_or_else(|| track_name(kind(track)));
        choices.push(style::PickerChoice { value: id(track).to_owned(), label: format!("A{} · {name}", choices.len()) });
    }
    choices
}

fn description(project: &Value, output: &Value) -> String {
    let sequence = label(&output["sequenceId"]);
    let seq = find(&project["sequences"], sequence).unwrap_or(&Value::Null);
    let title = seq["name"].as_str().unwrap_or(sequence);
    let format = label(&output["codec"]);
    let mut details = vec![title.to_owned(), CODECS.iter().find(|c| c.0 == format).map_or(format, |c| c.1).to_owned()];
    if format == "wav" {
        let track = label(&output["audioTrackId"]);
        details.push(audio_choices(seq).into_iter().find(|c| c.value == track).map_or_else(|| track.to_owned(), |c| c.label));
    } else {
        details.push(format!("{}×{} · {}/{} fps", output["width"], output["height"], output["fps"], output["fpsDen"]));
        if let Some(rate) = output["bitrateKbps"].as_u64() { details.push(format!("{rate} kbps")); }
        if output["colorSpace"] == "bt709" { details.push("BT.709".into()); }
    }
    details.push(match (output["start"].as_i64(), output["end"].as_i64()) {
        (Some(first), Some(end)) => crate::tr_format!("{}–{} 帧", "Frames {}–{}", first, end - 1),
        _ => crate::i18n::tr("完整视频").to_owned(),
    });
    format!("{}\n{}", details.join(" · "), label(&output["file"]))
}

impl CreationPanel {
    pub(super) fn export_list(&self, queue: Queue, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let outputs = queue.borrow();
        let count = outputs.len();
        let mut list = div().flex().flex_col().gap_2().min_w_0().flex_none();
        let start = queue.clone();
        list = list.child(style::actions().child(studio::heading(&crate::tr_format!("导出列表 · {count}", "Export list · {count}")))
            .child(self.action("video-batch-start", &crate::tr_format!("开始批量导出", "Start batch export"), window, cx, move |this, cx| {
                this.send("render.batch", json!({"outputs": &*start.borrow()}), cx);
            })));
        for (i, output) in outputs.iter().enumerate() {
            let remove = queue.clone();
            list = list.child(div().flex().items_center().gap_2()
                .child(studio::caption(&description(&self.data["project"], output), self.palette).flex_1())
                .child(self.action(("video-batch-remove", i), crate::i18n::tr("移除"), window, cx, move |_, _| {
                    remove.borrow_mut().remove(i);
                })));
        }
        list
    }
}
