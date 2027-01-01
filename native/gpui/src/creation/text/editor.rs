//! Text editing surface, Markdown preview and the workbench header.
use super::*;
use crate::controls::{RowBand, primary_activation};
use gpui::{AnyElement, Focusable, FontWeight, KeyDownEvent};
use gpui_base::input::{InputAccessibility, InputEditorStyle, InputEditsEvent, Editor};
use oneiron_native_dev::scroll::SmoothViewport;
use std::rc::Rc;

const READING_COLUMN: f32 = 820.;
const OUTLINE_WIDTH: f32 = 236.;

pub(super) fn text_editor_style(palette: NativePalette) -> InputEditorStyle {
    let colors = palette.colors();
    InputEditorStyle {
        foreground: rgb(colors.text).into(),
        muted_foreground: rgb(colors.muted).into(),
        background: gpui::transparent_black().into(),
        editor_gutter_background: Some(gpui::transparent_black().into()),
        selection: style::editor_selection(palette),
        caret: gpui::transparent_black().into(),
        ..Default::default()
    }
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
                let state = EditorState::new(window, cx)
                    .auto_close(false).smart_indent(false)
                    .searchable(false).replaceable(true)
                    .indent_guides(true).folding(true).soft_wrap(!self.text.no_wrap)
                    .placeholder(crate::i18n::editor_placeholder("开始写作…", window, cx));
                let mut state = oneiron_native_dev::scroll::with_editor_scroll_handle(state, cx, self.text.source_motion.clone());
                state.set_editor_style(text_editor_style(palette));
                state.set_accessibility(InputAccessibility::new(Some(gpui::Role::TextInput))
                    .with_label(Some(crate::i18n::tr("文本内容").into())));
                state
            });
            cx.subscribe(&editor, |this, editor, event: &InputEditsEvent, cx| {
                this.text_editor_events(&editor, event, cx);
            }).detach();
            Self::watch_mentions("text.editor", &editor, window, cx);
            self.text.editor = Some(editor);
            self.text.style_palette = Some(palette);
        }
        if let Some((id, value)) = self.text.editor_pending.take() {
            self.text_close_find(cx);
            if self.text.loaded == id && let Some(editor) = self.text.editor.clone() {
                let outline = &self.text.outline;
                let folded = self.text.folds.remove(&id).unwrap_or_default();
                editor.update(cx, |state, cx| {
                    state.set_value(value, window, cx);
                    state.apply_highlighter_fold_candidates(fold_ranges(outline), cx);
                    state.set_initial_folded_lines(folded.into_iter().filter_map(|(line, title)| {
                        let index = outline.binary_search_by_key(&line, |h| h.line).ok()?;
                        (outline[index].title == title).then_some(line)
                    }), cx);
                });
            }
        }
    }

    pub(in crate::creation) fn text_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.watch_text_navigation(window, cx);
        self.text_prepare_editor(window, cx);
        self.follow_script_link(window, cx);
        let mut page = div().w_full().min_w_0().flex_1().min_h_0().flex().gap_3();
        if !self.text.focus_mode { page = page.child(self.text_library(window, cx)); }
        page = page.child(self.text_studio(window, cx));
        if !self.text.focus_mode { page = page.children(self.parallel_document(window, cx)); }
        page = page
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let mods = event.keystroke.modifiers;
                if event.keystroke.key == "s" && (mods.control || mods.platform) && !mods.shift && !mods.alt {
                    if this.text.side.as_ref().is_some_and(|editor| editor.focus_handle(cx).is_focused(window)) {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.save_side(cx);
                    } else if this.ready() && this.text.dirty {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.text_save(cx);
                    }
                } else if event.keystroke.key == "escape" && mods == Default::default() && this.text.focus_mode
                    && this.mention.is_none() && !this.settings_composing(window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.text_set_focus_mode(false, cx);
                    if this.text.mode == Mode::Code && let Some(editor) = this.text.editor.clone() {
                        let focus = editor.focus_handle(cx);
                        window.focus(&focus, cx);
                    } else if this.text.mode == Mode::Render {
                        this.text_focus_active_rich(window, cx);
                    }
                }
            }));
        page = page.child(Self::text_viewport_probe(cx));
        if let Some(popup) = self.module_menu_popup(window, cx) { page = page.child(popup); }
        page
    }

    fn text_mode_button(&self, id: &'static str, title: &str, mode: Mode, window: &mut Window,
        cx: &mut Context<Self>) -> style::Projected<Button> {
        let selected = self.text.mode == mode;
        let p = self.palette;
        let button = style::action(id, title, self.ready(), self.wire.scope().epoch, p, window, cx)
            .h(px(32.)).px_2().text_size(type_px(15.));
        studio::active(button, selected, p, window, cx)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if !this.ready() || !primary_activation(event) { return; }
                this.text_set_mode(mode, window, cx);
                cx.stop_propagation();
                cx.notify();
            }))
    }

    fn text_toolbar_button(&self, id: &'static str, label: &str, selected: bool, action: rich::FormatAction,
        window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        let p = self.palette;
        let button = style::action(id, label, self.ready(), self.wire.scope().epoch, p, window, cx)
            .h(px(30.)).px_2().text_size(type_px(13.));
        studio::active(button, selected, p, window, cx)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if !this.ready() || !primary_activation(event) { return; }
                this.text_apply_format(action, window, cx);
                cx.stop_propagation();
                cx.notify();
            }))
    }

    fn text_toolbar_color(&self, hex: u32, name: &'static str, selected: bool,
        window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = ElementId::from(format!("text-color-{hex:06x}"));
        let button = style::action(id, "", self.ready(), self.wire.scope().epoch, p, window, cx)
            .w(px(30.)).h(px(30.)).px_0()
            .accessibility_label(name)
            .child(div().size(px(12.)).rounded_full().bg(rgb(hex)));
        studio::active(button, selected, p, window, cx)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if !this.ready() || !primary_activation(event) { return; }
                this.text_apply_format(rich::FormatAction::Color(Some(hex)), window, cx);
                cx.stop_propagation();
                cx.notify();
            })).into_any_element()
    }

    fn text_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let state = self.text_toolbar_state(window, cx);
        let mut bar = div().w_full().flex().flex_wrap().items_center().gap_1();
        for (id, label, selected, action) in [
            ("text-format-h1", "H1", state.heading == Some(1), rich::FormatAction::Heading(1)),
            ("text-format-h2", "H2", state.heading == Some(2), rich::FormatAction::Heading(2)),
            ("text-format-h3", "H3", state.heading == Some(3), rich::FormatAction::Heading(3)),
            ("text-format-body", crate::i18n::tr("正文"), state.heading.is_none() && !state.quote && !state.bullet && !state.ordered, rich::FormatAction::Paragraph),
            ("text-format-bold", "B", state.bold, rich::FormatAction::Bold),
            ("text-format-italic", "I", state.italic, rich::FormatAction::Italic),
            ("text-format-underline", "U", state.underline, rich::FormatAction::Underline),
            ("text-format-strike", "S", state.strike, rich::FormatAction::Strike),
            ("text-format-code", crate::i18n::tr("代码"), state.code, rich::FormatAction::InlineCode),
            ("text-format-quote", crate::i18n::tr("引用"), state.quote, rich::FormatAction::Quote),
            ("text-format-bullet", crate::i18n::tr("• 列表"), state.bullet, rich::FormatAction::Bullet),
            ("text-format-ordered", crate::i18n::tr("1. 列表"), state.ordered, rich::FormatAction::Ordered),
            ("text-format-clear", crate::i18n::tr("清除"), false, rich::FormatAction::Clear),
        ] {
            bar = bar.child(self.text_toolbar_button(id, label, selected, action, window, cx));
        }
        bar = bar.child(div().w(px(1.)).h(px(18.)).bg(rgb(p.colors().border)));
        for (hex, name) in rich::TEXT_COLORS {
            bar = bar.child(self.text_toolbar_color(hex, name, state.color == Some(hex), window, cx));
        }
        bar
    }

    pub(super) fn text_zoom_layer(cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        gpui::canvas(|bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
            move |_, hit, window, _| {
                window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture || !hit.should_handle_scroll(window) { return; }
                    let _ = owner.update(cx, |this, cx| {
                        if event.modifiers != gpui::Modifiers::control() {
                            this.text.zoom_pixels = 0.;
                            return;
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                        let steps = crate::controls::grid_zoom::zoom_steps(&mut this.text.zoom_pixels, event.delta);
                        this.text.view.pointer = Some(event.position);
                        this.text_step_font(this.text.font_size.step(steps), cx);
                        this.text.view.pointer = None;
                    });
                });
            }).absolute().size_full()
    }

    pub(super) fn text_source_view(&self, editor: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        div().relative().w_full().min_h_0().flex().flex_col().flex_1().overflow_hidden()
            .text_size(px(self.text.font_size.px())).line_height(px(self.text.font_size.line_height()))
            .child(Self::text_zoom_layer(cx))
            .child(Editor::new(editor))
            .child(caret::layer(editor, self.palette, self.text.vim))
            .children(self.mention_links(editor, window, cx))
    }

    fn text_editor_pane(&mut self, format: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let Some(editor) = self.text.editor.clone() else { return div(); };
        let font = self.text.font_size;
        let markdown = format == "markdown";
        let mut pane = style::raised(div().flex_1().min_w_0().min_h_0()
            .flex().flex_col().p_4(), p, p.colors().surface, 14., cx);
        if p == NativePalette::Contrast { pane = pane.border_1().border_color(rgb(p.colors().border)); }
        if !markdown && is_code_format(format) { pane = pane.font_family(style::CodeFont::family(cx)); }
        let toolbar = markdown.then(|| self.text_toolbar(window, cx));
        let body = if self.text.mode == Mode::Render && markdown {
            self.text_rich_body(window, cx)
        } else {
            let find = style::action("text-find", crate::i18n::tr("查找"), self.ready(), self.wire.scope().epoch, p, window, cx)
                .h(px(32.)).px_2().on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    if primary_activation(event) { this.text_open_find(window, cx); }
                }));
            let wrap = style::action("text-wrap", crate::i18n::tr("自动换行"), self.ready(), self.wire.scope().epoch, p, window, cx)
                .h(px(32.)).px_2().on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    if primary_activation(event) && let Some(editor) = &this.text.editor {
                        this.text.no_wrap = !this.text.no_wrap;
                        editor.update(cx, |state, cx| state.set_soft_wrap(!this.text.no_wrap, window, cx));
                        cx.notify();
                    }
                }));
            let actions = div().w_full().flex_none().flex().flex_wrap().gap_1().child(find)
                .child(studio::active(wrap, !self.text.no_wrap, p, window, cx));
            let bar = self.text_find_bar(window, cx);
            let column = self.text_source_view(&editor, window, cx);
            div().flex_1().min_h_0().flex().flex_col().gap_1()
                .child(actions).children(bar).child(self.mention_drop(column, "text.editor", editor, cx))
        };
        let wide_render = self.text.mode == Mode::Render && markdown;
        let column = div().w_full().when(!wide_render, |d| d.max_w(px(READING_COLUMN))).flex_1().min_h_0().flex().flex_col().gap_2()
            .when_some(toolbar, |column, toolbar| column.child(div().w_full().flex_none().flex().justify_center()
                .child(div().w_full().max_w(px(READING_COLUMN)).child(toolbar))))
            .child(body);
        pane.text_size(px(font.px())).line_height(px(font.line_height()))
            .child(div().flex_1().min_w_0().min_h_0().flex().justify_center().child(column))
    }

    fn text_empty_state(&self, title: &str, detail: &str, cx: &App) -> Div {
        let p = self.palette;
        style::raised(div().flex_1().min_w_0().min_h_0().flex().flex_col().items_center().justify_center()
            .gap_2().p_6(), p, p.colors().surface, 14., cx)
            .when(p == NativePalette::Contrast, |d| d.border_1().border_color(rgb(p.colors().border)))
            .child(div().text_size(type_px(20.)).font_weight(FontWeight::SEMIBOLD).child(title.to_owned()))
            .child(creation_hint(detail, p).text_center())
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
        let button = self.chapter_drag(button, index, cx);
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
            let mode_code = self.text_mode_button("text-mode-code", crate::i18n::tr("代码"), Mode::Code, window, cx);
            let mode_render = self.text_mode_button("text-mode-render", crate::i18n::tr("渲染"), Mode::Render, window, cx);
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
            let outline = if self.text.outline.is_empty() {
                style::action("text-outline", crate::i18n::tr("大纲"), false, self.wire.scope().epoch, p, window, cx)
            } else {
                let button = self.action("text-outline", crate::i18n::tr("大纲"), window, cx, |this, cx| this.text_toggle_outline(cx));
                studio::active(button, self.text.outline_open, p, window, cx)
            }.h(px(32.)).px_2().text_size(type_px(15.));
            let focus = style::action_on(None, "text-focus", crate::i18n::tr("专注"), self.ready(),
                self.wire.scope().epoch, p, window, cx)
                .h(px(32.)).px_2().text_size(type_px(15.))
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    if !this.ready() || !primary_activation(event) { return; }
                    this.text_set_focus_mode(true, cx);
                    cx.defer_in(window, |this, window, cx| {
                        if this.text.mode == Mode::Code {
                            if let Some(editor) = this.text.editor.clone() {
                                let focus = editor.focus_handle(cx);
                                window.focus(&focus, cx);
                            }
                        } else if this.text.mode == Mode::Render {
                            this.text_focus_active_rich(window, cx);
                        }
                    });
                    cx.stop_propagation();
                }));
            header = header.child(div().flex_none().px_2().py_0().rounded(px(6.))
                    .bg(rgb(p.colors().surface)).text_size(type_px(13.)).child(badge))
                .child(div().min_w_0().flex_1().truncate().text_size(type_px(20.)).font_weight(FontWeight::SEMIBOLD)
                    .child(name))
                .when(can_save, |d| d.child(div().flex_none().size(px(8.)).rounded_full().bg(rgb(p.selection_ink()))))
                .child(mode_code).child(mode_render)
                .when(ready_doc && !self.text.focus_mode, |d| d.child(self.text_vim_button(window, cx).h(px(32.))))
                .child(outline)
                .child(focus).child(save).child(reload);
        }
        let content_area = if asset.is_none() {
            self.text_empty_state(crate::i18n::tr("文本"), crate::i18n::tr("从左侧选择文本，或新建 Markdown 文本文件。"), cx)
        } else if !ready_doc {
            div().flex_1().min_w_0().min_h_0()
        } else {
            self.text_editor_pane(&format, window, cx)
        };
        let outline_open = ready_doc && self.text.outline_open && !self.text.outline.is_empty() && !self.text.focus_mode;
        let body = if outline_open {
            div().flex_1().min_w_0().min_h_0().flex().gap_3()
                .child(content_area).child(self.text_outline_panel(window, cx))
        } else { content_area };
        if self.text.focus_mode {
            return div().flex_1().min_w_0().min_h_0().flex().flex_col().gap_2()
                .child(div().w_full().flex_none().flex().justify_center()
                    .items_center().gap_2().child(self.text_vim_button(window, cx))
                    .child(studio::caption(crate::i18n::tr("专注写作 · 按 Esc 退出"), p)))
                .child(body);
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
            let reading = self.text.view.label(self.text.font_size);
            let meta = div().flex_none().flex().items_center().gap_2()
                .child(studio::caption(&reading, p)).child(smaller).child(larger);
            Some(div().w_full().min_w_0().flex_none().flex().flex_wrap().items_center().gap_2()
                .child(creation_hint(&text, p).min_w_0().flex_1().truncate())
                .when(self.text.stats.chars > 0, |d| d.child(studio::caption(&writing_stats_label(&self.text.stats), p)))
                .child(meta))
        } else { None };
        div().flex_1().min_w_0().min_h_0().flex().flex_col().gap_2()
            .child(header.flex_wrap()).children(ready_doc.then(|| self.review_tools(window, cx)))
            .child(body).children(status)
    }
}
