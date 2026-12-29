//! Each room keeps its editor and reconciles only its own send receipt.
use super::*;
type Images = Vec<std::sync::Arc<super::attachments::ClipboardImage>>;

#[derive(Default)]
pub(in crate::bots::groups) struct GroupDraft {
    pub(in crate::bots::groups) editor: Option<Entity<TextareaState>>,
    accepted: Option<GroupSend>,
    pub(super) clipboard: Images,
    pub(in crate::bots::groups) quote: Option<u64>,
    pub(in crate::bots::groups) attachments: Vec<String>,
}

pub(in crate::bots::groups) struct GroupSend {
    room: String,
    text: String,
    paths: Vec<String>,
    _clipboard: Images,
    quote: Option<u64>,
}

impl GroupDraft {
    fn take_clear(&mut self, text: &str, composing: bool) -> bool {
        // Only the editor's window can distinguish preedit from a committed change.
        if composing { return false; }
        let Some(sent) = self.accepted.take() else { return false; };
        if sent.text != text || sent.paths != self.attachments || sent.quote != self.quote { return false; }
        self.attachments.clear();
        self.clipboard.clear();
        self.quote = None;
        true
    }
}

impl BotPanel {
    pub(in crate::bots::groups) fn send_group_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.submit_group(false, window, cx);
    }

    pub(super) fn submit_group(&mut self, queue: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Group || !self.ready() || (!queue && self.rooms.speaker().is_some()) { return; }
        let room = label(&self.rooms.current["id"]);
        let Some(draft) = self.rooms.drafts.get(room) else { return; };
        let Some(input) = &draft.editor else { return; };
        if input.update(cx, |e,cx| e.marked_text_range(window,cx).is_some()) { return; }
        let text = input.read(cx).value();
        if text.trim().is_empty() && draft.attachments.is_empty() { return; }
        let sent = GroupSend { room: room.to_owned(), text: text.to_string(), paths: draft.attachments.clone(), _clipboard: draft.clipboard.clone(), quote: draft.quote };
        let mut args = self.group_args();
        args["text"] = json!(sent.text);
        if queue { args["queue"] = json!(true); }
        args["paths"] = json!(sent.paths);
        if let Some(seq) = sent.quote { args["quote"] = json!(seq); }
        self.rooms.sent = Some(sent);
        self.send("group.send", args, cx);
    }

    pub(in crate::bots) fn finish_group_send(&mut self, accepted: bool, cx: &mut Context<Self>) {
        let Some(sent) = self.rooms.sent.take() else { return; };
        if !accepted { return; }
        let Some(draft) = self.rooms.drafts.get_mut(&sent.room) else { return; };
        draft.accepted = Some(sent);
        cx.notify();
    }

    pub(super) fn group_draft(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> (Entity<TextareaState>, bool) {
        let draft = self.rooms.drafts.entry(id.to_owned()).or_default();
        let input = draft.editor.get_or_insert_with(|| Self::new_group_editor(id, window, cx)).clone();
        let sent = draft.accepted.is_some() && input.update(cx, |editor,cx| {
            let composing = editor.marked_text_range(window,cx).is_some();
            if !draft.take_clear(&editor.value(), composing) { return false; }
            editor.set_value("", window, cx);
            true
        });
        (input, sent)
    }

    fn new_group_editor(id: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let editor = cx.new(|cx| oneiron_native_dev::scroll::textarea(window,cx).auto_grow(1,6).submit_on_enter(true)
            .placeholder(crate::i18n::textarea_placeholder("发送群消息，@ 点名成员", window, cx)));
        let room = id.to_owned();
        cx.subscribe_in(&editor, window, move |panel, _, event: &InputEvent, window, cx| {
            if panel.page != Page::Group || panel.rooms.current["id"] != room { return; }
            match event {
                InputEvent::PressEnter { shift: false, secondary: false } => panel.send_group_text(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {
                    panel.rooms.extras.mentions.reset();
                    cx.notify();
                }
                _ => (),
            }
        }).detach();
        let mut caret = None;
        cx.observe_in(&editor, window, move |panel, editor, window, cx| {
            if panel.page != Page::Group || !editor.focus_handle(cx).is_focused(window) { return; }
            let marked = editor.update(cx, |e,cx| e.marked_text_range(window,cx).is_some());
            let next = (editor.read(cx).selected_range(), marked);
            if caret.as_ref() != Some(&next) {
                caret = Some(next);
                panel.rooms.extras.mentions.reset();
                cx.notify();
            }
        }).detach();
        editor
    }
}

#[test]
fn group_clipboard_image_lives_through_copy_and_clears_with_the_draft() {
    use crate::glass_window::clipboard_attachment::PastePayload;
    use super::attachments::ClipboardImage;
    for mime in ["image/png", "image/jpeg"] {
        let bytes = [0, 1, 2, 255];
        let image = ClipboardImage::stage(PastePayload::Image { mime, bytes: bytes.to_vec() }).unwrap();
        let path = image.0.clone();
        let mut draft = GroupDraft { attachments: vec![path.clone()], clipboard: vec![image], ..Default::default() };
        let sent = GroupSend { room: "r".into(), text: String::new(), paths: draft.attachments.clone(),
            _clipboard: draft.clipboard.clone(), quote: None };
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        draft.accepted = Some(sent);
        assert!(!draft.take_clear("", true));
        assert!(draft.take_clear("", false));
        assert!(!std::path::Path::new(&path).exists());
    }
}

#[test]
fn group_receipt_only_clears_the_unchanged_draft() {
    let sent = || GroupSend { room: "a".into(), text: "原稿".into(), paths: vec!["a.png".into()], _clipboard: vec![], quote: Some(1) };
    let mut draft = GroupDraft { attachments: sent().paths, quote: Some(1), ..Default::default() };
    draft.accepted = Some(sent());
    assert!(!draft.take_clear("改稿", false));
    assert_eq!(draft.attachments, ["a.png"]);
    assert_eq!(draft.quote, Some(1));
    draft.quote = Some(2);
    draft.accepted = Some(sent());
    assert!(!draft.take_clear("原稿", false));
    assert_eq!(draft.quote, Some(2));
    draft.quote = Some(1);
    draft.attachments.push("b.png".into());
    draft.accepted = Some(sent());
    assert!(!draft.take_clear("原稿", false));
    assert_eq!(draft.attachments, ["a.png", "b.png"]);
    draft.attachments.pop();
    draft.accepted = Some(sent());
    assert!(!draft.take_clear("原稿拼", true));
    assert_eq!(draft.attachments, ["a.png"]);
    assert_eq!(draft.quote, Some(1));
    assert!(draft.take_clear("原稿", false));
    assert!(draft.attachments.is_empty() && draft.quote.is_none());
}

#[test]
fn group_receipt_waits_for_ime_then_consumes_the_clear_once() {
    let pending = || GroupDraft {
        accepted: Some(GroupSend { room: "a".into(), text: "原稿".into(), paths: vec![], _clipboard: vec![], quote: None }),
        ..Default::default()
    };
    let mut draft = pending();
    assert!(!draft.take_clear("原稿", true));
    assert!(!draft.take_clear("原稿xin", true));
    assert!(draft.take_clear("原稿", false)); // Cancelled preedit.
    assert!(!draft.take_clear("原稿", false));

    let mut edited = pending();
    assert!(!edited.take_clear("原稿xin", true));
    assert!(!edited.take_clear("原稿新", false));
    assert!(edited.accepted.is_none());

    let mut quoted = pending();
    quoted.quote = Some(2);
    assert!(!quoted.take_clear("原稿", false));
    assert_eq!(quoted.quote, Some(2));
    let mut attached = pending();
    attached.attachments.push("b.png".into());
    assert!(!attached.take_clear("原稿", false));
    assert_eq!(attached.attachments, ["b.png"]);
}
