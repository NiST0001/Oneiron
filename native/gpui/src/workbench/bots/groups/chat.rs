//! Group page layout and member actions. The reader owns transcript positioning.
use super::*;

#[path = "chat/reader.rs"]
mod reader;
#[path = "chat/row.rs"]
mod row;
#[path = "chat/sidebar.rs"]
mod sidebar;

pub(super) use reader::Reader;

fn member_name<'a>(group: &'a Value, id: &str) -> Option<&'a str> {
    rows(&group["members"]).iter().find(|m| m["botId"] == id).map(|m| label(&m["name"]))
}

impl BotPanel {
    pub(in crate::bots) fn group_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        style::notifications::sync("bot-notice", self.error.as_deref(), window, cx);
        let header = self.group_header(window, cx);
        let insights = self.group_insights(window, cx);
        let (input, sent) = self.group_input(window, cx);
        let scroll = self.group_history(sent, window, cx);
        div().size_full().flex().flex_col().items_center().gap_2().px_3().py_2().text_color(rgb(p.colors().text))
            .child(header.flex_none().max_w(px(1040.))).child(insights.flex_none()).child(scroll)
            .children(crate::glass_window::RootView::group_interactions(window, cx))
            .child(input.max_w(px(1040.)))
    }

    fn group_header(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let group = &self.rooms.current;
        let enabled = self.wire.pending_args("group.yolo").map_or(self.rooms.yolo, |a| a["enabled"] == true);
        let timing = crate::controls::motion_timing(if enabled { 160 } else { 220 }, p, window, cx);
        let id = format!("group-yolo-{}", label(&group["id"]));
        let glow = gpui_base::motion::transition(id.clone(), if enabled { 1_f32 } else { 0. }, timing, window, cx);
        let mut actions = self.modes(false, window, cx).child(self.action(id, "YOLO", window, cx, |p, cx| {
            let mut args = p.group_args();
            args["enabled"] = json!(!p.rooms.yolo);
            args["confirmed"] = json!(true);
            p.send("group.yolo", args, cx);
        }).px_2().gap_1().selected(enabled)
            .accessibility_label(if enabled { tr("YOLO 已开启") } else { tr("YOLO 已关闭") })
            .child(crate::chat_view::yolo_indicator(enabled, glow, 0., None)));
        let name = label(&group["name"]);
        let id = label(&group["id"]);
        let running = self.rooms.activity.get(id).is_some_and(|a| a.running);
        actions = style::actions().w_full().child(self.badge(name, self.rooms.avatars.get(id), 40., running))
            .child(div().text_size(px(19.)).min_w_0().truncate().child(name.to_owned())).child(actions)
            .child(self.action("group-edit", tr("群设置"), window, cx, |p, cx| p.edit_group(p.rooms.current.clone(), cx)))
            .child(self.action("group-refresh", tr("刷新"), window, cx, |p, cx| p.group_request("group.read", cx)));
        if let Some(name) = self.rooms.speaker().and_then(|id| member_name(group, id)).filter(|s| !s.is_empty()) {
            let title = crate::tr_format!("本轮：{} · {}", "This turn: {} · {}", mode(&self.rooms.running_mode), name);
            actions = actions.child(style::settings_hint(&title, p));
        } else if group["mode"] == "host" && !rows(&group["members"]).is_empty() {
            let host = member_name(group, label(&group["host"])).unwrap_or_default();
            actions = actions.child(style::settings_hint(host, p));
        }
        for (speaker, pending) in &self.rooms.pending {
            let counts = pending.counts;
            let name = member_name(group, speaker).unwrap_or_default();
            let title = crate::tr_format!("打开 {} 的会话 · {} 项权限 · {} 个提问",
                "Open {} · {} permissions · {} questions", name, counts.permissions, counts.questions);
            let id = speaker.clone();
            let token = pending.token;
            actions = actions.child(self.action(format!("room-requests-{token}"), title, window, cx, move |panel, cx| {
                if panel.rooms.pending.iter().any(|(actor, g)| g.token == token && actor == &id) {
                    panel.open_member(json!({"botId":id}), cx);
                }
            }).text_color(rgb(p.selection_ink())));
        }
        actions
    }
}
