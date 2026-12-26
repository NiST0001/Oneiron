//! The library keeps its own scroll/selection; the inspector follows the active original.
use super::*;
use crate::i18n::tr;
use gpui::AvailableSpace;

mod graph;

#[derive(Clone, Copy, PartialEq)]
enum Tab { Details, Graph }

#[derive(Default)]
pub(in crate::creation) struct State {
    tab: Option<Tab>,
    scroll: ScrollHandle,
    index: graph::Index,
    current: String,
}

impl State {
    fn toggle(&mut self, tab: Tab) {
        self.tab = (self.tab != Some(tab)).then_some(tab);
        self.scroll.set_offset(Default::default());
    }
}

fn selected(form: &Value) -> Option<&str> {
    let ids = form["assetIds"].as_object()?;
    if let Some(anchor) = form["assetAnchor"].as_str().filter(|id| ids.get(*id) == Some(&Value::Bool(true))) {
        return Some(anchor);
    }
    ids.iter().find_map(|(id, checked)| (checked == true).then_some(id.as_str()))
}

impl CreationPanel {
    pub(super) fn inspector_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut controls = style::actions();
        for (tab, key, title) in [(Tab::Details, "library-details", tr("素材详情")), (Tab::Graph, "library-graph", tr("关系图谱"))] {
            let active = self.asset_grid.inspector.tab == Some(tab);
            let toggle = self.action(key, title, window, cx, move |this, _| this.asset_grid.inspector.toggle(tab))
                .aria_expanded(active).px_3();
            controls = controls.child(studio::active(toggle, active, self.palette, window, cx));
        }
        controls
    }

    pub(super) fn with_inspector(&mut self, content: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(tab) = self.asset_grid.inspector.tab else { return content };
        if self.entity_target() { return content; }
        let id = selected(&self.form).unwrap_or_default();
        let project = &self.data["project"];
        let state = &mut self.asset_grid.inspector;
        let asset = (!id.is_empty()).then(|| {
            state.index.sync(project);
            state.index.asset(project, id)
        }).flatten();
        if state.current != id {
            state.current = id.to_owned();
            state.scroll.set_offset(Default::default());
        }
        let scroll = state.scroll.clone();
        let p = self.palette;
        let title = match tab { Tab::Details => tr("素材详情"), Tab::Graph => tr("关系图谱") };
        let switch = self.action("inspector-switch", match tab { Tab::Details => tr("关系图谱"), Tab::Graph => tr("素材详情") }, window, cx,
            move |this, _| this.asset_grid.inspector.toggle(if tab == Tab::Graph { Tab::Details } else { Tab::Graph }));
        let header = style::actions().flex_none().justify_between().child(studio::heading(title))
            .child(switch.h(px(32.)).px_2().text_size(type_px(14.)))
            .child(self.action("inspector-close", tr("收起"), window, cx, move |this, _| this.asset_grid.inspector.toggle(tab))
                .h(px(32.)).px_2().text_size(type_px(14.)));
        let body = match (tab, asset) {
            (_, None) => studio::caption(tr("请选择素材"), p).self_center().py_4(),
            (Tab::Details, Some(asset)) => self.original_details(asset, window, cx),
            (Tab::Graph, Some(asset)) => self.relation_graph(asset, window, cx),
        };
        let body = motion::page("library-inspector-tab", tab as usize, body, p, window, cx);
        let pane = style::settings_surface(p, cx).size_full().p_3().gap_2().overflow_hidden().child(header)
            .child(div().id("library-inspector-scroll").flex_1().min_h_0().w_full().flex().flex_col()
                .smooth_y(window, cx, Some(&scroll)).child(body.flex_none()));
        let viewport = self.scroll.bounds().size;
        let width = viewport.width.as_f32();
        let layout = div().w_full().min_w_0().flex().flex_grow(1.).flex_shrink_0().gap_3();
        if width < 660. {
            return layout.flex_col().child(div().w_full().h((viewport.height * 0.42).clamp(px(184.), px(340.))).flex_none().child(pane)).child(content);
        }
        // The outer workspace scrolls through the entire grid. Pin the independent
        // scrollport to the *visible* part of its column, including during wheel motion.
        let slot = canvas(move |bounds, window, cx| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.is_empty() { return None; }
            let mut pane = pane.into_any_element();
            pane.layout_as_root(visible.size.map(AvailableSpace::Definite), window, cx);
            pane.prepaint_at(visible.origin, window, cx);
            Some(pane)
        }, |_, pane, window, cx| {
            if let Some(mut pane) = pane { pane.paint(window, cx); }
        }).absolute().inset_0().size_full();
        layout.child(div().min_w_0().flex_1().flex().flex_col().child(content))
            .child(div().w(px((width * 0.32).clamp(304., 440.))).flex_none().relative().child(slot))
            .min_h(px(310.))
    }

    fn original_details(&self, asset: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let id = studio::id(asset).to_owned();
        let open = style::action("inspect-original", if asset["kind"] == "text" { tr("打开文本") } else { tr("全屏查看") },
            self.ready(), self.wire.scope().epoch, p, window, cx).text_size(type_px(16.))
            .on_click(cx.listener(move |this, event, window, cx| {
                if this.ready() && primary_activation(event) {
                    this.view_original(&id, window, cx);
                    cx.stop_propagation();
                }
            }));
        let mut body = div().flex().flex_col().gap_2().min_w_0().w_full()
            .child(studio::heading(file_name(asset))).child(studio::caption(&media_info(asset), p));
        if let Some(path) = asset["thumbnail"].as_str().filter(|s| !s.is_empty()) {
            body = body.child(self.thumb(path, 256., 160.).max_w_full().self_center());
        } else if !rows(&asset["waveform"]).is_empty() {
            body = body.child(waveform(rows(&asset["waveform"]), p.colors().text, 64.));
        }
        body = body.child(style::actions().child(open).child(self.inspect_location(asset, "inspect-folder", tr("打开所在目录"), window, cx)))
            .child(studio::caption(&format!("ID · {}", studio::id(asset)), p))
            .child(studio::caption(label(&asset["path"]), p));
        let tags = tags(asset).collect::<Vec<_>>();
        if !tags.is_empty() {
            body = body.child(style::actions().children(tags.into_iter().map(|tag|
                div().flex().items_center().gap_1().child(self.tag_dot(tag)).child(tag.to_owned()))));
        }
        for link in rows(&asset["links"]) {
            let folder = label(link).to_owned();
            let path = self.data["assetDirectories"][&folder].as_str().unwrap_or(&folder);
            body = body.child(self.action(format!("inspect-link-{folder}"), &format!("↗ {path}"), window, cx,
                move |this, _| this.visit_asset_folder(&folder)).text_size(type_px(15.)));
        }
        for job in self.asset_grid.inspector.index.producers(&self.data["project"], asset) {
            body = body.child(self.inspect_job(job, window, cx)).child(studio::caption(&jobs::requested(job), p));
            if let Some(prompt) = job["input"]["prompt"].as_str().filter(|s| !s.is_empty()) {
                body = body.child(studio::heading(tr("任务提示词"))).child(div().w_full().text_size(type_px(16.)).child(prompt.to_owned()));
            }
        }
        body
    }
}
