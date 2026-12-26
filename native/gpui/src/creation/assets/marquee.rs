//! Library gestures use the same measured slots as keyboard navigation, including offscreen rows.
use super::*;
use gpui::{Bounds, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Point};
use std::{rc::Weak, time::{Duration, Instant}};

type Position = Point<Pixels>;

#[derive(Default)]
pub(in crate::creation) struct State {
    layout: Option<Layout>,
    sweep: Option<Sweep>,
    edge: Option<Instant>,
    hover: Option<Hover>,
}

struct Layout {
    grid: RowGrid,
    first: usize,
    order: Rc<Vec<usize>>,
}

struct Sweep {
    // Relative to slot zero, so scrolling moves the starting point with the grid.
    start: Position,
    pointer: Position,
    original: Value,
    toggle: bool,
    moved: bool,
}

struct Hover {
    source: Weak<drag::Source>,
    slot: usize,
    since: Instant,
    opened_at: Option<Position>,
}

impl Layout {
    fn slots(&self, rect: Bounds<Pixels>) -> std::ops::Range<usize> {
        let count = self.first + self.order.len();
        let row = |p| self.grid.nearest(p, count).unwrap_or(0) / self.grid.columns;
        row(rect.origin) * self.grid.columns..((row(rect.bottom_right()) + 1) * self.grid.columns).min(count)
    }

    fn hit(&self, at: Position, viewport: Bounds<Pixels>, placement: &layout::Layout) -> Option<usize> {
        self.slots(viewport).rev().find(|&i| placement.slot(self.grid, i).contains(&at))
    }

    fn rect(&self, sweep: &Sweep) -> Bounds<Pixels> {
        let a = self.grid.bounds(0).origin + sweep.start;
        let b = sweep.pointer;
        Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x) + px(1.), a.y.max(b.y) + px(1.)))
    }

    fn selected(&self, sweep: &Sweep, assets: &[Value], viewport: Bounds<Pixels>, placement: &layout::Layout) -> (Value, Value) {
        let rect = self.rect(sweep);
        let span = self.slots(rect);
        let visible = self.slots(viewport);
        let start = span.start.min(visible.start).max(self.first);
        let mut ids = sweep.original.clone();
        let mut anchor = Value::Null;
        for slot in start..span.end.max(visible.end) {
            if !placement.slot(self.grid, slot).intersects(&rect) { continue; }
            let Some(asset) = assets.get(self.order[slot - self.first]) else { continue };
            let id = studio::id(asset);
            let add = !sweep.toggle || sweep.original[id] != true;
            ids[id] = json!(add);
            if add { anchor = json!(id); }
        }
        (ids, anchor)
    }
}

fn speed(view: Bounds<Pixels>, at: Position) -> f32 {
    if !view.contains(&at) { return 0.; }
    let band = (view.size.height.as_f32() / 3.).min(60.).max(1.);
    let ramp = |d: Pixels| (1. - d.as_f32() / band).max(0.).powi(2);
    980. * (ramp(at.y - view.top()) - ramp(view.bottom() - at.y))
}

