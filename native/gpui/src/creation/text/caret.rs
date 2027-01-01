//! Cursor motion is local to the document. Scrolling moves the whole trail with the text.
use super::*;
use gpui_base::motion::{Interpolate, transition};

pub(super) fn layer(editor: &Entity<EditorState>, palette: NativePalette, mode: vim::Mode) -> impl IntoElement + use<> {
    let editor = editor.clone();
    gpui::canvas(|_, _, _| (), move |_, _, window, cx| {
        if !editor.focus_handle(cx).is_focused(window) || !window.is_window_active() { return; }
        let state = editor.read(cx);
        let block = mode == vim::Mode::Normal;
        let origin = state.input_bounds().origin + state.scroll_offset();
        let clip = state.input_bounds();
        let color = if block { palette.selection_ink() } else { palette.colors().accent };
        let at = state.cursor();
        let Some(mut target) = state.range_to_bounds(&(at..at)) else { return };
        let height = target.size.height;
        target.size.width = if block {
            state.text().slice(at..).chars().next().filter(|&ch| ch != '\n')
                .and_then(|ch| state.range_to_bounds(&(at..at + ch.len_utf8())))
                .filter(|b| b.size.height == height && b.size.width > px(0.))
                .map_or(height * 0.4, |b| b.size.width)
        } else { px(2.) };
        target.origin -= origin;
        let id = ElementId::from(("writing-caret", editor.entity_id()));
        let head = transition((id.clone(), "head"), target, motion::timing(68, palette, window, cx), window, cx);
        let tail = transition((id, "tail"), target, motion::timing(135, palette, window, cx), window, cx);
        let paint = |mut rect: gpui::Bounds<gpui::Pixels>, alpha: f32, window: &mut Window| {
            rect.origin += origin;
            let rect = rect.intersect(&clip);
            if !rect.is_empty() { window.paint_quad(gpui::fill(rect, rgb(color).opacity(alpha))); }
        };
        let gap = head.origin - tail.origin;
        if gap.x.abs() + gap.y.abs() > px(0.5) {
            for i in 1..=6 {
                let t = i as f32 / 7.;
                paint(tail.interpolate(&head, t), t * if block { 0.09 } else { 0.32 }, window);
            }
        }
        paint(head, if block { 0.62 } else { 1. }, window);
    }).absolute().size_full()
}
