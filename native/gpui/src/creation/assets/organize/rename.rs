use super::*;

struct Pattern {
    prefix: String,
    suffix: String,
    find: String,
    replacement: String,
    counter: Option<(usize, usize)>,
    omit_stem: bool,
}

impl Pattern {
    fn apply(&self, original: &str, index: usize) -> String {
        let (stem, extension) = original.rfind('.').filter(|&i| i > 0)
            .map(|i| original.split_at(i)).unwrap_or((original, ""));
        let mut name = self.prefix.clone();
        if !self.omit_stem {
            if self.find.is_empty() { name.push_str(stem); }
            else { name.push_str(&stem.replace(&self.find, &self.replacement)); }
        }
        if let Some((start, width)) = self.counter {
            name.push_str(&format!("{:0width$}", start + index));
        }
        name.push_str(&self.suffix);
        format!("{}{extension}", name.trim())
    }
}

impl CreationPanel {
    pub(in crate::creation::assets) fn batch_names(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) -> Div {
        if ids.is_empty() { return studio::caption(tr("请先选择要重命名的素材。"), self.palette); }
        let omit = self.form["omitStem"] == true;
        let mut inputs = style::actions().items_end();
        for (key, title) in [("batch-prefix", tr("前缀")), ("batch-suffix", tr("后缀")),
            ("batch-start", tr("起始编号，如 001")), ("batch-find", tr("查找")), ("batch-replace", tr("替换为"))] {
            if omit && matches!(key, "batch-find" | "batch-replace") { continue; }
            self.search_input(key, "", window, cx);
            inputs = inputs.child(self.field(key, title, "", window, cx).min_w(px(128.)).flex_1());
        }
        let button = self.action("batch-omit", tr("去除原名"), window, cx,
            move |this, _| this.form["omitStem"] = json!(!omit));
        let mut actions = style::actions().child(studio::active(button, omit, self.palette, window, cx));
        let mut body = div().flex().flex_col().gap_2().child(inputs);
        let start = self.value("batch-start", cx);
        let start = start.trim();
        let counter = if start.is_empty() { None } else if let Ok(n) = start.parse::<usize>()
            && n.checked_add(ids.len() - 1).is_some() {
            Some((n, start.len()))
        } else {
            return body.child(actions).child(studio::caption(tr("请填写有效的起始编号，留空跳过编号。"), self.palette));
        };
        let pattern = Pattern {
            prefix: self.value("batch-prefix", cx), suffix: self.value("batch-suffix", cx),
            find: self.value("batch-find", cx), replacement: self.value("batch-replace", cx),
            counter, omit_stem: omit,
        };
        let mut changes = Vec::new();
        let mut preview = Vec::with_capacity(ids.len());
        for asset in rows(&self.data["project"]["assets"]) {
            if self.form["assetIds"][studio::id(asset)] != true { continue; }
            let old = file_name(asset);
            let new = pattern.apply(old, preview.len());
            if old != new { changes.push(json!({"id":asset["id"],"name":new})); }
            preview.push((old.to_owned(), new));
        }
        if !changes.is_empty() {
            let title = crate::tr_format!("确认重命名 {} 项", "Rename {} items", changes.len());
            actions = actions.child(self.action("batch-submit", &title, window, cx,
                move |this, cx| this.send("assets.batchRename", json!({"names":changes}), cx)));
        }
        let height = px(28. * preview.len().min(5) as f32);
        let palette = self.palette;
        let band = RowBand::new(preview.len(), 28., 0., move |range, _, _, _| {
            preview[range].iter().map(|(old, new)| {
                div().flex().items_center().gap_2().child(studio::caption(old, palette).flex_1().truncate())
                    .child("→").child(div().flex_1().min_w_0().truncate().text_size(type_px(16.))
                        .when(old != new, |d| d.text_color(rgb(palette.selection_ink()))).child(new.clone()))
                    .into_any_element()
            }).collect()
        });
        body = body.child(div().id("batch-name-preview").w_full().h(height).smooth_y(window, cx, None).child(band));
        body.child(actions)
    }
}

#[cfg(test)]
#[test]
fn batch_names_preserve_extension_and_pad_the_start_number() {
    let mut pattern = Pattern { prefix: "A_".into(), suffix: "-好".into(), find: "旧".into(),
        replacement: "新".into(), counter: Some((9, 3)), omit_stem: false };
    assert_eq!(pattern.apply("旧.图.PNG", 1), "A_新.图010-好.PNG");
    pattern.omit_stem = true;
    assert_eq!(pattern.apply("图.PNG", 0), "A_009-好.PNG");
}
