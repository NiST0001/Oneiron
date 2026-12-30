use super::*;
use binding::GROUP_MODES;

const TARGET: &str = "/channelGroup/room";
type NumberFields = [(&'static str, &'static str); 3];
const SECTIONS: [(&str, &str, NumberFields); 2] = [
    ("channel-reading", "回看范围", [
        ("/channelGroup/limit", "最近消息（条）"),
        ("/channelGroup/minutes", "回看时长（分钟）"),
        ("/channelGroup/tokens", "群消息 Token 预算"),
    ]),
    ("channel-wait", "群聊阅读等待", [
        ("/channelGroup/mergeSeconds", "普通消息最低阅读等待（秒，0 无下限）"),
        ("/channelGroup/mentionSeconds", "@ 消息最低阅读等待（秒，0 无下限）"),
        ("/channelGroup/cooldownSeconds", "自主参与冷却（秒，仅非 @ 消息）"),
    ]),
];

pub(super) fn settings_key(row: &Value) -> String {
    format!("settings-{}-{}", label(&row["provider"]), label(&row["appId"]))
}

fn qq_permissions(state: &Value) -> String {
    if state["joined"] == false { return tr("机器人已退出该群").to_owned(); }
    let scope = match label(&state["scope"]) {
        "only_mention" => "仅接收 @",
        "mention_and_context" => "@ 及上下文",
        "all" => "全部群消息",
        _ => "接收范围未知",
    };
    let proactive = match state["proactive"].as_bool() {
        Some(true) => "允许主动发言",
        Some(false) => "主动发言已关闭",
        None => "主动发言权限未知",
    };
    format!("{} · {}", tr(scope), tr(proactive))
}

fn effective(row: &Value, room: &str) -> Value {
    let mut settings = row["settings"].clone();
    if let Some(overrides) = row["rooms"][room].as_object() {
        for (k, v) in overrides { settings[k] = v.clone(); }
    }
    settings
}

impl BotPanel {
    pub(super) fn toggle_channel_settings(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.channels.settings_key != key {
            let old = std::mem::replace(&mut self.channels.settings_key, key.into());
            if self.agent_folds.get(&old).is_some_and(|f| f.open) { self.toggle_fold(old, cx); }
            self.select_channel_room(Some(String::new()));
        }
        self.toggle_fold(key.into(), cx);
    }

    fn select_channel_room(&mut self, room: Option<String>) {
        self.picker.retire();
        for (key, _, _) in SECTIONS { self.agent_folds.remove(key); }
        self.reload_channel_room(room);
    }

    fn reload_channel_room(&mut self, room: Option<String>) {
        self.fields.retain(|path, _| !path.starts_with("/channelGroup/"));
        self.channels.settings = self.channels.rows.iter().find(|row| settings_key(row) == self.channels.settings_key)
            .map(|row| effective(row, room.as_deref().unwrap_or_default())).unwrap_or_default();
        self.channels.room = room;
    }

    pub(in crate::bots) fn refresh_channel_settings(&mut self, args: &Value, cx: &mut Context<Self>) {
        let key = settings_key(args);
        if self.channels.settings_key != key { return; }
        if self.channels.rows.iter().any(|row| settings_key(row) == key && row["state"] != "detached") {
            self.reload_channel_room(self.channels.room.clone());
        } else {
            self.channels.settings_key.clear();
            if self.agent_folds.get(&key).is_some_and(|f| f.open) { self.toggle_fold(key, cx); }
        }
    }

    pub(super) fn channel_modes(&self, provider: &str, bind: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let selected = if bind { GROUP_MODES[self.channels.group_mode].0 } else { label(&self.channels.settings["mode"]) };
        let mut modes = style::actions();
        for (index, (mode, title)) in GROUP_MODES.into_iter().enumerate() {
            let id = if bind { "channel-bind-mode" } else { "channel-settings-mode" };
            modes = modes.child(self.choice((id, index), tr(title), selected == mode, window, cx, move |p| {
                if bind { p.channels.group_mode = index; } else { p.channels.settings["mode"] = json!(mode); }
            }));
        }
        div().flex().flex_col().gap_1()
            .child(style::settings_row(tr("群消息模式"), "", self.palette).child(modes))
            .when(selected == "auto", |d| d.child(style::settings_hint(tr("自主参与时，模型判断是否回复也可能产生费用。"), self.palette)))
            .when(provider == "qq", |d| d.child(style::settings_hint(tr("全量阅读需在手机 QQ 群内将机器人接收范围设为全部消息。主动发言需单独授权。"), self.palette)))
    }

