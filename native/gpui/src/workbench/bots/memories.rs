use super::*;
use crate::{controls::{RowBand, grid_zoom::Scale, primary_activation}, i18n::tr};
use oneiron_native_dev::conversation_time::{absolute, duration_label};

fn trigger(item: &Value) -> &'static str {
    tr(match label(&item["trigger"]) {
        "manual" => "手动整理", "request" => "模型主动提炼",
        "evicted" => "提前提炼", "wake" => "自主唤醒", _ => "按轮数自动提炼",
    })
}

fn result(item: &Value) -> String {
    if let Some(error) = item["failure"].as_str() { return format!("{} · {error}", tr("失败")); }
    match item["changes"].as_array() {
        None => tr("已完成").into(),
        Some(changes) if changes.is_empty() => tr("无变更").into(),
        Some(changes) => crate::tr_format!("{} 项变更", "{} changes", changes.len()),
    }
}

fn change_title(change: &Value) -> &'static str {
    tr(match label(&change["operation"]) { "forget" => "遗忘", "update" => "更新", _ => "新增" })
}

fn clock(item: &Value) -> String {
    item["at"].as_f64().or_else(|| item["updatedAt"].as_f64()).map(absolute).unwrap_or_default()
}

impl BotPanel {
    pub(super) fn memories(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let offset = self.offset();
        let history = self.facts["history"] == true;
        let mut tabs = style::actions();
        for (show_history, title) in [(false, "长期记忆"), (true, "提炼历史")] {
            tabs = tabs.child(self.action(title, tr(title), window, cx, move |p, cx| {
                if show_history != (p.facts["history"] == true) {
                    p.send("memory", json!({"botId": p.selected["botId"], "history": show_history, "offset": 0}), cx);
                }
            }).selected(history == show_history).when(history == show_history, |b| b.text_color(gpui::rgb(self.palette.selection_ink()))));
        }
        let mut header = style::settings_header(label(&self.selected["name"]), tr("长期记忆"), self.palette).child(tabs);
        if self.facts["cognitive"] == true {
            header = header.child(self.field("/query", tr("记忆关键词"), false, window, cx))
                .child(style::actions().child(self.action("search-facts", tr("搜索"), window, cx, |p,cx| {
                    let Some(Field::Line(query)) = p.fields.get("/query") else { return; };
                    let query = query.read(cx).value().to_string();
                    p.send("memory", json!({"botId": p.selected["botId"], "offset":0, "query":query}), cx);
                })).child(self.action("all-facts", tr("全部"), window, cx, |p,cx|
                    p.send("memory", json!({"botId": p.selected["botId"], "offset":0}), cx))));
        }
        let mut actions = style::actions()
            .child(self.action("refresh", tr("刷新"), window, cx, |p,cx| p.read_page(p.offset(),cx)))
            .when(self.facts["cognitive"] == true, |a| a.child(self.action("new-fact", tr("新增记忆"), window, cx,
                |p,_| p.show(Page::Fact, json!({"content":"","weight":50,"confidence":100})))));
        if offset > 0 { actions = actions.child(self.action("prev", tr("上一页"), window, cx, move |p,cx| p.read_page(offset.saturating_sub(20),cx))); }
        let items = rows(&self.facts["items"]);
        if self.facts["hasMore"] == true {
            let next = offset + items.len() as u64;
            actions = actions.child(self.action("next", tr("下一页"), window, cx, move |p,cx| p.read_page(next,cx)));
        }
        let count = items.len();
        let body = div().w_full().min_w_0().flex().flex_col().gap_3().p_4()
            .text_color(gpui::rgb(self.palette.colors().text)).child(header.child(actions));
        if count == 0 {
            return body.when(self.facts["items"].is_array(), |d| d.child(style::settings_hint(
                tr(if history { "暂无提炼记录。" } else { "暂无本地记忆。" }), self.palette)));
        }
        let scale = Scale { key: "memory-zoom".into(), base: 244., gap: 12., list: false };
        let side = self.memory_zoom.sample_grid(scale.clone(), &self.scroll, count, self.palette, window, cx);
        let owner = cx.weak_entity();
        let band = RowBand::squares(count, side, scale.gap, move |visible, grid, window, cx| {
            owner.update(cx, |view, cx| {
                view.memory_zoom.measured = Some((grid, count, view.scroll.offset().y));
                visible.map(|i| view.memory_tile(i, grid.bounds(i).size.width.as_f32(), window, cx)).collect()
            }).unwrap_or_default()
        });
        body.child(band).on_scroll(cx.listener(move |view, event, window, cx| {
            view.memory_zoom.wheel(scale.clone(), &view.scroll, event, view.enabled, window, cx);
        }))
    }

