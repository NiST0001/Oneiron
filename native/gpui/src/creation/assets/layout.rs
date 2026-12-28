//! Library views share the same virtual slots, navigation and zoom anchor.
use super::*;
use gpui::{AnyElement, Bounds, Point};
use std::{cell::RefCell, ops::Range};

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode { #[default] Grid, Compact, List, Columns }

#[derive(Default)]
pub(in crate::creation) struct Layout {
    mode: Mode,
    frame: Rc<RefCell<Frame>>,
}

#[derive(Default)]
struct Frame {
    first: usize,
    origins: Vec<Point<Pixels>>,
    columns: usize,
    bias: isize,
}

impl Layout {
    // Pointer previews and keyboard menus need the actual moving card. Scroll
    // positioning and navigation keep using the final, regular RowGrid slots.
    pub(super) fn slot(&self, grid: RowGrid, index: usize) -> Bounds<Pixels> {
        let frame = self.frame.borrow();
        let mut slot = grid.bounds(index);
        if let Some(origin) = index.checked_sub(frame.first).and_then(|i| frame.origins.get(i)) {
            slot.origin = *origin;
        }
        slot
    }
}

impl CreationPanel {
    pub(super) fn layout_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut controls = style::actions();
        for (mode, title) in [(Mode::Grid, "网格"), (Mode::Compact, "紧凑"), (Mode::List, "列表"), (Mode::Columns, "分栏")] {
            let active = self.asset_grid.layout.mode == mode;
            let button = self.action(("library-view", mode as usize), crate::i18n::tr(title), window, cx, move |view, _| {
                if view.asset_grid.layout.mode == mode { return; }
                view.asset_grid.layout = Layout { mode, ..Default::default() };
                view.asset_grid.library.anchor.set(None);
            });
            controls = controls.child(studio::active(button, active, self.palette, window, cx));
        }
        controls
    }

    pub(super) fn library_band<K, F>(&self, count: usize, key: K, side: SquareSide, mut build: F,
        window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<K, F>
    where K: Fn(&Value, usize) -> String + 'static,
        F: FnMut(Range<usize>, RowGrid, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
    {
        let owner = cx.weak_entity();
        let mode = self.asset_grid.layout.mode;
        let state = self.asset_grid.layout.frame.clone();
        let placed = state.clone();
        let project = studio::id(&self.data["project"]).to_owned();
        let policy = motion::timing(175, self.palette, window, cx);
        let anchor = self.asset_grid.library.anchor.get().map(|(i, _)| i);
        let children = move |range: Range<usize>, grid: RowGrid, window: &mut Window, cx: &mut App| {
            let Some(owner) = owner.upgrade() else { return Vec::new() };
            let mut frame = state.borrow_mut();
            // Animate only changes of slot, in cell units. Pixel sizes already
            // follow the live zoom transition, and scrolling must stay immediate.
            if let Some(i) = anchor && frame.columns != 0 && frame.columns != grid.columns {
                let shift = (i / grid.columns) as isize - (i / frame.columns) as isize;
                frame.bias += shift;
            }
            frame.columns = grid.columns;
            frame.first = range.start;
            frame.origins.clear();
            let zero = grid.bounds(0);
            let dy = grid.bounds(grid.columns).top() - zero.top();
            let dx = zero.size.width + dy - zero.size.height;
            for i in range.clone() {
                let target = point(px((i % grid.columns) as f32), px(((i / grid.columns) as isize - frame.bias) as f32));
                let id = format!("library-placement:{project}:{}:{}", mode as usize, key(&owner.read(cx).data, i));
                let position = gpui_base::motion::transition(id, target, policy.clone(), window, cx);
                let delta = position - target;
                frame.origins.push(grid.bounds(i).origin + point(dx * delta.x.as_f32(), dy * delta.y.as_f32()));
            }
            drop(frame);
            build(range, grid, window, cx)
        };
        let band = match mode {
            Mode::Grid => RowBand::squares(count, side, GAP, children),
            Mode::Compact => RowBand::scaled_squares(count, side, GAP, 0.68, children),
            Mode::List | Mode::Columns => RowBand::details(count, side, GAP, 0.46,
                (mode == Mode::Columns).then_some(388.), children),
        }.placement(move |i| {
            let frame = placed.borrow();
            frame.origins[i - frame.first]
        });
        motion::page("library-view-change", mode as usize, div().w_full().flex_none().flex().flex_col().child(band), self.palette, window, cx)
    }
}
