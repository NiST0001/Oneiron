use super::*;
use oneiron_native_dev::p4_usage::{count, grouped};

#[derive(Clone, Copy, PartialEq)]
enum View { Members, Rounds, Relations }

#[derive(Default)]
pub(super) struct Insights {
    view: Option<View>,
    page: usize,
    observer: Option<String>,
}

const FOLD: &str = "room-insights";

fn totals(row: &Value) -> String {
    let cost = row["cost"].as_f64().map(|v| format!("${}", grouped(format_args!("{v:.6}"))))
        .unwrap_or_else(|| "—".into());
    let suffix = if row["partial"] == true { tr("（已知部分）") } else { "" };
    format!("{} Token · {cost}{suffix}", count(&row["tokens"]))
}

impl Insights {
    pub(super) fn usage_page(&self, panel: &BotPanel) -> Option<Value> {
        if !panel.agent_folds.get(FOLD).is_some_and(|fold| fold.open) { return None; }
        let view = match self.view? {
            View::Members => "members",
            View::Rounds => "rounds",
            View::Relations => return None,
        };
        Some(json!({"view":view, "page":self.page}))
    }
}

impl BotPanel {
    pub(super) fn group_insights(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let view = self.rooms.insights.view;
        if view.is_none() { self.agent_folds.remove(FOLD); }
        self.advance_folds(window, cx);
        let fold = self.agent_folds.get(FOLD);
        let open = fold.is_some_and(|f| f.open);
        let amount = fold.map_or(0., |f| f.amount);
        let mut bar = style::actions();
        for (tab, id, title) in [(View::Members, "room-member-usage", tr("成员用量")),
            (View::Rounds, "room-round-usage", tr("轮次用量")),
            (View::Relations, "room-relations", tr("群内关系与印象"))] {
            let selected = open && view == Some(tab);
            bar = bar.child(self.action(id, title, window, cx, move |p, cx| {
                if !open || selected { p.toggle_fold(FOLD.into(), cx); }
                p.rooms.insights.view = Some(tab);
                if !selected {
                    p.rooms.insights.page = 0;
                    if tab == View::Relations { p.group_request("group.relations", cx); }
                    else { p.rooms.sync.dirty = true; }
                }
            }).aria_expanded(selected).selected(selected).px_2().h(px(32.)).gap_1().child(Self::fold_arrow(selected))
                .when(selected, |b| b.text_color(rgb(self.palette.selection_ink()))));
        }
        if self.rooms.usage.is_object() {
            let mut total = crate::tr_format!("全群 · {}", "Group · {}", totals(&self.rooms.usage));
            if let Some(budget) = self.rooms.current["budget"].as_f64().filter(|v| *v > 0.) {
                total.push_str(&format!(" / ${}", grouped(budget)));
            }
            bar = bar.child(style::settings_hint(&total, self.palette));
        }
        let panel = div().w_full().min_w_0().max_w(px(1040.)).flex().flex_col().child(bar);
        let Some(tab) = view.filter(|_| amount > 0.) else { return panel; };
        let detail = match tab {
            View::Relations => self.room_relations(window, cx),
            _ => self.room_usage(tab, window, cx),
        };
        let scroll = div().id(("room-insights-scroll", tab as usize)).w_full().max_h(px(208.)).flex().flex_col()
            .smooth_y(window, cx, None).child(style::scroll_body(px(0.), detail));
        panel.child(gpui_base::MotionReveal::new("room-insights-body", amount, scroll.into_any_element()))
    }