    fn memory_tile(&self, index: usize, side: f32, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let item = &self.facts["items"][index];
        let history = self.facts["history"] == true;
        let (meta, text) = if history {
            let mut summary = result(item);
            for change in rows(&item["changes"]).iter().take(3) {
                summary.push_str(&format!("\n{} · {}", change_title(change), label(&change["content"])));
            }
            (crate::tr_format!("{} · {} 轮", "{} · {} turns", trigger(item), item["turns"]), summary)
        } else {
            let meta = if item["weight"].is_number() {
                crate::tr_format!("权重 {} · 置信度 {}", "Weight {} · Confidence {}", item["weight"], item["confidence"])
            } else { label(&item["factType"]).into() };
            (meta, item["content"].as_str().unwrap_or_else(|| label(&item["summary"])).to_owned())
        };
        let p = self.palette;
        let key = item["id"].clone();
        let id = ElementId::from(format!("memory-{}-{key}", label(&self.selected["botId"])));
        let size = (side * 0.077).clamp(15., 22.);
        let time = clock(item);
        let button = style::selection_card(Button::new(id.clone()).disabled(!self.ready()).cursor_pointer()
            .focus_visible(|s| s.underline()).accessibility_label(format!("{meta} · {text}")), false, p)
            .overflow_hidden().gap_2().text_color(gpui::rgb(p.colors().text))
            .child(div().w_full().flex_none().truncate().text_size(px(14.)).text_color(gpui::rgb(p.selection_ink())).child(meta))
            .child(div().w_full().flex_1().min_h_0().overflow_hidden().whitespace_normal()
                .text_size(px(size)).line_height(px(size * 1.35)).child(text))
            .when(!time.is_empty(), |b| b.child(div().w_full().flex_none().truncate().text_size(px(14.)).child(time)));
        style::selection_feedback(button, id, self.wire.scope().epoch, self.ready(), 15., p, window, cx)
            .on_click(cx.listener(move |view, event, _, cx| {
                if !view.ready() || !primary_activation(event) { return; }
                if history {
                    let record = view.facts["items"][index].clone();
                    view.show(Page::Fact, record);
                } else {
                    view.send("detail", json!({"botId":view.selected["botId"],"id":key}), cx);
                }
                cx.stop_propagation();
                cx.notify();
            })).into_any_element()
    }

    pub(super) fn extraction_detail(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let item = &self.form;
        let mut card = style::settings_card(trigger(item), "", self.palette, cx).whitespace_normal()
            .child(clock(item)).child(result(item))
            .child(crate::tr_format!("{} 轮 · {} 条消息 · {}", "{} turns · {} messages · {}",
                item["turns"], item["messages"], duration_label(item["duration"].as_f64().unwrap_or_default())))
            .child(label(&item["model"]["id"]).to_owned());
        for change in rows(&item["changes"]) {
            card = card.child(style::settings_row(change_title(change), "", self.palette))
                .child(label(&change["content"]).to_owned());
        }
        style::settings_page(self.palette).child(self.action("back", tr("返回"), window, cx,
            |view, _| view.show(Page::Memories, Value::Null))).child(card)
    }
}
