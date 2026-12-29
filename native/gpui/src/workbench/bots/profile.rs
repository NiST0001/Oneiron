use super::*;
#[path = "profile/channels.rs"]
pub(super) mod channels;
use crate::system::file_picker::{self, Mode, PickerOutcome, WindowPicker};
use gpui::EntityInputHandler;

pub(super) const ACTION_INSET: f32 = 16.;
pub(super) const ACTION_HEIGHT: f32 = 52.;
const ADVANCED: &[&str] = &["bot-mind", "bot-stages", "bot-wake", "bot-memory", "bot-tools", "bot-project-links"];

fn same_embedding(saved: &Value, item: &Value) -> bool {
    // A saved preset and the current catalog may describe the same revision differently.
    ["identifier", "port", "modelRevision"].iter().all(|&field| saved[field] == item[field])
}

const CODING: [&str; 8] = ["read", "grep", "find", "ls", "write", "edit", "bash", "powershell"];

fn memory_triggers(settings: &mut Value) -> (bool, bool) {
    let auto = settings["autoMemory"] != false;
    // Resolve the old single choice before either button changes it.
    if settings["modelMemory"].is_null() { settings["modelMemory"] = json!(!auto); }
    (auto, settings["modelMemory"] == true)
}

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

fn pair(left: Div, right: Div) -> Div {
    div().w_full().flex().flex_wrap().gap(px(16.))
        .children([left, right].map(|item| item.min_w_0().flex_basis(px(340.)).flex_grow(1.)))
}

fn preset(index: usize) -> Value {
    let mut mind = json!({});
    for (key, _) in ABILITIES {
        mind[key] = json!(index == 2 || matches!(key, "memory" | "organize" | "strategy" | "preference")
            || index == 1 && key == "personality");
    }
    mind
}

impl BotPanel {
    pub(super) fn init_mind(settings: &mut Value) {
        if !settings["mind"].is_object() { settings["mind"] = preset(0); }
        if !settings["persona"].is_string() { settings["persona"] = json!(""); }
        if !settings["userName"].is_string() { settings["userName"] = json!(""); }
        memory_triggers(settings);
    }

    pub(super) fn choice(&self, id: impl Into<ElementId>, title: &str, selected: bool, window: &mut Window, cx: &mut Context<Self>,
        change: impl Fn(&mut Self) + 'static) -> style::Projected<Button> {
        self.action(id, title.to_owned(), window, cx, move |p, _| change(p))
            .when(selected && self.palette == NativePalette::Contrast, |b| b.underline())
            .selected(selected).when(selected, |b| b.text_color(gpui::rgb(self.palette.selection_ink())))
    }

    pub(super) fn fold_button(&self, key: &str, title: &str, window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        let open = self.agent_folds.get(key).is_some_and(|f| f.open);
        let key = key.to_owned();
        self.action(key.clone(), title.to_owned(), window, cx, move |p, cx| {
            if !open && ADVANCED.contains(&key.as_str()) {
                for &other in ADVANCED {
                    if p.agent_folds.get(other).is_some_and(|f| f.open) { p.toggle_fold(other.into(), cx); }
                }
            }
            p.toggle_fold(key.clone(), cx);
        }).aria_expanded(open).gap_1().child(Self::fold_arrow(open))
    }

    fn reveal(&self, key: &str, content: Div) -> impl IntoElement + use<> {
        gpui_base::MotionReveal::new(format!("profile-{key}"), self.agent_folds[key].amount, content.into_any_element())
    }

    // Once open, let nested forms participate in the scroll layout at their current height.
    pub(super) fn nested_reveal(&self, key: &str, content: Div) -> gpui::AnyElement {
        if self.agent_folds[key].amount == 1. {
            content.w_full().flex_shrink_0().into_any_element()
        } else {
            self.reveal(key, content).into_any_element()
        }
    }

    pub(super) fn showing(&self, key: &str) -> bool {
        self.agent_folds.get(key).is_some_and(|f| f.amount > 0.)
    }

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

