//! The library keeps its own scroll/selection; the inspector follows the active original or entity.
use super::*;
use crate::i18n::tr;
use gpui::AvailableSpace;

mod graph;
use crate::{controls::slider::{SliderInput, capture_pointer}, workspace_dock::Axis};

#[derive(Clone, Copy, PartialEq)]
enum Tab { Details, Graph }

#[derive(Default)]
pub(in crate::creation) struct State {
    tab: Option<Tab>,
    scroll: ScrollHandle,
    index: graph::Index,
    current: String,
    camera: graph::Camera,
    entity: bool,
    sizes: [Option<f32>; 2],
    drag: Option<(bool, Pixels, f32, Option<f32>)>,
}

impl State {
    fn toggle(&mut self, tab: Tab) {
        self.drag = None;
        self.camera.cancel();
        self.tab = (self.tab != Some(tab)).then_some(tab);
        self.scroll.set_offset(Default::default());
    }
}

fn shifted(stacked: bool, start: f32, delta: f32, available: f32) -> f32 {
    let (value, min, leave) = if stacked { (start + delta, 184., 120.) } else { (start - delta, 304., 260.) };
    value.clamp(min, (available - leave).max(min))
}

#[test]
fn resizing_preserves_room_for_the_grid() {
    assert_eq!(shifted(false, 400., -120., 900.), 520.);
    assert_eq!(shifted(false, 400., -900., 900.), 640.);
    assert_eq!(shifted(true, 200., 100., 600.), 300.);
    assert_eq!(shifted(true, 200., -100., 600.), 184.);
}

fn selected(form: &Value) -> Option<&str> {
    let ids = form["assetIds"].as_object()?;
    if let Some(anchor) = form["assetAnchor"].as_str().filter(|id| ids.get(*id) == Some(&Value::Bool(true))) {
        return Some(anchor);
    }
    ids.iter().find_map(|(id, checked)| (checked == true).then_some(id.as_str()))
}

impl CreationPanel {
    pub(in crate::creation) fn graph_open(&self) -> bool {
        self.asset_grid.inspector.tab == Some(Tab::Graph)
    }

    pub(in crate::creation) fn show_graph(&mut self, open: bool) {
        if self.graph_open() != open { self.asset_grid.inspector.toggle(Tab::Graph); }
    }

