use super::*;

impl BotPanel {
    pub(super) fn edit_peer(&mut self, key: String, id: &str, name: &str) {
        self.channels.editor = Some(key);
        self.channels.draft = json!({"channelPeerId":id, "channelPeerName":name});
        self.fields.remove("/channelPeerId");
        self.fields.remove("/channelPeerName");
    }

    pub(super) fn peer_editor(&mut self, key: &str, app: &str, provider: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let title = if uses_numeric_account(provider) { "账号或群号" } else { "用户或群 OpenID" };
        let fields = pair(self.field("/channelPeerId", tr(title), false, window, cx),
            self.field("/channelPeerName", tr("本机备注（留空清除）"), false, window, cx));
        let mut actions = style::actions();
        for (kind, title, op) in [("user", "拉黑用户", "channel.block"), ("group", "拉黑群", "channel.block"),
            ("user", "备注用户", "channel.alias"), ("group", "备注群", "channel.alias")] {
            let (app, provider) = (app.to_owned(), provider.to_owned());
            actions = actions.child(self.action(format!("{key}-{kind}-{op}"), tr(title), window, cx, move |p,cx| {
                let id = p.fields["/channelPeerId"].value(cx);
                let name = p.fields["/channelPeerName"].value(cx);
                p.send(op, json!({"botId":p.form["botId"],"provider":provider,"appId":app,"kind":kind,"id":id,"enabled":true,"name":name}), cx);
            }));
        }
        div().flex().flex_col().gap_2().child(fields).child(actions)
    }

    pub(super) fn peers(&self, key: &str, row: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut panel = div().flex().flex_col().gap_2();
        let blocked = rows(&row["blocked"]);
        for (field, title) in [("blocked", "已拉黑"), ("recent", "最近发言者和群")] {
            let add = field == "recent";
            panel = panel.child(tr(title));
            let mut empty = true;
            for peer in rows(&row[field]) {
                if add && blocked.contains(peer) { continue; }
                empty = false;
                let kind = label(&peer["kind"]);
                let id = label(&peer["id"]).to_owned();
                let group = kind == "group";
                let name = tr(match (uses_numeric_account(label(&row["provider"])), group) {
                    (true, true) => "群号", (true, false) => "账号",
                    (false, true) => "群 OpenID", (false, false) => "用户 OpenID",
                });
                let button = if add { if group { "拉黑群" } else { "拉黑用户" } } else { "移出黑名单" };
                let args = json!({"botId":self.form["botId"],"provider":row["provider"],"appId":row["appId"],
                    "kind":kind,"id":id,"enabled":add});
                let alias = label(&row["aliases"][format!("{kind}:{id}")]).to_owned();
                let item = format!("{key}-{field}-{kind}-{id}");
                let target = key.to_owned();
                panel = panel.child(style::actions().items_center()
                    .child(format!("{name} · {}", peer_label(row, kind, &id)))
                    .child(self.action(format!("{item}-edit"), tr("备注"), window, cx,
                        move |p,_| p.edit_peer(target.clone(), &id, &alias)))
                    .child(self.action(item, tr(button), window, cx,
                        move |p,cx| p.send("channel.block", args.clone(), cx))));
            }
            if empty { panel = panel.child("—"); }
        }
        panel
    }

}
