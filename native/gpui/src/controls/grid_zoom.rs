//! Shared, pointer-anchored zoom for measured card grids.
use super::{RowGrid, motion_timing};
use crate::theme::NativePalette;
use gpui::{App, ElementId, Pixels, ScrollDelta, ScrollEvent, ScrollHandle, Window, point, px};
use oneiron_native_dev::row_band::{SquareSide, Waterfall};
use std::cell::Cell;

const MIN_ZOOM: i32 = -2;
const MAX_ZOOM: i32 = 4;

#[derive(Clone)]
pub(crate) struct Scale {
    pub key: ElementId,
    pub base: f32,
    pub gap: f32,
    pub list: bool,
}

impl Scale {
    fn size(&self, level: i32) -> f32 { self.base * 1.3_f32.powi(level) }
}

#[derive(Default)]
pub(crate) struct Zoom {
    #[cfg(feature = "creation")]
    pub(crate) scroll: ScrollHandle,
    zoom: i32,
    pub(crate) anchor: Cell<Option<(usize, f32)>>,
    pixels: f32,
    pub(crate) measured: Option<(RowGrid, usize, Pixels)>,
    pub(crate) waterfall: Option<Waterfall>,
}

impl Zoom {
    fn slot(&self, grid: RowGrid, index: usize, window: &Window) -> gpui::Bounds<Pixels> {
        self.waterfall.as_ref().map_or_else(|| grid.bounds(index), |flow| flow.bounds(grid, index, window))
    }

    pub(crate) fn sample_grid(&self, surface: Scale, scroll: &ScrollHandle, count: usize, palette: NativePalette,
        window: &mut Window, cx: &mut App) -> SquareSide {
        let target = self.zoom as f32;
        let timing = motion_timing(190, palette, window, cx).ease(|t| 1. - (1. - t).powi(3));
        let level = gpui_base::motion::transition((surface.key.clone(), "asset-zoom"), target, timing, window, cx);
        let lower = level.floor() as i32;
        let side = SquareSide::between(surface.size(lower), surface.size(lower + 1), level - lower as f32);
        // Correct only this frame's size change, keeping ordinary scrolling independent.
        if let Some((index, fraction)) = self.anchor.get()
            && let Some((grid, previous_count, offset)) = self.measured
            && previous_count == count && scroll.offset().y == offset
        {
            let from = self.slot(grid, index, window);
            let dy = if surface.list {
                let scale = window.scale_factor();
                let height = px((side.height() * scale - 0.5).ceil() / scale);
                (from.size.height - height) * (index as f32 + fraction)
            } else {
                let to = self.slot(grid.resized_squares(side, surface.gap), index, window);
                from.top() - to.top() + (from.size.height - to.size.height) * fraction
            };
            if dy != px(0.) { scroll.set_offset(point(px(0.), (offset + dy).min(px(0.)))); }
        } else { self.anchor.set(None); }
        if level == target { self.anchor.set(None); }
        side
    }

    fn steps(&mut self, delta: ScrollDelta) -> i32 {
        match delta {
            ScrollDelta::Lines(lines) => {
                self.pixels = 0.;
                if lines.y == 0. { 0 } else { lines.y.signum() as i32 }
            }
            ScrollDelta::Pixels(delta) => {
                self.pixels += delta.y.as_f32();
                let steps = (self.pixels / 32.).trunc() as i32;
                self.pixels %= 32.;
                steps
            }
        }
    }

    pub(crate) fn wheel<V: 'static>(&mut self, surface: Scale, scroll: &ScrollHandle, event: &ScrollEvent,
        enabled: bool, window: &mut Window, cx: &mut gpui::Context<V>) {
        if event.modifiers != gpui::Modifiers::control() {
            self.pixels = 0.;
            self.anchor.set(None);
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        if !enabled { return; }
        let Some((grid, count, offset)) = self.measured else { return };
        let nearest = match &self.waterfall {
            Some(flow) => flow.nearest(grid, event.position, window),
            None => grid.nearest(event.position, count),
        };
        let Some(index) = nearest else { return };
        let steps = self.steps(event.delta);
        if steps == 0 { return; }
        let layout = |level| grid.resized_squares(surface.size(level), surface.gap);
        let list = surface.list;
        // Collapse levels that all fill a narrow pane, including after a resize.
        let mut limit = MAX_ZOOM;
        while !list && limit > MIN_ZOOM && layout(limit - 1).bounds(0).size == layout(limit).bounds(0).size {
            limit -= 1;
        }
        let zoom = (self.zoom.min(limit) + steps).clamp(if list { 0 } else { MIN_ZOOM }, limit);
        if zoom == self.zoom { return; }
        self.zoom = zoom;
        let from = self.slot(grid, index, window);
        self.anchor.set((event.position.y >= grid.bounds(0).top() && offset == scroll.offset().y).then(||
            (index, ((event.position.y - from.top()) / from.size.height).clamp(0., 1.))));
        cx.notify();
    }
}
