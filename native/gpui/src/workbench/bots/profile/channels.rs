use super::*;
use crate::i18n::tr;

#[path = "channels/binding.rs"]
mod binding;
#[path = "channels/peers.rs"]
mod peers;
#[path = "channels/history.rs"]
mod history;
#[path = "channels/settings.rs"]
mod settings;

#[derive(Default)]
pub(in crate::bots) struct ChannelUi {
    pub(in crate::bots) rows: Vec<Value>,
    providers: Vec<String>,
    pub(in crate::bots) dirty: bool,
    pub(in crate::bots) superseded: bool,
    pub(in crate::bots) draft: Value,
    pub(in crate::bots) clear: Option<String>,
    pub(in crate::bots) export: Option<String>,
    editor: Option<String>,
    selected: Option<String>,
    group_mode: usize,
    settings_key: String,
    room: Option<String>,
    pub(in crate::bots) settings: Value,
}

impl ChannelUi {
    pub(in crate::bots) fn apply_snapshot(&mut self, data: &Value) {
        self.rows = rows(&data["channels"]).to_vec();
        if let Some(values) = data["providers"].as_array() {
            let providers: Vec<_> = values.iter().filter_map(Value::as_str).map(str::to_owned).collect();
            if !providers.is_empty() { self.providers = providers; }
        }
    }

    fn binding_providers(&self) -> Vec<&str> {
        if self.providers.is_empty() {
            return vec!["qq", "onebot11", "onebot12", "satori", "milky"];
        }
        self.providers.iter().map(String::as_str).collect()
    }
}

fn uses_numeric_account(provider: &str) -> bool {
    matches!(provider, "onebot11" | "onebot12" | "satori" | "milky")
}

