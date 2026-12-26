//! Native Composer shell, shortcuts and quote preview for the current room.
use super::*;
use crate::{composer_view::{ComposerBounds, ComposerShape, composer_shell}, controls::{self, StatusHint}};
use gpui::{EntityInputHandler, Focusable, MouseButton};
use gpui_base::input::{self as keys, InputEditorStyle};

#[path = "input/attachments.rs"]
mod attachments;
#[path = "input/draft.rs"]
mod draft;
#[path = "input/mentions.rs"]
mod mentions;

pub(super) use draft::{GroupDraft, GroupSend};

#[derive(Default)]
pub(super) struct InputExtras {
    bounds: ComposerBounds,
    mentions: mentions::Menu,
    attachment: controls::GlassButtonState,
}

pub(super) fn insert_mention(input: &Entity<TextareaState>, name: &str, window: &mut Window, cx: &mut gpui::App) {
    insert_token(input, &format!("@{name}"), false, window, cx);
}

fn insert_token(input: &Entity<TextareaState>, token: &str, completing: bool, window: &mut Window, cx: &mut gpui::App) {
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
    fn room_shortcuts(&self, input: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut bar = div().w_full().min_w_0().flex_none().flex().items_center().gap_2().px_4().pt_2();
        let mut strip = div().id("room-shortcuts").flex_1().min_w_0().flex().items_center().gap_2().smooth_x(window,cx,None);
        if !self.projects.is_empty() {
            for project in &self.projects {
                let path = label(&project["cwd"]).to_owned();
                let hint: gpui::SharedString = path.clone().into();
                strip = strip.child(self.action(format!("attach-project-{path}"), label(&project["title"]).to_owned(), window, cx, move |panel,cx| {
                    panel.add_room_paths([path.clone()]);
                    panel.projects.clear();
                    cx.notify();
                }).flex_none().tooltip(move |_,cx| cx.new(|_| StatusHint(hint.clone(),p == NativePalette::Contrast)).into()));
            }
            return bar.child(self.action("cancel-room-projects",tr("取消"),window,cx, |p,_| p.projects.clear()).flex_none()).child(strip);
        }
        bar = bar.child(self.action("room-projects",tr("项目"),window,cx, |p,cx| p.send("projects",json!({}),cx))
            .accessibility_label(tr("选择项目与工作树")).flex_none());
        let members = rows(&self.rooms.current["members"]);
        if members.is_empty() {
            strip = strip.child(self.action("room-add-members", tr("添加成员"), window, cx, |p,cx| p.edit_group(p.rooms.current.clone(),cx)).flex_none())
                .child(style::settings_hint(tr("暂无成员，消息仅保存到群聊。"),p).flex_none());
        } else {
            for name in members.iter().map(|m| label(&m["name"])).chain(["everyone"]) {
                let name = name.to_owned();
                let editor = input.clone();
                strip = strip.child(style::action(format!("room-mention-{name}"),format!("@{name}"),self.enabled,self.wire.scope().epoch,p,window,cx)
                    .flex_none().capture_any_mouse_down(|_,window,_| window.prevent_default())
                    .on_click(cx.listener(move |_,_,window,cx| insert_mention(&editor,&name,window,cx))));
            }
        }
        bar.child(strip)
    }

    fn room_quote(&self, room: &str, seq: u64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let msg = self.rooms.messages.binary_search_by_key(&Some(seq), |m| m.seq)
            .ok().map(|index| &self.rooms.messages[index]);
        let preview = msg.map_or_else(|| format!("#{seq}"), |m| {
            let name = if m.bot_id.is_none() { tr("我") } else { m.name.as_str() };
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
            let ink = rgb(p.colors().text).into();
            editor.set_editor_style(InputEditorStyle { foreground: ink, caret: ink, muted_foreground: rgb(p.colors().muted).into(),
                selection: style::editor_selection(p), ..Default::default() });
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
        let status = div().w_full().min_w_0().flex_none().flex().flex_col()
            .child(self.room_shortcuts(&input, window, cx))
            .children(draft.quote.map(|seq| self.room_quote(&id, seq, window, cx)))
            .children(self.room_attachments(&id, &draft.attachments, &input, window, cx));
        let editor = div().relative().flex_1().min_w_0().text_size(px(21.))
            .capture_action(cx.listener(Self::room_paste))
            .capture_action(cx.listener(|p,_:&keys::MoveUp,w,cx| p.mention_key("up",w,cx)))
            .capture_action(cx.listener(|p,_:&keys::MoveDown,w,cx| p.mention_key("down",w,cx)))
            .capture_action(cx.listener(|p,_:&keys::IndentInline,w,cx| p.mention_key("tab",w,cx)))
            .capture_action(cx.listener(|p,_:&keys::Escape,w,cx| p.mention_key("escape",w,cx)))
            .child(Textarea::new(&input));
        let narrow = window.viewport_size().width < px(620.);
        let gap = || div().w(px(if narrow { 7. } else { 14. })).flex_shrink_1();
        let row = div().relative().w_full().min_h(px(58.)).flex_none().flex().items_center().px_4().py(px(9.))
            .child(self.room_attach_button(window,cx)).child(gap())
            .child(div().w(px(1.)).h(px(23.)).flex_none().bg(rgb(p.colors().border))).child(gap())
            .child(editor).child(gap()).child(button.flex_none().h(px(38.)).max_w(gpui::relative(0.3)));
        let shell = composer_shell(self.rooms.extras.bounds.clone(), forced, ComposerShape { radius: 20. }, Some(status.into_any_element()), row)
            .min_h(px(58.)).max_w_full()
            .when(!forced, |d| d.child(controls::content_glass::surface(controls::content_glass::SurfaceLevel::Base, 20.))
                .child(controls::selection_corners("group-composer".into(), focused && self.enabled, p)))
            .when(self.enabled, |d| d.on_drop(cx.listener(|panel, paths: &gpui::ExternalPaths, _, cx| {
                panel.add_room_paths(paths.paths().iter().filter_map(|path| path.to_str().map(str::to_owned)));
                cx.stop_propagation(); cx.notify();
            })));
        let popup = gpui_base::Popup::new("room-input",shell).w_full().relative().anchor(gpui::Anchor::BottomCenter).offset(px(8.));
        let menu = (self.enabled && focused && !composing).then(|| self.mention_panel(&input,window,cx)).flatten();
        let view = div().w(gpui::relative(0.92)).min_w_0().flex_none().child(popup.when_some(menu, |popup,menu| popup.content(menu)));
        (view, sent)
    }
}