    fn channel_room_picker(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let row = &self.channels.rows[i];
        let mut choices = vec![PickerChoice { label: tr("账号默认").into(), value: Some(String::new()) },
            PickerChoice { label: tr("手动输入群 ID").into(), value: None }];
        let mut ids = std::collections::BTreeSet::new();
        for id in rows(&row["groupIds"]).iter().filter_map(Value::as_str)
            .chain(row["rooms"].as_object().into_iter().flat_map(|m| m.keys().map(String::as_str)))
            .chain(self.channels.room.as_deref()) {
            if !id.is_empty() && ids.insert(id) {
                choices.push(PickerChoice { label: peer_label(row, "group", id), value: Some(id.to_owned()) });
            }
        }
        let title = choices.iter().find(|c| c.value == self.channels.room).unwrap().label.clone();
        let enabled = self.ready();
        let focus = self.focus.entry(TARGET).or_insert_with(|| cx.focus_handle());
        self.picker.render_with_selection(PickerView { kind: TARGET, id: TARGET, title, choices: choices.into(),
            enabled, focus, palette: self.palette, group: |_| None }, Some(tr("搜索群号或备注")), Some(Some(&self.channels.room)),
            |p: &mut Self| p.ready().then_some(&mut p.picker), |_| {}, move |p, value, cx| {
                if p.channels.room != value { p.select_channel_room(value); } else { p.picker.retire(); }
                cx.notify();
            }, window, cx)
    }

    pub(super) fn channel_settings(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let picker = self.channel_room_picker(i, window, cx);
        let row = &self.channels.rows[i];
        let scope = match self.channels.room.as_deref() {
            None | Some("") => "",
            Some(room) if row["rooms"][room].is_object() => tr("已单独设置"),
            Some(_) => tr("沿用账号默认"),
        };
        let mut panel = div().w_full().min_w_0().flex().flex_col().gap_2()
            .child(style::settings_row(tr("设置范围"), scope, self.palette).child(picker));
        let Some(room) = self.channels.room.as_deref() else {
            let title = if uses_numeric_account(label(&row["provider"])) { "群号" } else { "群 OpenID" };
            return panel.child(self.field(TARGET, tr(title), false, window, cx))
                .child(style::actions().child(self.action("channel-edit-room", tr("编辑此群"), window, cx, |p,cx| {
                    let id = p.fields[TARGET].value(cx);
                    if id.trim().is_empty() { p.error = Some(tr("请填写群号或群 OpenID").into()); return; }
                    p.select_channel_room(Some(id.trim().into()));
                })));
        };
        let mut args = self.channel_args(row);
        args["room"] = json!(room);
        let account = room.is_empty();
        if !account && row["provider"] == "qq" {
            let state = &row["qqGroups"][room];
            let refresh = args.clone();
            let status = style::settings_row(tr("QQ 群权限（最近确认）"), &qq_permissions(state), self.palette)
                .when(row["state"] == "online", |d| d.child(self.action("qq-group-state", tr("刷新群权限"), window, cx,
                    move |p,cx| p.send("channel.groupState", refresh.clone(), cx))));
            panel = panel.child(status);
        }
        panel = panel.child(self.channel_modes(label(&row["provider"]), false, window, cx));
        let mut toggles = style::actions();
        for (key, title) in [("images", "读取图片"), ("audio", "读取语音"), ("proactiveRead", "允许主动查阅群消息")] {
            let on = self.channels.settings[key] == true;
            toggles = toggles.child(self.choice(format!("channel-{key}"), tr(title), on, window, cx,
                move |p| p.channels.settings[key] = json!(!on)));
        }
        let mut sections = style::actions();
        for (key, title, _) in SECTIONS {
            sections = sections.child(self.fold_button(key, tr(title), window, cx));
        }
        panel = panel.child(style::actions().justify_between().child(toggles).child(sections));
        for (key, _, fields) in SECTIONS {
            if self.showing(key) {
                let [left, right, last] = fields.map(|(path, title)| self.field(path, tr(title), false, window, cx));
                let body = div().flex().flex_col().gap_2().child(pair(left, right)).child(last);
                panel = panel.child(self.reveal(key, body, window, cx));
            }
        }
        let reset = if account { "恢复默认" } else { "恢复继承" };
        let save = args.clone();
        args["settings"] = Value::Null;
        panel.child(style::actions().justify_end().pt_2()
            .child(self.action("channel-save-settings", tr(if account { "保存账号默认" } else { "保存本群设置" }), window, cx,
                move |p,cx| p.save_channel_settings(save.clone(), cx)))
            .child(self.action("channel-reset-settings", tr(reset), window, cx, move |p,cx| p.send("channel.settings", args.clone(), cx))))
    }

