use super::*;
use crate::system::file_picker::{self, Mode, PickerOutcome, WindowPicker};
use gpui::EntityInputHandler;

fn same_embedding(saved: &Value, item: &Value) -> bool {
    // A saved preset and the current catalog may describe the same revision differently.
    ["identifier", "port", "modelRevision"].iter().all(|&field| saved[field] == item[field])
}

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

const ABILITIES: [(&str, &str); 12] = [
    ("memory", "长期记忆"), ("organize", "记忆整理"), ("strategy", "工作经验学习"),
    ("preference", "用户偏好学习"), ("personality", "人格系统"), ("growth", "性格养成"),
    ("mood", "情绪系统"), ("values", "价值观演化"), ("relationship", "关系发展"), ("people", "人物认知"), ("network", "社会关系网络"), ("awareness", "自我认知"),
];

fn preset(index: usize) -> Value {
    let mut mind = json!({});
    for (key, _) in ABILITIES {
        mind[key] = json!(index == 2 || matches!(key, "memory" | "organize" | "strategy" | "preference")
            || index == 1 && key == "personality");
    }
    mind
}

impl BotPanel {
    fn choice(&self, id: impl Into<ElementId>, title: &str, selected: bool, window: &mut Window, cx: &mut Context<Self>,
        change: impl Fn(&mut Self) + 'static) -> style::Projected<Button> {
        let label = if selected { format!("✓ {title}") } else { title.to_owned() };
        self.action(id, label, window, cx, move |p, _| change(p))
            .selected(selected).when(selected, |b| b.text_color(gpui::rgb(self.palette.selection_ink())))
    }

    fn toggle_reflection(&mut self) {
        let settings = &mut self.form["settings"];
        if settings["reflection"].is_string() {
            settings.as_object_mut().unwrap().remove("reflection");
        } else { settings["reflection"] = json!("quiet"); }
    }

    fn toggle_proactive(&mut self) {
        let settings = &mut self.form["settings"];
        settings["reflection"] = json!(if settings["reflection"] == "proactive" { "quiet" } else { "proactive" });
    }

