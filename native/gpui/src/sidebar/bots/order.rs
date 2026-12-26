//! Same window capture and insertion line as the session tree. Directory order
//! is a display preference; keep the backend roster and current chat untouched.
use super::*;
use crate::{controls::{RowBand, RowGrid}, topbar::HOLD};
use gpui::{AnyElement, App, Bounds, ClickEvent, MouseButton, Pixels, Point};
use std::ops::Range;

pub(in crate::sidebar) struct Drag {
    pub(in crate::sidebar) start: Instant,
    pub(in crate::sidebar) origin: Point<Pixels>,
    pub(in crate::sidebar) pointer: Point<Pixels>,
    section: &'static str,
    ids: Rc<[String]>,
    from: usize,
    grab: Pixels,
    frame: Option<(RowGrid, Bounds<Pixels>)>,
}

impl Drag {
    pub(in crate::sidebar) fn landing(&self, at: Point<Pixels>) -> Option<(usize, Bounds<Pixels>)> {
        let (grid, clip) = self.frame?;
        let index = grid.nearest(at, self.ids.len())?;
        let face = grid.bounds(index).intersect(&clip);
        if !face.contains(&at) { return None; }
        let after = at.y >= face.center().y;
        let to = row_drag::destination(self.from, index, after)?;
        Some((to, row_drag::insertion_line(face, after)))
    }
}

impl SidebarView {
    pub(in crate::sidebar) fn drop_bot(&mut self, drag: Drag, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if drag.start.elapsed() < HOLD { return; }
        self.bots.skip_click = true;
        cx.notify();
        if !self.row_window_presented(window) || self.session_marks_blocked { return; }
        let Some((to, _)) = drag.landing(at) else { return; };
        let mut ids = drag.ids.to_vec();
        let id = ids.remove(drag.from);
        ids.insert(to, id);
        self.tree.layout.bots.insert(drag.section.into(), ids.into_iter().enumerate().map(|(i, id)| (id, i)).collect());
        self.save_sidebar_layout(cx);
        window.refresh();
    }
}

pub(crate) struct BotList<'a> {
    owner: Entity<SidebarView>,
    layout: &'a SidebarLayout,
    drag: &'a mut Option<Drag>,
}

pub(crate) struct BotRow {
    rail: Entity<SidebarView>,
    section: &'static str,
    ids: Rc<[String]>,
    index: usize,
    top: Pixels,
    pub pulse: Option<f32>,
    enabled: bool,
}

impl BotRow {
    pub fn running(&self, path: &str, cx: &App) -> bool { self.rail.read(cx).tree.path_running(path) }

    pub fn bind_bot(self, panel: Entity<BotPanel>, card: crate::p4_models::panel_style::Projected<Button>,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
        let rail = self.rail.clone();
        let id = self.ids[self.index].clone();
        let open = move |anchor, window: &mut Window, cx: &mut App| {
            rail.update(cx, |view, cx| view.open_bot_menu(panel.clone(), &id, anchor, window, cx));
            window.prevent_default();
            cx.stop_propagation();
        };
        let mouse = open.clone();
        let top = self.top;
        let card = card.capture_any_mouse_down(move |event, window, cx| {
            if event.button == MouseButton::Right { mouse(event.position, window, cx); }
        }).on_key_down(move |event, window, cx| {
            if super::super::session_menu::menu_key(event) { open(gpui::point(px(24.), top + px(34.)), window, cx); }
        });
        self.bind(card, click)
    }

    pub fn bind(self, card: crate::p4_models::panel_style::Projected<Button>,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
        let owner = self.rail.clone();
        card.capture_any_mouse_down(move |event, window, cx| {
            if event.button != MouseButton::Left { return; }
            self.rail.update(cx, |view, cx| {
                view.bots.skip_click = false;
                if !self.enabled || self.ids.len() < 2 || !view.row_window_presented(window) || view.session_marks_blocked { return; }
                view.bots.scroll.cancel();
                view.bots.drag = Some(Drag { start: Instant::now(), origin: event.position, pointer: event.position,
                    section: self.section, ids: self.ids.clone(), from: self.index, grab: event.position.y - self.top, frame: None });
                cx.notify();
            });
        }).on_click(move |event, window, cx| {
            if matches!(event, ClickEvent::Mouse(_)) && owner.read(cx).bots.skip_click { return; }
            click(event, window, cx);
        }).with_images()
    }
}

impl<'a> BotList<'a> {
    pub(super) fn new(owner: Entity<SidebarView>, layout: &'a SidebarLayout, drag: &'a mut Option<Drag>) -> Self {
        if let Some(active) = drag { active.frame = None; }
        Self { owner, layout, drag }
    }

    pub fn band(&mut self, section: &'static str, mut rows: Vec<(usize, String)>, enabled: bool, panel: Entity<BotPanel>,
        build: impl Fn(&BotPanel, usize, BotRow, &mut Window, &mut Context<BotPanel>) -> AnyElement + 'static) -> AnyElement {
        if let Some(ranks) = self.layout.bots.get(section) {
            rows.sort_by_key(|(_, id)| ranks.get(id).copied().unwrap_or(usize::MAX));
        }
        let (indices, ids): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let ids: Rc<[String]> = ids.into();
        let rail = self.owner.clone();
        let mut floating = None;
        if let Some(drag) = self.drag && drag.section == section {
            if !enabled || drag.ids != ids { *self.drag = None; }
            else if drag.start.elapsed() >= HOLD { floating = Some(drag.from); }
        }
        RowBand::new(ids.len(), 68., 8., move |range: Range<usize>, grid, window, cx| {
            let clip = window.content_mask().bounds;
            let palette = if rail.read(cx).forced_colors { NativePalette::Contrast } else { NativePalette::default() };
            let grabbed = rail.update(cx, |view, _| {
                let drag = view.bots.drag.as_mut().filter(|d| d.section == section && floating.is_some())?;
                drag.frame = Some((grid, clip));
                let y = drag.pointer.y - drag.grab;
                Some((y, view.sort_pulse()))
            });
            panel.update(cx, |panel, cx| range.map(|index| {
                let rect = grid.bounds(index);
                let target = rect.top() - grid.bounds(0).top();
                let drag = grabbed.filter(|_| Some(index) == floating);
                let y = drag.map_or(target, |(top, _)| top - grid.bounds(0).top());
                let timing = crate::controls::motion_timing(if drag.is_some() { 0 } else { 220 }, palette, window, cx);
                let key = format!("{section}-{enabled}-slot-{}", ids[index]);
                let offset = px(gpui_base::motion::transition(key, y.as_f32(), timing, window, cx)) - target;
                let row = BotRow { rail: rail.clone(), section, ids: ids.clone(), index, top: rect.top() + offset,
                    pulse: drag.map(|(_, pulse)| pulse), enabled };
                div().size_full().relative().child(div().absolute().top(offset).size_full()
                    .child(build(panel, indices[index], row, window, cx))).into_any_element()
            }).collect())
        }).floating(floating).into_any_element()
    }
}
