//! Horizontal bars share a scale across pages. Expanding a bar shows the
//! exact identity and counters without changing any ledger filters.
use super::{charts::{detail, Metric}, count, grouped, model_choices, model_identity, model_label,
    model_matches, panel_style as style, row_identity, Picker, UsagePanel, PAGE_SIZE};
use gpui::{Context, Div, SharedString, Window, div, prelude::*, px, rgb};
use gpui_base::Button;
use serde_json::Value;

fn ranked(v: &Value, key: &str, metric: Metric, provider: Option<&Value>, model: Option<&Value>) -> Vec<usize> {
    let source = &v[key];
    let mut rows: Vec<_> = source.as_array().into_iter().flatten().enumerate()
        .filter_map(|(i, row)| (key != "byModel" || model_matches(row, provider, model)).then_some(i)).collect();
    // The host preserves deterministic identities on ties. Missing values stay after real zeroes.
    let value = |index: usize| metric.value(&source[index]["usage"]);
    rows.sort_by(|&a, &b| value(b).partial_cmp(&value(a)).unwrap());
    rows
}

fn labels(row: &Value, project: bool) -> (String, String) {
    if project {
        let cwd = row["cwd"].as_str().unwrap_or(crate::i18n::tr("未知项目"));
        let folder = cwd.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(cwd);
        (folder.into(), crate::tr_format!("{cwd} · {} 个会话", "{cwd} · {} chats", count(&row["sessions"])))
    } else {
        let summary = row["source"] == "tool-summary";
        let label = match row["modelId"].as_str() {
            None if summary => crate::i18n::tr("工具与摘要").to_owned(),
            id => format!("{}{} · {}", if summary { crate::i18n::tr("工具与摘要 · ") } else { "" },
                id.unwrap_or(crate::i18n::tr("未知模型")), row["provider"].as_str().unwrap_or(crate::i18n::tr("未知提供商"))),
        };
        (label, model_label(&model_identity(row)))
    }
}

impl UsagePanel {
    pub(super) fn reset_ranking(&mut self, index: usize) {
        self.ranks[index] = None;
        self.pages[index] = 0;
        self.expanded[index] = None;
        self.scrolls[index] = Default::default();
    }

    fn model_filters(&self, v: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let enabled = self.state.scope().active;
        let provider = self.provider.as_ref().map(|p| p.as_str().unwrap_or(crate::i18n::tr("未知"))).unwrap_or(crate::i18n::tr("全部"));
        let model = self.model.as_ref().map(model_label).unwrap_or_else(|| crate::i18n::tr("全部").into());
        style::actions().min_w_0()
            .child(self.picker(Picker::Provider, "usage-provider", crate::tr_format!("提供商 · {provider}", "Provider · {provider}"),
                model_choices(v, Picker::Provider, None), enabled, window, cx))
            .child(self.picker(Picker::Model, "usage-model", crate::tr_format!("模型 · {model}", "Model · {model}"),
                model_choices(v, Picker::Model, self.provider.as_ref()), enabled, window, cx))
    }