    fn wake_edit(&mut self, edit: Value) {
        for path in ["/wakeup/edit/seconds", "/wakeup/edit/intent"] {
            self.fields.remove(path);
            self.edited_fields.remove(path);
        }
        if edit.is_null() {
            self.form["wakeup"].as_object_mut().unwrap().remove("edit");
        } else {
            self.form["wakeup"]["edit"] = edit;
        }
    }

    fn wake_card(&mut self, cognitive: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use crate::i18n::tr;
        let enabled = self.form["wakeup"]["enabled"] == true;
        let mut card = style::settings_card(tr("自发思维"), "", self.palette, cx);
        let settings = &self.form["settings"];
        let memory = cognitive && settings["mind"]["memory"] == true;
        let reflect = memory && settings["reflection"].is_string();
        if memory {
            let proactive = settings["reflection"] == "proactive";
            let mut actions = style::actions().child(self.choice("thought-master", tr("启用自发思维"), reflect || enabled, window, cx, Self::toggle_thoughts));
            if reflect || enabled {
                actions = actions.child(self.choice("reflection", tr("随机回忆与联想"), reflect, window, cx, Self::toggle_reflection));
            }
            if reflect {
                actions = actions.child(self.choice("proactive", tr("允许主动发言"), proactive, window, cx, Self::toggle_proactive));
            }
            card = card.child(actions);
            if reflect {
                card = card.child(self.fold_button("thought-options", tr("自发思维设置"), window, cx));
                if self.showing("thought-options") {
                    let options = div().flex().flex_col().gap_2()
                        .child(pair(
                            self.field("/settings/reflectionSeedCount", tr("每次抽取的起点记忆条数"), false, window, cx),
                            self.field("/settings/reflectionFanout", tr("联想广度"), false, window, cx)))
                        .child(pair(
                            self.field("/settings/thoughts/randomness", tr("随机程度（0–100）"), false, window, cx),
                            self.field("/settings/thoughts/depth", tr("联想深度"), false, window, cx)))
                        .child(style::settings_hint(tr("联想广度决定每个起点每层最多想起几条记忆，深度决定最多联想几层。任一项为 0 时只回忆起点。"), self.palette))
                        .child(pair(
                            self.field("/settings/thoughts/moodSwing", tr("情绪波动（0–100）"), false, window, cx),
                            self.field("/settings/thoughts/initiative", tr("主动性（0–100）"), false, window, cx)))
                        .child(style::settings_hint(tr("主动性影响发言和安排活动的机会。允许主动发言且已开启自主活动时，念头可转为唤醒计划。"), self.palette));
                    card = card.child(self.nested_reveal("thought-options", options));
                }
            }
        }
        if !memory || reflect || enabled {
            card = card.child(style::actions().child(self.choice("wake-enable", tr("允许自主活动"), enabled, window, cx,
                move |p| p.form["wakeup"]["enabled"] = json!(!enabled))))
                .child(style::settings_hint(tr("可自行唤醒、调用已授权工具、发送私聊和群消息，可能持续产生费用。开启时若无计划，约 1 分钟后唤醒一次，之后按计划执行。"), self.palette));
        }
        if enabled {
            if let Some(at) = self.form["wakeup"]["next"]["at"].as_f64() {
                card = card.child(style::settings_row(tr("下次唤醒"), &oneiron_native_dev::conversation_time::absolute(at), self.palette));
            }
            card = card.child(pair(
                self.field("/wakeup/quietStart", tr("免打扰开始（HH:MM，可留空）"), false, window, cx),
                self.field("/wakeup/quietEnd", tr("免打扰结束（HH:MM，可留空）"), false, window, cx)));
        }
        let edit = &self.form["wakeup"]["edit"];
        if edit.is_null() && enabled && self.form["botId"].is_string() {
            card = card.child(style::actions().child(self.action("wake-add", tr("添加唤醒计划"), window, cx,
                |p, _| p.wake_edit(json!({"operation":"schedule","seconds":"","intent":""})))));
        }
        for (i, plan) in rows(&self.form["wakeup"]["plans"]).iter().enumerate() {
            let at = oneiron_native_dev::conversation_time::absolute(plan["at"].as_f64().unwrap_or_default());
            let mut row = style::settings_row(&at, "", self.palette).child(div().w_full().min_w_0().child(label(&plan["intent"]).to_owned()));
            if plan["interrupted"] == true {
                row = row.child(tr("上次执行未确认完成，请核对结果后重新安排或取消。"));
            }
            if edit.is_null() {
                let update = json!({"operation":"update","id":plan["id"],"intent":plan["intent"],"seconds":"","resume":plan["interrupted"] == true});
                let cancel = json!({"operation":"cancel","id":plan["id"]});
                row = row.child(style::actions()
                    .child(self.action(("wake-update", i), tr("修改"), window, cx, move |p,_| p.wake_edit(update.clone())))
                    .child(self.action(("wake-cancel", i), tr("取消计划"), window, cx, move |p,_| p.wake_edit(cancel.clone()))));
            } else if edit["id"] == plan["id"] && edit["operation"] == "cancel" {
                row = row.child(tr("保存后取消此计划"));
            }
            card = card.child(row);
        }
        if edit.is_object() {
            if edit["operation"] != "cancel" {
                let title = if edit["operation"] == "update" && edit["resume"] != true { tr("延后秒数（从保存起算，留空保留原时间）") } else { tr("多少秒后唤醒") };
                card = card.child(self.field("/wakeup/edit/seconds", title, false, window, cx))
                    .child(self.field("/wakeup/edit/intent", tr("唤醒意图"), true, window, cx));
            }
            card = card.child(style::actions().child(self.action("wake-reset", tr("放弃计划修改"), window, cx,
                |p,_| p.wake_edit(Value::Null))));
        }
        card
    }

