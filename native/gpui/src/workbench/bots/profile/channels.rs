use super::*;
use crate::i18n::tr;

#[path = "channels/binding.rs"]
mod binding;
#[path = "channels/peers.rs"]
mod peers;
#[path = "channels/history.rs"]
mod history;

#[derive(Default)]
pub(in crate::bots) struct ChannelUi {
    pub(in crate::bots) rows: Vec<Value>,
    pub(in crate::bots) providers: Vec<String>,
    pub(in crate::bots) dirty: bool,
    pub(in crate::bots) draft: Value,
    pub(in crate::bots) clear: Option<String>,
    pub(in crate::bots) export: Option<String>,
    editor: Option<String>,
    selected: Option<String>,
    group_mode: usize,
}

fn uses_qq_number(provider: &str) -> bool {
    matches!(provider, "napcat" | "llbot")
}

fn peer_label(row: &Value, kind: &str, id: &str) -> String {
    let alias = label(&row["aliases"][format!("{kind}:{id}")]);
    let nickname = || rows(&row["activity"]).iter().find(|m| kind == "user" && m["sender"] == id && m["name"] != "")
        .map(|m| label(&m["name"])).unwrap_or_default();
    let name = if alias.is_empty() { nickname() } else { alias };
    if name.is_empty() { id.to_owned() } else { format!("{name} · {id}") }
}

impl BotPanel {
    pub(crate) fn channel_event(&mut self, event: &Value, cx: &mut Context<Self>) {
        if self.page == Page::Profile && self.form["botId"] == event["botId"] {
            self.channels.dirty = true;
            cx.notify();
        }
    }

    pub(crate) fn refresh_channels(&mut self, cx: &mut Context<Self>) {
        if !self.channels.dirty || self.page != Page::Profile || !self.form["botId"].is_string()
            || !self.ready() || self.group_background.busy() { return; }
        self.channels.dirty = false;
        self.send_group_background("channel.list", json!({"botId":self.form["botId"]}), cx);
    }

    fn channel_args(&self, row: &Value) -> Value {
        json!({"botId":self.form["botId"],"provider":row["provider"],"appId":row["appId"]})
    }

    pub(super) fn channel_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut card = style::settings_card(tr("消息渠道"), "", self.palette, cx);
        for i in 0..self.channels.rows.len() {
            let row = &self.channels.rows[i];
            let provider = label(&row["provider"]).to_owned();
            let numeric = uses_qq_number(&provider);
            let state = tr(match label(&row["state"]) {
                "detached" => "已解绑", "online" => "已连接",
                "authError" if provider == "llbot" => "认证失败，请检查 QQ 号和 Satori Token",
                "authError" if numeric => "认证失败，请检查 QQ 号和 Access Token",
                "authError" => "认证失败，请检查 AppID 和 AppSecret",
                "reconnecting" => "正在重连", "paused" => "已暂停", "migration" => "密钥迁移失败，已保留原配置",
                "credential" => "请检查系统凭据库或环境变量", _ => "连接中",
            });
            let app = label(&row["appId"]).to_owned();
            let mut line = style::actions().items_center().child(format!("{} · {app} · {state} {}", binding::provider_name(&provider), label(&row["detail"])));
            if numeric {
                if let Some(endpoint) = row["endpoint"].as_str() { line = line.child(endpoint.to_owned()); }
                if let Some(mode) = binding::mode_name(label(&row["groupMode"])) { line = line.child(mode); }
            }
            if let Some(problem) = row["problem"].as_str() {
                line = line.child(tr(match problem { "agent" => "上次智能体回复失败", "journal" => "渠道记录读写失败", _ => "上次消息发送失败" }));
            }
            let key = format!("blocked-{provider}-{app}");
            let logs = format!("activity-{provider}-{app}");
            for (target, title) in [(key.clone(), "黑名单"), (logs.clone(), "收发记录")] {
                line = line.child(self.action(target.clone(), tr(title), window, cx, move |p,cx| p.toggle_fold(target.clone(), cx)));
            }
            if row["state"] != "detached" {
                let unlink = self.channel_args(row);
                line = line.child(self.action(format!("unlink-{key}"), tr("解绑"), window, cx,
                    move |p,cx| p.send("channel.unbind", unlink.clone(), cx)));
            }
            if !rows(&row["pending"]).is_empty() { line = line.child(tr("有未派发消息")); }
            card = card.child(line);
            if self.showing(&logs) { card = card.child(self.reveal(&logs, self.channel_history(&logs, row, window, cx))); }
            if self.showing(&key) {
                let target = key.clone();
                let mut panel = div().flex().flex_col().gap_2()
                    .when(!numeric, |panel| panel.child(tr("仅对这个机器人生效。私聊和群内的用户 OpenID 可能不同。")))
                    .child(style::actions().child(self.action(format!("{key}-manual"), tr(if numeric { "手动输入 QQ 号或群号" } else { "手动输入 OpenID" }), window, cx,
                        move |p,_| p.edit_peer(target.clone(), "", ""))));
                if self.channels.editor.as_deref() == Some(key.as_str()) {
                    panel = panel.child(self.peer_editor(&key, &app, &provider, window, cx));
                }
                panel = panel.child(self.peers(&key, &self.channels.rows[i], window, cx));
                card = card.child(self.reveal(&key, panel));
            }
        }
        if let Some(path) = &self.channels.export { card = card.child(path.clone()); }
        card = card.child(style::actions()
            .child(self.fold_button("channel-bind-form", tr("添加或更新机器人"), window, cx))
            .child(self.action("channel-list", tr("刷新状态"), window, cx, |p,cx| {
                p.send("channel.list", json!({"botId":p.form["botId"]}), cx);
            })));
        if self.showing("channel-bind-form") {
            let editor = self.channel_binding(window, cx);
            card = card.child(self.reveal("channel-bind-form", editor));
        }
        card
    }
}
