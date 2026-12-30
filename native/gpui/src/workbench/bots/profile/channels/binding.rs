use super::*;

pub(super) const GROUP_MODES: [(&str, &str); 5] = [
    ("mention", "群内仅回应 @"),
    ("read", "持续阅读，仅 @ 时回复"),
    ("auto", "自主参与"),
    ("silent", "静默观察"),
    ("off", "仅私聊"),
];

pub(super) fn provider_name(provider: &str) -> &str {
    match provider {
        "onebot11" => "OneBot 11",
        "onebot12" => "OneBot 12",
        "satori" => "Satori",
        "milky" => "Milky",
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
        let mut protocols = self.channels.binding_providers();
        let selected = self.channels.selected.as_deref().unwrap_or_else(|| if protocols.contains(&"qq") { "qq" } else { protocols[0] });
        if !protocols.contains(&selected) { protocols.push(selected); }
        let mut providers = style::actions();
        for (index, &provider) in protocols.iter().enumerate() {
            let title = if provider == "qq" { tr("QQ 官方机器人（推荐）") } else { provider_name(provider) };
            let active = provider == selected;
            let key = provider.to_owned();
            providers = providers.child(self.choice(("channel-provider", index), title, active, window, cx, move |p| {
                if !active {
                    p.reset_binding();
                    p.channels.selected = Some(key.clone());
                }
            }));
        }
        let mut editor = div().flex().flex_col().gap_2().child(providers);
        let provider = selected.to_owned();
        let third_party = uses_numeric_account(&provider);
        let (id, secret) = if third_party {
            let (hint, address, token, default_endpoint) = match provider.as_str() {
                "satori" => (tr("请自行部署 Satori v1 服务。仅支持当前已适配的账号。第三方接入有账号受限风险。").to_owned(),
                    "Satori 根地址（HTTP 或 HTTPS）", "Satori Token（可留空）", Some("http://127.0.0.1:5600")),
                "milky" => (tr("请自行部署 Milky 服务并登录账号。第三方接入有账号受限风险，协议变更可能中断收发。").to_owned(),
                    "Milky 根地址（HTTP 或 HTTPS）", "Milky Token（可留空）", Some("http://127.0.0.1:3000")),
                _ => {
                    let protocol = provider_name(&provider);
                    (crate::tr_format!("请自行部署 {protocol} 正向 WebSocket 服务（JSON）。请确认服务端版本与所选版本一致。第三方接入有账号受限风险。",
                        "Run your own {protocol} forward WebSocket server (JSON). Match the selected version to your server. Third-party access may lead to account restrictions."),
                        "正向 WebSocket 地址", "Access Token（可留空）", None)
                }
            };
            let initialize = default_endpoint.filter(|_| !self.fields.contains_key("/channelEndpoint"));
            editor = editor.child(hint).child(self.field("/channelEndpoint", tr(address), false, window, cx));
            if let Some(endpoint) = initialize && let Field::Line(state) = &self.fields["/channelEndpoint"] {
                state.update(cx, |input, cx| input.set_value(endpoint, window, cx));
            }
            let account_hint = match provider.as_str() {
                "milky" | "onebot11" => "当前模式无需填写机器人账号，绑定时自动识别已登录的 账号 ID。使用 env 时请填写 账号 ID。",
                _ => "单个在线账号无需填写，绑定时自动识别。多个账号在线或使用 env 时请填写机器人账号 ID。",
            };
            editor = editor.child(style::settings_hint(tr(account_hint), self.palette));
            (tr("机器人账号（可留空）"), tr(token))
        } else { ("AppID", "AppSecret") };
        editor = editor.child(pair(self.field("/channelAppId", id, false, window, cx),
            self.field("/channelSecret", secret, false, window, cx)));
        if third_party {
            editor = editor.child(tr(match provider.as_str() {
                "onebot11" => "填 env 使用环境变量 ONEIRON_ONEBOT11_SECRET_加上机器人账号。",
                "satori" => "填 env 使用环境变量 ONEIRON_SATORI_SECRET_加上机器人账号。",
                "milky" => "填 env 使用环境变量 ONEIRON_MILKY_SECRET_加上机器人账号。",
                _ => "填 env 使用环境变量 ONEIRON_ONEBOT12_SECRET_加上机器人账号。",
            }));
        } else if provider == "qq" {
            editor = editor.child(tr("密钥存入系统凭据库。填 env 使用环境变量 ONEIRON_QQ_SECRET_加上 AppID。"));
        }
        editor = editor.child(self.channel_modes(&provider, true, window, cx))
            .child(tr("智能体可调用已授权工具。群回复全群可见。"));
        editor.child(style::actions().child(self.action("channel-bind", tr("绑定并连接"), window, cx, move |p,cx| {
            let mut args = json!({"botId":p.form["botId"], "provider":provider,
                "appId":p.fields["/channelAppId"].value(cx).trim(), "secret":p.fields["/channelSecret"].value(cx)});
            if third_party {
                args["endpoint"] = json!(p.fields["/channelEndpoint"].value(cx));
            }
            args["groupMode"] = json!(GROUP_MODES[p.channels.group_mode].0);
            p.send("channel.bind", args, cx);
        })))
    }
}
