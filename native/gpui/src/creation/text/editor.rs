//! Text editing surface, Markdown preview and the workbench header.
use super::*;
use crate::controls::{RowBand, primary_activation};
use gpui::{AnyElement, Focusable, FontWeight, KeyDownEvent, SharedString};
use gpui_base::input::{InputAccessibility, InputEditorStyle, InputEvent, Textarea};
use oneiron_native_dev::scroll::SmoothViewport;
use std::rc::Rc;
use std::sync::Arc;

const READING_COLUMN: f32 = 820.;
const OUTLINE_WIDTH: f32 = 236.;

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
            Self::watch_mentions("text.editor", &editor, window, cx);
            self.text.editor = Some(editor);
            self.text.style_palette = Some(palette);
        }
        if let Some(editor) = self.text.editor.clone() {
            self.bodies.insert("text.editor".into(), editor);
        }
        if let Some((id, value)) = self.text.editor_pending.take() {
            if self.text.loaded == id && let Some(editor) = self.text.editor.clone() {
                editor.update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
    }

    pub(in crate::creation) fn text_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.text_prepare_editor(window, cx);
        let mut page = div().w_full().min_w_0().flex_1().min_h_0().flex().gap_3();
        if !self.text.focus_mode { page = page.child(self.text_library(window, cx)); }
        page = page.child(self.text_studio(window, cx))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let mods = event.keystroke.modifiers;
                if event.keystroke.key == "s" && (mods.control || mods.platform) && !mods.shift && !mods.alt {
                    if this.ready() && this.text.dirty {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.text_save(cx);
                    }
                } else if event.keystroke.key == "escape" && mods == Default::default() && this.text.focus_mode
                    && this.mention.is_none() && !this.settings_composing(window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.text_set_focus_mode(false, cx);
                    if this.text.mode != Mode::Preview && let Some(editor) = this.text.editor.clone() {
                        let focus = editor.focus_handle(cx);
                        window.focus(&focus, cx);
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
        let font = self.text.font_size;
        let mut pane = style::raised(div().flex_1().min_w_0().min_h_0()
            .flex().flex_col().p_4(), p, p.colors().surface, 14., cx);
        if p == NativePalette::Contrast { pane = pane.border_1().border_color(rgb(p.colors().border)); }
        if is_code_format(format) { pane = pane.font_family(style::CodeFont::family(cx)); }
        let links = self.mention_links(&editor, cx);
        let column = div().relative().w_full().max_w(px(READING_COLUMN)).h_full().min_h_0().flex().flex_col()
            .child(div().flex_1().min_h_0().flex().flex_col().child(Textarea::new(&editor)))
            .children(links);
        let column = self.mention_drop(column, "text.editor", editor, cx);
        pane.text_size(px(font.px())).line_height(px(font.line_height()))
            .child(div().flex_1().min_w_0().min_h_0().flex().justify_center().child(column))
    }

    fn text_preview_pane(&mut self, content: SharedString, format: &str, window: &mut Window,
        cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let font = self.text.font_size;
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
            div().w_full().min_w_0().whitespace_normal()
                .when(is_code_format(format), |d| d.font_family(style::CodeFont::family(cx))
                    .text_size(px((font.px() - 1.).max(16.))))
                .child(content).into_any_element()
        };
        let column = div().w_full().max_w(px(READING_COLUMN)).flex().flex_col()
            .text_size(px(font.px())).line_height(px(font.line_height())).child(body);
        pane.child(div().id("creation-text-preview-scroll").w_full().flex_1().min_h_0().flex().justify_center()
            .p_5().text_size(px(font.px())).line_height(px(font.line_height()))
            .smooth_y(window, cx, Some(&self.text.preview_scroll)).child(column))
    }

    fn text_empty_state(&self, title: &str, detail: &str, cx: &App) -> Div {
        let p = self.palette;
        style::raised(div().flex_1().min_w_0().min_h_0().flex().flex_col().items_center().justify_center()
            .gap_2().p_6(), p, p.colors().surface, 14., cx)
            .when(p == NativePalette::Contrast, |d| d.border_1().border_color(rgb(p.colors().border)))
            .child(div().text_size(type_px(20.)).font_weight(FontWeight::SEMIBOLD).child(title.to_owned()))
            .child(creation_hint(detail, p))
    }

    fn text_outline_row(&self, index: usize, item: &OutlineItem, window: &mut Window,
        cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let active = self.text.outline_active == Some(index);
        let key = ElementId::from(format!("text-outline-row-{index}"));
        let depth = item.level.saturating_sub(1).min(3) as f32;
        let offset = item.offset;
        let hint = crate::tr_format!("{} · {} 字", "{} · {} chars", item.title, item.words);
        let button = style::selection_card(Button::new(key.clone()).focusable(false).cursor_pointer()
            .accessibility_label(hint), active, p)
            .h_full().w_full().flex_row().items_center().gap_2()
            .pl(px(8. + depth * 10.)).pr_2().py_0().rounded(px(8.))
            .child(div().min_w_0().flex_1().truncate().text_size(type_px(14.))
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.selection_ink())))
                .child(item.title.clone()))
            .child(div().flex_none().text_size(type_px(11.)).text_color(rgb(p.colors().muted))
                .child(format!("{}", item.words)))
            .on_click(cx.listener(move |this, event, window, cx| {
                if !primary_activation(event) { return; }
                cx.stop_propagation();
                this.text_goto(offset, window, cx);
            }));
        style::selection_feedback(button, key, self.wire.scope().epoch, true, 8., p, window, cx).into_any_element()
    }

    fn text_outline_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let items = Rc::new(self.text.outline.clone());
        let count = items.len();
        let owner = cx.weak_entity();
        let band = RowBand::new(count, 42., 2., move |visible, _, window, cx| {
            owner.update(cx, |view, cx| visible.filter_map(|index| items.get(index)
                .map(|item| view.text_outline_row(index, item, window, cx))).collect()).unwrap_or_default()
        });
        let list = div().id("creation-text-outline").w_full().flex_1().min_h_0().flex().flex_col()
            .smooth_y(window, cx, Some(&self.text.outline_scroll)).child(band);
        let mut panel = style::raised(div().w(px(OUTLINE_WIDTH)).flex_none().min_h_0()
            .flex().flex_col().gap_2().p_2(), p, p.colors().surface, 14., cx);
        if p == NativePalette::Contrast { panel = panel.border_1().border_color(rgb(p.colors().border)); }
        panel.child(div().w_full().flex().items_center().justify_between().gap_2().px_1()
                .child(div().text_size(type_px(15.)).font_weight(FontWeight::SEMIBOLD)
                    .child(crate::i18n::tr("剧情大纲")))
                .child(studio::caption(&crate::tr_format!("{count} 节", "{count} sections"), p)))
            .child(list)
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
            let outline = (!self.text.outline.is_empty()).then(|| studio::active(
                self.action("text-outline", crate::i18n::tr("大纲"), window, cx, |this, cx| this.text_toggle_outline(cx))
                    .h(px(32.)).px_2().text_size(type_px(15.)),
                self.text.outline_open, p, window, cx));
            let focus = style::action_on(None, "text-focus", crate::i18n::tr("专注"), self.ready(),
                self.wire.scope().epoch, p, window, cx)
                .h(px(32.)).px_2().text_size(type_px(15.))
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    if !this.ready() || !primary_activation(event) { return; }
                    this.text_set_focus_mode(true, cx);
                    cx.defer_in(window, |this, window, cx| {
                        if this.text.mode != Mode::Preview && let Some(editor) = this.text.editor.clone() {
                            let focus = editor.focus_handle(cx);
                            window.focus(&focus, cx);
                        }
                    });
                    cx.stop_propagation();
                }));
            header = header.child(div().flex_none().px_2().py_0().rounded(px(6.))
                    .bg(rgb(p.colors().surface)).text_size(type_px(13.)).child(badge))
                .child(div().min_w_0().flex_1().truncate().text_size(type_px(20.)).font_weight(FontWeight::SEMIBOLD)
                    .child(name))
                .when(can_save, |d| d.child(div().flex_none().size(px(8.)).rounded_full().bg(rgb(p.selection_ink()))))
                .child(mode_edit).child(mode_split).child(mode_preview).children(outline)
                .child(focus).child(save).child(reload);
        }
        let content_area = if asset.is_none() {
            self.text_empty_state(crate::i18n::tr("文本"), crate::i18n::tr("从左侧选择文本，或新建 Markdown、TXT 等文本文件。"), cx)
        } else if !ready_doc {
            div().flex_1().min_w_0().min_h_0()
        } else {
            let editor = self.text_editor_pane(&format, cx);
            let content = (self.text.mode != Mode::Edit).then(|| self.text.editor.clone()
                .map(|editor| editor.read(cx).value()).unwrap_or_default());
            match self.text.mode {
                Mode::Edit => div().flex_1().min_w_0().min_h_0().flex().child(editor),
                Mode::Preview => div().flex_1().min_w_0().min_h_0().flex()
                    .child(self.text_preview_pane(content.unwrap_or_default(), &format, window, cx)),
                Mode::Split => div().flex_1().min_w_0().min_h_0().flex().gap_3().items_stretch()
                    .child(editor).child(self.text_preview_pane(content.unwrap_or_default(), &format, window, cx)),
            }
        };
        let outline_open = ready_doc && self.text.outline_open && !self.text.outline.is_empty() && !self.text.focus_mode;
        let body = if outline_open {
            div().flex_1().min_w_0().min_h_0().flex().gap_3()
                .child(content_area).child(self.text_outline_panel(window, cx))
        } else { content_area };
        if self.text.focus_mode {
            return div().flex_1().min_w_0().min_h_0().flex().flex_col().gap_2()
                .child(body)
                .child(div().w_full().flex_none().flex().justify_center()
                    .child(studio::caption(crate::i18n::tr("专注写作 · 按 Esc 退出"), p)));
        }
        let status = if ready_doc {
            let state = if ready_doc && self.text.dirty { crate::i18n::tr("已修改") } else { crate::i18n::tr("已保存") };
            let ending = self.text.docs.get(&selected).map(|d| if d.line_ending == "crlf" { "CRLF" } else { "LF" })
                .unwrap_or("LF");
            let label = format_label(&format);
            let text = crate::tr_format!("{path} · {label} · {ending} · {state}", "{path} · {label} · {ending} · {state}");
            let smaller = self.action("text-font-smaller", "A−", window, cx, |this, cx| {
                let next = this.text.font_size.smaller();
                this.text_step_font(next, cx);
            }).h(px(26.)).px_1().text_size(type_px(13.)).accessibility_label(crate::i18n::tr("减小字号"));
            let smaller = if self.text.font_size.smaller().is_none() { style::Projected(smaller.0.disabled(true)) } else { smaller };
            let larger = self.action("text-font-larger", "A＋", window, cx, |this, cx| {
                let next = this.text.font_size.larger();
                this.text_step_font(next, cx);
            }).h(px(26.)).px_1().text_size(type_px(13.)).accessibility_label(crate::i18n::tr("增大字号"));
            let larger = if self.text.font_size.larger().is_none() { style::Projected(larger.0.disabled(true)) } else { larger };
            let meta = div().flex_none().flex().items_center().gap_2()
                .when(self.text.stats.chars > 0, |d| d.child(studio::caption(&writing_stats_label(&self.text.stats), p)))
                .child(smaller).child(larger);
            Some(div().w_full().min_w_0().flex().items_center().gap_3()
                .child(creation_hint(&text, p).min_w_0().flex_1().truncate())
                .child(meta))
        } else { None };
        div().flex_1().min_w_0().min_h_0().flex().flex_col().gap_2()
            .child(header).child(body).children(status)
    }
}
