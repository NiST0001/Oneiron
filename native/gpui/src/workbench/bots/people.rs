use super::*;
use crate::i18n::tr;
use gpui::{PathBuilder, canvas, point, rgb};
use oneiron_native_dev::conversation_time::absolute;

// Keep the link direction visible even when the description wraps.
fn direction(palette: NativePalette, confirmed: bool) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| {
        let y = bounds.center().y;
        let end = bounds.right() - px(1.);
        let mut arrow = PathBuilder::stroke(px(2.));
        arrow.move_to(point(bounds.left(), y));
        arrow.line_to(point(end, y));
        arrow.move_to(point(end - px(6.), y - px(4.)));
        arrow.line_to(point(end, y));
        arrow.line_to(point(end - px(6.), y + px(4.)));
        if let Ok(path) = arrow.build() {
            window.paint_path(path, rgb(if confirmed { palette.selection_ink() } else { palette.colors().muted }));
        }
    }).w_full().h(px(10.))
}

impl BotPanel {
    pub(super) fn open_person(&mut self, id: &str, cx: &mut Context<Self>) {
        self.status_view(json!({"page":{"person":id}}), cx);
    }

    pub(super) fn people_page(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let selected = label(&self.form["page"]["person"]);
        let directory = &self.facts["directory"];
        let people = rows(&directory["people"]);
        let name = |id: &str| {
            let Some(p) = people.iter().find(|p| p["id"] == id) else { return id.to_owned(); };
            let title = label(&p["name"]);
            match id {
                "self" => crate::tr_format!("{title} · 我", "{title} · Me"),
                "user" => crate::tr_format!("{title} · 对话者", "{title} · Chat partner"),
                _ if people.iter().filter(|v| v["name"] == title).count() > 1 => format!("{title} · {id}"),
                _ => title.to_owned(),
            }
        };
        let mut body = style::settings_page(palette).child(style::settings_header(crate::i18n::tr("人物与关系"), label(&self.selected["name"]), palette)
            .child(self.action("people-back", crate::i18n::tr("返回状态"), window, cx, |p,cx| {
                p.status_view(Value::Null, cx);
            })));
        if !directory.is_object() { return body; }
        let mut nav = style::actions().child(self.action("people-all", crate::i18n::tr("全部关系"), window, cx, |p,cx| p.open_person("",cx)));
        for (i, person) in people.iter().enumerate() {
            let id = label(&person["id"]).to_owned();
            let current = selected == id;
            nav = nav.child(self.action(("person",i), name(&id), window, cx, move |p,cx| p.open_person(&id,cx))
                .selected(current).when(current, |b| b.text_color(gpui::rgb(palette.selection_ink()))));
        }
        let mut index = style::settings_card(crate::i18n::tr("人物档案"), crate::i18n::tr("选择人物查看相关经历和双向联系。"), palette, cx).child(nav);
        if self.facts["mind"]["people"] != true { index = index.child(crate::i18n::tr("人物认知已暂停，保留已有档案。")); }
        body = body.child(index);
        if let Some(p) = people.iter().find(|p| p["id"] == selected) {
            let mut card = style::settings_card(&name(selected), "", palette, cx);
            if !matches!(selected, "self" | "user") {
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
        let mut graph = style::settings_card(crate::i18n::tr("社会关系网络"), crate::i18n::tr("箭头从关系发出方指向对方。选择任一端可切换人物。"), palette, cx);
        if self.facts["mind"]["network"] != true { graph = graph.child(crate::i18n::tr("关系更新已暂停")); }
        let links = rows(&directory["links"]);
        if directory["links"].is_array() && links.is_empty() {
            graph = graph.child(style::settings_hint(tr("暂无关系记录"), palette));
        }
        for (i, link) in links.iter().enumerate() {
            let from = label(&link["from"]).to_owned();
            let to = label(&link["to"]).to_owned();
            let state = match label(&link["status"]) {
                "proposed" => crate::i18n::tr("意向"), "reported" => crate::i18n::tr("转述"), "confirmed" => crate::i18n::tr("已确认"), _ => crate::i18n::tr("已结束"),
            };
            let confirmed = link["status"] == "confirmed";
            let endpoint = |key: &'static str, id: String, cx: &mut Context<Self>, window: &mut Window| {
                let current = id == selected;
                div().min_w_0().flex_1().child(self.action((key, i), name(&id), window, cx,
                    move |p,cx| p.open_person(&id,cx)).w_full().min_w_0().px_1()
                    .selected(current).when(current, |b| b.text_color(rgb(palette.selection_ink()))))
            };
            let flow = div().flex().items_center().min_w_0().flex_basis(px(390.)).flex_grow(1.).gap_2()
                .child(endpoint("from", from, cx, window))
                .child(div().min_w_0().flex_1().flex().flex_col().text_center()
                    .child(label(&link["label"]).to_owned())
                    .child(direction(palette, confirmed))
                    .child(style::settings_hint(state, palette).text_size(px(15.)).line_height(px(20.))
                        .when(confirmed, |d| d.text_color(rgb(palette.selection_ink())))))
                .child(endpoint("to", to, cx, window));
            let mut row = div().w_full().min_w_0().flex().flex_wrap().gap_3().items_center().py_2().child(flow);
            if i > 0 {
                row = row.border_t_1().border_color(rgb(palette.colors().border));
            }
            let fields = [("familiarity", "熟悉程度"), ("trust", "信任"), ("feeling", "情感倾向")];
            if fields.iter().any(|(key, _)| link[*key].is_string()) {
                let cells = fields.map(|(key, title)| {
                    div().flex().flex_col().min_w_0().flex_1().gap_1()
                        .child(style::settings_hint(tr(title), palette).text_size(px(15.)).line_height(px(20.)))
                        .child(link[key].as_str().unwrap_or("—").to_owned())
                });
                row = row.child(div().flex().min_w_0().flex_basis(px(330.)).flex_grow(1.).gap_3().children(cells));
            }
            graph = graph.child(row);
        }
        body = body.child(graph);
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
