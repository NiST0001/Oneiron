//! Per-agent tool, skill, plugin and MCP choices retain their catalog IDs.
use super::*;

const CODING: [&str; 8] = ["read", "grep", "find", "ls", "write", "edit", "bash", "powershell"];

fn toggle_id(list: &mut Value, id: &Value) {
    if let Some(index) = rows(list).iter().position(|v| v == id) {
        list.as_array_mut().unwrap().remove(index);
    } else if let Some(items) = list.as_array_mut() {
        items.push(id.clone());
    } else {
        *list = json!([id]);
    }
}

fn mcp_tool(item: &Value) -> bool {
    item["kind"] == "tool" && (item["origin"] == "mcp" || label(&item["id"]).starts_with("tool:mcp__"))
}

fn channel_tool(item: &Value) -> bool {
    matches!(label(&item["id"]), "tool:oneiron_channel_connection" | "tool:oneiron_channel_read"
        | "tool:oneiron_qq_manage" | "tool:oneiron_qq_chat" | "tool:oneiron_reply_image"
        | "tool:oneiron_block_sender" | "tool:oneiron_outreach")
}

fn mcp_groups(items: &[Value]) -> Vec<(Option<usize>, String, Vec<usize>)> {
    let mut groups: Vec<_> = items.iter().enumerate().filter(|(_, item)| item["kind"] == "mcp")
        .map(|(i, item)| (Some(i), format!("mcp__{}__", label(&item["label"]).replace('-', "_")), Vec::new()))
        .collect();
    let mut other = Vec::new();
    for (i, tool) in items.iter().enumerate().filter(|(_, item)| mcp_tool(item)) {
        let name = label(&tool["id"]).trim_start_matches("tool:");
        if let Some(group) = groups.iter_mut().filter(|g| name.starts_with(g.1.as_str())).max_by_key(|g| g.1.len()) {
            group.2.push(i);
        } else { other.push(i); }
    }
    if !other.is_empty() { groups.push((None, String::new(), other)); }
    groups
}

impl BotPanel {
    // Restore original ordering and missing keys when a selection returns to its saved set.
    fn edit_options(&mut self, key: &str, id: Option<&Value>) {
        let (form, saved) = if key == "disabledCapabilities" {
            (&mut self.form["settings"], &self.saved_profile["settings"])
        } else { (&mut self.form, &self.saved_profile) };
        if let Some(id) = id { toggle_id(&mut form[key], id); } else { form[key] = json!([]); }
        let current = rows(&form[key]);
        let original = rows(&saved[key]);
        if current.len() == original.len() && current.iter().all(|v| original.contains(v)) {
            if let Some(value) = saved.get(key) { form[key] = value.clone(); }
            else { form.as_object_mut().unwrap().remove(key); }
        }
    }

    fn capability(&self, index: usize, prefix: &str, window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        let item = &self.capabilities[index];
        let id = item["id"].clone();
        let selected = !rows(&self.form["settings"]["disabledCapabilities"]).contains(&id);
        let title = if id == "tool:oneiron_channel_connection" {
            "Agent Channel Control"
        } else if channel_tool(item) {
            label(&item["name"])
        } else {
            label(&item["label"])
        };
        let mut title = title.strip_prefix(prefix).unwrap_or(title).to_owned();
        if selected && item["enabled"] == false { title.push_str(crate::i18n::tr(" · 当前关闭")); }
        self.choice(("bot-cap", index), &title, selected, window, cx,
            move |p| p.edit_options("disabledCapabilities", Some(&id)))
    }