fn channel_detail(row: &Value) -> Option<&str> {
    match (label(&row["state"]), row["detail"].as_str()?) {
        (_, "") | ("authError", "Login failed") | ("reconnecting", "Disconnected") => None,
        (_, detail) => Some(detail),
    }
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
        self.channels.superseded = false;
        self.send_group_background("channel.list", json!({"botId":self.form["botId"]}), cx);
    }

    fn channel_args(&self, row: &Value) -> Value {
        json!({"botId":self.form["botId"],"provider":row["provider"],"appId":row["appId"]})
    }

    pub(super) fn channel_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let bound = self.channels.rows.iter().filter(|row| row["state"] != "detached").count();
        let online = self.channels.rows.iter().filter(|row| row["state"] == "online").count();
        let title = if bound == 0 { tr("消息渠道").to_owned() }
            else { format!("{}  {online}/{bound} {}", tr("消息渠道"), tr("已连接")) };
        let mut card = style::settings_surface(self.palette, cx).flex_shrink_0();
        let mut header = style::actions().child(self.fold_button("bot-channels", &title, window, cx));
        let expanded = self.showing("bot-channels");
        if expanded {
            header = header.child(self.fold_button("channel-bind-form", tr("添加或更新机器人"), window, cx))
                .child(self.action("channel-list", tr("刷新状态"), window, cx, |p,cx| {
                    p.send("channel.list", json!({"botId":p.form["botId"]}), cx);
                }));
        }
        card = card.child(header);
        if !expanded { return card; }
        let yolo = self.form["settings"]["channelYolo"] == true;
        let mut list = div().flex().flex_col().gap_3()
            .child(self.field("/settings/channelOwners", tr("主人账号（多个用逗号分隔）"), false, window, cx))
            .child(style::actions().child(self.choice("channel-yolo", tr("外部渠道 YOLO"), yolo, window, cx,
                move |p| p.form["settings"]["channelYolo"] = json!(!yolo))))
            .child(style::settings_hint(tr("开启并保存后，本智能体所有外部账号的私聊和群聊可免审批调用已授权工具。"), self.palette));
        if self.form["settings"]["channelIndependentContext"] != true && !self.showing("bot-context") {
            list = list.child(style::settings_hint(tr("外部渠道与本智能体的私聊和内部群聊共享近期对话，群回复可能提到私聊内容。"), self.palette));
        }
        if self.showing("channel-bind-form") {
            let editor = self.channel_binding(window, cx);
            list = list.child(self.reveal("channel-bind-form", editor, window, cx));
        }
        for i in 0..self.channels.rows.len() {
            let row = &self.channels.rows[i];
            let provider = label(&row["provider"]).to_owned();
            let numeric = uses_numeric_account(&provider);
            let state = tr(match label(&row["state"]) {
                "detached" => "已解绑", "online" => "已连接",
                "disconnected" if row["disconnectedBy"] == "user" => "手动断开",
                "disconnected" => "智能体已断开",
                "authError" if provider == "satori" => "认证失败，请检查机器人账号和 Satori Token",
                "authError" if provider == "milky" => "认证失败，请检查机器人账号和 Milky Token",
                "authError" if numeric => "认证失败，请检查机器人账号和 Access Token",
                "authError" => "认证失败，请检查 AppID 和 AppSecret",
                "reconnecting" => "正在重连", "paused" => "已暂停", "migration" => "密钥迁移失败，已保留原配置",
                "credential" => "请检查系统凭据库或环境变量", _ => "连接中",
            });
            let app = label(&row["appId"]).to_owned();
            let account = format!("account-{provider}-{app}");
            let title = format!("{} · {app}", binding::provider_name(&provider));
            let mut summary = style::actions().items_center()
                .child(self.fold_button(&account, &title, window, cx));
            if row["state"] != "detached" {
                let mut args = self.channel_args(row);
                let connect = row["state"] == "disconnected";
                args["enabled"] = json!(connect);
                summary = summary.child(self.action(format!("connection-{account}"),
                    tr(if connect { "连接" } else { "断开" }), window, cx,
                    move |p,cx| p.send("channel.connection", args.clone(), cx)));
            }
            summary = summary.child(state);
            if row["disconnectedBy"] == "agent" {
                let mut args = self.channel_args(row);
                args["enabled"] = json!(false);
                summary = summary.child(self.action(format!("manual-{account}"), tr("保持断开"), window, cx,
                    move |p,cx| p.send("channel.connection", args.clone(), cx)));
            }
            if row["state"] != "detached" && let Some(mode) = binding::mode_name(label(&row["settings"]["mode"])) {
                summary = summary.child(style::settings_hint(mode, self.palette));
            }
            if let Some(detail) = channel_detail(row) { summary = summary.child(detail.to_owned()); }
            if let Some(problem) = row["problem"].as_str() {
                summary = summary.child(tr(match problem { "agent" => "上次智能体回复失败", "journal" => "渠道记录读写失败", _ => "上次消息发送失败" }));
            }
            if !rows(&row["pending"]).is_empty() { summary = summary.child(tr("有未派发消息")); }
            list = list.child(summary);
            if !self.showing(&account) { continue; }
            let mut section = div().flex().flex_col().gap_2().pl_3();
            if let Some(endpoint) = row["endpoint"].as_str() { section = section.child(style::settings_hint(endpoint, self.palette)); }
            let mut line = style::actions();
            let key = format!("blocked-{provider}-{app}");
            let logs = format!("activity-{provider}-{app}");
            for (target, title) in [(&key, "黑名单与备注"), (&logs, "收发记录")] {
                line = line.child(self.fold_button(target, tr(title), window, cx));
            }
            let settings = settings::settings_key(row);
            if row["state"] != "detached" {
                let target = settings.clone();
                line = line.child(self.action(settings.clone(), tr("群消息设置"), window, cx,
                    move |p,cx| p.toggle_channel_settings(&target, cx)));
                let unlink = self.channel_args(row);
                line = line.child(self.action(format!("unlink-{key}"), tr("解绑"), window, cx,
                    move |p,cx| p.send("channel.unbind", unlink.clone(), cx)));
            }
            section = section.child(line);
            if self.showing(&logs) { section = section.child(self.reveal(&logs, self.channel_history(&logs, row, window, cx), window, cx)); }
            if row["state"] != "detached" && self.channels.settings_key == settings && self.showing(&settings) {
                let panel = self.channel_settings(i, window, cx);
                section = section.child(self.reveal(&settings, panel, window, cx));
            }
            if self.showing(&key) {
                let target = key.clone();
                let mut panel = div().flex().flex_col().gap_2()
                    .when(!numeric, |panel| panel.child(tr("仅对这个机器人生效。私聊和群内的用户 OpenID 可能不同。")))
                    .child(style::actions().child(self.action(format!("{key}-manual"), tr(if numeric { "手动输入账号或群号" } else { "手动输入 OpenID" }), window, cx,
                        move |p,_| p.edit_peer(target.clone(), "", ""))));
                if self.channels.editor.as_deref() == Some(key.as_str()) {
                    panel = panel.child(self.peer_editor(&key, &app, &provider, window, cx));
                }
                panel = panel.child(self.peers(&key, &self.channels.rows[i], window, cx));
                section = section.child(self.reveal(&key, panel, window, cx));
            }
            list = list.child(self.reveal(&account, section, window, cx));
        }
        if let Some(path) = &self.channels.export { list = list.child(path.clone()); }
        card.child(self.reveal("bot-channels", list, window, cx))
    }
}

