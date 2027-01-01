//! Optional navigation keys. Editing and selection stay with the focused Base editor.
use super::*;
use gpui::KeyDownEvent;
use gpui_base::input::{MoveLeft, MoveRight};
mod commands;
pub(super) use commands::Commands;

fn row_offset(state: &EditorState, row: usize, column: usize, normal: bool) -> usize {
    let map = state.display_map();
    let start = map.display_row_column_to_offset(row, 0);
    let end = map.display_row_column_to_offset(row, state.text().len());
    let line = state.text().slice(start..end);
    let mut last = start;
    for (i, (offset, ch)) in line.char_indices().enumerate() {
        if ch == '\n' { break; }
        last = start + offset;
        if i == column { return last; }
    }
    if normal || map.offset_to_display_row(end, false) != row { last } else { end }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode { Off, Normal, Insert }

impl CreationPanel {
    pub(super) fn text_vim_button(&self, window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        let label = match self.text.vim {
            Mode::Off => "Vim", Mode::Normal => "Vim · N", Mode::Insert => "Vim · I",
        };
        let button = style::action("text-vim", label, true, self.wire.scope().epoch, self.palette, window, cx)
            .w(px(92.)).h(px(26.)).text_size(type_px(13.));
        studio::active(button, self.text.vim != Mode::Off, self.palette, window, cx)
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                if !crate::controls::primary_activation(event) { return; }
                this.toggle_text_vim(window, cx);
                if !this.text.side.as_ref().is_some_and(|side| side.focus_handle(cx).is_focused(window)) {
                    if this.text.rich.is_some() {
                        this.text_focus_active_rich(window, cx);
                    } else if let Some(editor) = &this.text.editor {
                        editor.focus_handle(cx).focus(window, cx);
                    }
                }
                cx.stop_propagation();
                cx.notify();
            }))
    }

    pub(super) fn toggle_text_vim(&mut self, _window: &Window, cx: &mut Context<Self>) {
        self.text.vim_column = None;
        self.text.commands.pending = None;
        self.text.vim = if self.text.vim == Mode::Off { Mode::Normal } else { Mode::Off };
        cx.notify();
    }

    pub(super) fn watch_text_navigation(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.text.navigation_keys.is_some() { return; }
        let host = window.window_handle();
        let owner = cx.weak_entity();
        // Run before Base's delete, enter and macOS Ctrl+D bindings.
        self.text.navigation_keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != host { return; }
            let _ = owner.update(cx, |this, cx| {
                if this.page != CreationPage::Text { return; }
                let key = KeyDownEvent {
                    keystroke: event.keystroke.clone(), is_held: false,
                    prefer_character_input: event.input_preference == gpui::InputPreference::CharacterInput,
                };
                if this.text_navigation_key(&key, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        }));
    }

    fn text_navigation_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.mention.is_some() || self.asset_menu.is_some() || self.managing_projects() { return false; }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let arrow = mods == Default::default() && matches!(key, "up" | "down");
        if self.text.vim == Mode::Off && !arrow { return false; }
        let paging = mods == gpui::Modifiers::control() && matches!(key, "u" | "d");
        let redo = self.text.vim == Mode::Normal && mods == gpui::Modifiers::control() && key == "r";
        if !paging && !redo && (mods.control || mods.platform || mods.alt || mods.function || event.prefer_character_input) { return false; }
        let focused = |editor: &&Entity<EditorState>| editor.focus_handle(cx).is_focused(window);
        let (editor, scroll, block) = if let Some(side) = self.text.side.as_ref().filter(focused) {
            (side.clone(), self.text.side_motion.clone(), None)
        } else if let Some(main) = self.text.editor.as_ref().filter(focused) {
            (main.clone(), self.text.source_motion.clone(), None)
        } else if let Some((index, rich)) = self.active_rich_editor().filter(|(_, e)| focused(e)) {
            (rich.clone(), self.text.preview_motion.clone(), Some(index))
        } else { return false };
        if editor.update(cx, |state, cx| state.marked_text_range(window, cx).is_some()) { return false; }
        let normal = self.text.vim == Mode::Normal;
        if arrow && !normal && !editor.read(cx).selected_range().is_empty() { return false; }
        if normal {
            let rich = block.is_some();
            if self.vim_command(&editor, rich, key, mods.shift, redo, paging, window, cx) { return true; }
        }
        let direction = match key {
            "u" if paging => -1, "d" if paging => 1,
            "up" if arrow => -1, "down" if arrow => 1,
            "k" if normal && !mods.shift => -1, "j" if normal && !mods.shift => 1,
            _ => 0,
        };
        if direction != 0 {
            let state = editor.read(cx);
            let Some(height) = state.line_height() else { return false };
            let viewport = if block.is_some() { self.text.preview_scroll.bounds() } else { state.input_bounds() };
            let steps = if paging { ((viewport.size.height / height) * 0.5).round().max(1.) as isize } else { 1 };
            let map = state.display_map();
            let row = map.offset_to_display_row(state.cursor(), false);
            let start = map.display_row_column_to_offset(row, 0);
            let column = match self.text.vim_column {
                Some((id, pos, col)) if id == editor.entity_id() && pos == state.cursor() => col,
                _ => state.text().slice(start..state.cursor()).chars().count(),
            };
            let lines = direction * steps;
            let (index, target_row, target) = if let Some(index) = block {
                self.rich_motion_target(index, row, lines, cx)
            } else {
                let last = map.display_row_count().saturating_sub(1);
                (0, row.saturating_add_signed(lines).min(last), editor.clone())
            };
            let dest = target.read(cx);
            let at = row_offset(dest, target_row, column, normal);
            let line = dest.line_height().unwrap_or(height);
            let top = if block.is_some() {
                dest.input_bounds().top() - viewport.top() + line * target_row as f32
            } else {
                state.scroll_offset().y + line * target_row as f32
            };
            let pages = if paging { -0.5 * direction as f32 } else { 0. };
            scroll.follow_row(top, line, pages, window);
            self.text.vim_column = Some((target.entity_id(), at, column));
            if block.is_some() {
                self.text_rich_focus_index(index, at, window, cx);
            } else {
                target.update(cx, |state, cx| {
                    state.set_selected_range(at..at, cx);
                    // The shared spring owns vertical reveal, Base still handles horizontal reveal.
                    state.set_scroll_y_f64(state.scroll_y_f64(), cx);
                });
            }
        } else if !normal {
            if key != "escape" { return false; }
            let state = editor.read(cx);
            let pos = state.cursor();
            if pos > state.text().line_start_offset(state.text().offset_to_point(pos).row) {
                editor.focus_handle(cx).dispatch_action(&MoveLeft, window, cx);
            }
            self.text.vim_column = None;
            self.text.vim = Mode::Normal;
        } else if key == "i" {
            self.text.vim_column = None;
            self.text.vim = Mode::Insert;
        } else if matches!(key, "h" | "left" | "l" | "right") && !mods.shift {
            let state = editor.read(cx);
            let pos = state.cursor();
            let left = matches!(key, "h" | "left");
            let line = state.text().offset_to_point(pos).row;
            let start = state.text().line_start_offset(line);
            if left && pos > start {
                editor.focus_handle(cx).dispatch_action(&MoveLeft, window, cx);
            } else if !left && state.text().slice(pos..).chars().take_while(|&c| c != '\n').take(2).count() == 2 {
                editor.focus_handle(cx).dispatch_action(&MoveRight, window, cx);
            }
            self.text.vim_column = None;
        } else if mods.shift && matches!(key, "left" | "right" | "up" | "down") {
            return false;
        } else {
            return key.chars().count() == 1 || matches!(key, "space" | "enter" | "backspace" | "delete");
        }
        cx.notify();
        true
    }
}