impl CreationPanel {
    pub(super) fn marquee_area(&mut self, area: Div, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let owner = cx.weak_entity();
        area.relative().on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
            let Some(layout) = &this.asset_grid.marquee.layout else { return };
            if !this.ready() || layout.hit(event.position, this.scroll.bounds(), &this.asset_grid.layout).is_some() { return; }
            let start = event.position - layout.grid.bounds(0).origin;
            let toggle = event.modifiers.control || event.modifiers.platform;
            this.select_kind(false);
            this.reset_asset_editor();
            this.form["pickedFolder"] = Value::Null;
            if !toggle && !event.modifiers.shift {
                this.form["assetIds"] = Value::Null;
                this.form["assetAnchor"] = Value::Null;
            }
            this.asset_grid.marquee.sweep = Some(Sweep {
                start, pointer: event.position, original: this.form["assetIds"].clone(), toggle, moved: false,
            });
            cx.notify();
        })).child(canvas(|_, _, _| (), move |bounds, _, window, cx| {
            let Some(entity) = owner.upgrade() else { return };
            let view = entity.read(cx);
            let state = &view.asset_grid.marquee;
            if let (Some(layout), Some(sweep)) = (&state.layout, &state.sweep) && sweep.moved {
                let rect = layout.rect(sweep).intersect(&bounds).intersect(&view.scroll.bounds());
                if !rect.is_empty() {
                    let ink = rgb(view.palette.selection_ink());
                    window.paint_quad(fill(rect, ink.opacity(0.15)));
                    window.paint_quad(gpui::outline(rect, ink, gpui::BorderStyle::Solid));
                }
            }
            // Register even before the press: quick drags can finish within a single frame.
            let moving = owner.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if !phase.capture() { return; }
                let Some(view) = moving.upgrade() else { return };
                if view.read(cx).asset_grid.marquee.sweep.is_none() { return; }
                view.update(cx, |this, cx| {
                    if event.pressed_button == Some(MouseButton::Left) { this.sweep_to(event.position); }
                    else { this.asset_grid.marquee.sweep = None; }
                    cx.notify();
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if !phase.capture() || event.button != MouseButton::Left { return; }
                let _ = owner.update(cx, |this, cx| {
                    if this.asset_grid.marquee.sweep.is_none() { return; }
                    this.sweep_to(event.position);
                    this.asset_grid.marquee.sweep = None;
                    cx.notify();
                });
            });
        }).absolute().size_full())
    }

    fn sweep_to(&mut self, pointer: Position) -> bool {
        let state = &mut self.asset_grid.marquee;
        let (Some(layout), Some(sweep)) = (&state.layout, &mut state.sweep) else { return false };
        sweep.moved |= pointer != sweep.pointer;
        if !sweep.moved { return false; }
        sweep.pointer = pointer;
        let (ids, anchor) = layout.selected(sweep, rows(&self.data["project"]["assets"]), self.scroll.bounds(), &self.asset_grid.layout);
        if self.form["assetIds"] == ids { return false; }
        self.form["assetIds"] = ids;
        self.form["assetAnchor"] = anchor;
        true
    }

    pub(super) fn marquee_layout(&mut self, grid: RowGrid, first: usize, order: Rc<Vec<usize>>, window: &mut Window, cx: &mut Context<Self>) {
        let source = drag::source(self, window, cx);
        let state = &mut self.asset_grid.marquee;
        state.layout = Some(Layout { grid, first, order });
        if !window.is_window_active() || source.is_some() { state.sweep = None; }
        if source.is_none() || !window.is_window_active() { state.hover = None; }
        let sweeping = state.sweep.as_ref().is_some_and(|s| s.moved);
        if !window.is_window_active() || (!sweeping && source.is_none()) { state.edge = None; return; }
        let pointer = window.mouse_position();
        let viewport = self.scroll.bounds().intersect(&window.content_mask().bounds);
        let now = Instant::now();
        let velocity = speed(viewport, pointer);
        let offset = self.scroll.offset();
        let elapsed = state.edge.replace(now).map_or(1. / 60., |last| (now - last).as_secs_f32().min(0.05));
        let y = (offset.y + px(velocity * elapsed)).clamp(-self.scroll.max_offset().y, px(0.));
        if velocity != 0. && y != offset.y {
            self.scroll.set_offset(point(offset.x, y));
            state.hover = None;
            window.request_animation_frame();
        } else {
            state.edge = None;
            if let Some(source) = source {
                let slot = state.layout.as_ref().and_then(|l| l.hit(pointer, viewport, &self.asset_grid.layout))
                    .filter(|&i| i < first && viewport.contains(&pointer));
                let Some(slot) = slot else { state.hover = None; return };
                if let Some(previous) = &state.hover && previous.source.ptr_eq(&source)
                    && previous.opened_at == Some(pointer) { return; }
                if !state.hover.as_ref().is_some_and(|h| h.source.ptr_eq(&source) && h.slot == slot && h.opened_at.is_none()) {
                    state.hover = Some(Hover { source: source.clone(), slot, since: now, opened_at: None });
                }
                let hover = state.hover.as_mut().unwrap();
                if now - hover.since < Duration::from_millis(550) { window.request_animation_frame(); return; }
                hover.opened_at = Some(pointer);
                // Commit after prepaint so the current band keeps its original page and order.
                let target = self.asset_grid.layout.slot(grid, slot).intersect(&viewport);
                cx.on_next_frame(window, move |this, window, cx| {
                    if !drag::source(this, window, cx).is_some_and(|token| token.ptr_eq(&source))
                        || !window.is_window_active() || !target.contains(&window.mouse_position()) { return; }
                    let parent = library_parent(&this.form);
                    let query = this.value("asset-search", cx).trim().to_lowercase();
                    let tree = rows(&this.data["assetTree"]);
                    let folders = matching_folders(tree, parent, &this.form, &query);
                    let Some(&index) = folders.get(slot) else { return };
                    let folder = studio::id(&tree[index]).to_owned();
                    this.visit_asset_folder(&folder);
                    cx.notify();
                });
            }
        }
        if sweeping && self.sweep_to(pointer) { window.request_animation_frame(); }
    }
}

fn library_parent(form: &Value) -> &str {
    form["assetFolder"].as_str().or(form["assetGroup"].as_str()).filter(|&id| id != "folder:").unwrap_or("")
}

#[test]
fn edge_scroll_speeds_up_only_inside_the_viewport() {
    let viewport = Bounds::new(point(px(20.), px(40.)), size(px(200.), px(240.)));
    let at = |y| speed(viewport, point(px(30.), px(y)));
    assert_eq!(at(39.), 0.);
    assert_eq!(at(160.), 0.);
    assert!(at(41.) > at(70.) && at(70.) > 0.);
    assert_eq!(at(41.), -at(279.));
}