    fn details_title(&self) -> &'static str {
        if self.entity_target() { tr("实体详情") } else { tr("素材详情") }
    }

    pub(super) fn inspector_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut controls = style::actions();
        for (tab, key, title) in [(Tab::Details, "library-details", self.details_title()), (Tab::Graph, "library-graph", tr("关系图谱"))] {
            let active = self.asset_grid.inspector.tab == Some(tab);
            let toggle = self.action(key, title, window, cx, move |this, _| this.asset_grid.inspector.toggle(tab))
                .aria_expanded(active).px_2().h(px(34.)).text_size(type_px(16.));
            controls = controls.child(studio::active(toggle, active, self.palette, window, cx));
        }
        controls
    }

    fn inspector_divider(&self, stacked: bool, extent: f32, available: f32, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        use studio::DividerInput::*;
        let axis = if stacked { Axis::Y } else { Axis::X };
        let title = if stacked { tr("上下调整面板高度") } else { tr("左右调整面板宽度") };
        let id = gpui::ElementId::from("library-split");
        let bar = self.studio_divider(id.clone(), axis, title, move |this, input| {
            let state = &mut this.asset_grid.inspector;
            let saved = &mut state.sizes[stacked as usize];
            match input {
                Grab { double: true, .. } => { state.drag = None; *saved = None; }
                Grab { at, .. } => state.drag = Some((stacked, at, extent, *saved)),
                Step(delta) => *saved = Some(shifted(stacked, extent, delta, available)),
            }
        }, window, cx);
        let owner = cx.weak_entity();
        let p = self.palette;
        let (bar, lift) = style::feedback(bar, id, self.wire.scope().epoch, self.ready(), p, window, cx);
        bar.relative().flex().items_center().justify_center()
            .child(div().rounded_full().bg(rgb(p.colors().muted).blend(rgb(p.selection_ink()).opacity(lift)))
                .map(|g| if stacked { g.w(px(36.)).h(px(3.)) } else { g.w(px(3.)).h(px(36.)) }))
            .child(canvas(|_, _, _| (), move |_, _, window, _| {
                capture_pointer(window, move |input, pos, cx| owner.update(cx, |this, cx| {
                    let state = &mut this.asset_grid.inspector;
                    let Some((vertical, at, start, old)) = state.drag else { return false };
                    let here = if vertical { pos.y } else { pos.x };
                    state.sizes[vertical as usize] = if vertical != stacked || matches!(input, SliderInput::Cancel) { old }
                        else { Some(shifted(stacked, start, (here - at).as_f32(), available)) };
                    if vertical != stacked || !matches!(input, SliderInput::Preview(_)) { state.drag = None; }
                    cx.notify();
                    true
                }).unwrap_or(false));
            }).absolute().inset_0().size_full())
    }

    pub(super) fn with_inspector(&mut self, content: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(tab) = self.asset_grid.inspector.tab else { return content };
        let entity = self.entity_target();
        let id = selected(&self.form).unwrap_or_default();
        let project = &self.data["project"];
        let state = &mut self.asset_grid.inspector;
        let item = if id.is_empty() { None } else {
            if !entity || tab == Tab::Graph { state.index.sync(project); }
            if entity { studio::find(&project["entities"], id) } else { state.index.asset(project, id) }
        };
        if state.current != id || state.entity != entity {
            state.entity = entity;
            state.index.orbit = None;
            state.camera = Default::default();
            state.current = id.to_owned();
            state.scroll.set_offset(Default::default());
        }
        if tab == Tab::Graph && state.index.orbit.is_none() && let Some(item) = item {
            state.index.orbit = Some(state.index.stars(project, item, entity));
        }
        let scroll = state.scroll.clone();
        let p = self.palette;
        let title = match tab { Tab::Details => self.details_title(), Tab::Graph => tr("关系图谱") };
        let switch = self.action("inspector-switch", match tab { Tab::Details => tr("关系图谱"), Tab::Graph => self.details_title() }, window, cx,
            move |this, _| this.asset_grid.inspector.toggle(if tab == Tab::Graph { Tab::Details } else { Tab::Graph }));
        let header = style::actions().flex_none().justify_between().child(studio::heading(title))
            .child(switch.h(px(32.)).px_2().text_size(type_px(14.)))
            .child(self.action("inspector-close", tr("收起"), window, cx, move |this, _| this.asset_grid.inspector.toggle(tab))
                .h(px(32.)).px_2().text_size(type_px(14.)));
        let body = match (tab, item) {
            (_, None) => studio::caption(if entity { tr("请选择实体") } else { tr("请选择素材") }, p).self_center().py_4(),
            (Tab::Details, Some(item)) if entity => self.entity_details(item, window, cx),
            (Tab::Details, Some(asset)) => self.original_details(asset, window, cx),
            (Tab::Graph, Some(asset)) => self.relation_graph(asset, entity, window, cx),
        };
        let body = motion::page("library-inspector-tab", tab as usize, body, p, window, cx);
        let pane = style::settings_surface(p, cx).size_full().p_3().gap_2().overflow_hidden().child(header)
            .child(div().id("library-inspector-scroll").flex_1().min_h_0().w_full().flex().flex_col()
                .when(tab == Tab::Details, |d| d.smooth_y(window, cx, Some(&scroll)))
                .child(if tab == Tab::Graph { body.flex_1().min_h_0() } else { body.flex_none() }));
        let viewport = self.scroll.bounds().size;
        let width = viewport.width.as_f32();
        let stacked = width < 660.;
        let available = if stacked { viewport.height.as_f32() } else { width };
        let default = if stacked { (available * 0.5).clamp(184., 440.) } else { (width * 0.32).clamp(304., 440.) };
        let extent = shifted(stacked, self.asset_grid.inspector.sizes[stacked as usize].unwrap_or(default), 0., available);
        let divider = self.inspector_divider(stacked, extent, available, window, cx);
        let layout = div().w_full().min_w_0().flex().flex_grow(1.).flex_shrink_0();
        if stacked {
            return layout.flex_col().child(div().w_full().h(px(extent)).flex_none().child(pane)).child(divider).child(content);
        }
        let pane = div().size_full().flex().child(divider).child(div().min_w_0().flex_1().h_full().child(pane));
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
            .child(div().w(px(extent + Axis::X.strip_width())).flex_none().relative().child(slot))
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
