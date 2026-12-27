//! Full-height virtual slots inside an existing scroll viewport.
//! Materialize only rows inside the current, already translated aperture.
use gpui::{AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Style, Window, point, px, relative, size};
use std::ops::Range;

#[path = "row_band/waterfall.rs"]
mod waterfall;
pub use waterfall::Waterfall;

#[derive(Clone, Copy)]
pub struct RowGrid {
    pub columns: usize,
    left: Pixels,
    width: Pixels,
    device_top: f32,
    scale: f32,
    offset: Pixels,
    pitch: f32,
    x_pitch: f32,
    fit: Fit,
    cell: gpui::Size<Pixels>,
}

impl RowGrid {
    pub fn bounds(&self, index: usize) -> Bounds<Pixels> {
        let x = self.left + px((index % self.columns) as f32 * self.x_pitch / self.scale);
        let y = self.row_top(index / self.columns);
        Bounds::new(point(x, y), self.cell)
    }

    /// Predict the next layout in the current scroll space, including device-pixel rounding.
    pub fn resized_squares(&self, side: impl Into<SquareSide>, gap: f32) -> Self {
        let (_, gap) = row_metrics(0., gap, self.scale);
        let (columns, width, height) = self.fit.metrics(side.into(), self.width, gap, self.scale);
        Self { columns, pitch: height + gap, x_pitch: width + gap,
            cell: size(px(width / self.scale), px(height / self.scale)), ..*self }
    }

    /// The nearest occupied slot, including gaps and the incomplete last row.
    pub fn nearest(&self, at: gpui::Point<Pixels>, count: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        let first = self.bounds(0).center();
        let step = |delta: Pixels, pitch: f32| (delta.as_f32() * self.scale / pitch).round().max(0.) as usize;
        let row = step(at.y - first.y, self.pitch).min(last / self.columns);
        let col = step(at.x - first.x, self.x_pitch).min(self.columns - 1);
        Some((row * self.columns + col).min(last))
    }

    fn row_top(&self, row: usize) -> Pixels {
        px((self.device_top + row as f32 * self.pitch) / self.scale) + self.offset
    }
}

#[derive(Clone, Copy)]
enum Shape { Rows, Cards(SquareSide, Fit), Aspect(f32) }

#[derive(Clone, Copy)]
enum Fit { Squares(f32), Details { min_width: Option<f32>, height_factor: f32 } }

impl Fit {
    // The layout, wheel limit and pointer anchor must all use the same fitted size.
    fn metrics(self, side: SquareSide, width: Pixels, gap: f32, scale: f32) -> (usize, f32, f32) {
        match self {
            Self::Squares(factor) => {
                let side = SquareSide::between(side.from * factor, side.to * factor, side.progress);
                let (columns, edge) = side.grid(width, gap, scale);
                (columns, edge, edge)
            }
            Self::Details { min_width, height_factor } => {
                let width = (width.as_f32() * scale).round();
                let columns = min_width.map_or(1, |min| ((width + gap) / (min * scale + gap)).floor().max(1.) as usize);
                let height = row_metrics(side.height() * height_factor, 0., scale).0;
                (columns, ((width + gap) / columns as f32).floor() - gap, height)
            }
        }
    }
}

/// Interpolate the fitted edges, not the nominal minimums: within one
/// column count, different minimums often produce exactly the same grid.
#[derive(Clone, Copy)]
pub struct SquareSide { from: f32, to: f32, progress: f32 }

impl From<f32> for SquareSide {
    fn from(side: f32) -> Self { Self::between(side, side, 0.) }
}

impl SquareSide {
    pub fn between(from: f32, to: f32, progress: f32) -> Self { Self { from, to, progress } }

    pub fn height(self) -> f32 { self.from + (self.to - self.from) * self.progress }

    fn grid(self, width: Pixels, gap: f32, scale: f32) -> (usize, f32) {
        let fit = |side| grid(width, row_metrics(side, 0., scale).0, gap, scale);
        let a = fit(self.from);
        if self.progress == 0. { return a; }
        let b = fit(self.to);
        let edge = (a.1 + (b.1 - a.1) * self.progress).round();
        let columns = (((width.as_f32() * scale).round() + gap) / (edge + gap)).floor() as usize;
        (columns.clamp(a.0.min(b.0), a.0.max(b.0)), edge)
    }
}

type Placement = Box<dyn Fn(usize) -> gpui::Point<Pixels>>;

