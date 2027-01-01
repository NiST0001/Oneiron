use super::*;

impl CreationPanel {
    pub(in crate::creation::text) fn text_rich_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.text_ensure_rich(window, cx);
        let p = self.palette;
        let font = self.text.font_size;
        let mut changed = false;
        let viewport = &self.text.preview_scroll;
        let top = -f32::from(viewport.offset().y);
        let height = f32::from(viewport.bounds().size.height);
        let mut y = 0.;
        let mut spacer = 0.;
        let mut rows = Vec::new();
        self.text.view.visible.clear();
        let Some(doc) = self.text.rich.as_mut() else { return div(); };
        for block in &mut doc.blocks {
            let kind = &block.kind;
            let id = block.id;
            let editor = &block.editor;
            let links = if block.source.contains('@') {
                Self::editor_links(&self.data["project"], editor, window, cx)
            } else { None };
            let (size, line_height, weight, ink, mono) = block_typography(kind, font, p);
            let padding = match kind {
                BlockKind::Heading(_) => 10.,
                BlockKind::Code { .. } => 12. + f32::from(window.rem_size()),
                _ => 0.,
            };
            // Keep the active editor mounted. Reserve cached heights outside a viewport of overscan.
            let cached = line_height * block.rows as f32 + padding;
            if height > 0. && Some(id) != doc.active && !self.text.view.anchored(editor) && (y + cached < top - height || y > top + height * 2.) {
                spacer += cached;
                y += cached;
                continue;
            }
            if spacer > 0. {
                rows.push(div().flex_none().h(px(spacer)).into_any_element());
                spacer = 0.;
            }
            self.text.view.visible.push(editor.clone());
            let wrap = editor.read(cx).display_map().wrap_row_count().max(1);
            let count = if matches!(kind, BlockKind::Code { .. }) {
                editor.read(cx).value().split('\n').count().max(wrap)
            } else { wrap };
            changed |= block.rows != count;
            block.rows = count;
            let height = line_height * count as f32;
            y += height + padding;
            let editor_box = div().relative().w_full().h(px(height)).overflow_hidden()
                .text_size(px(size)).line_height(px(line_height)).font_weight(weight)
                .when(mono, |d| d.font_family(style::CodeFont::family(cx)))
                .text_color(rgb(ink))
                .child(Editor::new(editor)).children(links)
                .when(doc.active == Some(id), |d| d.child(caret::layer(editor, p, self.text.vim)));
            let mut row = div().id(("text-rich-row", id))
                .flex_none().relative().w_full().min_w_0()
                .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if this.text_rich_key(id, event, window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }));
            row = match kind {
                BlockKind::Heading(_) => row.pt(px(8.)).pb(px(2.)).child(editor_box),
                BlockKind::Quote => row.flex().gap_2().pl(px(4.)).pr(px(4.))
                    .child(div().w(px(3.)).flex_none().rounded(px(2.)).bg(rgb(p.selection_ink())))
                    .child(div().flex_1().min_w_0().child(editor_box)),
                BlockKind::Bullet { indent } => row.flex().items_start().gap_2()
                    .pl(px(8. + *indent as f32 * 18.))
                    .child(div().flex_none().min_w(px(12.)).text_size(px(size)).line_height(px(line_height))
                        .text_color(rgb(p.colors().muted)).child("•"))
                    .child(div().flex_1().min_w_0().child(editor_box)),
                BlockKind::Ordered { indent, number } => row.flex().items_start().gap_2()
                    .pl(px(8. + *indent as f32 * 18.))
                    .child(div().flex_none().min_w(px(24.)).text_right().text_size(px(size))
                        .line_height(px(line_height)).text_color(rgb(p.colors().muted))
                        .child(format!("{number}.")))
                    .child(div().flex_1().min_w_0().child(editor_box)),
                BlockKind::Code { .. } => row.py(px(6.)).child(
                    div().w_full().rounded(px(10.)).bg(rgb(p.colors().surface)).px_3().py_2()
                        .child(editor_box)),
                BlockKind::Paragraph => row.child(editor_box),
            };
            rows.push(row.into_any_element());
        }
        if spacer > 0. { rows.push(div().flex_none().h(px(spacer)).into_any_element()); }
        if changed { cx.notify(); }
        self.text.preview_motion.set_animation_enabled(!cx.reduce_motion() && p != NativePalette::Contrast);
        let scroll = self.text.preview_motion.vertical_viewport("creation-text-rich-scroll", false)
            .w_full().flex_1().min_w_0().min_h_0().flex().flex_col()
            .child(div().w_full().max_w(px(READING_COLUMN)).self_center().flex_none().flex().flex_col()
                .pb(px(80.)).children(rows));
        let caret = window.use_keyed_state("text-rich-follow", cx, |_, _| std::cell::Cell::new(None));
        let motion = self.text.preview_motion.clone();
        let active = self.active_rich_editor().map(|(_, editor)| editor.clone());
        // Only a new caret position requests reveal. Wheel scrolling alone leaves it parked.
        let follow = gpui::canvas(|_, _, _| (), move |_, _, window, cx| {
            let Some(editor) = active.as_ref().filter(|e| e.focus_handle(cx).is_focused(window)) else { return };
            let state = editor.read(cx);
            let pos = state.cursor();
            let Some(rect) = state.range_to_bounds(&(pos..pos)) else { return };
            let key = Some((editor.entity_id(), pos));
            if caret.read(cx).replace(key) != key {
                motion.follow_row(rect.top() - motion.native().bounds().top(), rect.size.height, 0., window);
            }
        }).absolute().size_full();
        div().relative().w_full().flex_1().min_h_0().flex().flex_col().child(Self::text_zoom_layer(cx)).child(scroll).child(follow)
    }
}

fn block_typography(kind: &BlockKind, font: TextSize, palette: NativePalette)
    -> (f32, f32, FontWeight, u32, bool) {
    let base = font.px();
    let line = font.line_height();
    match kind {
        BlockKind::Heading(level) => {
            let scale = match level { 1 => 1.85, 2 => 1.58, 3 => 1.36, 4 => 1.20, 5 => 1.10, _ => 1.04 };
            let size = (base * scale).round();
            let line = (size * 1.38).round();
            (size, line, FontWeight::SEMIBOLD, palette.colors().text, false)
        }
        BlockKind::Quote => (base, line, FontWeight::NORMAL, palette.colors().muted, false),
        BlockKind::Code { .. } => {
            let size = base - 1.;
            (size, (size * 1.55).round(), FontWeight::NORMAL, palette.colors().text, true)
        }
        _ => (base, line, FontWeight::NORMAL, palette.colors().text, false),
    }
}