    fn mcp_controls(&self, card: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let groups = mcp_groups(&self.capabilities);
        if groups.is_empty() { return card; }
        let mut servers = style::actions();
        let mut details = Vec::new();
        for (server, prefix, tools) in groups {
            let mut pair = div().flex().items_center().gap_1();
            let (name, key) = if let Some(i) = server {
                pair = pair.child(self.capability(i, "", window, cx));
                let item = &self.capabilities[i];
                (label(&item["label"]), label(&item["id"]).to_owned())
            } else { (crate::i18n::tr("其他 MCP 工具"), "other-mcp".to_owned()) };
            if !tools.is_empty() {
                let fold = self.agent_folds.get(&key);
                let amount = fold.map_or(0., |f| f.amount);
                let open = fold.is_some_and(|f| f.open);
                let count = tools.len();
                let title = if server.is_some() { count.to_string() } else { format!("{name} {count}") };
                let target = key.clone();
                pair = pair.child(self.action(format!("bot-fold-{key}"), title, window, cx,
                    move |p, cx| p.toggle_fold(target.clone(), cx)).aria_expanded(open).gap_1().child(Self::fold_arrow(open))
                    .accessibility_label(format!("{name} · {} {count}", crate::i18n::tr("工具"))));
                if amount > 0. {
                    let buttons = style::actions().children(tools.into_iter().map(|i| self.capability(i, &prefix, window, cx)));
                    let group = div().w_full().flex().flex_col().gap_2().child(name.to_owned()).child(buttons);
                    details.push(gpui_base::MotionReveal::new(format!("bot-tools-{key}"), amount, group.into_any_element()));
                }
            }
            servers = servers.child(pair);
        }
        card.child(style::settings_row(crate::i18n::tr("MCP 服务"), "", self.palette).child(servers)).children(details)
    }

    pub(super) fn capability_card(&self, cognitive: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let mut card = style::settings_card(crate::i18n::tr("工具与能力"), "", palette, cx)
            .child(crate::i18n::tr("默认沿用全局设置。可单独关闭工具、MCP 和技能，保存后在会话空闲时应用。"));
        let coding = rows(&self.form["tools"]);
        let count = CODING.iter().filter(|&&key| coding.iter().any(|v| v == key)).count();
        let mut groups = style::actions().child(self.fold_button("bot-coding",
            &format!("{}  {count}/{}", crate::i18n::tr("编码工具"), CODING.len()), window, cx));
        let mut panels = Vec::new();
        if self.showing("bot-coding") {
            let tools = style::actions().children(CODING.map(|key| {
                self.choice(key, key, coding.iter().any(|v| v == key), window, cx,
                    move |p| p.edit_options("tools", Some(&json!(key))))
            }));
            panels.push(self.nested_reveal("bot-coding", tools));
        }
        if self.form["pluginIds"].is_array() {
            let disabled = rows(&self.form["settings"]["disabledCapabilities"]);
            for (kind, title) in [("tool", "工具"), ("skill", "技能")] {
                let indices: Vec<_> = self.capabilities.iter().enumerate().filter_map(|(i, item)| {
                    let name = label(&item["name"]);
                    let group = if item["kind"] == "subagent" { "tool" } else { label(&item["kind"]) };
                    if group != kind || mcp_tool(item) || (kind == "tool" && (CODING.contains(&name)
                        || matches!(name, "oneiron_wakeup" | "oneiron_sessions" | "oneiron_plugin_tool" | "oneiron_cognition_memory_search" | "oneiron_cognition_memory_request")
                        || (cognitive && name == "oneiron_subagents"))) { return None; }
                    Some(i)
                }).collect();
                if indices.is_empty() { continue; }
                let count = indices.iter().filter(|&&i| !disabled.contains(&self.capabilities[i]["id"])).count();
                groups = groups.child(self.fold_button(kind, &format!("{}  {count}/{}", crate::i18n::tr(title), indices.len()), window, cx));
                if self.showing(kind) {
                    let mut choices = style::actions();
                    let mut channels = Vec::new();
                    let key = "oneiron_channel";
                    for i in indices {
                        if channel_tool(&self.capabilities[i]) {
                            if channels.is_empty() {
                                choices = choices.child(self.fold_button(key, key, window, cx));
                            }
                            channels.push(i);
                        } else {
                            choices = choices.child(self.capability(i, "", window, cx));
                        }
                    }
                    let mut panel = div().flex().flex_col().gap_2().child(crate::i18n::tr(title)).child(choices);
                    if !channels.is_empty() && self.showing(key) {
                        let tools = style::actions().children(channels.into_iter().map(|i| self.capability(i, "", window, cx)));
                        panel = panel.child(self.nested_reveal(key, tools));
                    }
                    panels.push(self.nested_reveal(kind, panel));
                }
            }
            let selected = rows(&self.form["pluginIds"]);
            let count = self.plugins.iter().filter(|item| selected.contains(&item["id"])).count();
            groups = groups.child(self.fold_button("bot-extensions",
                &format!("{}  {count}/{}", crate::i18n::tr("Pi 插件"), self.plugins.len()), window, cx));
            if self.showing("bot-extensions") {
                let mut plugins = div().flex().flex_col().gap_2()
                    .child(if cognitive { crate::i18n::tr("工作代理执行任务时加载所选插件的本机代码。") }
                        else { crate::i18n::tr("从下一轮对话起，所选插件会执行本机代码。") });
                if self.plugins.is_empty() { plugins = plugins.child(crate::i18n::tr("暂无已启用的本机插件。")); }
                plugins = plugins.child(style::actions().children(self.plugins.iter().enumerate().map(|(i, item)| {
                    let id = item["id"].clone();
                    self.choice(("bot-plugin", i), label(&item["name"]), selected.contains(&id), window, cx,
                        move |p| p.edit_options("pluginIds", Some(&id)))
                })));
                panels.push(self.nested_reveal("bot-extensions", plugins));
            }
            groups = groups.child(self.choice("bot-inherit", crate::i18n::tr("恢复全局继承"),
                disabled.is_empty(), window, cx, |p| p.edit_options("disabledCapabilities", None)));
        } else {
            groups = groups.child(self.action("bot-plugins", crate::i18n::tr("配置能力与插件"), window, cx,
                |p,cx| p.send("plugins", json!({"botId":p.form["botId"]}),cx)));
        }
        card = card.child(groups).children(panels);
        self.mcp_controls(card, window, cx)
    }
}

