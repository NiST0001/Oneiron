use super::*;
#[path = "profile/channels.rs"]
pub(super) mod channels;
#[path = "profile/capabilities.rs"]
mod capabilities;
#[path = "profile/mind.rs"]
mod mind;
#[path = "profile/autonomy.rs"]
mod autonomy;
#[cfg(all(test, target_os = "linux"))]
#[path = "profile/tests.rs"]
mod tests;

use crate::system::file_picker::{self, Mode, PickerOutcome, WindowPicker};
use gpui::EntityInputHandler;

pub(super) const ACTION_INSET: f32 = 16.;
pub(super) const ACTION_HEIGHT: f32 = 52.;
const ADVANCED: &[&str] = &["bot-mind", "bot-stages", "bot-wake", "bot-memory", "bot-tools", "bot-project-links"];

fn pair(left: Div, right: Div) -> Div {
    div().w_full().flex().flex_wrap().gap(px(16.))
        .children([left, right].map(|item| item.min_w_0().flex_basis(px(340.)).flex_grow(1.)))
}

impl BotPanel {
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
            let card = self.capability_card(cognitive, window, cx);
            body = body.child(self.nested_reveal("bot-tools", card));
        }
        if cognitive && self.showing("bot-mind") {
            let mind = self.mind_controls(window, cx);
            body = body.child(self.reveal("bot-mind", mind));
        }
        if cognitive && self.showing("bot-stages") {
            let stages = self.stage_controls(window, cx);
            body = body.child(self.reveal("bot-stages", stages));
        }
        if self.showing("bot-memory") {
            let memory = self.memory_card(cognitive, window, cx);
            body = body.child(self.reveal("bot-memory", memory));
        }
        body.pb(px(ACTION_INSET + ACTION_HEIGHT + 12.))
    }
}
