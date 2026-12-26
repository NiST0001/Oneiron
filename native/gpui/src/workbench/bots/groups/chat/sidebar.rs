//! Group entries in the bot directory share its cards and search query.
use super::*;

impl BotPanel {
    pub(in crate::bots) fn group_rows(&self, mut body: Div, query: &str, window: &mut Window, cx: &mut Context<Self>) -> (Div, bool) {
        if !self.template.is_object() { return (body, false); }
        body = body.child(style::actions().justify_between().child(tr("群聊"))
            .child(self.action("new-group", tr("＋ 新建群聊"), window, cx, |p, cx| {
                p.edit_group(json!({"name":"", "announcement":"", "mode":"free", "host":"", "members":[]}), cx);
            })));
        let mut found = false;
        for group in &self.rooms.list {
            let name = label(&group["name"]);
            let members = rows(&group["members"]);
            if !query.is_empty() && !name.to_lowercase().contains(query)
                && !members.iter().any(|m| label(&m["name"]).to_lowercase().contains(query)) {
                continue;
            }
            found = true;
            let id = label(&group["id"]).to_owned();
            let selected = match self.page {
                Page::Group => self.rooms.current["id"] == id,
                Page::GroupEdit => self.form["id"] == id,
                _ => false,
            };
            let mut detail = crate::tr_format!("{} 位成员 · {}", "{} members · {}", members.len(), mode(label(&group["mode"])));
            if let Some(activity) = self.rooms.activity.get(&id) {
                if activity.running { detail = format!("{} · {detail}", tr("运行中")); }
                let n = activity.unread;
                if n > 0 {
                    detail = crate::tr_format!("{n} 条未读 · {detail}", "{n} unread · {detail}");
                }
            }
            let card = bot_card(format!("room-{id}").into(), name, &detail, None, selected, self.ready(), self.wire.scope().epoch,
                self.palette, window, cx).on_click(cx.listener(move |p, _, _, cx| {
                    if !p.ready() { return; }
                    if p.page == Page::Group && p.rooms.current["id"] == id {
                        p.group_request("group.read", cx);
                    } else {
                        p.send("group.read", json!({"groupId":id}), cx);
                    }
                    cx.stop_propagation();
                }));
            body = body.child(div().w_full().flex_none().h(px(68.)).child(card));
        }
        if found { body = body.child(div().pt_2().child(tr("智能体"))); }
        (body, found)
    }
}
