use super::*;
use gpui::{EntityInputHandler, Focusable};

pub(super) fn insert_mention(input: &Entity<TextareaState>, name: &str, window: &mut Window, cx: &mut gpui::App) {
    input.update(cx, |input, cx| {
        if input.marked_text_range(window, cx).is_some() { return; }
        let text = input.value();
        let mut range = input.selected_range();
        let prefix = &text[..range.start];
        if range.is_empty() && let Some(at) = prefix.rfind('@')
            && !prefix[at+1..].contains(char::is_whitespace) && name.starts_with(&prefix[at+1..]) {
            range.start = at;
        }
        let space = if range.start > 0 && !text[..range.start].ends_with(char::is_whitespace) { " " } else { "" };
        let utf16 = |i| text[..i].encode_utf16().count();
        window.focus(&input.focus_handle(cx), cx);
        input.replace_text_in_range(Some(utf16(range.start)..utf16(range.end)), &format!("{space}@{name} "), window, cx);
    });
}

impl BotPanel {
    pub(super) fn send_group_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Group || !self.ready() || self.rooms.speaker.is_some() { return; }
        let Some(input) = self.rooms.drafts.get(label(&self.rooms.current["id"])) else { return; };
        if input.update(cx, |e,cx| e.marked_text_range(window,cx).is_some()) { return; }
        let text = input.read(cx).value().to_string();
        if text.trim().is_empty() { return; }
        let mut args = self.group_args();
        args["text"] = json!(text);
        self.rooms.sent = Some(text);
        self.send("group.send", args, cx);
    }

    pub(super) fn group_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let id = label(&self.rooms.current["id"]).to_owned();
        let input = self.rooms.drafts.entry(id.clone()).or_insert_with(|| {
            let editor = cx.new(|cx| oneiron_native_dev::scroll::textarea(window,cx).auto_grow(2,6).submit_on_enter(true)
                .placeholder(crate::i18n::textarea_placeholder("发送群消息，@ 点名成员", window, cx)));
            cx.subscribe_in(&editor, window, move |panel, _, event: &InputEvent, window, cx| {
                if panel.rooms.current["id"] == id && matches!(event, InputEvent::PressEnter { shift: false, secondary: false }) {
                    panel.send_group_text(window, cx);
                }
            }).detach();
            editor
        }).clone();
        if let Some((room, sent)) = self.rooms.accepted.take() && self.rooms.current["id"] == room {
            input.update(cx, |e,cx| {
                if e.value().as_ref() == sent && e.marked_text_range(window,cx).is_none() { e.set_value("", window, cx); }
            });
        }
        let mut mentions = div().id("room-mentions").flex_1().min_w_0().flex().gap_2().smooth_x(window,cx,None);
        let members = rows(&self.rooms.current["members"]);
        if members.is_empty() {
            mentions = mentions.items_center()
                .child(self.action("room-add-members", tr("添加成员"), window, cx, |p,cx| p.edit_group(p.rooms.current.clone(),cx)).flex_none())
                .child(style::settings_hint(tr("暂无成员，消息仅保存到群聊。"),p).flex_none());
        }
        let everyone = (!members.is_empty()).then_some("everyone");
        for (i,name) in members.iter().map(|m| label(&m["name"])).chain(everyone).enumerate() {
            let name = name.to_owned();
            let editor = input.clone();
            mentions = mentions.child(style::action(("mention",i),format!("@{name}"), self.enabled, self.wire.scope().epoch, p,window,cx)
                .flex_none().on_click(cx.listener(move |_,_,window,cx| insert_mention(&editor,&name,window,cx))));
        }
        let button = if self.rooms.speaker.is_some() {
            self.action("stop-group",tr("停止"),window,cx, |p,cx| p.group_request("group.stop",cx))
        } else {
            style::action("send-group",tr("发送"),self.ready(),self.wire.scope().epoch,p,window,cx)
                .on_click(cx.listener(|p,_,window,cx| p.send_group_text(window,cx)))
        };
        style::settings_surface(p,cx).p_3().flex_none()
            .child(div().flex().items_center().gap_2().child(mentions).child(button.flex_none()))
            .child(Textarea::new(&input))
    }
}