    fn toggle_thoughts(&mut self) {
        if self.form["wakeup"]["enabled"] == true || self.form["settings"]["reflection"].is_string() {
            self.form["wakeup"]["enabled"] = json!(false);
            if self.form["settings"]["reflection"].is_string() { self.toggle_reflection(); }
        } else {
            self.toggle_reflection();
        }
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
        let mind = self.form["settings"]["mind"].clone();
        let mut presets = style::actions();
        let mut custom = true;
        for (i, name) in [crate::i18n::tr("纯工具型"), crate::i18n::tr("固定人格型"), crate::i18n::tr("成长人格型")].into_iter().enumerate() {
            let selected = mind == preset(i);
            custom &= !selected;
            presets = presets.child(self.choice(("mind-preset", i), name, selected, window, cx,
                move |p| p.form["settings"]["mind"] = preset(i)));
        }
        if custom { presets = presets.child(crate::i18n::tr("自定义")); }
        let mut card = style::settings_card(crate::i18n::tr("心智能力"), crate::i18n::tr("预设只切换能力，自发思维和主动发言单独设置。关闭后保留记录。"), self.palette, cx)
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
            card = card.child(style::settings_hint(crate::i18n::tr("成功回复后按本轮对话更新人物档案。自定义思考阶段输出时需在 JSON 中提供 contacts。"), self.palette));
        }
        card.child(style::settings_hint(crate::i18n::tr("学习和整理需长期记忆、嵌入模型与自发思维。自发思维会调用模型，可能产生费用。"), self.palette))
    }

    pub(super) fn file_button(&self, id: &'static str, title: &'static str, mode: Mode,
        window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        let enabled = self.ready() && !self.avatar.loading && cx.has_global::<WindowPicker>();
        style::action(id, title, enabled, self.wire.scope().epoch, self.palette, window, cx)
            .on_click(cx.listener(move |panel, event, window, cx| {
                if !panel.ready() || !crate::controls::primary_activation(event) { return; }
                let Some(Field::Line(name)) = panel.fields.get("/name") else { return };
                let owner = name.entity_id();
                if panel.fields.values().any(|field| match field {
                    Field::Line(input) => input.update(cx, |s, cx| s.marked_text_range(window, cx).is_some()),
                    Field::Body(input) => input.update(cx, |s, cx| s.marked_text_range(window, cx).is_some()),
                }) { return; }
                panel.picker.retire();
                file_picker::choose(mode, window, cx, move |panel, _, outcome, _, cx| {
                    if !matches!(panel.fields.get("/name"), Some(Field::Line(name)) if name.entity_id() == owner) { return; }
                    if mode == Mode::File { panel.pick_avatar(owner, outcome, cx); }
                    else { panel.picked_directory(owner, outcome); }
                    cx.notify();
                });
            }))
    }

    fn directory_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let button = self.file_button("bot-directory", crate::i18n::tr("选择目录…"), Mode::Directory, window, cx);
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

    fn conversation_model_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let pending = self.form["conversationModel"].is_null();
        let action = &self.form["settings"]["models"]["action"];
        let default = if action.is_object() { action } else { &self.form["model"] };
        let model = if pending { default } else { &self.form["conversationModel"] };
        let title = if pending { crate::i18n::tr("保存后跟随默认模型") } else { crate::i18n::tr("私聊模型覆盖") };
        style::settings_row(title, "", self.palette)
            .child(div().min_w_0().text_color(gpui::rgb(self.palette.selection_ink())).child(models::model_name(model)))
            .child(self.action("bot-model-reset", if pending { crate::i18n::tr("撤销") } else { crate::i18n::tr("恢复默认") },
                window, cx, move |p, _| {
                    p.form["conversationModel"] = if pending { p.saved_profile["conversationModel"].clone() } else { Value::Null };
                }))
    }

    pub(super) fn profile(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        self.advance_folds(window, cx);
        let new = self.form["botId"].is_null();
        let cognitive = self.form["settings"]["mode"] == "cognition";
        let name = if new { crate::i18n::tr("新建智能体") } else { label(&self.form["name"]) };
        let mut header = style::settings_header(name, label(&self.form["cwd"]), palette);
        if !new {
            header = header.child(style::actions()
                .child(div().text_color(gpui::rgb(palette.selection_ink()))
                    .child(if cognitive { crate::i18n::tr("心智模式") } else { crate::i18n::tr("普通模式") }))
                .child(self.fold_button("bot-manage", crate::i18n::tr("管理"), window, cx)));
        }
        let mut identity = style::settings_surface(palette, cx)
            .child(div().w_full().flex().flex_wrap().items_center().gap_4()
                .child(self.avatar_view(cx))
                .child(div().min_w_0().flex_basis(px(260.)).flex_grow(1.).flex().flex_col().gap_1()
                    .child(header).child(self.avatar_actions(window, cx))));
        if new {
            let mut mode = style::actions();
            for (key, title) in [("direct", crate::i18n::tr("普通")), ("cognition", crate::i18n::tr("心智"))] {
                mode = mode.child(self.choice(key, title, self.form["settings"]["mode"] == key, window, cx,
                    move |p| {
                        p.form["settings"]["mode"] = json!(key);
                        if key == "cognition" { Self::init_mind(&mut p.form["settings"]); }
                    }));
            }
            identity = identity.child(style::settings_row(crate::i18n::tr("模式"), crate::i18n::tr("创建后固定"), palette).child(mode));
        } else if self.showing("bot-manage") {
            let archived = self.form["status"] == "archived";
            let management = style::actions()
                .child(self.action("copy-bot", crate::i18n::tr("复制已保存配置"), window, cx, |p,cx|
                    p.send("copy", json!({"botId":p.form["botId"]}), cx)))
                .child(self.action("archive-bot", if archived { crate::i18n::tr("恢复") } else { crate::i18n::tr("归档") }, window, cx, move |p,cx|
                    p.send("archive", json!({"botId":p.form["botId"],"archived":!archived}), cx)));
            identity = identity.child(self.reveal("bot-manage", management));
        }
        identity = identity.child(pair(
                self.field("/name", crate::i18n::tr("名称"), false, window, cx),
                self.field("/description", crate::i18n::tr("简介"), false, window, cx)))
            .when(new, |card| card.child(self.directory_row(window, cx)))
            .child(pair(
                self.pick("/model", crate::i18n::tr("默认模型"), true, window, cx),
                self.pick("/settings/mainThinkingLevel", crate::i18n::tr("思考等级"), false, window, cx)))
            .when(self.saved_profile["conversationModel"].is_object(), |card| card.child(self.conversation_model_row(window, cx)));
        let mut documents = style::actions().child(self.fold_button("bot-context", crate::i18n::tr("近期对话"), window, cx));
        let mut editors = Vec::new();
        if self.showing("bot-context") {
            let context = div().flex().flex_col().gap_2().child(pair(
                self.field("/settings/contextTurns", crate::i18n::tr("近期对话轮数（一问一答为一轮）"), false, window, cx),
                self.field("/settings/contextTokens", crate::i18n::tr("近期消息 Token 预算"), false, window, cx)));
            let independent = self.form["settings"]["qqIndependentContext"] == true;
            let context = context.child(style::actions().child(self.choice("qq-independent-context",
                crate::i18n::tr("外部渠道独立上下文"), independent, window, cx,
                move |p| p.form["settings"]["qqIndependentContext"] = json!(!independent))))
                .child(style::settings_hint(crate::i18n::tr(if independent {
                    "外部渠道按账号和聊天分别保留近期对话，同群成员共用前文。"
                } else {
                    "外部渠道与本智能体的私聊和内部群聊共享近期对话，群回复可能提到私聊内容。"
                }), self.palette));
            editors.push(self.reveal("bot-context", context));
        }
        for (path, title) in [("/instructions", crate::i18n::tr("指令")), ("/rule", "RULE.md"), ("/soul", "SOUL.md")] {
            if cognitive && path == "/soul" { continue; }
            documents = documents.child(self.fold_button(path, title, window, cx));
            if self.showing(path) {
                let mut editor = self.field(path, title, true, window, cx);
                if path == "/soul" {
                    let auto = self.form["autoSoul"] == true;
                    editor = editor.child(style::actions().child(self.choice("auto-soul", crate::i18n::tr("自动提炼 SOUL"), auto, window, cx,
                        move |p| p.form["autoSoul"] = json!(!auto))))
                        .child(style::settings_hint(crate::i18n::tr("启用后，从通用记忆中提炼沟通风格并更新 SOUL.md。每天（UTC）最多调用一次 openai-codex / gpt-6-luna · max，可能产生费用。"), palette));
                }
                editors.push(self.reveal(path, editor));
            }
        }
        identity = identity.child(documents).children(editors);
        let mut body = style::settings_page(palette).child(identity);
        if !new { body = body.child(self.channel_card(window, cx)); }
        let mut options = style::actions();
        if cognitive {
            for (key, title) in [("bot-mind", "心智能力"), ("bot-stages", "心智阶段")] {
                options = options.child(self.fold_button(key, crate::i18n::tr(title), window, cx));
            }
        }
        let wake = self.form["wakeup"]["enabled"] == true;
        let thought = cognitive && self.form["settings"]["mind"]["memory"] == true && self.form["settings"]["reflection"].is_string();
        let summary = match (wake, thought) {
            (true, true) => crate::i18n::tr("已开启"),
            (true, false) => crate::i18n::tr("自主唤醒"),
            (false, true) => crate::i18n::tr("随机回忆与联想"),
            _ => crate::i18n::tr("已关闭"),
        };
        options = options.child(self.fold_button("bot-wake", &format!("{} · {summary}", crate::i18n::tr("自发思维")), window, cx))
            .child(self.fold_button("bot-memory", crate::i18n::tr("长期记忆"), window, cx))
            .child(self.fold_button("bot-tools", crate::i18n::tr("工具与能力"), window, cx));
        if !new {
            let title = format!("{}  {}", crate::i18n::tr("外部代码项目"), rows(&self.form["projects"]).len());
            options = options.child(self.fold_button("bot-project-links", &title, window, cx));
        }
        body = body.child(style::settings_surface(palette, cx).child(options));
        if self.showing("bot-wake") {
            let wake = self.wake_card(cognitive, window, cx);
            body = body.child(self.nested_reveal("bot-wake", wake));
        }
        if !new && self.showing("bot-project-links") {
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
            body = body.child(self.reveal("bot-project-links", projects));
        }
        if self.showing("bot-tools") {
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
            body = body.child(self.nested_reveal("bot-tools", self.mcp_controls(card, window, cx)));
        }
        if cognitive && self.showing("bot-mind") {
            let mind = self.mind_controls(window, cx);
            body = body.child(self.reveal("bot-mind", mind));
        }
        if cognitive && self.showing("bot-stages") {
            let custom = self.form["settings"]["customStages"]["enabled"] == true;
            let stages = self.choice("custom", if custom { crate::i18n::tr("自定义阶段 · 已启用") } else { crate::i18n::tr("自定义阶段 · 已关闭") },
                custom, window, cx, move |p| p.form["settings"]["customStages"]["enabled"] = json!(!custom));
            let stages_panel = div().flex().flex_col().gap_3()
                .child(style::settings_card(crate::i18n::tr("心智阶段"), crate::i18n::tr("感知、思考和行动分别调用模型。"), palette, cx)
                    .child(style::actions().child(stages))
                    .child(pair(
                        self.field("/settings/stageMaxTurns", crate::i18n::tr("阶段轮次上限（0 为不限）"), false, window, cx),
                        self.field("/settings/workerMaxTurns", crate::i18n::tr("工作代理轮次上限（0 为不限）"), false, window, cx))));
            let mut grid = div().w_full().flex().flex_wrap().gap(px(16.));
            let stage_card = |card: Div| card.flex_basis(px(352.)).flex_grow(1.);
            macro_rules! stage {
                ($role:literal, $title:expr) => {{
                    let mut card = style::settings_card($title, "", palette, cx)
                        .child(self.pick(concat!("/settings/models/", $role), crate::i18n::tr("模型"), true, window, cx))
                        .child(self.pick(concat!("/settings/thinkingLevels/", $role), crate::i18n::tr("思考等级"), false, window, cx));
                    if custom {
                        card = card.child(self.field(concat!("/settings/customStages/stages/", $role, "/prompt"), crate::i18n::tr("提示词"), true, window, cx))
                            .child(self.field(concat!("/settings/customStages/stages/", $role, "/outputSchema"), crate::i18n::tr("输出格式"), true, window, cx));
                    }
                    grid = grid.child(stage_card(card));
                }};
            }
            stage!("understanding", crate::i18n::tr("感知"));
            stage!("decision", crate::i18n::tr("思考"));
            stage!("action", crate::i18n::tr("行动"));
            let auto = self.form["settings"]["workerProfile"]["mode"] == "auto";
            let mut worker = style::settings_surface(palette, cx).child(style::actions().justify_between()
                .child(div().text_size(px(22.)).font_weight(gpui::FontWeight::SEMIBOLD).child(crate::i18n::tr("工作代理")))
                .child(self.choice("worker",
                if auto { crate::i18n::tr("自动选模") } else { crate::i18n::tr("固定模型") }, true, window, cx,
                move |p| p.form["settings"]["workerProfile"] = json!({"mode":if auto {"fixed"} else {"auto"}, "model":null, "thinkingLevel":null}))));
            if !auto {
                worker = worker.child(self.pick("/settings/workerProfile/model", crate::i18n::tr("模型"), true, window, cx))
                    .child(self.pick("/settings/workerProfile/thinkingLevel", crate::i18n::tr("思考等级"), false, window, cx));
            }
            body = body.child(self.reveal("bot-stages", stages_panel.child(grid.child(stage_card(worker)))));
        }
        if self.showing("bot-memory") {
            let memory = self.memory_card(cognitive, window, cx);
            body = body.child(self.reveal("bot-memory", memory));
        }
        body.pb(px(ACTION_INSET + ACTION_HEIGHT + 12.))
    }

    fn memory_card(&mut self, cognitive: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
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
            let mut embeddings = style::actions();
            for (index, item) in self.models.embeddings.iter().enumerate() {
                let name = label(&item["identifier"]);
                let title = item["dimensions"].as_u64().map_or_else(|| name.to_owned(), |n| crate::tr_format!("{name} · {n} 维", "{name} · {n} dimensions"));
                let selection = item.clone();
                embeddings = embeddings.child(self.choice(("embedding", index), &title,
                    same_embedding(&self.form["embedding"], item), window, cx, move |p| p.form["embedding"] = selection.clone()));
            }
            if !self.models.embeddings.is_empty() { memory = memory.child(embeddings); }
        }
        memory = memory.child(style::settings_row(crate::i18n::tr("记忆提炼"), "", palette))
            .child(pair(
                self.pick("/settings/memoryProfile/model", crate::i18n::tr("模型"), true, window, cx),
                self.pick("/settings/memoryProfile/thinkingLevel", crate::i18n::tr("思考等级"), false, window, cx)));
        if cognitive {
            let (auto, model) = memory_triggers(&mut self.form["settings"]);
            memory = memory.child(style::actions()
                .child(self.choice("auto-memory", crate::i18n::tr("按轮数自动提炼"), auto, window, cx,
                    move |p| p.form["settings"]["autoMemory"] = json!(!auto)))
                .child(self.choice("model-memory", crate::i18n::tr("模型主动提炼"), model, window, cx,
                    move |p| p.form["settings"]["modelMemory"] = json!(!model))))
                .child(crate::i18n::tr("配置嵌入模型后，两项可同时开启。按轮数提炼时，超出 Token 预算的内容提前处理。行动代理可申请提炼本轮，已提炼的轮次会跳过。可能产生模型和嵌入费用。"));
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
        memory
    }
}

