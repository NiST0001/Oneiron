use super::*;
use crate::{controls::{RowBand, grid_zoom::Scale, primary_activation}, i18n::tr};
use oneiron_native_dev::{conversation_time::{absolute, duration_label}, row_band::Waterfall};

fn trigger(item: &Value) -> &'static str {
    tr(match label(&item["trigger"]) {
        "manual" => "手动整理", "request" => "模型主动提炼",
        "evicted" => "提前提炼", "wake" => "自主唤醒", _ => "按轮数自动提炼",
    })
}

const UNCHANGED: &str = "memory-unchanged";

fn folded_extraction(item: &Value) -> bool {
    item["failure"].is_string() || item["changes"].as_array().is_some_and(Vec::is_empty)
}

#[test]
fn bot_feed_folds_failed_and_empty_extractions() {
    assert!(folded_extraction(&json!({"changes":[]})));
    assert!(folded_extraction(&json!({"changes":[],"failure":"失败"})));
    assert!(folded_extraction(&json!({"failure":"失败"})));
    assert!(!folded_extraction(&json!({"changes":[{"operation":"forget"}]})));
    assert!(!folded_extraction(&json!({"turns":3})));
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn memory_tabs_keep_their_bounds_when_filters_change() {
    use crate::controls::content_glass::{self, Frame, visible_bounds};
    struct Host(Entity<BotPanel>, Frame, f32);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            content_glass::collect(div().w(px(self.2)).h(px(480.)).child(self.0.clone()), self.1.clone(), true)
        }
    }
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        content_glass::install(cx);
        let frame = Frame::default();
        let panel = cx.new(|_| {
            let mut p = BotPanel::new(Default::default(), false);
            p.selected = json!({"name":"旅伴","botId":"a"});
            p.show(Page::Memories, Value::Null);
            p
        });
        let host = cx.new(|_| Host(panel.clone(), frame.clone(), 340.));
        let handle = cx.open_window_sync(Default::default(), |window, cx| {
            cx.new(|cx| gpui_base::Root::new(host.clone(), window, cx))
        }).unwrap();
        for width in [340., 960.] {
            host.update(cx, |h, cx| { h.2 = width; cx.notify(); });
            let mut baseline = None;
            for history in [false, true, false] {
                panel.update(cx, |p,cx| {
                    p.facts = json!({"history":history,"cognitive":!history,"items":[]});
                    cx.notify();
                });
                cx.update_window(handle.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                }).unwrap();
                // Refresh, then both tabs, ahead of any conditional controls.
                let buttons = frame.borrow().surfaces.iter().filter_map(|(face,_)| visible_bounds(*face))
                    .filter(|b| b.size.height == px(40.)).take(3).collect::<Vec<_>>();
                assert_eq!(buttons.len(), 3);
                assert_eq!(baseline.get_or_insert_with(|| buttons.clone()), &buttons);
            }
        }
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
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

fn preview(item: &Value, history: bool) -> gpui::SharedString {
    if !history {
        return item["content"].as_str().unwrap_or_else(|| label(&item["summary"])).to_owned().into();
    }
    let mut summary = result(item);
    for change in rows(&item["changes"]).iter().take(3) {
        summary.push_str(&format!("\n{} · {}", change_title(change), label(&change["content"])));
    }
    summary.into()
}

fn font_size(width: f32) -> f32 { (width * 0.077).clamp(15., 22.) }

#[derive(Clone)]
pub(super) struct Preview {
    text: gpui::SharedString,
    time: gpui::SharedString,
    folded: bool,
    measured: Cell<Option<(gpui::Pixels, f32, gpui::Pixels)>>,
}

impl Preview {
    fn height(&self, width: gpui::Pixels, window: &Window) -> gpui::Pixels {
        if let Some((w, scale, h)) = self.measured.get() && width == w && scale == window.scale_factor() { return h; }
        let size = font_size(width.as_f32());
        let run = window.text_style().to_run(self.text.len());
        let wrap = (width - px(26.)).max(px(1.));
        let lines = window.text_system().shape_text(self.text.clone(), px(size), &[run], Some(wrap), Some(10))
            .unwrap_or_default().iter().map(|line| 1 + line.wrap_boundaries().len()).sum::<usize>().clamp(1, 10);
        // 12 px inset, 20 px metadata and optional timestamp, 8 px gaps.
        let chrome = if self.time.is_empty() { 54. } else { 82. };
        let height = px(chrome) + window.pixel_snap(px(size * 1.35)) * lines as f32;
        self.measured.set(Some((width, window.scale_factor(), height)));
        height
    }
}