    pub(super) fn distribution(&mut self, index: usize, v: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let project = index == 0;
        let (key, title) = if project { ("byProject", crate::i18n::tr("项目分布")) } else { ("byModel", crate::i18n::tr("模型分布")) };
        let p = self.palette;
        let c = p.colors();
        let metric = self.metric;
        let filters = (!project).then(|| self.model_filters(v, window, cx));
        let rows = self.ranks[index].get_or_insert_with(|| ranked(v, key, metric, self.provider.as_ref(), self.model.as_ref()));
        let peak = rows.first().and_then(|&i| metric.value(&v[key][i]["usage"])).unwrap_or(0.);
        let pages = rows.len().div_ceil(PAGE_SIZE).max(1);
        let page = self.pages[index].min(pages - 1);
        self.pages[index] = page;
        let heading = crate::tr_format!("{} 项 · 按{}排序", "{} items · Sorted by {}", grouped(rows.len()), metric.label());
        let mut card = style::settings_card(title, &heading, p, cx).flex_basis(px(400.)).flex_grow(1.)
            .children(filters);
        if rows.is_empty() { return card.child(style::settings_hint(crate::i18n::tr("当前筛选暂无记录"), p)); }
        let mut list = style::scroll_viewport(key, &self.scrolls[index], p, cx)
            .w_full().min_w_0().max_h(px(344.)).flex().flex_col().gap_2();
        for (rank, &i) in rows.iter().enumerate().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
            let row = &v[key][i];
            let identity = row_identity(key, row);
            let open = self.expanded[index].as_ref() == Some(&identity);
            let (name, full) = labels(row, project);
            let usage = &row["usage"];
            let value = metric.display(usage);
            let bar = style::slider_track(p, metric.fraction(usage, peak), rgb(if open || rank == 0 {
                p.slider_colors().alert
            } else { p.slider_colors().fill })).w_full().h(px(7.)).overflow_hidden();
            let id = gpui::ElementId::from(SharedString::from(identity.clone()));
            let button = Button::new(id.clone()).accessibility_label(format!("{full} · {} {value}", metric.label()))
                .selected(open).w_full().min_w_0().h(px(36.)).px_2().gap_2().cursor_pointer().text_size(px(18.))
                .focus_visible(|s| s.underline()).text_color(rgb(if open { c.accent } else { c.text }))
                .child(div().text_size(px(16.)).text_color(rgb(c.muted)).child(grouped(rank + 1)))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(div().min_w_0().truncate().child(value)).child(if open { "▴" } else { "▾" });
            let button = style::panel_feedback(button, id, 0, true, false, p, window, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.expanded[index] = (!open).then(|| identity.clone());
                    cx.notify();
                }));
            list = list.child(div().flex_none().w_full().min_w_0().flex().flex_col().gap_1()
                .child(button).child(bar).when(open, |d| d.child(style::settings_hint(&full, p)).child(detail(usage, p))));
        }
        // Stop the page's previous glide on the first packet over a ranking.
        // Its own wheel listener and native fallback get the packet before the boundary.
        let outer = self.page_scroll.clone();
        let (listener, witness) = crate::scroll::wheel_boundary(move || outer.cancel());
        if pages > 1 {
            let mut pager = style::actions();
            for (slot, name, next) in [(0usize, crate::i18n::tr("上一页"), page.checked_sub(1)), (1, crate::i18n::tr("下一页"), (page + 1 < pages).then_some(page + 1))] {
                pager = pager.child(style::action((key, slot), name, next.is_some(), page as u64, p, window, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = next {
                            this.pages[index] = page;
                            this.expanded[index] = None;
                            this.scrolls[index] = Default::default();
                            cx.notify();
                        }
                    })));
            }
            card = card.child(pager.child(format!("{} / {}", grouped(page + 1), grouped(pages))));
        }
        card.child(div().relative().child(listener).child(list).child(witness))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(target_os = "linux")]
    #[test]
    fn wheel_scrolls_only_the_hovered_ranking_even_at_its_edges() {
        use gpui::{AnyWindowHandle, PlatformInput, ScrollDelta, ScrollEvent, WindowBounds, WindowOptions, bounds, point, size};
        use std::{cell::Cell, rc::Rc};

        gpui_platform::headless().run(|cx| {
            gpui_base::init(cx);
            let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds(
                point(px(0.), px(0.)), size(px(1100.), px(760.))))), ..Default::default() };
            let win = cx.open_window_sync(options, |window, cx| cx.new(|cx| {
                let mut panel = UsagePanel::new(Rc::new(Cell::new(0)), window, cx);
                let rows: Vec<_> = (0..12).map(|i| json!({"cwd":format!("/work/{i}"), "provider":"mock",
                    "modelId":format!("model-{i}"), "usage":{"total":i}})).collect();
                panel.snapshot = Some(Rc::new(json!({"byProject":rows, "byModel":rows})));
                panel
            })).unwrap();
            AnyWindowHandle::from(win).update(cx, |view, window, cx| {
                let panel = view.downcast::<UsagePanel>().unwrap();
                let page = panel.read(cx).page_scroll.clone();
                let [projects, models] = panel.read(cx).scrolls.each_ref().map(|scroll| scroll.native());
                window.refresh();
                window.draw(cx).clear(cx);
                let mut wheel = |position, delta| {
                    let event = ScrollEvent { position, delta, ..Default::default() };
                    // Stage a page glide before each outward packet over a ranking.
                    if matches!(delta, ScrollDelta::Lines(_)) { assert!(page.host_wheel(&event, window)); }
                    window.dispatch_event(PlatformInput::Scroll(event), cx);
                    assert_eq!(page.advance_host(true), (false, false));
                    window.refresh();
                    window.draw(cx).clear(cx);
                };
                let pixels = |dy| ScrollDelta::Pixels(point(px(0.), px(dy)));
                let margin = point(px(8.), px(100.));
                // Leave the page room to move in both directions behind the lists.
                let top = projects.bounds().top();
                wheel(margin, pixels(-2000.));
                let bottom = projects.bounds().top();
                wheel(margin, pixels(60.));
                let resting = projects.bounds().top();
                assert!(bottom < resting && resting < top);
                for (list, peer) in [(&projects, &models), (&models, &projects)] {
                    let position = list.bounds().center();
                    let other = peer.offset();
                    wheel(position, ScrollDelta::Lines(point(0., 1.)));
                    assert_eq!(list.offset().y, px(0.));
                    assert_eq!(projects.bounds().top(), resting);
                    wheel(position, pixels(-24.));
                    assert_eq!(list.offset().y, px(-24.));
                    assert_eq!(projects.bounds().top(), resting);
                    wheel(position, pixels(-2000.));
                    wheel(position, ScrollDelta::Lines(point(0., -1.)));
                    assert_eq!(list.offset().y, -list.max_offset().y);
                    assert_eq!(peer.offset(), other);
                    assert_eq!(projects.bounds().top(), resting);
                }
            }).unwrap();
            cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
        });
    }

    #[test]
    fn metric_and_exact_model_filter_rank_full_snapshot_before_paging() {
        let snapshot = json!({"byModel":[
            {"provider":"a","modelId":"m","usage":{"total":20,"costUsd":1}},
            {"provider":"b","modelId":"m","usage":{"total":2,"costUsd":9}},
            {"source":"tool-summary","usage":{"total":0}}
        ]});
        let row = |metric| &snapshot["byModel"][ranked(&snapshot, "byModel", metric, None, None)[0]];
        assert_eq!(row(Metric::Tokens)["provider"], "a");
        assert_eq!(row(Metric::Cost)["provider"], "b");
        let rows = ranked(&snapshot, "byModel", Metric::Cost, Some(&json!("a")), None);
        assert_eq!(rows, [0]);
        assert_eq!(labels(&snapshot["byModel"][2], false).0, "工具与摘要");
    }
}
