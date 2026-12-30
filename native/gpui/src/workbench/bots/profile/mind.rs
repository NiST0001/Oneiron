//! Mind presets, stage models and long-term memory settings.
use super::*;

fn same_embedding(saved: &Value, item: &Value) -> bool {
    // A saved preset and the current catalog may describe the same revision differently.
    ["identifier", "port", "modelRevision"].iter().all(|&field| saved[field] == item[field])
}

fn memory_triggers(settings: &mut Value) -> (bool, bool) {
    let auto = settings["autoMemory"] != false;
    // Resolve the old single choice before either button changes it.
    if settings["modelMemory"].is_null() { settings["modelMemory"] = json!(!auto); }
    (auto, settings["modelMemory"] == true)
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
    pub(in super::super) fn init_mind(settings: &mut Value) {
        if !settings["mind"].is_object() { settings["mind"] = preset(0); }
        if !settings["persona"].is_string() { settings["persona"] = json!(""); }
        if !settings["userName"].is_string() { settings["userName"] = json!(""); }
        memory_triggers(settings);
    }

    pub(super) fn mind_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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

    pub(super) fn stage_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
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
        stages_panel.child(grid.child(stage_card(worker)))
    }

    pub(super) fn memory_card(&mut self, cognitive: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
fn embedding_selection_tracks_the_model_revision_across_catalog_formats() {
    let saved = json!({"identifier":"custom", "port":2345, "modelRevision":"a", "profile":"BAAI/bge-m3"});
    let mut item = json!({"identifier":"custom", "port":2345, "modelRevision":"a", "dimensions":1024});
    assert!(same_embedding(&saved, &item));
    item["modelRevision"] = json!("b");
    assert!(!same_embedding(&saved, &item));
}