    fn room_usage(&self, tab: View, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let by_round = tab == View::Rounds;
        let usage = &self.rooms.usage;
        let mut body = style::settings_surface(self.palette, cx).p_2().gap_1();
        if usage["view"] != (if by_round { "rounds" } else { "members" }) { return body; }
        let entries = rows(&usage["entries"]);
        if entries.is_empty() { return body.child(tr("暂无记录")); }
        let pages = usage["pages"].as_u64().unwrap_or_default();
        if pages > 1 {
            let page = usage["page"].as_u64().unwrap_or_default();
            let mut nav = style::actions();
            for (id, title, target) in [
                ("room-usage-prev", tr("上一页"), page.checked_sub(1)),
                ("room-usage-next", tr("下一页"), (page + 1 < pages).then_some(page + 1)),
            ] {
                if let Some(target) = target {
                    nav = nav.child(self.action(id, title, window, cx, move |p,cx| {
                        p.rooms.insights.page = target as usize;
                        p.group_request("group.read", cx);
                    }));
                } else {
                    nav = nav.child(style::action(id, title, false, self.wire.scope().epoch, self.palette, window, cx));
                }
            }
            body = body.child(nav.child(format!("{} / {pages}", page + 1)));
        }
        for entry in entries {
            let title = if by_round {
                crate::tr_format!("消息 #{} · 第 {} 轮", "Message #{} · Round {}", entry["userSeq"], entry["round"])
            } else {
                let id = &entry["botId"];
                rows(&self.rooms.current["members"]).iter().chain(self.bots.iter()).find(|m| m["botId"] == *id)
                    .map_or_else(|| label(id).to_owned(), |m| label(&m["name"]).to_owned())
            };
            body = body.child(style::actions().justify_between().child(title).child(totals(entry)));
        }
        body
    }

    fn room_relations(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut body = style::settings_surface(self.palette, cx).p_2().gap_2();
        let list = rows(&self.rooms.relations);
        let selected = list.iter().find(|m| m["botId"].as_str() == self.rooms.insights.observer.as_deref()).or(list.first());
        let mut nav = style::actions();
        for member in list {
            let id = label(&member["botId"]).to_owned();
            let active = selected.is_some_and(|m| m["botId"] == id);
            nav = nav.child(self.choice(format!("room-observer-{id}"), label(&member["name"]), active, window, cx,
                move |p| p.rooms.insights.observer = Some(id.clone())));
        }
        body = body.child(nav.child(self.action("refresh-room-relations", tr("刷新"), window, cx,
            |p,cx| p.group_request("group.relations", cx))));
        if self.rooms.relations.is_null() { return body; }
        let Some(observer) = selected else { return body.child(tr("暂无记录")); };
        // Each observer's `people` uses the status directory shape, scoped to this roster.
        let directory = &observer["people"];
        let people = rows(&directory["people"]);
        let name = |id: &str| {
            if id == "self" { return label(&observer["name"]); }
            if let Some(bot) = id.strip_prefix("bot:")
                && let Some(member) = rows(&self.rooms.current["members"]).iter().find(|m| m["botId"] == bot) {
                return label(&member["name"]);
            }
            people.iter().find(|p| p["id"] == id).map_or("—", |p| label(&p["name"]))
        };
        let mut empty = true;
        for person in people {
            if let Some(text) = person["impression"].as_str().filter(|s| !s.is_empty()) {
                empty = false;
                body = body.child(crate::tr_format!("对 {} 的印象：{text}", "Impression of {}: {text}", name(label(&person["id"]))));
            }
        }
        for link in rows(&directory["links"]) {
            empty = false;
            let state = match label(&link["status"]) {
                "proposed" => tr("意向"), "reported" => tr("转述"), "confirmed" => tr("已确认"), _ => tr("已结束"),
            };
            let mut line = format!("{} → {} · {} · {state}", name(label(&link["from"])), name(label(&link["to"])), label(&link["label"]));
            for (key, title) in [("familiarity", tr("熟悉程度")), ("trust", tr("信任")), ("feeling", tr("情感倾向"))] {
                if let Some(value) = link[key].as_str() { line.push_str(&format!(" · {title}：{value}")); }
            }
            body = body.child(line);
        }
        body.when(empty, |b| b.child(tr("暂无记录")))
    }
}