#[test]
fn channel_summary_skips_only_redundant_status_details() {
    for (state, detail) in [("authError", "Login failed"), ("reconnecting", "Disconnected")] {
        assert_eq!(channel_detail(&json!({"state":state,"detail":detail})), None);
        assert_eq!(channel_detail(&json!({"state":state,"detail":"HTTP 403"})), Some("HTTP 403"));
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn binding_and_channel_tools_use_their_open_content_height() {
    struct Host(Entity<BotPanel>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(580.)).h(px(380.)).child(self.0.clone())
        }
    }
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| {
            let mut p = BotPanel::new(Default::default(), false);
            p.show(Page::Profile, json!({"botId":"a","name":"A","settings":{"mode":"direct"}}));
            p.agent_folds.insert("bot-channels".into(), oneiron_ui::animation::Disclosure::new(true));
            p
        });
        let handle = cx.open_window_sync(Default::default(), |window, cx| {
            let host = cx.new(|_| Host(panel.clone()));
            cx.new(|cx| gpui_base::Root::new(host, window, cx))
        }).unwrap();
        let scroll = panel.read(cx).scroll.clone();
        let before = scroll.max_offset().y;
        panel.update(cx, |p, cx| {
            p.channels.selected = Some("milky".into());
            p.agent_folds.insert("channel-bind-form".into(), oneiron_ui::animation::Disclosure::new(true));
            cx.notify();
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        let fields = &panel.read(cx).fields;
        assert!(fields.contains_key("/channelAppId") && fields.contains_key("/channelSecret"));
        assert_eq!(fields["/channelEndpoint"].value(cx), "http://127.0.0.1:3000");
        assert_eq!(scroll.bounds().size.height, px(380.));
        assert!(scroll.max_offset().y > before, "{before:?} -> {:?}", scroll.max_offset().y);

        let mut measure_tools = |open: bool| {
            panel.update(cx, |p, cx| {
                p.agent_folds.clear();
                for key in ["bot-tools", "tool"] {
                    p.agent_folds.insert(key.into(), oneiron_ui::animation::Disclosure::new(true));
                }
                p.agent_folds.insert("oneiron_channel".into(), oneiron_ui::animation::Disclosure::new(open));
                p.form["pluginIds"] = json!([]);
                p.capabilities = ["channel_connection", "channel_read", "channel_manage", "channel_chat", "reply_image",
                    "block_sender", "outreach"].map(|name| json!({"kind":"tool","name":format!("oneiron_{name}"),
                        "id":format!("tool:oneiron_{name}"),"enabled":true})).to_vec();
                cx.notify();
            });
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            }).unwrap();
            scroll.max_offset().y
        };
        let closed = measure_tools(false);
        let growth = measure_tools(true) - closed;
        assert!(growth >= px(40.) && growth <= px(7. * 52.), "channel tools: {growth:?}");
        assert_eq!(measure_tools(false), closed);
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

#[test]
fn binding_survives_missing_catalog_and_channel_refresh() {
    let mut ui = ChannelUi::default();
    ui.apply_snapshot(&json!({"channels":[], "providers":[]}));
    assert_eq!(ui.binding_providers(), ["qq", "onebot11", "onebot12", "satori", "milky"]);
    ui.apply_snapshot(&json!({"providers":["milky","qq"], "channels":[]}));
    ui.selected = Some("milky".into());
    ui.apply_snapshot(&json!({"channels":[{"state":"online"}]}));
    assert_eq!(ui.binding_providers(), ["milky","qq"]);
    assert_eq!(ui.selected.as_deref(), Some("milky"));
    assert_eq!(ui.rows[0]["state"], "online");
}

#[test]
fn channel_protocols_keep_separate_account_controls() {
    let mut keys = std::collections::HashSet::new();
    for (provider, title) in [("onebot11", "OneBot 11"), ("onebot12", "OneBot 12"), ("satori", "Satori"), ("milky", "Milky"), ("qq", tr("QQ 官方机器人"))] {
        assert_eq!(binding::provider_name(provider), title);
        assert_eq!(uses_numeric_account(provider), provider != "qq");
        assert!(keys.insert(settings::settings_key(&json!({"provider":provider,"appId":"123"}))));
    }
}

#[test]
fn channel_refresh_keeps_progress_during_events_and_skips_pre_edit_snapshots() {
    gpui_platform::headless().run(|cx| {
        let panel = cx.new(|_| BotPanel::new(Default::default(), false));
        panel.update(cx, |p, cx| {
            p.show(Page::Profile, json!({"botId":"a"}));
            let apply = |p: &mut BotPanel, state: &str, cx: &mut Context<BotPanel>| {
                p.finish_group_background(BusinessReply {
                    operation: "channel.list".into(), current: true, error: false,
                    payload: json!({"channels":[{"state":state}]}),
                }, json!({"args":{"botId":"a"}}), cx);
            };
            p.channel_event(&json!({"botId":"a"}), cx);
            apply(p, "online", cx);
            assert!(p.channels.dirty);
            assert_eq!(p.channels.rows[0]["state"], "online");
            p.channels.superseded = true;
            apply(p, "paused", cx);
            assert_eq!(p.channels.rows[0]["state"], "online");
        });
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