#[test]
fn channel_group_only_collects_external_tools() {
    for name in ["channel_connection", "channel_read", "qq_manage", "qq_chat", "reply_image", "block_sender", "outreach"] {
        assert!(channel_tool(&json!({"id": format!("tool:oneiron_{name}")})));
    }
    for id in ["tool:oneiron_group", "tool:oneiron_wakeup", "skill:oneiron_qq_chat"] {
        assert!(!channel_tool(&json!({"id": id})));
    }
}

#[test]
fn mcp_tools_belong_to_one_server_and_keep_their_catalog_indices() {
    let items = json!([
        {"kind":"tool","id":"tool:read"},
        {"kind":"mcp","label":"a"},
        {"kind":"mcp","label":"a__b-c"},
        {"kind":"tool","id":"tool:mcp__a__b_c__list"},
        {"kind":"tool","origin":"mcp","id":"tool:custom"}
    ]);
    assert_eq!(mcp_groups(rows(&items)), vec![
        (Some(1), "mcp__a__".into(), vec![]),
        (Some(2), "mcp__a__b_c__".into(), vec![3]),
        (None, String::new(), vec![4]),
    ]);
}

#[test]
fn local_capabilities_use_source_ids_and_restore_inheritance() {
    let mut settings = json!({});
    let disabled = &mut settings["disabledCapabilities"];
    toggle_id(disabled, &json!("skill:a"));
    toggle_id(disabled, &json!("mcp:a"));
    toggle_id(disabled, &json!("skill:a"));
    assert_eq!(*disabled, json!(["mcp:a"]));
    toggle_id(disabled, &json!("mcp:a"));
    assert_eq!(*disabled, json!([]));

    let mut panel = BotPanel::new(Default::default(), false);
    panel.show(Page::Profile, json!({"tools":["bash","read"],"settings":{"mode":"cognition"}}));
    for (key, id) in [("tools", "bash"), ("disabledCapabilities", "mcp:a")] {
        panel.edit_options(key, Some(&json!(id)));
        assert!(panel.profile_changed());
        panel.edit_options(key, Some(&json!(id)));
        assert!(!panel.profile_changed());
    }
}
