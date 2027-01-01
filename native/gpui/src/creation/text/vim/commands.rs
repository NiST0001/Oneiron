//! Linewise register and two-key operators. Keep Markdown prefixes on rendered lines.
use super::super::*;
use gpui_base::input::{MoveToPreviousWord, Redo, Rope, Undo};

#[derive(Default)]
pub(in crate::creation::text) struct Commands {
    pub(super) pending: Option<(gpui::EntityId, usize, char)>,
    register: Option<String>,
    undo: Vec<Change>,
    redo: Vec<Change>,
}

struct Change { at: usize, remove: String, insert: String }

impl Commands {
    pub(in crate::creation::text) fn reset(&mut self) {
        self.pending = None;
        self.undo.clear();
        self.redo.clear();
    }
}

fn line_edit(text: &Rope, pos: usize, key: &str, register: &mut Option<String>) -> Option<Change> {
    let row = text.offset_to_point(pos).row;
    let start = text.line_start_offset(row);
    let end = text.line_end_offset(row);
    if key == "p" {
        let value = register.as_ref()?;
        return Some(Change { at: end, remove: String::new(), insert: format!("\n{value}") });
    }
    *register = Some(text.slice(start..end).to_string());
    if key == "y" { return None; }
    let range = if end < text.len() { start..end + 1 } else { start.saturating_sub(1)..end };
    Some(Change { at: range.start, remove: text.slice(range).to_string(), insert: String::new() })
}

fn next_word(text: &Rope, pos: usize) -> usize {
    let mut chars = text.slice(pos..).char_indices();
    let Some((_, first)) = chars.next() else { return pos };
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut space = first.is_whitespace();
    for (offset, c) in chars {
        if c.is_whitespace() { space = true; }
        else if space || word(first) != word(c) { return pos + offset; }
    }
    text.len()
}

impl CreationPanel {
    pub(super) fn vim_command(&mut self, editor: &Entity<EditorState>, rich: bool, key: &str,
        shift: bool, redo: bool, paging: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let pending = self.text.commands.pending.take();
        if paging { return false; }
        let pos = editor.read(cx).cursor();
        if !shift && matches!(key, "g" | "d" | "y") {
            let op = (editor.entity_id(), pos, key.chars().next().unwrap());
            if pending != Some(op) {
                self.text.commands.pending = Some(op);
                return true;
            }
        }
        let focus = editor.focus_handle(cx);
        match key {
            "g" | "G" => {
                let last = shift || key == "G";
                if rich {
                    self.text_rich_edge(last, window, cx);
                } else {
                    editor.update(cx, |s, cx| {
                        let row = if last { s.text().lines_len() - 1 } else { 0 };
                        let at = s.text().line_start_offset(row);
                        s.set_selected_range(at..at, cx);
                    });
                }
            }
            "w" => editor.update(cx, |s, cx| {
                let at = next_word(s.text(), pos);
                s.set_selected_range(at..at, cx);
            }),
            "b" => focus.dispatch_action(&MoveToPreviousWord, window, cx),
            "u" | "r" if key == "u" || redo => {
                let commands = &mut self.text.commands;
                let history = if redo { &mut commands.redo } else { &mut commands.undo };
                if rich && let Some(change) = history.pop() {
                    self.apply_rich_line(change, redo, window, cx);
                } else if redo { focus.dispatch_action(&Redo, window, cx); }
                else { focus.dispatch_action(&Undo, window, cx); }
            }
            "d" | "y" | "p" if !shift => {
                if rich {
                    let doc = self.text.rich.as_ref().unwrap();
                    let Some(at) = doc.active_source_offset(cx) else { return true };
                    let text = Rope::from(doc.source().as_str());
                    if let Some(edit) = line_edit(&text, at, key, &mut self.text.commands.register) {
                        self.text.commands.redo.clear();
                        self.apply_rich_line(edit, true, window, cx);
                    }
                } else if let Some(edit) = line_edit(editor.read(cx).text(), pos, key, &mut self.text.commands.register) {
                    editor.update(cx, |s, cx| {
                        s.begin_undo_group();
                        s.replace_ranges([(edit.at..edit.at + edit.remove.len(), edit.insert)], window, cx);
                        let at = (edit.at + usize::from(key == "p")).min(s.text().len());
                        s.set_selected_range(at..at, cx);
                        s.end_undo_group();
                    });
                }
            }
            _ => return false,
        }
        self.text.vim_column = None;
        cx.notify();
        true
    }

    fn apply_rich_line(&mut self, edit: Change, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Change { at, remove, insert } = edit;
        let mut source = self.text.rich.as_ref().unwrap().source();
        source.replace_range(at..at + remove.len(), &insert);
        let caret = at + usize::from(insert.starts_with('\n'));
        self.text_rebuild_rich(&source, window, cx);
        self.text_rich_goto(caret, window, cx);
        let commands = &mut self.text.commands;
        let history = if forward { &mut commands.undo } else { &mut commands.redo };
        history.push(Change { at, remove: insert, insert: remove });
    }
}

#[test]
fn line_register_handles_last_line_and_utf8() {
    let mut register = None;
    let mut text = "甲\n乙".to_owned();
    for (key, pos, expected) in [("d", 4, "甲"), ("p", 0, "甲\n乙"), ("y", 0, "甲\n乙"), ("p", 4, "甲\n乙\n甲")] {
        if let Some(edit) = line_edit(&Rope::from(text.as_str()), pos, key, &mut register) {
            text.replace_range(edit.at..edit.at + edit.remove.len(), &edit.insert);
        }
        assert_eq!(text, expected);
    }
}