    fn mind_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let settings = &mut self.form["settings"];
        if !settings["mind"].is_object() { settings["mind"] = preset(0); }
        if !settings["persona"].is_string() { settings["persona"] = json!(""); }
        if !settings["userName"].is_string() { settings["userName"] = json!(""); }
        let mind = settings["mind"].clone();
        let reflect = settings["reflection"].is_string();
        let proactive = settings["reflection"] == "proactive";
        let mut presets = style::actions();
        let mut custom = true;
        for (i, name) in [crate::i18n::tr("纯工具型"), crate::i18n::tr("固定人格型"), crate::i18n::tr("成长人格型")].into_iter().enumerate() {
            let selected = mind == preset(i);
            custom &= !selected;
            presets = presets.child(self.choice(("mind-preset", i), name, selected, window, cx,
                move |p| p.form["settings"]["mind"] = preset(i)));
        }
        if custom { presets = presets.child(crate::i18n::tr("自定义")); }
        let mut card = style::settings_card(crate::i18n::tr("心智能力"), crate::i18n::tr("预设只切换能力，空闲反思和主动发言单独设置。关闭后保留记录。"), self.palette, cx)
            .child(presets);
        let mut choices = style::actions();
        for (key, title) in ABILITIES {
            let title = crate::i18n::tr(title);
            let need = if key == "network" && mind["people"] != true {
                Some(crate::i18n::tr("需人物认知"))
            } else if matches!(key, "growth" | "values" | "awareness") && mind["personality"] != true {
                Some(crate::i18n::tr("需人格系统"))
            } else if key == "organize" && mind["memory"] != true { Some(crate::i18n::tr("需长期记忆")) } else { None };
            let on = mind[key] == true;
            choices = if let Some(reason) = need {
                choices.child(style::action(key, format!("{title} · {reason}"), false, self.wire.scope().epoch, self.palette, window, cx))
            } else {
                choices.child(self.choice(key, title, on, window, cx, move |p| p.form["settings"]["mind"][key] = json!(!on)))
            };
        }
        card = card.child(choices);
        if mind["personality"] == true {
            card = card.child(self.field("/settings/persona", crate::i18n::tr("初始人格 · 固定设定优先"), true, window, cx));
        }
        if mind["people"] == true {
            card = card.child(self.field("/settings/userName", crate::i18n::tr("我的称呼 · 留空时从自我介绍中识别"), false, window, cx));
            card = card.child(style::settings_hint(crate::i18n::tr("成功回复后按本轮对话更新人物档案。自定义决策输出时需在 JSON 中提供 contacts。"), self.palette));
        }
        let mut actions = style::actions();
        if mind["memory"] == true {
            actions = actions.child(self.choice("reflection", crate::i18n::tr("空闲反思"), reflect, window, cx, Self::toggle_reflection));
            if reflect {
                actions = actions.child(self.choice("proactive", crate::i18n::tr("允许主动发言"), proactive, window, cx, Self::toggle_proactive));
            }
        }
        card.child(actions).child(style::settings_hint(crate::i18n::tr("学习和整理需长期记忆、嵌入模型与空闲反思。反思会调用模型，可能产生费用。"), self.palette))
    }

    fn directory_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let enabled = self.ready() && cx.has_global::<WindowPicker>();
        let button = style::action("bot-directory", crate::i18n::tr("选择目录…"), enabled, self.wire.scope().epoch, self.palette, window, cx)
            .on_click(cx.listener(|panel, event, window, cx| {
                if !panel.ready() || !crate::controls::primary_activation(event) { return; }
                let Some(Field::Line(name)) = panel.fields.get("/name") else { return };
                let owner = name.entity_id();
                if panel.fields.values().any(|field| match field {
                    Field::Line(input) => input.update(cx, |s, cx| s.marked_text_range(window, cx).is_some()),
                    Field::Body(input) => input.update(cx, |s, cx| s.marked_text_range(window, cx).is_some()),
                }) { return; }
                panel.picker.retire();
                file_picker::choose(Mode::Directory, window, cx, move |panel, _, outcome, _, cx| {
                    panel.picked_directory(owner, outcome);
                    cx.notify();
                });
            }));
        let actions = style::actions().child(button).when(self.create_directory.is_some(), |row| {
            row.child(self.action("bot-default-directory", crate::i18n::tr("恢复默认"), window, cx, |panel, _| panel.create_directory = None))
        });
        let path = self.create_directory.as_ref().unwrap_or(&self.default_directory);
        style::settings_row(crate::i18n::tr("创建位置"), crate::i18n::tr("在所选目录下按智能体名称新建文件夹"), self.palette).child(actions)
            .child(div().w_full().min_w_0().text_color(gpui::rgb(self.palette.selection_ink())).child(path.clone()))
    }

    fn picked_directory(&mut self, owner: gpui::EntityId, outcome: PickerOutcome) {
        if !matches!(self.fields.get("/name"), Some(Field::Line(name)) if name.entity_id() == owner) { return; }
        match outcome {
            PickerOutcome::Selected(paths) => match file_picker::chosen_path(&paths) {
                Ok(path) => {
                    self.create_directory = (path != self.default_directory).then(|| path.to_owned());
                    self.error = None;
                }
                Err(message) => self.error = Some(message.into()),
            },
            PickerOutcome::Unknown(message) => self.error = Some(message),
            PickerOutcome::Cancelled => {}
        }
    }

    pub(super) fn profile(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let new = self.form["botId"].is_null();
        let cognitive = self.form["settings"]["mode"] == "cognition";
        let mut identity = style::settings_card(if new { crate::i18n::tr("新建智能体") } else { crate::i18n::tr("智能体配置") }, label(&self.form["cwd"]), palette, cx)
            .child(style::actions()
                .child(self.action("back-bot", crate::i18n::tr("返回"), window, cx, |p,_| p.show(Page::List, Value::Null)))
                .child(self.action("submit-bot", if new { crate::i18n::tr("创建") } else { crate::i18n::tr("保存") }, window, cx, Self::submit)));
        if new {
            let mut mode = style::actions();
            for (key, title) in [("direct", crate::i18n::tr("普通")), ("cognition", crate::i18n::tr("心智"))] {
                mode = mode.child(self.choice(key, title, self.form["settings"]["mode"] == key, window, cx,
                    move |p| p.form["settings"]["mode"] = json!(key)));
            }
            identity = identity.child(style::settings_row(crate::i18n::tr("模式"), crate::i18n::tr("创建后固定"), palette).child(mode));
        } else {
            identity = identity.child(div().text_color(gpui::rgb(palette.selection_ink()))
                .child(if cognitive { crate::i18n::tr("心智模式") } else { crate::i18n::tr("普通模式") }));
            let archived = self.form["status"] == "archived";
            let bot_id = label(&self.form["botId"]).to_owned();
            let confirming = self.delete_confirm.as_deref() == Some(bot_id.as_str());
            let mut actions = style::actions()
                .child(self.action("copy-bot", crate::i18n::tr("复制已保存配置"), window, cx, |p,cx|
                    p.send("copy", json!({"botId":p.form["botId"]}), cx)))
                .child(self.action("archive-bot", if archived { crate::i18n::tr("恢复") } else { crate::i18n::tr("归档") }, window, cx, move |p,cx|
                    p.send("archive", json!({"botId":p.form["botId"],"archived":!archived}), cx)));
            if !confirming {
                let target = bot_id.clone();
                actions = actions.child(self.action("delete-bot", crate::i18n::tr("删除智能体…"), window, cx,
                    move |p, _| p.delete_confirm = Some(target.clone())));
            }
            identity = identity.child(actions);
            if confirming {
                identity = identity.child(div().w_full().min_w_0().flex().flex_col().gap_2()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(gpui::rgb(palette.selection_ink()))
                        .child(crate::i18n::tr("删除智能体？")))
                    .child(style::settings_hint(crate::i18n::tr("将永久删除此智能体及其会话、文件、记忆和配置，无法撤销。"), palette))
                    .child(style::actions()
                        .child(self.action("delete-confirm", crate::i18n::tr("确认删除"), window, cx,
                            |p,cx| p.send("delete", json!({"botId":p.form["botId"]}), cx)))
                        .child(self.action("delete-cancel", crate::i18n::tr("取消"), window, cx,
                            |p,_| p.delete_confirm = None))));
            }
        }
        identity = identity.child(self.field("/name", crate::i18n::tr("名称"), false, window, cx))
            .when(new, |card| card.child(self.directory_row(window, cx)))
            .child(self.field("/description", crate::i18n::tr("简介"), false, window, cx))
            .child(self.pick("/model", crate::i18n::tr("主模型"), true, window, cx))
            .child(self.pick("/settings/mainThinkingLevel", crate::i18n::tr("思考等级"), false, window, cx))
            .child(self.field("/settings/contextTurns", crate::i18n::tr("近期对话轮数（一问一答为一轮）"), false, window, cx))
            .child(self.field("/settings/contextTokens", crate::i18n::tr("近期消息 Token 预算"), false, window, cx))
            .child(self.field("/instructions", crate::i18n::tr("指令"), true, window, cx))
            .child(self.field("/rule", "RULE.md", true, window, cx));
        if !cognitive {
            let auto = self.form["autoSoul"] == true;
            identity = identity.child(self.field("/soul", "SOUL.md", true, window, cx))
                .child(style::actions().child(self.choice("auto-soul", crate::i18n::tr("自动提炼 SOUL"), auto, window, cx,
                    move |p| p.form["autoSoul"] = json!(!auto))))
                .child(crate::i18n::tr("启用后，从通用记忆中提炼沟通风格并更新 SOUL.md。每天（UTC）最多调用一次 openai-codex / gpt-6-luna · max，可能产生费用。"));
        }
        let mut tools = style::actions();
        for key in CODING {
            let selected = rows(&self.form["tools"]).iter().any(|item| item == key);
            tools = tools.child(self.choice(key, key, selected, window, cx, move |p| {
                toggle_id(&mut p.form["tools"], &json!(key));
            }));
        }
        let mut body = style::settings_page(palette).child(identity.child(style::settings_row(crate::i18n::tr("编码工具"), "", palette).child(tools)));
        if !new {
            let linked = rows(&self.form["projects"]);
            let mut projects = style::settings_card(crate::i18n::tr("外部代码项目"), crate::i18n::tr("保存后将所选路径提供给智能体。对话仍使用原文件空间，权限沿用项目设置。"), palette, cx)
                .child(style::actions().child(self.action("bot-projects", crate::i18n::tr("选择项目与工作树"), window, cx,
                    |p,cx| p.send("projects", json!({}), cx))));
            for (i, cwd) in linked.iter().enumerate() {
                projects = projects.child(style::settings_row(label(cwd), "", palette).child(
                    self.action(("unlink-project",i), crate::i18n::tr("移除关联"), window, cx, move |p,_| {
                        p.form["projects"].as_array_mut().unwrap().remove(i);
                    })));
            }
            for (i, item) in self.projects.iter().enumerate() {
                let cwd = item["cwd"].clone();
                if cwd == self.form["cwd"] || linked.contains(&cwd) { continue; }
                projects = projects.child(style::settings_row(label(&item["title"]), label(&cwd), palette).child(
                    self.action(("link-project",i), crate::i18n::tr("关联"), window, cx, move |p,_| {
                        p.form["projects"].as_array_mut().unwrap().push(cwd.clone());
                    })));
            }
            body = body.child(projects);
        }
        {
            let mut card = style::settings_card(crate::i18n::tr("工具与能力"), "", palette, cx)
                .child(crate::i18n::tr("勾选表示沿用全局设置，取消勾选可单独关闭。保存后在会话空闲时应用。"));
            if self.form["pluginIds"].is_array() {
                let disabled = &self.form["settings"]["disabledCapabilities"];
                card = card.child(style::actions().child(self.choice("bot-inherit", crate::i18n::tr("恢复全局继承"),
                    rows(disabled).is_empty(), window, cx, |p| p.form["settings"]["disabledCapabilities"] = json!([]))));
                for (kind, title) in [("tool", "工具"), ("mcp", "MCP 服务"), ("skill", "技能")] {
                    let mut choices = style::actions();
                    let mut count = 0;
                    for (i, item) in self.capabilities.iter().enumerate() {
                        let name = label(&item["name"]);
                        let group = if item["kind"] == "subagent" { "tool" } else { label(&item["kind"]) };
                        if group != kind || (kind == "tool" && (CODING.contains(&name)
                            || matches!(name, "oneiron_sessions" | "oneiron_plugin_tool" | "oneiron_cognition_memory_search" | "oneiron_cognition_memory_request")
                            || (cognitive && name == "oneiron_subagents"))) { continue; }
                        let id = item["id"].clone();
                        let selected = !rows(disabled).contains(&id);
                        let mut title = label(&item["label"]).to_owned();
                        if !selected { title.push_str(crate::i18n::tr(" · 已单独关闭")); }
                        else if item["enabled"] == false { title.push_str(crate::i18n::tr(" · 当前关闭")); }
                        choices = choices.child(self.choice(("bot-cap", i), &title, selected,
                            window, cx, move |p| toggle_id(&mut p.form["settings"]["disabledCapabilities"], &id)));
                        count += 1;
                    }
                    if count > 0 { card = card.child(style::settings_row(crate::i18n::tr(title), "", palette).child(choices)); }
                }
            } else {
                card = card.child(style::actions().child(self.action("bot-plugins", crate::i18n::tr("配置能力与插件"), window, cx,
                    |p,cx| p.send("plugins", json!({"botId":p.form["botId"]}),cx))));
            }
            body = body.child(card);
        }
        if self.form["pluginIds"].is_array() {
            let mut plugins = style::settings_card(crate::i18n::tr("Pi 插件"), if cognitive { crate::i18n::tr("工作代理执行任务时加载所选插件的本机代码。") }
                else { crate::i18n::tr("从下一轮对话起，所选插件会执行本机代码。") }, palette, cx);
            {
                let mut choices = style::actions();
                for (i, item) in self.plugins.iter().enumerate() {
                    let id = item["id"].clone();
                    let selected = rows(&self.form["pluginIds"]).contains(&id);
                    choices = choices.child(self.choice(("bot-plugin",i), label(&item["name"]), selected, window, cx, move |p| {
                        toggle_id(&mut p.form["pluginIds"], &id);
                    }));
                }
                plugins = plugins.child(choices);
                if self.plugins.is_empty() { plugins = plugins.child(crate::i18n::tr("暂无已启用的本机插件。")); }
            }
            body = body.child(plugins);
        }
        if cognitive {
            let custom = self.form["settings"]["customStages"]["enabled"] == true;
            let stages = self.choice("custom", if custom { crate::i18n::tr("自定义阶段 · 已启用") } else { crate::i18n::tr("自定义阶段 · 已关闭") },
                custom, window, cx, move |p| p.form["settings"]["customStages"]["enabled"] = json!(!custom));
            body = body.child(self.mind_controls(window, cx))
                .child(style::settings_card(crate::i18n::tr("心智阶段"), crate::i18n::tr("理解、决策和行动分别调用模型。"), palette, cx)
                    .child(style::actions().child(stages))
                    .child(self.field("/settings/stageMaxTurns", crate::i18n::tr("阶段轮次上限（0 为不限）"), false, window, cx)));
            macro_rules! stage {
                ($role:literal, $title:expr) => {{
                    let mut card = style::settings_card($title, "", palette, cx)
                        .child(self.pick(concat!("/settings/models/", $role), crate::i18n::tr("模型"), true, window, cx))
                        .child(self.pick(concat!("/settings/thinkingLevels/", $role), crate::i18n::tr("思考"), false, window, cx));
                    if custom {
                        card = card.child(self.field(concat!("/settings/customStages/stages/", $role, "/prompt"), crate::i18n::tr("提示词"), true, window, cx))
                            .child(self.field(concat!("/settings/customStages/stages/", $role, "/outputSchema"), crate::i18n::tr("输出格式"), true, window, cx));
                    }
                    body = body.child(card);
                }};
            }
            stage!("understanding", crate::i18n::tr("理解"));
            stage!("decision", crate::i18n::tr("决策"));
            stage!("action", crate::i18n::tr("行动"));
            let auto = self.form["settings"]["workerProfile"]["mode"] == "auto";
            let mut worker = style::settings_card(crate::i18n::tr("工作代理"), "", palette, cx).child(self.choice("worker",
                if auto { crate::i18n::tr("自动选模") } else { crate::i18n::tr("固定模型") }, true, window, cx,
                move |p| p.form["settings"]["workerProfile"] = json!({"mode":if auto {"fixed"} else {"auto"}, "model":null, "thinkingLevel":null})));
            if !auto {
                worker = worker.child(self.pick("/settings/workerProfile/model", crate::i18n::tr("模型"), true, window, cx))
                    .child(self.pick("/settings/workerProfile/thinkingLevel", crate::i18n::tr("思考"), false, window, cx));
            }
            worker = worker.child(self.field("/settings/workerMaxTurns", crate::i18n::tr("工作代理轮次上限（0 为不限）"), false, window, cx));
            body = body.child(worker);
        }
        let mut memory = style::settings_card(crate::i18n::tr("长期记忆"), if cognitive { "pgvector" }
            else { crate::i18n::tr("Hindsight dev4 支持 1024 和 4096 维。配置记忆提炼模型和嵌入模型后，按近期对话轮数批量提炼，超出 Token 预算时提前提炼移出的内容，可能产生费用。") }, palette, cx)
            .child(self.pick(embeddings::SOURCE, crate::i18n::tr("嵌入来源"), true, window, cx));
        if self.form["embeddingProvider"].is_string() {
            memory = memory.child(self.provider_fields(window, cx));
        } else {
            memory = memory.child(div().w_full().flex().items_end().gap_2()
                .child(div().flex_1().min_w_0().child(self.field("/port", crate::i18n::tr("LM Studio 嵌入服务端口"), false, window, cx)))
                .child(self.refresh_button(true, window, cx)));
            if let Some(model) = self.form["embedding"]["identifier"].as_str() {
                memory = memory.child(style::settings_row(crate::i18n::tr("嵌入模型"), "", palette)
                    .child(div().text_color(gpui::rgb(palette.selection_ink())).child(model.to_owned())));
            }
            for (index, item) in self.models.embeddings.iter().enumerate() {
                let name = label(&item["identifier"]);
                let title = item["dimensions"].as_u64().map_or_else(|| name.to_owned(), |n| crate::tr_format!("{name} · {n} 维", "{name} · {n} dimensions"));
                let selection = item.clone();
                memory = memory.child(style::actions().child(self.choice(("embedding", index), &title,
                    same_embedding(&self.form["embedding"], item), window, cx, move |p| p.form["embedding"] = selection.clone())));
            }
        }
        memory = memory.child(self.pick("/settings/memoryProfile/model", if cognitive { crate::i18n::tr("记忆模型") } else { crate::i18n::tr("记忆提炼模型") }, true, window, cx))
            .child(self.pick("/settings/memoryProfile/thinkingLevel", crate::i18n::tr("思考"), false, window, cx));
        if cognitive {
            let auto = self.form["settings"]["autoMemory"] != false;
            memory = memory.child(style::actions()
                .child(self.choice("auto-memory", crate::i18n::tr("按轮数自动提炼"), auto, window, cx,
                    |p| p.form["settings"]["autoMemory"] = json!(true)))
                .child(self.choice("model-memory", crate::i18n::tr("模型自主决定"), !auto, window, cx,
                    |p| p.form["settings"]["autoMemory"] = json!(false))))
                .child(crate::i18n::tr("配置嵌入模型后，自动模式按近期对话轮数批量提炼，超出 Token 预算时提前提炼移出的内容。模型自主决定时由行动代理按需发起。可能产生模型和嵌入费用。"));
        } else {
            let daily = self.form["maintenance"]["enabled"] == true;
            if self.form["settings"]["memoryProfile"]["model"].is_object() {
                memory = memory.child(style::actions().child(self.action("clear-collection", crate::i18n::tr("清除记忆提炼模型"), window, cx, |p,_| {
                    p.form["settings"]["memoryProfile"]["model"] = Value::Null;
                })));
            }
            memory = memory.child(style::actions().child(self.choice("daily", crate::i18n::tr("每日补收历史"), daily, window, cx,
                move |p| p.form["maintenance"]["enabled"] = json!(!daily))));
            if daily {
                memory = memory.child(self.field("/maintenance/localTime", crate::i18n::tr("每日时间（本机 HH:MM）"), false, window, cx))
                    .child(crate::i18n::tr("配置记忆提炼模型和嵌入模型后，空闲时逐条补收历史，直至完成或暂停。历史较长时可能产生较多模型费用。"));
            }
        }
        body.child(memory).child(style::actions()
            .child(self.action("cancel-bot", crate::i18n::tr("返回"), window, cx, |p,_| p.show(Page::List, Value::Null)))
            .child(self.action("save-bot", if new { crate::i18n::tr("创建") } else { crate::i18n::tr("保存") }, window, cx, Self::submit)))
    }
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
}

