//! Shared conversation composer with group mentions, attachments and quotes.
use super::*;
use crate::{composer_view::oneiron, controls::{self, StatusHint}};
use gpui::{EntityInputHandler, Focusable, MouseButton};
use gpui_base::input as keys;

#[path = "input/attachments.rs"]
mod attachments;
#[path = "input/draft.rs"]
mod draft;
#[path = "input/mentions.rs"]
mod mentions;

pub(super) use draft::{GroupDraft, GroupSend};

#[derive(Default)]
pub(super) struct InputExtras {
    mentions: mentions::Menu,
    attachment: controls::GlassButtonState,
}

pub(super) fn insert_token(input: &Entity<TextareaState>, token: &str, completing: bool, window: &mut Window, cx: &mut gpui::App) {
    input.update(cx, |input, cx| {
        if input.marked_text_range(window, cx).is_some() { return; }
        let text = input.value();
        let mut range = input.selected_range();
        if let Some(at) = mentions::trigger(&text, range.clone()) {
            let query = text[at.clone()].trim_start_matches(['@', '＠']);
            if completing || token[1..].starts_with(query) { range.start = at.start; }
        }
        let utf16 = |i| text[..i].encode_utf16().count();
        let Some(edit) = oneiron_native_dev::image_reference::replace_with(&text, utf16(range.start)..utf16(range.end), token) else { return; };
        window.focus(&input.focus_handle(cx), cx);
        input.replace_text_in_range(Some(edit.range), &edit.text, window, cx);
    });
}

impl BotPanel {
    fn room_quote(&self, room: &str, seq: u64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let msg = self.rooms.messages.binary_search_by_key(&Some(seq), |m| m.seq)
            .ok().map(|index| &self.rooms.messages[index]);
        let preview = msg.map_or_else(|| format!("#{seq}"), |m| {
            let profile = crate::bots::PersonalProfile::current(cx);
            let name = if m.bot_id.is_none() { profile.name() } else { m.name.as_str() };
            let text = m.text.trim_start().lines().next()
                .or_else(|| m.attachments.first().map(|a| a.name.as_str())).unwrap_or_default();
            format!("{name} · {}", text.chars().take(160).collect::<String>())
        });
        let room = room.to_owned();
        let cancel = style::action("room-quote-clear",tr("取消"),self.enabled,self.wire.scope().epoch,self.palette,window,cx)
            .flex_none().h(px(32.)).capture_any_mouse_down(|_,window,_| window.prevent_default())
            .on_click(cx.listener(move |panel,_,_,cx| {
                if let Some(draft) = panel.rooms.drafts.get_mut(&room) { draft.quote = None; }
                cx.notify();
            }));
        div().flex_none().flex().items_center().gap_2().px_4().pt_2()
            .child(div().text_color(rgb(self.palette.selection_ink())).child(tr("引用")))
            .child(div().flex_1().min_w_0().truncate().child(preview)).child(cancel)
    }

    pub(super) fn group_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (Div, bool) {
        let p = self.palette;
        let forced = p == NativePalette::Contrast;
        let id = label(&self.rooms.current["id"]).to_owned();
        let (input, sent) = self.group_draft(&id, window, cx);
        let focused = input.focus_handle(cx).is_focused(window);
        let composing = input.update(cx, |editor,cx| {
            editor.set_editor_style(oneiron::editor_style(true, forced));
            editor.marked_text_range(window,cx).is_some()
        });
        let draft = &self.rooms.drafts[&id];
        let button = if self.rooms.speaker().is_some() {
            self.action("stop-group",tr("停止"),window,cx, |p,cx| p.group_request("group.stop",cx))
        } else {
            let has_paths = !draft.attachments.is_empty();
            let active = self.ready() && !composing && (has_paths || !input.read(cx).value().trim().is_empty());
            style::action("send-group",tr("发送"),active,self.wire.scope().epoch,p,window,cx)
                .when(active && !forced, |b| b.text_color(rgb(crate::theme::Role::Send.rgb())))
                .capture_any_mouse_down(|_,window,_| window.prevent_default())
                .on_click(cx.listener(|p,_,window,cx| p.send_group_text(window,cx)))
        };
        let empty = rows(&self.rooms.current["members"]).is_empty();
        let status = (empty || self.rooms.queued.is_some() || draft.quote.is_some() || !draft.attachments.is_empty()).then(|| {
            div().w_full().min_w_0().flex_none().flex().flex_col()
                .when(empty, |d| d.child(div().flex().items_center().gap_2().px_4().pt_2()
                    .child(self.action("room-add-members", tr("添加成员"), window, cx,
                        |p,cx| p.edit_group(p.rooms.current.clone(),cx)).flex_none())
                    .child(style::settings_hint(tr("暂无成员，消息仅保存到群聊。"),p))))
                .children(self.rooms.queued.as_ref().map(|(count, next)| {
                    let preview = next.lines().next().unwrap_or_default();
                    style::settings_hint(&format!("{} · {count}  {preview}", tr("已排队")), p)
                        .mx_4().mt_2().truncate()
                }))
                .children(draft.quote.map(|seq| self.room_quote(&id, seq, window, cx)))
                .children(self.room_attachments(&id, &draft.attachments, &input, window, cx))
                .into_any_element()
        });
        let editor = div().relative().flex_1().min_w_0().text_size(px(21.))
            .capture_action(cx.listener(Self::room_paste))
            .capture_action(cx.listener(|p,_:&keys::MoveUp,w,cx| p.mention_key("up",w,cx)))
            .capture_action(cx.listener(|p,_:&keys::MoveDown,w,cx| p.mention_key("down",w,cx)))
            .capture_action(cx.listener(|p,_:&keys::IndentInline,w,cx| p.mention_key("tab",w,cx)))
            .capture_action(cx.listener(|p,_:&keys::Escape,w,cx| p.mention_key("escape",w,cx)))
            .child(Textarea::new(&input));
        let narrow = window.viewport_size().width < px(620.);
        let gap = || div().w(px(if narrow { 7. } else { 14. })).flex_shrink_1();
        let row = oneiron::editor_row().flex_none()
            .child(self.room_attach_button(window,cx)).child(gap())
            .child(div().w(px(1.)).h(px(23.)).flex_none().bg(rgb(if forced { 0xffffff } else { 0x333336 }))).child(gap())
            .child(editor).child(gap()).child(button.flex_none().h(px(38.)).max_w(gpui::relative(0.3)));
        let enabled = self.enabled;
        let shell = oneiron::shell(move |face,window,cx| {
            if let Some(face) = face {
                controls::content_glass::group_composer(face, enabled, focused, p, window, cx);
            }
        }, forced, false, status, row)
            .when(self.enabled, |d| d.on_drop(cx.listener(|panel, paths: &gpui::ExternalPaths, _, cx| {
                panel.add_room_paths(paths.paths().iter().filter_map(|path| path.to_str().map(str::to_owned)));
                cx.stop_propagation(); cx.notify();
            })));
        let popup = gpui_base::Popup::new("room-input",shell).w_full().relative().anchor(gpui::Anchor::BottomCenter).offset(px(8.));
        let menu = (self.enabled && focused && !composing).then(|| self.mention_panel(&input,window,cx)).flatten();
        let view = div().w(gpui::relative(oneiron::WIDTH_RATIO)).min_w_0().flex_none().child(popup.when_some(menu, |popup,menu| popup.content(menu)));
        (view, sent)
    }
}
