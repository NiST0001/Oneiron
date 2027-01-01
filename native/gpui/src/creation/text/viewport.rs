//! Anchor the character beneath the pointer across line reflow, independently per pane.
use super::*;
use gpui::{Pixels, Point};

struct Anchor {
    editor: Entity<EditorState>,
    motion: SmoothScrollHandle,
    byte: usize,
    y: Pixels,
    rich: bool,
}

#[derive(Default)]
pub(super) struct View {
    pub(super) pointer: Option<Point<Pixels>>,
    pub(super) visible: Vec<Entity<EditorState>>,
    anchors: Vec<Anchor>,
    reading: Option<(usize, usize, u8)>,
}

impl View {
    pub(super) fn anchored(&self, editor: &Entity<EditorState>) -> bool {
        self.anchors.iter().any(|a| a.editor == *editor)
    }

    pub(super) fn label(&self, font: TextSize) -> String {
        let (row, col, progress) = self.reading.unwrap_or((1, 1, 0));
        let size = font.0;
        crate::tr_format!("{row} 行 {col} 列 · {progress}% · {size} px", "Ln {row} Col {col} · {progress}% · {size} px")
    }
}

impl CreationPanel {
    pub(super) fn capture_zoom(&mut self, cx: &App) {
        let t = &mut self.text;
        t.view.anchors.clear();
        let pointer = t.view.pointer;
        let mut capture = |editor: &Entity<EditorState>, motion: &SmoothScrollHandle, rich: bool| {
            let state = editor.read(cx);
            let bounds = if rich { t.preview_scroll.bounds() } else { state.input_bounds() };
            let Some(height) = state.line_height() else { return };
            let point = pointer.filter(|p| bounds.contains(p)).unwrap_or_else(|| bounds.center());
            let (byte, affinity) = state.index_for_mouse_position(point);
            let row = state.display_map().offset_to_display_row(byte, affinity);
            let byte = if affinity { state.display_map().display_row_column_to_offset(row, 0) } else { byte };
            let origin = if rich { state.input_bounds().top() - bounds.top() } else { state.scroll_offset().y };
            let y = origin + height * row as f32;
            motion.cancel();
            t.view.anchors.push(Anchor { editor: editor.clone(), motion: motion.clone(), byte, y, rich });
        };
        if t.rich.is_some() {
            let bounds = t.preview_scroll.bounds();
            let y = pointer.filter(|p| bounds.contains(p)).unwrap_or_else(|| bounds.center()).y;
            if let Some(editor) = t.view.visible.iter().min_by_key(|e| {
                let b = e.read(cx).input_bounds();
                (b.top() - y).max(y - b.bottom()).max(px(0.))
            }) { capture(editor, &t.preview_motion, true); }
        } else if let Some(editor) = &t.editor { capture(editor, &t.source_motion, false); }
        if !t.focus_mode && let Some(side) = &t.side { capture(side, &t.side_motion, false); }
    }

    pub(super) fn text_viewport_probe(cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        gpui::canvas(|_, _, _| (), move |_, _, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                let t = &mut this.text;
                t.view.anchors.retain(|a| {
                    let state = a.editor.read(cx);
                    let Some(height) = state.line_height() else { return false };
                    let row = state.display_map().offset_to_display_row(a.byte.min(state.text().len()), false);
                    let top = if a.rich {
                        state.input_bounds().top() - t.preview_scroll.bounds().top() - t.preview_scroll.offset().y
                    } else { px(0.) };
                    let changed = a.motion.anchor_y(a.y - top - height * row as f32);
                    if changed { window.request_animation_frame(); }
                    changed && a.rich
                });
                if t.focus_mode { return; }
                let t = &this.text;
                let (editor, prefix, motion) = if let Some(side) = t.side.as_ref().filter(|e| e.focus_handle(cx).is_focused(window)) {
                    (side, 0, &t.side_motion)
                } else if let Some(doc) = &t.rich {
                    let Some((index, editor)) = this.active_rich_editor() else { return };
                    (editor, doc.preceding_lines(index), &t.preview_motion)
                } else if let Some(editor) = &t.editor { (editor, 0, &t.source_motion) } else { return };
                let state = editor.read(cx);
                let pos = state.cursor();
                let row = state.text().offset_to_point(pos).row;
                let col = state.text().slice(state.text().line_start_offset(row)..pos).chars().count();
                let reading = Some((prefix + row + 1, col + 1, motion.reading_percent()));
                if this.text.view.reading != reading {
                    this.text.view.reading = reading;
                    cx.notify();
                }
            });
        }).absolute().size(px(0.))
    }
}
