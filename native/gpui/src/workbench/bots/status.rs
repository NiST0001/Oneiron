use super::*;
use oneiron_ui::animation::Disclosure;
use oneiron_native_dev::conversation_time::{absolute, duration_label};
use std::time::{Duration, Instant};

pub(super) fn delivery_label(event: &Value) -> &'static str {
    crate::i18n::tr(match label(&event["state"]) {
        "ignored" => match label(&event["detail"]) {
            "pass" => "主动静默",
            "tools" => "工具已执行，无需正文",
            "empty" => "未发送：行动没有正文",
            "control" => "未发送：仅有控制标记",
            _ => "已忽略",
        },
        "running" | "busy" => "已生成，待投递",
        "sending" => "正在发送",
        "sent" if event["receipt"] == 1 => "渠道已回执",
        "more" => "等待继续",
        "failed" if event["hasAnswer"] == 1 => "部分发送成功",
        "failed" if event["detail"] == "agent" => "智能体执行失败",
        "failed" => "渠道发送失败",
        "blocked" => "已拉黑",
        "expired" => "回复时限已过",
        "interrupted" => "已中断",
        _ => "投递未确认",
    })
}

fn state(agent: &Value, run: &Value) -> &'static str {
    if agent["closed"] == true { return crate::i18n::tr("已结束会话"); }
    if run["channelTurn"].is_string() && run["status"] == "completed" {
        return delivery_label(&agent["delivery"]);
    }
    if run["status"] == "completed" && run["scheduled"].is_number() {
        match (run["resolution"].as_str(), run["decision"].as_str()) {
            (Some("early"), _) => return crate::i18n::tr("提前完成"),
            (_, Some("later")) => return crate::i18n::tr("已安排活动"),
            (_, Some("silent")) => return crate::i18n::tr("静默结束"),
            (Some("done"), _) | (_, Some("now")) => return crate::i18n::tr("到期完成"),
            _ => {}
        }
    }
    match label(&run["status"]) {
        "cancelled" => crate::i18n::tr("已取消"),
        "running" => crate::i18n::tr("运行中"), "completed" => crate::i18n::tr("已完成"), "failed" => crate::i18n::tr("失败"),
        "aborted" => crate::i18n::tr("已中止"), "disconnected" => crate::i18n::tr("连接已断开，结果未知"),
        _ => crate::i18n::tr("本次连接暂无记录"),
    }
}

#[test]
fn wake_resolution_labels() {
    for (record, title) in [
        (json!({"status":"completed","scheduled":20,"resolution":"early"}), "提前完成"),
        (json!({"status":"completed","scheduled":20,"decision":"now"}), "到期完成"),
        (json!({"status":"cancelled"}), "已取消"),
        (json!({"status":"completed","scheduled":20,"decision":"later"}), "已安排活动"),
        (json!({"status":"completed","scheduled":20,"decision":"silent"}), "静默结束"),
    ] {
        assert_eq!(state(&Value::Null, &record), crate::i18n::tr(title));
    }
}

impl BotPanel {
    pub(crate) fn status_panel(tickets: Rc<Cell<u64>>) -> Self {
        Self { follow_page: Some(Page::Status), ..Self::new(tickets, false) }
    }

    pub(super) fn read_status(&mut self, cx: &mut Context<Self>) {
        self.status_slice(0, cx);
    }

