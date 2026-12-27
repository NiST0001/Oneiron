use super::*;

const GROUP_MODES: [(&str, &str); 3] = [
    ("mention", "群内仅回应 @"),
    ("auto", "群内自主回复"),
    ("off", "仅私聊"),
];

pub(super) fn provider_name(provider: &str) -> &str {
    match provider {
        "napcat" => "OneBot 11",
        "llbot" => "Satori",
        "qq" => tr("QQ 官方机器人"),
        other => other,
    }
}

pub(super) fn mode_name(mode: &str) -> Option<&'static str> {
    GROUP_MODES.into_iter().find(|(key, _)| *key == mode).map(|(_, title)| tr(title))
}

impl BotPanel {
    pub(in crate::bots) fn reset_binding(&mut self) {
        self.channels.group_mode = 0;
        for path in ["/channelAppId", "/channelSecret", "/channelEndpoint"] { self.fields.remove(path); }
    }

    pub(super) fn channel_binding(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let selected = self.channels.selected.as_deref().unwrap_or("qq");
        let mut providers = style::actions();
        for (index, provider) in self.channels.providers.iter().enumerate() {
            let title = if provider == "qq" { tr("QQ 官方机器人（推荐）") } else { provider_name(provider) };
            let active = provider == selected;
            let key = provider.clone();
            providers = providers.child(self.choice(("channel-provider", index), title, active, window, cx, move |p| {
                if !active {
                    p.reset_binding();
                    p.channels.selected = Some(key.clone());
                }
            }));
        }
        let mut editor = div().flex().flex_col().gap_2().child(providers);
        let Some(provider) = self.channels.providers.iter().find(|p| *p == selected).cloned() else { return editor };
        let third_party = uses_qq_number(&provider);
        let satori = provider == "llbot";
        let (id, secret) = if third_party {
            let (hint, address, token) = if satori {
                ("请自行部署 Satori v1 服务。仅支持当前已适配的账号。第三方接入有账号受限风险。",
                    "Satori 根地址（HTTP 或 HTTPS）", "Satori Token（可留空）")
            } else {
                ("请自行部署 OneBot 11 正向 WebSocket 服务。第三方接入有账号受限风险。",
                    "正向 WebSocket 地址", "Access Token（可留空）")
            };
            let initialize = satori && !self.fields.contains_key("/channelEndpoint");
            editor = editor.child(tr(hint)).child(self.field("/channelEndpoint", tr(address), false, window, cx));
            if initialize && let Field::Line(state) = &self.fields["/channelEndpoint"] {
                state.update(cx, |input, cx| input.set_value("http://127.0.0.1:5600", window, cx));
            }
            (tr("机器人账号"), tr(token))
        } else { ("AppID", "AppSecret") };
        editor = editor.child(pair(self.field("/channelAppId", id, false, window, cx),
            self.field("/channelSecret", secret, false, window, cx)));
        if third_party {
            let mut modes = style::actions();
            for (index, (_, title)) in GROUP_MODES.into_iter().enumerate() {
                modes = modes.child(self.choice(("channel-mode", index), tr(title), self.channels.group_mode == index,
                    window, cx, move |p| p.channels.group_mode = index));
            }
            editor = editor.child(tr(if satori { "填 env 使用环境变量 ONEIRON_LLBOT_SECRET_加上机器人账号。" }
                else { "填 env 使用环境变量 ONEIRON_NAPCAT_SECRET_加上机器人账号。" }))
                .child(modes)
                .child(tr("群内自主回复会将全部群消息交给模型判断是否回复，即使未回复也可能产生额外费用。"))
                .child(tr("智能体可调用已授权工具。群回复全群可见。"));
        } else if provider == "qq" {
            editor = editor.child(tr("绑定后接收 QQ 后台允许的私聊和群 @，可调用工具并产生费用。群回复全群可见。"))
                .child(tr("密钥存入系统凭据库。填 env 使用环境变量 ONEIRON_QQ_SECRET_加上 AppID。"));
        }
        editor.child(style::actions().child(self.action("channel-bind", tr("绑定并连接"), window, cx, move |p,cx| {
            let mut args = json!({"botId":p.form["botId"], "provider":provider,
                "appId":p.fields["/channelAppId"].value(cx), "secret":p.fields["/channelSecret"].value(cx)});
            if third_party {
                args["endpoint"] = json!(p.fields["/channelEndpoint"].value(cx));
                args["groupMode"] = json!(GROUP_MODES[p.channels.group_mode].0);
            }
            p.send("channel.bind", args, cx);
        })))
    }
}
