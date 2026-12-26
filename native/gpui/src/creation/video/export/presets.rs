use super::*;
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
struct Presets(HashMap<gpui::WindowId, BTreeMap<String, format::ExportFormat>>);
impl gpui::Global for Presets {}

impl CreationPanel {
    fn apply_export_preset(&mut self, key: &str, params: &format::ExportFormat, window: &mut Window, cx: &mut Context<Self>) {
        self.form[key]["codec"] = json!(params.codec);
        if let Some(color) = &params.color { self.form[key]["colorSpace"] = json!(color); }
        for (field, number) in params.numbers() {
            let value = number.map(|n| n.to_string()).unwrap_or_default();
            self.export_input(&format!("{key}{field}"), "", window, cx)
                .update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }

    pub(super) fn named_export_presets(&mut self, key: &str, codec: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !cx.has_global::<Presets>() {
            cx.set_global(Presets::default());
            cx.on_window_closed(|cx, closed| { cx.global_mut::<Presets>().0.remove(&closed); }).detach();
        }
        let win = window.window_handle().window_id();
        let name_key = format!("{key}presetName");
        let input = self.field(&name_key, &crate::tr_format!("预设名称", "Preset name"), "", window, cx).w(px(180.));
        let owner = key.to_owned();
        let mut row = style::actions().items_end().child(input)
            .child(self.action("video-preset-save", &crate::tr_format!("保存预设", "Save preset"), window, cx, move |this, cx| {
                let text = this.value(&name_key, cx);
                let name = text.trim();
                if name.is_empty() {
                    this.error = Some(crate::tr_format!("请填写预设名称", "Enter a preset name"));
                    return;
                }
                match this.export_parameters(&owner, codec, cx) {
                    Ok(params) => {
                        cx.global_mut::<Presets>().0.entry(win).or_default().insert(name.to_owned(), params);
                        this.form[&owner]["preset"] = json!(name);
                        this.error = None;
                    }
                    Err(message) => this.error = Some(message),
                }
            }));
        let Some(saved) = cx.global::<Presets>().0.get(&win).filter(|items| !items.is_empty()) else { return row; };
        let selected = saved.get_key_value(label(&self.form[key]["preset"])).map(|(name, _)| name.clone());
        let choices = saved.keys().map(|name| style::PickerChoice { value: name.clone(), label: name.clone() }).collect();
        let owner = key.to_owned();
        let title = crate::tr_format!("选择预设", "Choose preset");
        row = row.child(self.studio_picker("video-preset", selected.as_deref().unwrap_or(&title), choices, window, cx,
            move |this, name, _| this.form[&owner]["preset"] = json!(name)));
        let Some(name) = selected else { return row; };
        let apply = name.clone();
        let owner = key.to_owned();
        let remove_owner = owner.clone();
        row.child(style::action("video-preset-apply", crate::tr_format!("应用预设", "Apply preset"), self.ready(),
            self.wire.scope().epoch, self.palette, window, cx).h(px(34.)).px_2().text_size(type_px(16.))
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.ready() && let Some(params) = cx.global::<Presets>().0[&win].get(&apply).cloned() {
                    this.apply_export_preset(&owner, &params, window, cx);
                    this.error = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            })))
            .child(self.action("video-preset-remove", &crate::tr_format!("移除预设", "Remove preset"), window, cx, move |this, cx| {
                if let Some(items) = cx.global_mut::<Presets>().0.get_mut(&win) { items.remove(&name); }
                this.form[&remove_owner]["preset"] = Value::Null;
            }))
    }
}