    pub(super) fn status_slice(&mut self, offset: u64, cx: &mut Context<Self>) {
        self.status_read = Some(Instant::now());
        let mut page = self.form["page"].clone();
        if page.is_object() { page["offset"] = json!(offset); }
        let wake = self.form["wakeOffset"].is_u64().then_some(offset);
        self.send("status", json!({"botId": self.selected["botId"], "page": page, "wakeOffset": wake}), cx);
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
                .child(div().flex().items_center().gap_1().text_size(px(22.)).font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(gpui::rgb(palette.colors().text)).child(Self::chevron(amount)).child(name.to_owned()))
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
            let mut line = format!("{} · {}", if run["reflection"] == true { crate::i18n::tr("自发思维") } else { crate::i18n::tr("开始") }, absolute(start));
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
        card.child(self.reveal(key, detail, window, cx).mt(px(-12. * (1. - amount))))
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

    pub(super) fn status_view(&mut self, form: Value, cx: &mut Context<Self>) {
        self.show(Page::Status, form);
        self.facts = Value::Null;
        if self.wire.busy() {
            // Retire the previous page's snapshot, then read the new page on receipt.
            let scope = self.wire.scope().clone();
            self.wire.set_scope(BusinessScope { active: false, ..scope.clone() });
            self.wire.set_scope(scope);
            self.refresh = true;
        } else {
            self.read_status(cx);
        }
    }

    fn wake_history(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use crate::i18n::tr;
        let page = &self.facts["wakeup"]["history"];
        let actions = style::actions().child(self.action("wake-back", tr("返回"), window, cx,
            |p, cx| p.status_view(Value::Null, cx)));
        self.wake_records(style::settings_page(self.palette).child(actions), page, cx)
    }

    pub(super) fn wake_records(&self, mut body: Div, page: &Value, cx: &mut Context<Self>) -> Div {
        use crate::i18n::tr;
        if page.is_object() && rows(&page["items"]).is_empty() {
            body = body.child(tr("暂无唤醒记录"));
        }
        for item in rows(&page["items"]) {
            let start = item["started"].as_f64().unwrap_or_default();
            let end = item["at"].as_f64().unwrap_or(start);
            let mut card = style::settings_card(state(&Value::Null, item), "", self.palette, cx)
                .child(if item["resolution"].is_string() { absolute(end) } else {
                    format!("{} · {} · {}", absolute(start), duration_label(end - start), label(&item["model"]["id"]))
                })
                .child(style::settings_row(tr("计划时间"), &item["scheduled"].as_f64()
                    .map(absolute).unwrap_or_else(|| tr("立即行动").to_owned()), self.palette));
            for (key, title) in [("source", "来源"), ("intent", "唤醒意图"), ("summary", "执行结果"), ("message", "私聊消息"), ("error", "错误")] {
                if let Some(text) = item[key].as_str().filter(|t| !t.is_empty()) {
                    let value = if key == "intent" && ["idle:", "initial:"].iter().any(|prefix| label(&item["planId"]).starts_with(*prefix)) {
                        tr("根据目标和记忆安排下一步")
                    } else { text };
                    card = card.child(style::settings_hint(tr(title), self.palette)).child(value.to_owned());
                }
            }
            body = body.child(card);
        }
        body
    }

    pub(super) fn status(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use crate::i18n::tr;
        self.advance_folds(window, cx);
        if self.form["wakeOffset"].is_u64() { return self.wake_history(window, cx); }
        if self.form["page"]["person"].is_string() { return self.people_page(window, cx); }
        if self.form["page"].is_object() { return self.personality_page(window, cx); }
        let (s, palette) = (&self.facts, self.palette);
        let mut body = style::settings_page(palette).child(style::settings_header(label(&self.selected["name"]), crate::i18n::tr("智能体状态"), palette)
            .child(self.action("refresh-status", crate::i18n::tr("刷新"), window, cx, Self::read_status)));
        let wake = &s["wakeup"];
        let review = &s["reflection"];
        if wake.is_object() || review.is_object() {
            let next = &wake["next"];
            let time = next["at"].as_f64().map(absolute).unwrap_or_else(|| {
                crate::i18n::tr(if wake["enabled"] == true { "暂无唤醒计划" } else { "已暂停" }).to_owned()
            });
            let mut card = style::settings_card(crate::i18n::tr("自发思维"), "", palette, cx)
                .child(style::settings_row(crate::i18n::tr("下次唤醒"), &time, palette));
            if label(&next["id"]).starts_with("initial:") {
                card = card.child(crate::i18n::tr("根据目标和记忆安排下一步"));
            } else if let Some(intent) = next["intent"].as_str() {
                card = card.child(intent.to_owned());
            }
            if let Some(progress) = next["progress"].as_str() {
                card = card.child(style::settings_row(crate::i18n::tr("进度"), progress, palette));
            }
            card = card.child(style::actions().child(self.action("wake-history", crate::i18n::tr("唤醒历史"), window, cx,
                |p, cx| p.status_view(json!({"wakeOffset":0}), cx))));
            let affect = &review["affect"];
            if affect.is_object() {
                let axes = [
                    ("energy", "精力"), ("curiosity", "好奇心"), ("social", "社交需求"),
                    ("tolerance", "社交耐受度"),
                    ("sharing", "分享欲"), ("focus", "专注"), ("satisfaction", "满足感"),
                    ("fatigue", "心理疲劳"),
                ];
                let scores = axes.map(|(field, _)| affect[field].as_f64().unwrap_or_default() as f32 / 100.);
                card = card.child(tr("心理状态")).child(super::personality::radar_chart(
                    axes.map(|(_, name)| name), scores, palette,
                ));
            } else if let Some(fatigue) = review["fatigue"].as_f64() {
                card = card.child(style::settings_row(tr("心理疲劳"), &format!("{fatigue:.0}%"), palette));
            }
            if s["reflecting"] == true && let Some(pace) = review["pace"].as_u64() {
                let tempo = match pace { 0..=89 => "舒缓", 90..=110 => "平稳", _ => "活跃" };
                card = card.child(style::settings_row(crate::i18n::tr("思考节奏"), crate::i18n::tr(tempo), palette));
            }
            for (key, title, field) in [
                ("thought-motives", "挂念", "urges"),
                ("thought-responses", "主动行为反馈", "responses"),
                ("thought-interests", "长期兴趣", "interests"),
            ] {
                let items = rows(&review[field]);
                if items.is_empty() { continue; }
                let mut section = div().w_full().min_w_0().flex_none().flex().flex_col().child(self.fold_button(key, tr(title), window, cx));
                if self.showing(key) {
                    let list = div().flex().flex_col().gap_1().children(items.iter().map(|item| {
                        let topic = label(&item["topic"]);
                        if field == "responses" {
                            let context = [label(&item["person"]), topic, tr(label(&item["behavior"]))]
                                .into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                            return style::settings_row(&context, tr(label(&item["signal"])), palette);
                        }
                        if let Some(kind) = item["kind"].as_str() {
                            let note = label(&item["note"]).trim();
                            return if note.is_empty() || note == topic {
                                style::settings_row(topic, tr(kind), palette)
                            } else {
                                style::settings_row(note, &format!("{topic} · {}", tr(kind)), palette)
                            };
                        }
                        style::settings_row(topic, &format!("{}%", item["strength"]), palette)
                    }));
                    section = section.child(self.reveal(key, list.pt(px(12.)), window, cx));
                }
                card = card.child(section);
            }
            for (key, name) in [("lastReviewAt", crate::i18n::tr("最近自发思维")), ("lastMessageAt", crate::i18n::tr("最近主动发言"))] {
                if let Some(at) = review[key].as_f64() { card = card.child(format!("{name}：{}", absolute(at))); }
            }
            let thoughts = rows(&review["thoughts"]);
            if !thoughts.is_empty() {
                let key = "recent-thoughts";
                let mut section = div().w_full().min_w_0().flex_none().flex().flex_col().child(self.fold_button(key, tr("近期念头与来源"), window, cx));
                if self.showing(key) {
                    let mut list = div().flex().flex_col().gap_3();
                    for item in thoughts {
                        let at = absolute(item["at"].as_f64().unwrap_or_default());
                        let direction = crate::i18n::tr(label(&item["direction"]));
                        let source = crate::i18n::tr(label(&item["source"]));
                        let spoken = crate::i18n::tr(if item["activity"].is_string() { "已安排活动" }
                            else if item["spoken"] == true { "已主动发言" } else { "保持安静" });
                        let mut row = div().flex().flex_col().gap_1().w_full().min_w_0()
                            .child(format!("{at} · {direction} · {source} · {spoken}"));
                        if let Some(previous) = item["continuedFrom"].as_str().filter(|s| !s.is_empty()) {
                            row = row.child(style::settings_hint(&format!("{} · {previous}", tr("延续自")), palette));
                        }
                        if let Some(summary) = item["summary"].as_str().filter(|s| !s.is_empty()) {
                            row = row.child(summary.to_owned());
                        }
                        if let Some(intent) = item["activity"].as_str() { row = row.child(intent.to_owned()); }
                        for memory in rows(&item["memories"]) {
                            row = row.child(style::settings_hint(label(memory), palette));
                        }
                        list = list.child(row);
                    }
                    section = section.child(self.reveal(key, list.pt(px(12.)), window, cx));
                }
                card = card.child(section);
            }
            body = body.child(card);
        }
        let cognitive = s["cognitive"] == true;
        if cognitive {
            body = body.child(style::actions().child(self.action("mind-page", crate::i18n::tr("人格与成长"), window, cx,
                |p, cx| p.mind_page("", cx)))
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
