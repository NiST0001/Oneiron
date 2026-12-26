use super::*;
use gpui_base::MotionReveal;
use oneiron_ui::animation::Disclosure;
use oneiron_native_dev::conversation_time::{absolute, duration_label};
use std::time::{Duration, Instant};

fn state(agent: &Value, run: &Value) -> &'static str {
    if agent["closed"] == true { return crate::i18n::tr("已结束会话"); }
    match label(&run["status"]) {
        "running" => crate::i18n::tr("运行中"), "completed" => crate::i18n::tr("已完成"), "failed" => crate::i18n::tr("失败"),
        "aborted" => crate::i18n::tr("已中止"), "disconnected" => crate::i18n::tr("连接已断开，结果未知"),
        _ => crate::i18n::tr("本次连接暂无记录"),
    }
}

impl BotPanel {
    pub(crate) fn status_panel(tickets: Rc<Cell<u64>>) -> Self {
        Self { follow_page: Some(Page::Status), ..Self::new(tickets, false) }
    }

    pub(super) fn read_status(&mut self, cx: &mut Context<Self>) {
        self.status_read = Some(Instant::now());
        self.send("status", json!({"botId": self.selected["botId"], "page": self.form["page"]}), cx);
    }

    pub(crate) fn refresh_status(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.page == Page::Status && self.form["change"].is_null() && self.ready() && self.error.is_none()
            && self.status_read.is_some_and(|last| now.duration_since(last) >= Duration::from_secs(2)) {
            self.read_status(cx);
        }
    }

    pub(super) fn toggle_fold(&mut self, key: String, cx: &mut Context<Self>) {
        self.agent_folds.entry(key).or_insert_with(|| Disclosure::new(false))
            .toggle(cx.reduce_motion() || self.palette == NativePalette::Contrast);
        self.fold_frame = Some(cx.background_executor().now());
        cx.notify();
    }