#[test]
fn embedding_selection_tracks_the_model_revision_across_catalog_formats() {
    let saved = json!({"identifier":"custom", "port":2345, "modelRevision":"a", "profile":"BAAI/bge-m3"});
    let mut item = json!({"identifier":"custom", "port":2345, "modelRevision":"a", "dimensions":1024});
    assert!(same_embedding(&saved, &item));
    item["modelRevision"] = json!("b");
    assert!(!same_embedding(&saved, &item));
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn creation_directory_belongs_to_the_original_form_and_only_the_create_request() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let draft = json!({"name":"旅伴", "settings":{"mode":"direct","contextTurns":12,"contextTokens":48000}});
        let panel = cx.new(|_| {
            let mut panel = BotPanel::new(Default::default(), false);
            panel.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
            panel.show(Page::Profile, draft.clone());
            panel
        });
        let window = cx.open_window(Default::default(), |window, cx|
            cx.new(|cx| gpui_base::Root::new(panel.clone(), window, cx))).unwrap();
        gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        let Field::Line(name) = &panel.read(cx).fields["/name"] else { unreachable!() };
        let owner = name.entity_id();
        let sent = Rc::new(Cell::new(None));
        let sink = sent.clone();
        let sub = cx.subscribe(&panel, move |_, req: &BusinessRequest, _| sink.set(Some(req.params.clone())));
        cx.to_async().spawn(async move |cx| {
            let _sub = sub;
            let path = "/资料/智能体 空间";
            let selected = || PickerOutcome::Selected(vec![path.into()]);
            cx.update(|cx| panel.update(cx, |p, cx| {
                p.picked_directory(owner, selected());
                p.picked_directory(owner, PickerOutcome::Cancelled);
                assert_eq!(p.create_directory.as_deref(), Some(path));
                p.submit(cx);
            }));
            let request = sent.take().unwrap();
            assert_eq!(request["operation"], "create");
            assert_eq!(request["args"]["directory"], path);
            assert_eq!(request["args"]["draft"]["name"], "旅伴");
            assert_eq!(request["args"]["draft"]["settings"]["contextTurns"], 12);
            assert_eq!(request["args"]["draft"]["settings"]["contextTokens"], 48000);
            assert!(request["args"]["draft"].get("directory").is_none());
            cx.update(|cx| panel.update(cx, |p, _| {
                p.show(Page::Profile, draft);
                p.picked_directory(owner, selected());
                assert!(p.create_directory.is_none());
            }));
            cx.update(|cx| cx.quit());
        }).detach();
    });
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn reflection_and_proactive_save_independently() {
    gpui_platform::headless().run(|cx| {
        let panel = cx.new(|_| {
            let mut panel = BotPanel::new(Rc::new(Cell::new(0)), false);
            panel.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
            panel.show(Page::Profile, json!({"botId":"bot", "settings":{"mode":"cognition"}}));
            panel
        });
        let sent = Rc::new(Cell::new(None));
        let sink = sent.clone();
        let sub = cx.subscribe(&panel, move |_, req: &BusinessRequest, _| sink.set(Some(req.clone())));
        cx.to_async().spawn(async move |cx| {
            let _sub = sub;
            for mode in [None, Some("quiet"), Some("proactive"), None] {
                cx.update(|cx| panel.update(cx, |p, cx| {
                    p.submit(cx);
                }));
                let req = sent.take().unwrap();
                assert_eq!(req.params["operation"], "save");
                let settings = &req.params["args"]["draft"]["settings"];
                assert_eq!(settings["mode"], "cognition");
                assert_eq!(settings.get("reflection").cloned(), mode.map(|name| json!(name)));
                cx.update(|cx| panel.update(cx, |p, _| {
                    p.wire.rejected(req.ticket);
                    if mode == Some("quiet") { p.toggle_proactive(); } else { p.toggle_reflection(); }
                }));
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn confirmed_delete_announces_the_removed_bot_and_returns_to_the_list() {
    use oneiron_native_dev::agent_wire::AgentMethod;
    use std::cell::RefCell;
    gpui_platform::headless().run(|cx| {
        let tickets = Rc::new(Cell::new(0));
        let panel = cx.new(|_| BotPanel::new(tickets.clone(), false));
        let deleted = Rc::new(RefCell::new(Vec::new()));
        let deleted_sink = deleted.clone();
        let deleted_sub = cx.subscribe(&panel, move |_, event: &BotDeleted, _| deleted_sink.borrow_mut().push(event.id.clone()));
        let sent = Rc::new(RefCell::new(Vec::new()));
        let sent_sink = sent.clone();
        let request_sub = cx.subscribe(&panel, move |_, request: &BusinessRequest, _| sent_sink.borrow_mut().push(request.clone()));
        cx.to_async().spawn(async move |cx| {
            let _subs = (deleted_sub, request_sub);
            cx.update(|cx| panel.update(cx, |p, cx| {
                p.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
                p.bots = Rc::from([json!({"botId":"a","name":"A","status":"active"})]);
                p.show(Page::Profile, json!({"botId":"a","name":"A","status":"active","settings":{"mode":"direct"}}));
                assert_eq!(tickets.get(), 0);
                p.delete_confirm = Some("a".into());
                p.send("delete", json!({"botId":"a"}), cx);
            }));
            let request = sent.borrow_mut().pop().unwrap();
            assert_eq!(request.params["operation"], "delete");
            assert_eq!(request.params["args"], json!({"botId":"a"}));
            cx.update(|cx| panel.update(cx, |p, cx| {
                p.receive(&Response { connection_epoch: 1, ticket: request.ticket, id: request.ticket,
                    method: AgentMethod::BusinessRequest, result: Ok(json!({"payload":{"items":[]}})) }, cx);
                assert!(p.page == Page::List && p.bots.is_empty());
            }));
            assert_eq!(deleted.borrow().as_slice(), ["a".to_owned()].as_slice());
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