impl BotPanel {
    pub(super) fn back_to_memories(&mut self) {
        self.show(Page::Memories, Value::Null);
        self.scroll.set_offset(gpui::point(px(0.), self.memory_return));
    }

    pub(super) fn memory_history(&self) -> Value {
        if self.facts["history"] == "wakeup" { json!("wakeup") } else { json!(self.facts["history"] == true) }
    }

    pub(super) fn memories(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let current = self.memory_history();
        let history = current == true;
        let mut tabs = style::actions().w_full().min_w_0();
        for (view, title) in [(json!(false), "长期记忆"), (json!(true), "反思"), (json!("wakeup"), "主动行动记录")] {
            let active = current == view;
            let ink = style::selection_text(title, active, self.palette, window, cx);
            tabs = tabs.child(self.action(title, tr(title), window, cx, move |p, cx| {
                if view != p.memory_history() {
                    p.send("memory", json!({"botId": p.selected["botId"], "history": view, "offset": 0}), cx);
                }
            }).selected(active).text_color(ink).when(active && self.palette == NativePalette::Contrast, |b| b.underline()));
        }
        self.advance_folds(window, cx);
        let fold = self.agent_folds.get(UNCHANGED);
        let expanded = fold.is_some_and(|f| f.open);
        let reveal = fold.map_or(0., |f| f.amount);
        if history {
            let p = self.palette;
            let enabled = self.enabled && self.wire.scope().active;
            let ink = gpui::rgb(p.colors().text).blend(gpui::rgb(p.selection_ink()).opacity(reveal));
            tabs = tabs.child(style::action(UNCHANGED, tr("无变更与失败"), enabled, self.wire.scope().epoch, p, window, cx)
                .h(px(30.)).px_3().text_size(px(15.)).selected(expanded).aria_expanded(expanded)
                .text_color(ink).when(expanded && p == NativePalette::Contrast, |b| b.underline())
                .on_click(cx.listener(|view, event, _, cx| {
                    if primary_activation(event) {
                        view.memory_zoom.anchor.set(None);
                        view.toggle_fold(UNCHANGED.into(), cx);
                        cx.stop_propagation();
                    }
                })));
        }
        // Keep mode-specific controls out of the title row's space distribution.
        let header = style::settings_header(label(&self.selected["name"]), tr("长期记忆"), self.palette)
            .child(self.action("refresh", tr("刷新"), window, cx, |p,cx| p.read_page(0,cx)));
        let mut body = div().w_full().min_w_0().flex().flex_col().gap_3().p_4()
            .text_color(gpui::rgb(self.palette.colors().text)).child(header).child(tabs);
        if current == "wakeup" { return self.wake_records(body, &self.facts, cx); }
        if self.facts["cognitive"] == true {
            body = body.child(self.field("/query", tr("记忆关键词"), false, window, cx))
                .child(style::actions().child(self.action("search-facts", tr("搜索"), window, cx, |p,cx| {
                    let Some(Field::Line(query)) = p.fields.get("/query") else { return; };
                    let query = query.read(cx).value().to_string();
                    p.send("memory", json!({"botId": p.selected["botId"], "offset":0, "query":query}), cx);
                })).child(self.action("all-facts", tr("全部"), window, cx, |p,cx|
                    p.send("memory", json!({"botId": p.selected["botId"], "offset":0}), cx)))
                .child(self.action("new-fact", tr("新增记忆"), window, cx,
                    |p,_| p.show(Page::Fact, json!({"content":"","weight":50,"confidence":100})))));
        }
        let items = rows(&self.facts["items"]);
        let count = items.len();
        // A continuation only adds records. Reuse the original preview and line
        // measurement for every prior card, including hidden history entries.
        let start = self.memory_cards.len();
        if count > start {
            self.memory_zoom.waterfall = None;
            Rc::make_mut(&mut self.memory_cards).extend(items[start..].iter().map(|item| Preview {
                text: preview(item, history), time: clock(item).into(), folded: history && folded_extraction(item),
                measured: Cell::new(None),
            }));
        }
        if count == 0 || (history && reveal == 0. && self.memory_cards.iter().all(|c| c.folded)) {
            return body.when(self.facts["items"].is_array() && self.facts["hasMore"] != true, |d| d.child(style::settings_hint(
                tr(if count > 0 { "暂无可见记录，点「无变更与失败」查看全部。" }
                    else if history { "暂无反思记录。" } else { "暂无本地记忆。" }), self.palette)));
        }
        let flow = self.memory_zoom.waterfall.get_or_insert_with(|| {
            let cards = self.memory_cards.clone();
            Waterfall::new(count, move |width, window| {
                cards.iter().map(|card| (card.height(width, window), card.folded)).collect()
            })
        });
        flow.reveal = reveal;
        let flow = flow.clone();
        let scale = Scale { key: "memory-zoom".into(), base: 244., gap: 12., list: false };
        let side = self.memory_zoom.sample_grid(scale.clone(), &self.scroll, count, self.palette, window, cx);
        let owner = cx.weak_entity();
        let band = RowBand::waterfall(flow, side, scale.gap, move |range, grid, window, cx| {
            owner.update(cx, |view, cx| {
                view.memory_zoom.measured = Some((grid, count, view.scroll.offset().y));
                range.map(|i| view.memory_tile(i, grid.bounds(i).size.width.as_f32(), window, cx)).collect()
            }).unwrap_or_default()
        });
        body.child(band).on_scroll(cx.listener(move |view, event, window, cx| {
            view.memory_zoom.wheel(scale.clone(), &view.scroll, event, view.enabled, window, cx);
        }))
    }

