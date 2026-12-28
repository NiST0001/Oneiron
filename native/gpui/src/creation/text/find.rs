use super::*;
use crate::i18n::tr;
use gpui::KeyDownEvent;
use gpui_base::input::{EditorState, InputEvent, RopeExt as _};

const QUERY: &str = "text.find.query";
const REPLACEMENT: &str = "text.find.replacement";

#[derive(Clone, Copy)]
enum FindAction { Previous, Next, Case, Word, Regex, ToggleReplace, Replace, All, Close }

fn reveal(state: &mut EditorState, cx: &mut Context<EditorState>) {
    let matcher = &state.search_session().matcher;
    let Some(range) = matcher.matched_ranges().get(matcher.current_match_index()).cloned() else { return; };
    for offset in [range.start, range.end] {
        state.unfold_at(state.text().offset_to_position(offset), cx);
    }
    state.set_selected_range(range, cx);
}

impl CreationPanel {
    pub(super) fn text_open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ready() && !self.settings_composing(window, cx) { self.show_find(false, window, cx); }
    }

    fn show_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.text.editor.clone() else { return; };
        let state = editor.read(cx);
        let search = state.search_session();
        let mut query = search.query.clone();
        if !search.is_active() && !search.is_regex() {
            let selected = state.selected_text().to_string();
            if !selected.is_empty() && !selected.contains(['\r', '\n']) { query = selected; }
        }
        let field = self.fields.entry(QUERY.into()).or_insert_with(|| {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(tr("查找")));
            cx.subscribe(&field, |this, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && let Some(editor) = &this.text.editor {
                    let query = field.read(cx).value().to_string();
                    editor.update(cx, |state, cx| {
                        let search = state.search_session();
                        if search.is_active() && search.query != query {
                            state.set_search_query(query, search.case_insensitive, cx);
                            reveal(state, cx);
                        }
                    });
                    cx.notify();
                }
            }).detach();
            field
        }).clone();
        editor.update(cx, |state, cx| {
            state.set_search_replace_mode(replace, cx);
            state.set_search_query(query.clone(), state.search_session().case_insensitive, cx);
            reveal(state, cx);
        });
        field.update(cx, |state, cx| {
            state.set_value(query, window, cx);
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn text_close_find(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.text.editor && editor.read(cx).search_session().is_active() {
            editor.update(cx, |state, cx| state.close_search(cx));
            cx.notify();
        }
    }

    pub(in crate::creation) fn text_find_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mods = e.keystroke.modifiers;
        if self.page != CreationPage::Text || self.text.mode != Mode::Code || self.text.loaded.is_empty()
            || self.text.loaded != self.text.selected || !self.ready() || self.mention.is_some()
            || self.managing_projects() || self.asset_menu.is_some() || e.prefer_character_input || mods.function || mods.alt { return false; }
        let Some(editor) = &self.text.editor else { return false; };
        let focused = |key: &str| self.fields.get(key).is_some_and(|field| field.focus_handle(cx).is_focused(window));
        let replacement = focused(REPLACEMENT);
        let in_bar = replacement || focused(QUERY);
        let key = e.keystroke.key.as_str();
        if mods.control ^ mods.platform && !mods.shift && !e.is_held && matches!(key, "f" | "h")
            && (in_bar || editor.focus_handle(cx).is_focused(window)) {
            if self.settings_composing(window, cx) { return false; }
            self.show_find(key == "h", window, cx);
        } else if !mods.control && !mods.platform && editor.read(cx).search_session().is_active() {
            let action = match key {
                "escape" if !mods.shift && (in_bar || editor.focus_handle(cx).is_focused(window)) => FindAction::Close,
                "enter" if in_bar && mods.shift => FindAction::Previous,
                "enter" if replacement && !e.is_held => FindAction::Replace,
                "enter" if in_bar && !replacement => FindAction::Next,
                _ => return false,
            };
            if self.settings_composing(window, cx) { return false; }
            self.find_action(action, window, cx);
        } else { return false; }
        window.prevent_default();
        cx.stop_propagation();
        true
    }

    fn find_action(&mut self, action: FindAction, window: &mut Window, cx: &mut Context<Self>) {
        use FindAction::*;
        let Some(editor) = self.text.editor.clone() else { return; };
        if matches!(action, Close) {
            self.text_close_find(cx);
            window.focus(&editor.focus_handle(cx), cx);
            return;
        }
        editor.update(cx, |state, cx| {
            let search = state.search_session();
            match action {
                Previous => { state.previous_search_match(cx); }
                Next => { state.next_search_match(cx); }
                Case => state.set_search_query(search.query.clone(), !search.case_insensitive, cx),
                Word => state.set_search_whole_word(!search.is_whole_word(), cx),
                Regex => state.set_search_regex(!search.is_regex(), cx),
                ToggleReplace => { state.set_search_replace_mode(!search.replace_mode, cx); return; }
                Replace | All => {
                    let Some(field) = self.fields.get(REPLACEMENT) else { return; };
                    let value = field.read(cx).value();
                    if matches!(action, All) { state.replace_all_search_matches(&value, window, cx); }
                    else { state.replace_current_search_match(&value, window, cx); }
                }
                Close => unreachable!(),
            }
            reveal(state, cx);
        });
        cx.notify();
    }

    pub(super) fn text_find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        use FindAction::*;
        let Some(query) = self.fields.get(QUERY).cloned() else {
            self.text_close_find(cx);
            return None;
        };
        let state = self.text.editor.as_ref()?.read(cx);
        let search = state.search_session();
        if !search.is_active() { return None; }
        let (case, word, regex, replace) = (!search.case_insensitive, search.is_whole_word(), search.is_regex(), search.replace_mode);
        let editable = state.is_replaceable();
        let matcher = &search.matcher;
        let count = matcher.matched_ranges().len();
        let summary = if matcher.is_invalid() { tr("正则表达式无效").to_owned() }
            else if count == 0 { "0 / 0".into() } else { format!("{} / {count}", matcher.current_match_index() + 1) };
        let p = self.palette;
        let input = |field: &Entity<InputState>, cx: &App| div().flex_1().min_w(px(120.)).child(style::input(field, p, cx));
        let row = || div().w_full().min_w_0().flex().flex_wrap().items_center().gap_1();
        let controls = row().child(input(&query, cx));
        let mut button = |id: &'static str, title: &'static str, action: FindAction, selected: bool, enabled: bool| {
            let b = style::action(id, tr(title), enabled && self.ready(), self.wire.scope().epoch, p, window, cx)
                .h(px(32.)).px_2().text_size(type_px(15.)).on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                    if this.ready() && crate::controls::primary_activation(e) && !this.settings_composing(window, cx) {
                        this.find_action(action, window, cx);
                        cx.stop_propagation();
                    }
                }));
            studio::active(b, selected, p, window, cx)
        };
        let controls = controls.child(button("text-find-prev", "查找上一个", Previous, false, count > 0))
            .child(button("text-find-next", "查找下一个", Next, false, count > 0))
            .child(button("text-find-case", "区分大小写", Case, case, true))
            .child(button("text-find-word", "全词", Word, word, true))
            .child(button("text-find-regex", "正则表达式", Regex, regex, true))
            .child(button("text-find-expand", "替换", ToggleReplace, replace, editable))
            .child(button("text-find-close", "关闭查找", Close, false, true))
            .child(creation_hint(&summary, p));
        let replacement = replace.then(|| {
            let current = button("text-find-replace", "替换当前", Replace, false, editable && count > 0);
            let all = button("text-find-all", "全部替换", All, false, editable && count > 0);
            (current, all)
        });
        let mut bar = div().w_full().flex_none().flex().flex_col().gap_1().child(controls);
        if let Some((current, all)) = replacement {
            let field = self.search_input(REPLACEMENT, tr("替换为"), window, cx);
            bar = bar.child(row().child(input(&field, cx)).child(current).child(all));
        }
        Some(bar)
    }
}