    fn save_channel_settings(&mut self, mut args: Value, cx: &mut Context<Self>) {
        let mut settings = self.channels.settings.clone();
        for (section, _, fields) in SECTIONS {
            for (path, _) in fields {
                let Some(field) = self.fields.get(path) else { continue };
                let key = path.trim_start_matches("/channelGroup/");
                let value = field.value(cx);
                let Some(n) = value.trim().parse::<u64>().ok().filter(|n| *n > 0 || key.ends_with("Seconds")) else {
                    if !self.agent_folds.get(section).is_some_and(|f| f.open) { self.toggle_fold(section.into(), cx); }
                    self.error = Some(tr("群消息设置请填写非负整数。条数、分钟和 Token 预算须大于 0。").into());
                    return;
                };
                settings[key] = json!(n);
            }
        }
        args["settings"] = settings;
        self.send("channel.settings", args, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_rooms_and_saving_with_unopened_fields_uses_the_selected_room() {
        gpui_platform::headless().run(|cx| {
            let panel = cx.new(|_| BotPanel::new(Default::default(), false));
            panel.update(cx, |p, cx| {
                p.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
                let row = json!({"provider":"qq", "appId":"1", "settings":{"limit":100,"mergeSeconds":5,
                    "mentionSeconds":2,"cooldownSeconds":30},
                    "rooms":{"a":{"limit":5},"b":{"mergeSeconds":0,"mentionSeconds":0}}});
                p.channels.settings_key = settings_key(&row);
                p.channels.rows.push(row);
                p.select_channel_room(Some("a".into()));
                p.channels.settings["limit"] = json!(7);
                p.select_channel_room(Some("b".into()));
                p.channels.settings["mode"] = json!("read");
                let args = json!({"provider":"qq", "appId":"1", "room":"b"});
                p.save_channel_settings(args.clone(), cx);
                assert_eq!(p.wire.pending_args("channel.settings").unwrap()["settings"],
                    json!({"limit":100,"mergeSeconds":0,"mode":"read","mentionSeconds":0,"cooldownSeconds":30}));
                p.channels.rows[0]["rooms"] = json!({});
                p.refresh_channel_settings(&args, cx);
                assert_eq!(p.channels.room.as_deref(), Some("b"));
                assert_eq!(p.channels.settings, p.channels.rows[0]["settings"]);
            });
            cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
        });
    }

    #[test]
    fn official_group_permissions_distinguish_unknown_from_disabled() {
        let known = json!({"scope":"all","proactive":false});
        assert_ne!(qq_permissions(&known), qq_permissions(&json!({"scope":"all"})));
        assert_ne!(qq_permissions(&known), qq_permissions(&json!({"scope":"only_mention","proactive":false})));
        assert_eq!(qq_permissions(&json!({"joined":false})), tr("机器人已退出该群"));
    }

    #[test]
    fn group_editor_inherits_missing_values_and_keeps_explicit_zero_and_false() {
        let row = json!({"settings":{"mode":"mention","limit":100,"images":true,"mergeSeconds":3},
            "rooms":{"a":{"mode":"read","images":false,"mergeSeconds":0}}});
        assert_eq!(effective(&row, "a"), json!({"mode":"read","limit":100,"images":false,"mergeSeconds":0}));
        assert_eq!(effective(&row, "b"), row["settings"]);
        assert_eq!(effective(&row, ""), row["settings"]);
    }
}