    fn agent_card(&self, name: &str, agent: &Value, run: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let info = if run.is_object() { run } else { agent };
        let model = &info["model"];
        let status = state(agent, run);
        let key = agent["session"].as_str().or(agent["role"].as_str()).unwrap_or_else(|| label(&run["role"]));
        let fold = self.agent_folds.get(key);
        let open = fold.is_some_and(|f| f.open);
        let amount = fold.map_or(0., |f| f.amount);
        let id = ElementId::from(format!("bot-run-{}-{key}", label(&self.selected["botId"])));
        let target = key.to_owned();
        let enabled = self.enabled && self.wire.scope().active;
        let toggle = Button::new(id.clone()).w_full().min_w_0().h_auto().py_1().border_0().disabled(!enabled)
            .aria_expanded(open).accessibility_label(crate::tr_format!("{name}，{status}，运行详情", "{name}, {status}, run details"))
            .when(enabled, |b| b.cursor_pointer()).focus_visible(|s| s.underline())
            .child(div().w_full().flex().items_center().justify_between().flex_wrap().gap_2()
                .child(div().text_size(px(22.)).font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(gpui::rgb(palette.colors().text)).child(format!("{}  {name}", if open { "▾" } else { "›" })))
                .child(div().text_color(gpui::rgb(palette.selection_ink())).child(status)))
            .on_click(cx.listener(move |panel, event, _, cx| {
                if crate::controls::primary_activation(event) { panel.toggle_fold(target.clone(), cx); }
            }));
        let mut card = style::settings_surface(palette, cx)
            .child(style::panel_feedback(toggle, id, self.wire.scope().epoch, enabled, false, palette, window, cx));
        if model.is_object() {
            card = card.child(crate::tr_format!("{} / {} · 思考 {}", "{} / {} · Reasoning {}", label(&model["provider"]), label(&model["id"]),
                info["thinkingLevel"].as_str().unwrap_or(crate::i18n::tr("默认"))));
        }
        if let Some(start) = run["started"].as_f64() {
            let mut line = format!("{} · {}", if run["reflection"] == true { crate::i18n::tr("空闲反思") } else { crate::i18n::tr("开始") }, absolute(start));
            let end = if run["status"] == "running" { &self.facts["now"] } else { &run["ended"] };
            if let Some(end) = end.as_f64() { line.push_str(&crate::tr_format!(" · 耗时 {}", " · Elapsed {}", duration_label(end - start))); }
            if let Some(tokens) = run["tokens"].as_u64() { line.push_str(&format!(" · {tokens} Token")); }
            card = card.child(style::settings_hint(&line, palette));
        }
        if amount == 0. { return card; }
        let mut detail = div().w_full().min_w_0().flex().flex_col().gap_2();
        if let Some(session) = agent["session"].as_str() { detail = detail.child(crate::tr_format!("会话  {session}", "Chat {session}")); }
        if let Some(id) = run["runId"].as_str().or_else(|| agent["runId"].as_str()) { detail = detail.child(crate::tr_format!("运行  {id}", "Run {id}")); }
        if let Some(end) = run["ended"].as_f64() { detail = detail.child(crate::tr_format!("结束  {}", "End {}", absolute(end))); }
        let usage = &run["usage"];
        if usage.is_object() {
            detail = detail.child(crate::tr_format!("Token · 输入 {} · 输出 {} · 缓存读取 {} · 缓存写入 {}", "Tokens · Input {} · Output {} · Cache read {} · Cache write {}",
                usage["input"], usage["output"], usage["cacheRead"], usage["cacheWrite"]));
        }
        if let Some(task) = run["task"].as_str() { detail = detail.child(crate::tr_format!("任务：{task}", "Task: {task}")); }
        let tools = rows(&run["tools"]);
        if !tools.is_empty() {
            detail = detail.child(crate::tr_format!("工具调用 · {} 次", "Tool calls · {}", tools.len()));
            for tool in tools {
                detail = detail.child(format!("{}  {}", absolute(tool["at"].as_f64().unwrap_or_default()), label(&tool["label"])));
            }
        }
        for (field, title) in [("output", crate::i18n::tr("执行结果")), ("error", crate::i18n::tr("错误"))] {
            if let Some(text) = run[field].as_str().filter(|s| !s.is_empty()) {
                detail = detail.child(style::settings_hint(title, palette)).child(text.to_owned());
            }
        }
        let last = &self.facts["cognition"];
        if let (Some(at), Some(text)) = (last["time"].as_f64(), last[key].as_str())
            && matches!(key, "understanding" | "decision") {
            detail = detail.child(style::settings_hint(&crate::tr_format!("上次保存的对话 · {} · 召回 {} 条记忆", "Last saved chat · {} · {} memories recalled",
                absolute(at), rows(&last["recalled"]).len()), palette));
            if run["output"].as_str() != Some(text) { detail = detail.child(text.to_owned()); }
        } else if !run.is_object() {
            detail = detail.child(style::settings_hint(if key == "memory" {
                crate::i18n::tr("记忆代理按已选方式提炼，也可用 /compact 手动整理。")
            } else { crate::i18n::tr("本次连接尚未收到该代理的运行详情。") }, palette));
        }
        card.child(MotionReveal::new(format!("bot-run-body-{key}"), amount, detail.into_any_element()))
    }