pub struct RowBand<F> {
    waterfall: Option<Waterfall>,
    placement: Option<Placement>,
    floating: Option<usize>,
    count: usize,
    height: f32,
    gap: f32,
    shape: Shape,
    build: F,
}

impl<F> RowBand<F>
where F: FnMut(Range<usize>, RowGrid, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
{
    pub fn new(count: usize, height: f32, gap: f32, build: F) -> Self {
        Self { count, height, gap, build, shape: Shape::Rows, waterfall: None, placement: None, floating: None }
    }

    pub fn squares(count: usize, side: impl Into<SquareSide>, gap: f32, build: F) -> Self {
        Self::scaled_squares(count, side.into(), gap, 1., build)
    }

    pub fn waterfall(flow: Waterfall, side: SquareSide, gap: f32, build: F) -> Self {
        let mut band = Self::squares(flow.count, side, gap, build);
        band.waterfall = Some(flow);
        band
    }

    pub fn scaled_squares(count: usize, side: SquareSide, gap: f32, factor: f32, build: F) -> Self {
        Self { shape: Shape::Cards(side, Fit::Squares(factor)), ..Self::new(count, side.height() * factor, gap, build) }
    }

    pub fn details(count: usize, side: SquareSide, gap: f32, height_factor: f32, min_width: Option<f32>, build: F) -> Self {
        Self { shape: Shape::Cards(side, Fit::Details { min_width, height_factor }),
            ..Self::new(count, side.height() * height_factor, gap, build) }
    }

    /// Place live children (including their hitboxes) without moving the virtual scroll slots.
    pub fn placement(mut self, place: impl Fn(usize) -> gpui::Point<Pixels> + 'static) -> Self {
        self.placement = Some(Box::new(place));
        self
    }

    /// Keep the grabbed row mounted above its siblings even when its slot scrolls away.
    pub fn floating(mut self, index: Option<usize>) -> Self {
        self.floating = index;
        self
    }

    /// A single card whose final height follows its measured column width.
    pub fn aspect(ratio: f32, build: F) -> Self {
        Self { shape: Shape::Aspect(ratio), ..Self::new(1, 0., 0., build) }
    }
}

fn row_metrics(height: f32, gap: f32, scale: f32) -> (f32, f32) {
    // GPUI snaps the explicit height and the flex gap independently.
    let snap = |logical: f32| (logical * scale - 0.5_f32).ceil();
    (snap(height), snap(gap))
}

// Use device pixels for both the height calculation and per-card placement.
fn grid(width: Pixels, side: f32, gap: f32, scale: f32) -> (usize, f32) {
    let width = (width.as_f32() * scale).round();
    let columns = ((width + gap) / (side + gap)).floor().max(1.) as usize;
    let cell = ((width + gap) / columns as f32).floor() - gap;
    (columns, cell.min((side * 1.25).floor()))
}

fn visible_rows(count: usize, top: impl Fn(usize) -> Pixels, height: Pixels, clip: Bounds<Pixels>) -> Range<usize> {
    // Binary partition of the implicit slots; there is no per-row layout
    // placeholder and a clip covering only the gap admits no row.
    let partition = |before: &dyn Fn(usize) -> bool| {
        let (mut lo, mut hi) = (0, count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if before(mid) { lo = mid + 1; } else { hi = mid; }
        }
        lo
    };
    partition(&|i| top(i) + height <= clip.top())..partition(&|i| top(i) < clip.bottom())
}

impl<F> IntoElement for RowBand<F>
where F: FnMut(Range<usize>, RowGrid, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
{
    type Element = Self;
    fn into_element(self) -> Self { self }
}

impl<F> Element for RowBand<F>
where F: FnMut(Range<usize>, RowGrid, &mut Window, &mut App) -> Vec<AnyElement> + 'static,
{
    type RequestLayoutState = LayoutId;
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> { None }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> { None }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, LayoutId) {
        let scale = window.scale_factor();
        let (card, gap) = row_metrics(self.height, self.gap, scale);
        let count = self.count;
        let height = move |columns: usize, side: f32| {
            let rows = count.div_ceil(columns);
            px((side * rows as f32 + gap * rows.saturating_sub(1) as f32) / scale)
        };
        let mut style = Style { flex_shrink: 0., ..Style::default() };
        style.size.width = relative(1.).into();
        let layout = if let Shape::Aspect(ratio) = self.shape {
            style.aspect_ratio = Some(ratio);
            window.request_layout(style, [], cx)
        } else if let Shape::Cards(side, fit) = self.shape {
            let waterfall = self.waterfall.clone();
            window.request_measured_layout(style, move |known, available, window, _| {
                let width = known.width.unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(width) => width,
                    _ => px(card / scale),
                });
                let (columns, edge, side) = fit.metrics(side, width, gap, scale);
                let extent = match &waterfall {
                    Some(flow) => flow.height(columns, px(edge / scale), px(gap / scale), window),
                    None => height(columns, side),
                };
                size(width, extent)
            })
        } else {
            style.size.height = height(1, card).into();
            window.request_layout(style, [], cx)
        };
        (layout, layout)
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, layout: &mut LayoutId, window: &mut Window, cx: &mut App) -> Self::PrepaintState {
        let scale = window.scale_factor();
        let (card, gap) = row_metrics(self.height, self.gap, scale);
        let full = bounds.size.width.as_f32() * scale;
        let (columns, width, card, fit) = match self.shape {
            Shape::Rows => (1, full, card, Fit::Squares(1.)),
            Shape::Cards(side, fit) => {
                let (columns, width, height) = fit.metrics(side, bounds.size.width, gap, scale);
                (columns, width, height, fit)
            }
            Shape::Aspect(_) => (1, full, bounds.size.height.as_f32() * scale, Fit::Squares(1.)),
        };
        let offset = window.pixel_snap(window.element_offset().y);
        // Start from the unscrolled device origin to avoid losing precision
        // from subtracting a large translated scroll coordinate.
        let origin = window.with_absolute_element_offset(point(px(0.), px(0.)), |window| window.layout_bounds(*layout));
        let device_top = (origin.top().as_f32() * scale).round();
        let clip = window.content_mask().bounds;
        let height = px(card / scale);
        let grid = RowGrid { columns, left: bounds.left(), width: bounds.size.width, device_top, scale, offset, pitch: card + gap,
            x_pitch: width + gap, fit,
            cell: size(if matches!(self.shape, Shape::Cards(..)) { px(width / scale) } else { bounds.size.width }, height) };
        if let Some(flow) = &self.waterfall {
            let mut children = Vec::new();
            for (i, rect) in flow.visible(grid, clip, window) {
                for mut child in (self.build)(i..i + 1, grid, window, cx) {
                    child.prepaint_as_root(rect.origin, rect.size.map(AvailableSpace::Definite), window, cx);
                    children.push(child);
                }
            }
            return children;
        }
        let visible = if height > px(0.) && clip.size.height.as_f32().is_finite()
            && clip.size.width.as_f32().is_finite() && !bounds.intersect(&clip).is_empty() {
            let rows = visible_rows(self.count.div_ceil(columns), |row| grid.row_top(row), height, clip);
            rows.start * columns..(rows.end * columns).min(self.count)
        } else { 0..0 };
        let mut children = (self.build)(visible.clone(), grid, window, cx);
        if let Some(i) = self.floating {
            let child = if visible.contains(&i) { children.remove(i - visible.start) }
                else { (self.build)(i..i + 1, grid, window, cx).pop().unwrap() };
            children.push(child);
        }
        let indices = visible.filter(|i| Some(*i) != self.floating).chain(self.floating);
        for (i, child) in indices.zip(&mut children) {
            let rect = grid.bounds(i);
            let origin = self.placement.as_ref().map_or(rect.origin, |place| place(i));
            child.prepaint_as_root(origin, rect.size.map(AvailableSpace::Definite), window, cx);
        }
        children
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut LayoutId, children: &mut Self::PrepaintState, window: &mut Window, cx: &mut App) {
        for child in children { child.paint(window, cx); }
    }
}

#[cfg(test)]
#[test]
fn detail_columns_keep_horizontal_pitch_and_wheel_anchor_when_zooming() {
    let base = RowGrid { columns: 1, left: px(42.), width: px(916.), device_top: 60., scale: 1.5,
        offset: px(-81.), pitch: 0., x_pitch: 0., cell: size(px(0.), px(0.)),
        fit: Fit::Details { min_width: Some(388.), height_factor: 0.46 } };
    let grid = base.resized_squares(204., 12.);
    let larger = grid.resized_squares(265., 12.);
    assert_eq!(larger.columns, 2);
    assert_eq!(grid.bounds(1).left(), larger.bounds(1).left());
    assert!(larger.bounds(2).top() > grid.bounds(2).top());
    for i in 0..5 { assert_eq!(larger.nearest(larger.bounds(i).center(), 5), Some(i)); }
    assert_eq!(larger.nearest(larger.bounds(5).center(), 5), Some(4));
}
