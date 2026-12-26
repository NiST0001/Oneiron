//! Group transcript adapter, mounted in `chat_view` to share its private Markdown pipeline.
use super::{MESSAGE_TEXT_SIZE, PaintReceipts, TranscriptSelection, image_viewer, native_markdown_blocks::OwnedBlocks, reply_images};
use gpui::{App, Div, ElementId, Entity, EntityInputHandler, FocusHandle, ObjectFit, StyledImage, Window,
    canvas, div, img, prelude::*, px};
use gpui_base::input::TextareaState;
use std::{path::PathBuf, rc::Rc, time::Instant};

#[derive(Default)]
pub(crate) struct Document {
    pictures: reply_images::Cache,
    receipts: PaintReceipts,
    selection: Option<(FocusHandle, TranscriptSelection)>,
    origin: Option<Instant>,
    now: f64,
    animate: bool,
    forced: bool,
}

impl Document {
    pub(crate) fn begin(&mut self, editor: Option<&Entity<TextareaState>>, enabled: bool, forced: bool,
        window: &Window, cx: &mut App) {
        self.forced = forced;
        self.animate = enabled && !forced && !cx.reduce_motion() && window.is_visible() && window.is_window_active();
        self.now = self.origin.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
        if self.animate { self.receipts.advance(self.now); } else { self.receipts.clear(); }
        if !enabled { self.selection = None; }
        else if self.selection.is_none() && let Some(editor) = editor {
            let focus = cx.focus_handle();
            let draft = editor.downgrade();
            let selection = TranscriptSelection::new(gpui_base::TextSelectionScopeId::new(), focus.clone(), || true,
                Rc::new(move |window, cx| draft.update(cx, |input, cx| input.marked_text_range(window, cx).is_some()).unwrap_or(true)));
            self.selection = Some((focus, selection));
        }
    }

    /// The variable-height list materializes only visible and adjacent rows. GPUI retires
    /// the parsed blocks on unmount; the image cache belongs to the whole room.
    pub(crate) fn markdown(&self, key: ElementId, index: usize, text: &str, reply_root: Option<&str>,
        live: bool, window: &mut Window) -> Div {
        window.with_global_id(key, |id, window| window.with_element_state(id, |prior: Option<OwnedBlocks>, _| {
            let mut blocks = prior.unwrap_or_default();
            blocks.update_body(text, None);
            let body = blocks.render(self.forced, self.animate && live, live, self.now, &self.receipts,
                false, None, self.selection.as_ref().map(|(_, selection)| selection), index)
                .text_size(px(MESSAGE_TEXT_SIZE)).line_height(px(34.));
            let body = match reply_root {
                Some(cwd) => blocks.images.append(body, cwd, false, &self.pictures),
                None => body,
            };
            (body, blocks)
        }))
    }

    pub(crate) fn viewport(&self, content: impl IntoElement) -> Div {
        let receipts = self.receipts.clone();
        let mut body = div().id("group-history").relative().size_full().overflow_hidden().child(content);
        if let Some((focus, selection)) = &self.selection {
            let selection = selection.clone();
            body = body.track_focus(focus).on_action(move |_: &gpui_base::input::Copy, window, cx| {
                if !selection.copy(window, cx) { cx.propagate(); }
            });
        }
        div().relative().flex_1().w_full().min_h_0().max_w(px(1040.)).child(body)
            .child(canvas(|_, _, _| (), move |_, _, window, _| {
                if receipts.pending() { window.request_animation_frame(); }
            }).absolute().size(px(0.)))
    }
}

pub(crate) fn attachment(path: PathBuf, name: &str, slot: usize) -> impl IntoElement + use<> {
    let label = name.to_owned();
    div().id(("group-image", slot)).w(px(480.)).h(px(300.)).max_w_full().overflow_hidden()
        .cursor_pointer().on_click(image_viewer::enlarge(path.clone()))
        .child(img(path).id(("group-picture", slot)).size_full().object_fit(ObjectFit::Contain)
            .with_fallback(move || div().child(crate::tr_format!("无法预览：{label}", "Preview unavailable: {label}")).into_any_element()))
}
