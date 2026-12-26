use super::*;

fn capacity(bytes: Option<u64>) -> String {
    let Some(bytes) = bytes else { return "—".into() };
    if bytes < 1024 { return format!("{bytes} B"); }
    let mut n = bytes as f64;
    let mut unit = "B";
    for next in ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        if n < 1024. { break; }
        n /= 1024.;
        unit = next;
    }
    format!("{n:.1} {unit}")
}

impl CreationPanel {
    pub(in crate::creation) fn library_status(&self, count: usize, items: &[usize], _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sizes = self.library_sizes(cx);
        let total = capacity(items.iter().map(|&i| sizes[i].bytes).sum());
        let folder = self.form["pickedFolder"].is_string();
        let entities = self.entity_target();
        let mut selected = usize::from(folder);
        let mut picked = (!folder).then_some(0u64);
        // Actions keep their actual selection even when a filter hides a selected card.
        if let Some(ids) = self.form["assetIds"].as_object() && !ids.is_empty() {
            for (i, item) in rows(&self.data["project"][self.tag_items()]).iter().enumerate() {
                if !ids.get(studio::id(item)).is_some_and(|on| on == true) { continue; }
                selected += 1;
                picked = if entities { None } else { picked.zip(sizes[i].bytes).map(|(a, b)| a + b) };
            }
        }
        let picked = capacity(picked);
        let summary = crate::tr_format!("{count} 项 · 合计 {total}", "{count} items · Total {total}");
        let selection = crate::tr_format!("已选 {selected} 项 · {picked}", "{selected} selected · {picked}");
        let p = self.palette;
        style::settings_surface(p, cx).flex_none().flex_row().flex_wrap().items_center().justify_between().px_3().py_2().gap_1()
            .child(studio::caption(&summary, p).truncate())
            .child(studio::caption(&selection, p).truncate().when(selected > 0, |d| d.text_color(rgb(p.selection_ink()))))
    }
}