    fn memory_tile(&self, index: usize, side: f32, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let item = &self.facts["items"][index];
        let history = self.facts["history"] == true;
        let meta = if history {
            crate::tr_format!("{} · {} 轮", "{} · {} turns", trigger(item), item["turns"])
        } else if item["weight"].is_number() {
            crate::tr_format!("权重 {} · 置信度 {}", "Weight {} · Confidence {}", item["weight"], item["confidence"])
        } else { label(&item["factType"]).into() };
        let card = &self.memory_cards[index];
        let text = card.text.clone();
        let fold = self.agent_folds.get(UNCHANGED).filter(|_| card.folded);
        let enabled = self.ready() && fold.is_none_or(|f| f.open);
        let p = self.palette;
        let key = item["id"].clone();
        let id = ElementId::from(format!("memory-{}-{history}-{key}", label(&self.selected["botId"])));
        let size = font_size(side);
        let time = card.time.clone();
        let button = style::selection_card(Button::new(id.clone()).disabled(!enabled).cursor_pointer()
            .focus_visible(|s| s.underline()).accessibility_label(format!("{meta} · {text}")), false, p)
            .overflow_hidden().p(px(12.)).gap(px(8.)).text_color(gpui::rgb(p.colors().text))
            .child(div().w_full().flex_none().truncate().text_size(px(14.)).line_height(px(20.)).text_color(gpui::rgb(p.selection_ink())).child(meta))
            .child(div().w_full().flex_1().min_h_0().overflow_hidden().whitespace_normal()
                .text_size(px(size)).line_height(px(size * 1.35)).child(text))
            .when(!time.is_empty(), |b| b.child(div().w_full().flex_none().truncate().text_size(px(14.)).line_height(px(20.)).child(time)));
        style::selection_feedback(button, id, self.wire.scope().epoch, enabled, 15., p, window, cx)
            .opacity(fold.map_or(1., |f| f.amount))
            .on_click(cx.listener(move |view, event, _, cx| {
                if !enabled || !view.ready() || !primary_activation(event) { return; }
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
            |view, _| view.back_to_memories())).child(card)
    }
}
