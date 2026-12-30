use super::*;
use crate::i18n::tr;
use gpui::rgb;
use oneiron_native_dev::conversation_time::absolute;

#[path = "people/graph.rs"]
mod graph;
pub(super) use graph::Network;

fn compact_id(id: &str) -> &str {
    id.strip_prefix("channel:").and_then(|rest| rest.rsplit_once(':'))
        .map_or(id, |(_, peer)| peer)
}

const SEARCH: &str = "/peopleSearch";
const PAGE_SIZE: usize = 12;

impl BotPanel {
    pub(super) fn open_person(&mut self, id: &str, cx: &mut Context<Self>) {
        let search = self.fields.remove(SEARCH);
        let roster_page = self.form["rosterPage"].clone();
        self.status_view(json!({"page":{"person":id}, "rosterPage":roster_page}), cx);
        if let Some(search) = search { self.fields.insert(SEARCH, search); }
    }

    pub(super) fn people_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let search = self.fields.entry(SEARCH).or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx)
                .placeholder(crate::i18n::placeholder("搜索人物名称或 ID", window, cx)));
            cx.subscribe(&input, |panel, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    panel.form["rosterPage"] = json!(0);
                    if !panel.agent_folds.get("person-roster").is_some_and(|f| f.open) {
                        panel.toggle_fold("person-roster".into(), cx);
                    }
                    cx.notify();
                }
            }).detach();
            Field::Line(input)
        });
        let Field::Line(search) = search else { unreachable!() };
        let query = search.read(cx).value().trim().to_lowercase();
        let input = style::input(search, palette, cx);
        let selected = label(&self.form["page"]["person"]);
        let directory = &self.facts["directory"];
        let people = rows(&directory["people"]);
        let mut labels = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for person in people {
            let id = label(&person["id"]);
            let raw = label(&person["name"]);
            let title = compact_id(if raw.is_empty() { id } else { raw });
            labels.insert(id, title);
            *counts.entry(title).or_insert(0usize) += 1;
        }
        let name = |id: &str| {
            let Some(&title) = labels.get(id) else { return compact_id(id).to_owned(); };
            match id {
                "self" => crate::tr_format!("{title} · 我", "{title} · Me"),
                "user" => crate::tr_format!("{title} · 对话者", "{title} · Chat partner"),
                _ if counts[title] > 1 && title == compact_id(id) => {
                    let account = id.rsplit(':').nth(1).unwrap_or_default();
                    format!("{title} · {account}")
                }
                _ if counts[title] > 1 => format!("{title} · {}", compact_id(id)),
                _ => title.to_owned(),
            }
        };
        let mut body = style::settings_page(palette).child(style::settings_header(crate::i18n::tr("人物与关系"), label(&self.selected["name"]), palette)
            .child(self.action("people-back", crate::i18n::tr("返回状态"), window, cx, |p,cx| {
                p.status_view(Value::Null, cx);
            })));
        if !directory.is_object() { return body; }
        let mut index = style::actions()
            .child(self.fold_button("person-roster", tr("人物档案"), window, cx))
            .child(self.action("people-all", tr("全部关系"), window, cx, |p,cx| p.open_person("",cx))
                .selected(selected.is_empty()));
        index = index.child(div().min_w_0().flex_basis(px(240.)).flex_grow(1.).child(input));
        let mut index = div().w_full().flex().flex_col().gap_2().child(index);
        if self.showing("person-roster") {
            let matches: Vec<_> = people.iter().filter(|p| query.is_empty()
                || label(&p["name"]).to_lowercase().contains(&query)
                || label(&p["id"]).to_lowercase().contains(&query)).collect();
            let pages = matches.len().div_ceil(PAGE_SIZE).max(1);
            let page = (self.form["rosterPage"].as_u64().unwrap_or_default() as usize).min(pages - 1);
            let mut nav = style::actions();
            for (key, title, target) in [
                ("people-prev", tr("上一页"), page.checked_sub(1)),
                ("people-next", tr("下一页"), (page + 1 < pages).then_some(page + 1)),
            ] {
                let enabled = self.enabled && self.wire.scope().active && target.is_some();
                nav = nav.child(style::action(key, title, enabled, self.wire.scope().epoch, palette, window, cx)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.form["rosterPage"] = json!(target);
                        cx.notify();
                    })));
            }
            let count = matches.len();
            let total = crate::tr_format!("共 {count} 人", "{count} people");
            nav = nav.child(format!("{} / {pages}  ·  {total}", page + 1));
            let mut grid = style::actions().w_full().min_w_0();
            for person in matches.into_iter().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
                let id = label(&person["id"]).to_owned();
                let current = selected == id;
                let hint: gpui::SharedString = format!("{} · {id}", name(&id)).into();
                grid = grid.child(self.action(ElementId::from(format!("person-{id}")), name(&id), window, cx,
                    move |p,cx| p.open_person(&id,cx)).w(px(176.)).max_w_full().px_2()
                    .accessibility_label(hint.clone())
                    .tooltip(move |_, cx| cx.new(|_| crate::controls::StatusHint(hint.clone(), palette == NativePalette::Contrast)).into())
                    .selected(current).when(current, |b| b.text_color(rgb(palette.selection_ink()))));
            }
            let roster = div().flex().flex_col().gap_2().child(nav)
                .child(grid.when(count == 0, |g| g.child(tr("暂无匹配人物"))));
            index = index.child(self.reveal("person-roster", roster, window, cx));
        }
        if self.facts["mind"]["people"] != true { index = index.child(crate::i18n::tr("人物认知已暂停，保留已有档案。")); }
        body = body.child(index).child(self.relationship_graph(directory, selected, &name, window, cx));
        if let Some(p) = people.iter().find(|p| p["id"] == selected) {
            let mut card = style::settings_card(&name(selected), "", palette, cx);
            if !matches!(selected, "self" | "user") {
                card = card.child(style::settings_hint(selected, palette));
                card = card.child(if p["met"] == true { crate::i18n::tr("已认识") } else { crate::i18n::tr("听说过 · 尚未确认见面") });
            }
            let aliases = rows(&p["aliases"]).iter().map(label).collect::<Vec<_>>().join("、");
            if !aliases.is_empty() { card = card.child(crate::tr_format!("其他称呼：{aliases}", "Aliases: {aliases}")); }
            for (key, title) in [("identity", crate::i18n::tr("身份")), ("impression", crate::i18n::tr("主观印象")), ("expectation", crate::i18n::tr("待确认与期待"))] {
                if let Some(value) = p[key].as_str().filter(|s| !s.is_empty()) { card = card.child(format!("{title}：{value}")); }
            }
            for (key, title) in [("lastInteraction", crate::i18n::tr("最近直接对话")), ("lastMention", crate::i18n::tr("最近提及"))] {
                if let Some(at) = p[key].as_f64() { card = card.child(format!("{title}：{}", absolute(at))); }
            }
            body = body.child(card);
        }
        let mut events = style::settings_card(crate::i18n::tr("近期经历"), "", palette, cx);
        for event in rows(&directory["events"]) {
            let who = rows(&event["ids"]).iter().map(|id| name(label(id))).collect::<Vec<_>>().join(" → ");
            let source = &event["source"];
            let origin = if let Some(turn) = source["turn"].as_str() { crate::tr_format!("对话 {turn}", "Turn {turn}") }
                else if let Some(entry) = source["extraction"].as_str() { crate::tr_format!("记忆提炼 {entry}", "Memory extraction {entry}") }
                else { crate::tr_format!("反思 {}@{}", "Reflection {}@{}", label(&source["memory"]), source["revision"]) };
            events = events.child(format!("{who} · {}", label(&event["text"])))
                .child(style::settings_hint(&format!("{} · {origin}", absolute(event["at"].as_f64().unwrap_or_default())), palette));
        }
        body.child(events)
    }
}

#[test]
fn roster_shortens_only_channel_ids() {
    assert_eq!(compact_id("channel:onebot11:123:456"), "456");
    assert_eq!(compact_id("bot:456"), "bot:456");
}