#[test]
fn memory_triggers_preserve_legacy_choices_and_toggle_independently() {
    for mut settings in [json!({}), json!({"autoMemory":true}), json!({"autoMemory":false})] {
        let auto = settings["autoMemory"] != false;
        assert_eq!(memory_triggers(&mut settings), (auto, !auto));
        settings["autoMemory"] = json!(!auto);
        assert_eq!(memory_triggers(&mut settings), (!auto, !auto));
        settings["modelMemory"] = json!(auto);
        assert_eq!(memory_triggers(&mut settings), (!auto, auto));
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
fn profile_actions_float_over_the_scroll_and_clear_the_last_card() {
    use crate::controls::content_glass::{self, Frame, SurfaceLevel, visible_bounds};
    use oneiron_raytrace_lab::glass_surface::GlassPose;
    struct Host(Entity<BotPanel>, Frame);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            content_glass::collect(div().w(px(580.)).h(px(380.)).child(self.0.clone()), self.1.clone(), true)
        }
    }

    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        content_glass::install(cx);
        let frame = Frame::default();
        let panel = cx.new(|_| {
            let mut p = BotPanel::new(Default::default(), false);
            p.show(Page::Profile, json!({"botId":"a","name":"旅伴","settings":{"mode":"direct"}}));
            p
        });
        let handle = cx.open_window_sync(Default::default(), |window, cx| {
            let host = cx.new(|_| Host(panel.clone(), frame.clone()));
            cx.new(|cx| gpui_base::Root::new(host, window, cx))
        }).unwrap();
        let scroll = panel.read(cx).scroll.clone();
        let actions = || {
            let f = frame.borrow();
            f.surfaces.iter().filter(|(_, level)| *level == SurfaceLevel::SidebarOverlay)
                .map(|(face, _)| {
                    assert!(f.poses.contains(&(*face, GlassPose::default().sidebar_overlay())));
                    visible_bounds(*face).unwrap()
                }).collect::<Vec<_>>()
        };
        let before = actions();
        assert_eq!(before.len(), 2);
        assert_eq!(scroll.bounds().size.height, px(380.));
        assert_eq!(before[1].bottom(), scroll.bounds().bottom() - px(ACTION_INSET));
        assert!(before.iter().all(|b| b.size.height == px(ACTION_HEIGHT) && b.size.width == px(144.)));
        assert_eq!(before[0].union(&before[1]).center().x, scroll.bounds().center().x);
        assert!(scroll.max_offset().y > px(0.));
        scroll.set_offset(-scroll.max_offset());
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        assert_eq!(actions(), before);
        let last = frame.borrow().surfaces.iter().filter(|(_, level)| *level == SurfaceLevel::Raised)
            .filter_map(|(face, _)| visible_bounds(*face)).map(|b| b.bottom()).max().unwrap();
        assert!(last < before[1].top());
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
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
        let window = cx.open_window_sync(Default::default(), |window, cx|
            cx.new(|cx| gpui_base::Root::new(panel.clone(), window, cx))).unwrap();
        gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        let Field::Line(name) = &panel.read(cx).fields["/name"] else { unreachable!() };
        let owner = name.entity_id();
        assert!(!panel.read(cx).profile_changed());
        assert!(!panel.read(cx).fields.contains_key("/instructions"));
        panel.update(cx, |p, _| {
            p.form["settings"]["contextTokens"] = json!(96000);
            assert!(p.profile_changed());
            p.form["settings"]["contextTokens"] = json!(48000);
            assert!(!p.profile_changed());
        });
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
                assert!(p.profile_changed());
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
fn profile_save_keeps_the_default_separate_from_the_conversation_choice() {
    gpui_platform::headless().run(|cx| {
        let panel = cx.new(|_| BotPanel::new(Default::default(), false));
        let sent = Rc::new(Cell::new(None));
        let sink = sent.clone();
        let sub = cx.subscribe(&panel, move |_, req: &BusinessRequest, _| sink.set(Some(req.clone())));
        cx.to_async().spawn(async move |cx| {
            let _sub = sub;
            let choice = json!({"provider":"chat","id":"same"});
            for reset in [false, true] {
                cx.update(|cx| panel.update(cx, |p, cx| {
                    p.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
                    p.show(Page::Profile, json!({"botId":"a","settings":{"mode":"direct"},
                        "model":{"provider":"default","id":"same"},"conversationModel":choice}));
                    if reset { p.form["conversationModel"] = Value::Null; }
                    assert_eq!(p.profile_changed(), reset);
                    p.submit(cx);
                }));
                let req = sent.take().unwrap();
                let args = &req.params["args"];
                assert_eq!(args["draft"]["model"]["provider"], "default");
                assert!(args["draft"].get("conversationModel").is_none());
                assert_eq!(args.get("resetConversationModel"), reset.then_some(&choice));
                cx.update(|cx| panel.update(cx, |p, _| { p.wire.rejected(req.ticket); }));
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn spontaneous_thought_and_proactive_save_independently() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| {
            let mut panel = BotPanel::new(Rc::new(Cell::new(0)), false);
            panel.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
            panel.show(Page::Profile, json!({"botId":"bot", "settings":{"mode":"cognition", "mind":{"memory":true}, "reflection":"quiet",
                "reflectionSeedCount":1, "reflectionFanout":3,
                "thoughts":{"randomness":65,"depth":3,"moodSwing":25,"initiative":50}}}));
            for key in ["bot-wake", "thought-options"] {
                panel.agent_folds.insert(key.into(), oneiron_ui::animation::Disclosure::new(true));
            }
            panel
        });
        let window = cx.open_window_sync(Default::default(), |window, cx|
            cx.new(|cx| gpui_base::Root::new(panel.clone(), window, cx))).unwrap();
        gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            panel.update(cx, |p,cx| {
                let Field::Line(input) = &p.fields["/settings/thoughts/initiative"] else { unreachable!() };
                input.update(cx, |input,cx| input.set_value("0", window, cx));
                p.form["wakeup"]["enabled"] = json!(true);
                p.toggle_thoughts();
                assert_eq!(p.form["wakeup"]["enabled"], false);
            });
        }).unwrap();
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
                assert_eq!(settings["thoughts"], json!({"randomness":65,"depth":3,"moodSwing":25,"initiative":0}));
                cx.update(|cx| panel.update(cx, |p, _| {
                    p.wire.rejected(req.ticket);
                    if mode == Some("quiet") { p.toggle_proactive(); } else { p.toggle_thoughts(); }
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
                p.delete_bot("a", cx);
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
