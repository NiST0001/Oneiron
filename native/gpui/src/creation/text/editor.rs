//! Text editing surface, Markdown preview and the workbench header.
use super::*;
use gpui::{FontWeight, KeyDownEvent, SharedString};
use gpui_base::input::{InputAccessibility, InputEditorStyle, InputEvent, Textarea};
use oneiron_native_dev::scroll::SmoothViewport;
use std::sync::Arc;

fn text_editor_style(palette: NativePalette) -> InputEditorStyle {
    let colors = palette.colors();
    InputEditorStyle {
        foreground: rgb(colors.text).into(),
        muted_foreground: rgb(colors.muted).into(),
        background: gpui::transparent_black().into(),
        selection: style::highlight(palette, 0.35),
        caret: rgb(colors.accent).into(),
        ..Default::default()
    }
}

fn markdown_style(palette: NativePalette) -> gpui_base::TextViewStyle {
    let colors = palette.colors();
    gpui_base::TextViewStyle::default()
        .with_dark(true)
        .with_foreground(rgb(colors.text).into())
        .with_muted_foreground(rgb(colors.muted).into())
        .with_link(rgb(colors.accent).into())
        .with_selection(style::highlight(palette, 0.35))
        .with_code_background(rgb(colors.surface).into())
}

impl CreationPanel {
    fn text_prepare_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let palette = self.palette;
        if let Some(editor) = self.text.editor.clone() {
            if self.text.style_palette != Some(palette) {
                editor.update(cx, |state, _| state.set_editor_style(text_editor_style(palette)));
                self.text.style_palette = Some(palette);
            }
        } else {
            let editor = cx.new(|cx| {
                let mut state = oneiron_native_dev::scroll::textarea(window, cx)
                    .submit_on_enter(false)
                    .placeholder(crate::i18n::textarea_placeholder("开始写作…", window, cx));
                state.set_editor_style(text_editor_style(palette));
                state.set_accessibility(InputAccessibility::new(Some(gpui::Role::TextInput))
                    .with_label(Some(crate::i18n::tr("文本内容").into())));
                state
            });
            cx.subscribe(&editor, |this, editor, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) { this.text_editor_events(&editor, cx); }
            }).detach();
            self.text.editor = Some(editor);
            self.text.style_palette = Some(palette);
        }
        if let Some((id, value)) = self.text.editor_pending.take() {
            if self.text.loaded == id && let Some(editor) = self.text.editor.clone() {
                editor.update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
    }

    pub(in crate::creation) fn text_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.text_prepare_editor(window, cx);
        let mut page = div().w_full().min_w_0().flex_1().min_h_0().flex().gap_3()
            .child(self.text_library(window, cx))
            .child(self.text_studio(window, cx))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let mods = event.keystroke.modifiers;
                if event.keystroke.key == "s" && (mods.control || mods.platform) && !mods.shift && !mods.alt {
                    if this.ready() && this.text.dirty {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.text_save(cx);
                    }
                }
            }));
        if let Some(popup) = self.module_menu_popup(window, cx) { page = page.child(popup); }
        page
    }

    fn text_mode_button(&self, id: &'static str, title: &str, mode: Mode, window: &mut Window,
        cx: &mut Context<Self>) -> style::Projected<Button> {
        let selected = self.text.mode == mode;
        studio::active(self.action(id, title, window, cx, move |this, _| this.text.mode = mode),
            selected, self.palette, window, cx)
            .h(px(32.)).px_2().text_size(type_px(15.))
    }

    fn text_editor_pane(&self, format: &str, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let Some(editor) = self.text.editor.clone() else { return div(); };
        let mut pane = style::raised(div().flex_1().min_w_0().min_h_0()
            .flex().flex_col().p_4(), p, p.colors().surface, 14., cx);
        if p == NativePalette::Contrast { pane = pane.border_1().border_color(rgb(p.colors().border)); }
        if is_code_format(format) { pane = pane.font_family(style::CodeFont::family(cx)); }
        pane.text_size(type_px(18.)).line_height(px(29.))
            .child(div().flex_1().min_w_0().min_h_0().flex().flex_col().child(Textarea::new(&editor)))
    }

    fn text_preview_pane(&mut self, content: SharedString, format: &str, window: &mut Window,
        cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut pane = style::raised(div().flex_1().min_w_0().min_h_0()
            .flex().flex_col(), p, p.colors().surface, 14., cx);
        if p == NativePalette::Contrast { pane = pane.border_1().border_color(rgb(p.colors().border)); }
        let body = if format == "markdown" {
            gpui_base::TextView::markdown(
                ElementId::from(format!("creation-text-preview-{}", self.text.loaded)),
                content,
            ).style(markdown_style(p)).scrollable(false).selectable(true)
                .image_source(|_| gpui::ImageSource::Custom(Arc::new(|_, _| None)))
                .on_link_click(|_, _, _, _| {})
                .into_any_element()
        } else {
            div().w_full().min_w_0().whitespace_normal().text_size(type_px(18.)).line_height(px(30.))
                .when(is_code_format(format), |d| d.font_family(style::CodeFont::family(cx))
                    .text_size(type_px(17.))).child(content).into_any_element()
        };
        pane.child(div().id("creation-text-preview-scroll").w_full().flex_1().min_h_0().flex().flex_col()
            .p_5().text_size(type_px(18.)).smooth_y(window, cx, Some(&self.text.preview_scroll)).child(body))
    }

    fn text_empty_state(&self, title: &str, detail: &str, cx: &App) -> Div {
        let p = self.palette;
        style::raised(div().flex_1().min_w_0().min_h_0().flex().flex_col().items_center().justify_center()
            .gap_2().p_6(), p, p.colors().surface, 14., cx)
            .when(p == NativePalette::Contrast, |d| d.border_1().border_color(rgb(p.colors().border)))
            .child(div().text_size(type_px(20.)).font_weight(FontWeight::SEMIBOLD).child(title.to_owned()))
            .child(creation_hint(detail, p))
    }

    fn text_studio(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let selected = self.text.selected.clone();
        let asset = studio::find(&self.data["project"]["assets"], &selected)
            .filter(|a| a["kind"] == "text").cloned();
        let ready_doc = !selected.is_empty() && self.text.loaded == selected && self.text.docs.contains_key(&selected);
        let name = asset.as_ref().map(|a| label(&a["name"]).to_owned()).unwrap_or_default();
        let path = asset.as_ref().map(|a| label(&a["path"]).to_owned()).unwrap_or_default();
        let format = self.text.docs.get(&selected).map(|d| d.format.clone())
            .or_else(|| asset.as_ref().map(|a| label(&a["textFormat"]).to_owned())).unwrap_or_default();
        let mut header = div().w_full().flex_none().flex().items_center().gap_2().min_w_0();
        if asset.is_some() {
            let badge = short_badge(&path, &format);
            let mode_edit = self.text_mode_button("text-mode-edit", crate::i18n::tr("编辑"), Mode::Edit, window, cx);
            let mode_split = self.text_mode_button("text-mode-split", crate::i18n::tr("分屏"), Mode::Split, window, cx);
            let mode_preview = self.text_mode_button("text-mode-preview", crate::i18n::tr("预览"), Mode::Preview, window, cx);
            let can_save = ready_doc && self.text.dirty;
            let save = self.action("text-save", crate::i18n::tr("保存"), window, cx, |this, cx| this.text_save(cx))
                .h(px(32.)).px_3().text_size(type_px(15.));
            let save = if can_save {
                save.text_color(rgb(p.selection_ink())).font_weight(FontWeight::SEMIBOLD)
            } else {
                style::Projected(save.0.disabled(true))
            };
            let reload = self.action("text-reload", crate::i18n::tr("重新读取"), window, cx,
                |this, cx| this.text_reload_selected(cx)).h(px(32.)).px_2().text_size(type_px(15.));
            header = header.child(div().flex_none().px_2().py_0().rounded(px(6.))
                    .bg(rgb(p.colors().surface)).text_size(type_px(13.)).child(badge))
                .child(div().min_w_0().flex_1().truncate().text_size(type_px(20.)).font_weight(FontWeight::SEMIBOLD)
                    .child(name))
                .when(can_save, |d| d.child(div().flex_none().size(px(8.)).rounded_full().bg(rgb(p.selection_ink()))))
                .child(mode_edit).child(mode_split).child(mode_preview).child(save).child(reload);
        }
        let body = if asset.is_none() {
            self.text_empty_state(crate::i18n::tr("文本"), crate::i18n::tr("从左侧选择文本，或新建 Markdown、TXT 等文本文件。"), cx)
        } else if !ready_doc {
            div().flex_1().min_w_0().min_h_0()
        } else {
            let content: SharedString = self.text.editor.clone()
                .map(|editor| editor.read(cx).value()).unwrap_or_default();
            let editor = self.text_editor_pane(&format, cx);
            match self.text.mode {
                Mode::Edit => div().flex_1().min_w_0().min_h_0().flex().child(editor),
                Mode::Preview => div().flex_1().min_w_0().min_h_0().flex()
                    .child(self.text_preview_pane(content, &format, window, cx)),
                Mode::Split => div().flex_1().min_w_0().min_h_0().flex().gap_3().items_stretch()
                    .child(editor).child(self.text_preview_pane(content, &format, window, cx)),
            }
        };
        let status = if ready_doc {
            let state = if ready_doc && self.text.dirty { crate::i18n::tr("已修改") } else { crate::i18n::tr("已保存") };
            let ending = self.text.docs.get(&selected).map(|d| if d.line_ending == "crlf" { "CRLF" } else { "LF" })
                .unwrap_or("LF");
            let label = format_label(&format);
            let text = crate::tr_format!("{path} · {label} · {ending} · {state}", "{path} · {label} · {ending} · {state}");
            Some(creation_hint(&text, p))
        } else { None };
        div().flex_1().min_w_0().min_h_0().flex().flex_col().gap_2()
            .child(header).child(body).children(status)
    }
}