    pub(super) fn advance_folds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let dt = self.fold_frame.take().map_or(0., |last| now.duration_since(last).as_secs_f64());
        for fold in self.agent_folds.values_mut() {
            fold.advance(dt, cx.reduce_motion() || self.palette == NativePalette::Contrast);
            if fold.moving() { self.fold_frame = Some(now); }
        }
        if self.fold_frame.is_some() { window.request_animation_frame(); }
    }

    pub(super) fn status(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.advance_folds(window, cx);
        if self.form["page"]["person"].is_string() { return self.people_page(window, cx); }
        if self.form["page"].is_object() { return self.personality_page(window, cx); }
        let (s, palette) = (&self.facts, self.palette);
        let mut body = style::settings_page(palette).child(style::settings_header(label(&self.selected["name"]), crate::i18n::tr("智能体状态"), palette)
            .child(self.action("refresh-status", crate::i18n::tr("刷新"), window, cx, Self::read_status)));
        let cognitive = s["cognitive"] == true;
        if cognitive {
            body = body.child(style::actions().child(self.action("mind-page", crate::i18n::tr("人格与成长"), window, cx,
                |p, cx| p.mind_page(0, "", cx)))
                .child(self.action("people-page", crate::i18n::tr("人物与关系"), window, cx, |p,cx| p.open_person("", cx))));
        }
        if cognitive && s["emotion"].is_object() {
            let mood = &s["emotion"];
            let mut card = style::settings_card(crate::i18n::tr("情绪与状态"), "", palette, cx)
                .child(div().text_size(px(24.)).text_color(gpui::rgb(palette.selection_ink()))
                    .child(mood["emotion"].as_str().unwrap_or(crate::i18n::tr("暂无情绪记录")).to_owned()));
            if let Some(value) = mood["state"].as_str() { card = card.child(value.to_owned()); }
            if let Some(at) = mood["updatedAt"].as_f64() { card = card.child(style::settings_hint(&absolute(at), palette)); }
            body = body.child(card);
        }
        for agent in rows(&s["agents"]) {
            let title = match label(&agent["role"]) {
                "wakeup" => crate::i18n::tr("自主唤醒"),
                "understanding" => crate::i18n::tr("感知代理"), "decision" => crate::i18n::tr("思考代理"), "memory" => crate::i18n::tr("记忆代理"),
                _ if cognitive => crate::i18n::tr("行动代理"), _ => crate::i18n::tr("主模型"),
            };
            body = body.child(self.agent_card(title, agent, &agent["run"], window, cx));
        }
        for (i, worker) in rows(&s["workers"]).iter().enumerate() {
            body = body.child(self.agent_card(&crate::tr_format!("工作代理 {}", "Worker {}", i + 1), worker, &worker["run"], window, cx));
        }
        for run in rows(&s["collection"]) {
            let title = if run["role"] == "daily" { crate::i18n::tr("每日补收") } else { crate::i18n::tr("记忆提炼") };
            body = body.child(self.agent_card(title, &Value::Null, run, window, cx));
        }

        let review = &s["reflection"];
        if review.is_object() {
            let mut card = style::settings_card(crate::i18n::tr("空闲反思"), "", palette, cx);
            for (key, name) in [("lastReviewAt", crate::i18n::tr("最近反思")), ("lastMessageAt", crate::i18n::tr("最近主动发言"))] {
                if let Some(at) = review[key].as_f64() { card = card.child(format!("{name}：{}", absolute(at))); }
            }
            body = body.child(card);
        }
        let daily = &s["daily"];
        if daily.is_object() {
            let progress = match label(&daily["state"]) {
                "running" => crate::i18n::tr("进行中"), "completed" => crate::i18n::tr("已完成"), "partial" => crate::i18n::tr("部分完成"), "failed" => crate::i18n::tr("失败"), _ => crate::i18n::tr("未知"),
            };
            body = body.child(style::settings_card(crate::i18n::tr("补收进度"), "", palette, cx)
                .child(crate::tr_format!("{progress} · 已处理 {} / {} 条 · {} 次操作", "{progress} · Processed {} / {} · {} operations", daily["nextEntry"], daily["total"], daily["operations"])));
        }
        let soul = &s["soul"];
        if soul.is_object() {
            let enabled = if soul["enabled"] == true { crate::i18n::tr("已开启") } else { crate::i18n::tr("已关闭") };
            let result = match label(&soul["state"]) {
                "ready" => crate::i18n::tr("已更新"), "running" => crate::i18n::tr("提炼中"), "failed" => crate::i18n::tr("失败"), _ => crate::i18n::tr("暂无记录"),
            };
            body = body.child(style::settings_card(crate::i18n::tr("SOUL 提炼"), "", palette, cx).child(format!("{enabled} · {result}")));
        }
        let error = &s["lastError"];
        if let Some(text) = error["text"].as_str() {
            let mut card = style::settings_card(crate::i18n::tr("最近错误"), "", palette, cx).child(text.to_owned());
            if let Some(at) = error["time"].as_f64() { card = card.child(style::settings_hint(&absolute(at), palette)); }
            body = body.child(card);
        }
        body
    }
}
