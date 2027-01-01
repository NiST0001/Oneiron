//! Optional navigation keys. Editing and selection stay with the focused Base editor.
use super::*;
use gpui::KeyDownEvent;
use gpui_base::input::{MoveDown, MoveLeft, MoveRight, MoveUp};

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

    pub(super) fn toggle_text_vim(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.text.vim_keys.take().is_some() {
            self.text.vim = Mode::Off;
            return;
        }
        self.text.vim = Mode::Normal;
        let host = window.window_handle();
        let owner = cx.weak_entity();
        // Run before Base's delete, enter and macOS Ctrl+D bindings.
        self.text.vim_keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != host { return; }
            let _ = owner.update(cx, |this, cx| {
                if this.page != CreationPage::Text { return; }
                let key = KeyDownEvent {
                    keystroke: event.keystroke.clone(), is_held: false,
                    prefer_character_input: event.input_preference == gpui::InputPreference::CharacterInput,
                };
                if this.text_vim_key(&key, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        }));
    }

    fn text_vim_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.text.vim == Mode::Off || self.mention.is_some() || self.asset_menu.is_some() || self.managing_projects() { return false; }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let paging = mods == gpui::Modifiers::control() && matches!(key, "u" | "d");
        if !paging && (mods.control || mods.platform || mods.alt || mods.function || event.prefer_character_input) { return false; }
        let focused = |editor: &&Entity<EditorState>| editor.focus_handle(cx).is_focused(window);
        let (editor, scroll, block) = if let Some(side) = self.text.side.as_ref().filter(focused) {
            (side, &self.text.side_motion, None)
        } else if let Some(main) = self.text.editor.as_ref().filter(focused) {
            (main, &self.text.source_motion, None)
        } else if let Some((_, rich)) = self.active_rich_editor().filter(|(_, e)| focused(e)) {
            (rich, &self.text.preview_motion, self.text.rich.as_ref().and_then(|doc| doc.active))
        } else { return false };
        if editor.update(cx, |state, cx| state.marked_text_range(window, cx).is_some()) { return false; }
        if paging {
            scroll.page(if key == "u" { 0.5 } else { -0.5 }, window);
            return true;
        }
        if self.text.vim == Mode::Insert {
            if key != "escape" { return false; }
            self.text.vim = Mode::Normal;
        } else if key == "i" {
            self.text.vim = Mode::Insert;
        } else if let Some(arrow) = match key {
            "h" => Some("left"), "j" => Some("down"), "k" => Some("up"), "l" => Some("right"), _ => None,
        } {
            scroll.cancel();
            if let Some(id) = block {
                let mut movement = event.clone();
                movement.keystroke.key = arrow.into();
                if self.text_rich_key(id, &movement, window, cx) { return true; }
            }
            window.dispatch_action(match arrow {
                "left" => Box::new(MoveLeft), "down" => Box::new(MoveDown),
                "up" => Box::new(MoveUp), _ => Box::new(MoveRight),
            }, cx);
        } else {
            return key.chars().count() == 1 || matches!(key, "space" | "enter" | "backspace" | "delete");
        }
        cx.notify();
        true
    }
}
