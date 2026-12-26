//! Group entries in the bot directory share its cards and search query.
use super::*;

impl BotPanel {
    pub(in crate::bots) fn group_rows(&self, list: &mut crate::sidebar::BotList<'_>, mut body: Div, query: &str, window: &mut Window, cx: &mut Context<Self>) -> (Div, bool) {
        if !self.template.is_object() { return (body, false); }
        body = body.child(style::actions().justify_between().child(tr("群聊"))
            .child(self.action("new-group", tr("＋ 新建群聊"), window, cx, |p, cx| {
                p.edit_group(json!({"name":"", "announcement":"", "mode":"free", "host":"", "members":[]}), cx);
            })));
        let mut indices = Vec::new();
        for (i, group) in self.rooms.list.iter().enumerate() {
            let name = label(&group["name"]);
            let members = rows(&group["members"]);
            if !query.is_empty() && !name.to_lowercase().contains(query)
                && !members.iter().any(|m| label(&m["name"]).to_lowercase().contains(query)) {
                continue;
            }
            indices.push((i, label(&group["id"]).to_owned()));
        }
        let found = !indices.is_empty();
        if found {
            body = body.child(list.band("groups", indices, query.is_empty() && self.ready(), cx.entity(), |panel, i, row, window, cx| {
                let group = &panel.rooms.list[i];
                let name = label(&group["name"]);
                let members = rows(&group["members"]);
                let id = label(&group["id"]).to_owned();
                let selected = match panel.page {
                    Page::Group => panel.rooms.current["id"] == id,
                    Page::GroupEdit => panel.form["id"] == id,
                    _ => false,
                };
                let mut detail = crate::tr_format!("{} 位成员 · {}", "{} members · {}", members.len(), mode(label(&group["mode"])));
                let activity = panel.rooms.activity.get(&id);
                if let Some(activity) = activity {
                    if activity.running { detail = format!("{} · {detail}", tr("运行中")); }
                    let n = activity.unread;
                    if n > 0 {
                        detail = crate::tr_format!("{n} 条未读 · {detail}", "{n} unread · {detail}");
                    }
                }
                let running = activity.is_some_and(|a| a.running);
                let avatar = panel.badge(name, panel.rooms.avatars.get(&id), 44., running);
                let pulse = row.pulse;
                let card = row.bind(bot_card(format!("room-{id}").into(), name, &detail, Some(avatar), selected, pulse, panel.ready(), panel.wire.scope().epoch,
                    panel.palette, window, cx), cx.listener(move |p, _, _, cx| {
                        if !p.ready() { return; }
                        if p.page == Page::Group && p.rooms.current["id"] == id {
                            p.group_request("group.read", cx);
                        } else {
                            p.send("group.read", json!({"groupId":id}), cx);
                        }
                        cx.stop_propagation();
                    }));
                card.into_any_element()
            })).child(div().pt_2().child(tr("智能体")));
        }
        (body, found)
    }
}
