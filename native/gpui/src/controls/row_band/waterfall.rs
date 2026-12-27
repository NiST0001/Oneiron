//! Variable-height slots for RowBand. Measure both fold endpoints at the same
//! column width; scrolling and reversing an animation only sample the positions.
use super::*;
use std::{cell::{Ref, RefCell}, rc::Rc};

type Rect = Bounds<Pixels>;
type Measure = dyn Fn(Pixels, &Window) -> Vec<(Pixels, bool)>;

#[derive(Clone)]
pub struct Waterfall {
    pub count: usize,
    pub reveal: f32,
    measure: Rc<Measure>,
    cache: Rc<RefCell<Option<Layout>>>,
}

struct Layout {
    columns: usize,
    width: Pixels,
    gap: Pixels,
    slots: Vec<(Rect, Rect)>,
    tallest: Pixels,
    height: (Pixels, Pixels),
}

impl Layout {
    fn new(columns: usize, width: Pixels, gap: Pixels, cards: Vec<(Pixels, bool)>) -> Self {
        let mut closed = vec![px(0.); columns];
        let mut open = closed.clone();
        let place = |bottoms: &mut [Pixels], height: Pixels| {
            let (column, y) = bottoms.iter_mut().enumerate().min_by_key(|(_, y)| **y).unwrap();
            let rect = Bounds::new(point((width + gap) * column as f32, *y), size(width, height));
            if height > px(0.) { *y += height + gap; }
            rect
        };
        let mut tallest = px(0.);
        let slots = cards.into_iter().map(|(height, folded)| {
            tallest = tallest.max(height);
            let from = place(&mut closed, if folded { px(0.) } else { height });
            (from, place(&mut open, height))
        }).collect();
        let extent = |bottoms: Vec<Pixels>| (bottoms.into_iter().max().unwrap() - gap).max(px(0.));
        Self { columns, width, gap, slots, tallest, height: (extent(closed), extent(open)) }
    }

    fn rect(&self, index: usize, t: f32, origin: gpui::Point<Pixels>) -> Rect {
        let (a, b) = self.slots[index];
        let at = a.origin + (b.origin - a.origin) * t;
        Bounds::new(origin + at, size(self.width, a.size.height + (b.size.height - a.size.height) * t))
    }
}

impl Waterfall {
    pub fn new(count: usize, measure: impl Fn(Pixels, &Window) -> Vec<(Pixels, bool)> + 'static) -> Self {
        Self { count, reveal: 0., measure: Rc::new(measure), cache: Default::default() }
    }

    fn layout(&self, columns: usize, width: Pixels, gap: Pixels, window: &Window) -> Ref<'_, Layout> {
        if self.cache.borrow().as_ref().is_none_or(|v| (v.columns, v.width, v.gap) != (columns, width, gap)) {
            self.cache.replace(Some(Layout::new(columns, width, gap, (self.measure)(width, window))));
        }
        Ref::map(self.cache.borrow(), |v| v.as_ref().unwrap())
    }

    pub(super) fn height(&self, columns: usize, width: Pixels, gap: Pixels, window: &Window) -> Pixels {
        let (a, b) = self.layout(columns, width, gap, window).height;
        a + (b - a) * self.reveal
    }

    fn grid(&self, grid: RowGrid, window: &Window) -> Ref<'_, Layout> {
        let gap = (grid.x_pitch - grid.cell.width.as_f32() * grid.scale).round();
        self.layout(grid.columns, grid.cell.width, px(gap / grid.scale), window)
    }

    pub fn bounds(&self, grid: RowGrid, index: usize, window: &Window) -> Rect {
        self.grid(grid, window).rect(index, self.reveal, grid.bounds(0).origin)
    }

    pub fn nearest(&self, grid: RowGrid, at: gpui::Point<Pixels>, window: &Window) -> Option<usize> {
        let layout = self.grid(grid, window);
        let origin = grid.bounds(0).origin;
        (0..self.count).filter_map(|i| {
            let r = layout.rect(i, self.reveal, origin);
            let dx = (at.x - r.center().x).abs() - r.size.width * 0.5;
            let dy = (at.y - r.center().y).abs() - r.size.height * 0.5;
            (!r.is_empty()).then_some((i, dx.max(px(0.)) + dy.max(px(0.))))
        }).min_by_key(|(_, distance)| *distance).map(|(i, _)| i)
    }

    pub(super) fn visible(&self, grid: RowGrid, clip: Rect, window: &Window) -> Vec<(usize, Rect)> {
        let layout = self.grid(grid, window);
        let origin = grid.bounds(0).origin;
        // Shortest-column placement keeps tops ordered at both endpoints and
        // throughout interpolation. Skip the offscreen prefix even mid-fold.
        let top = |(a, b): &(Rect, Rect)| origin.y + a.top() + (b.top() - a.top()) * self.reveal;
        let start = layout.slots.partition_point(|pair| top(pair) + layout.tallest <= clip.top());
        let end = layout.slots.partition_point(|pair| top(pair) < clip.bottom());
        (start..end).filter_map(|i| {
            let rect = layout.rect(i, self.reveal, origin);
            (!rect.intersect(&clip).is_empty()).then_some((i, rect))
        }).collect()
    }
}

#[test]
fn waterfall_fills_short_columns_and_interpolates_both_directions() {
    let layout = Layout::new(2, px(200.), px(10.), vec![
        (px(210.), false), (px(100.), true), (px(140.), false), (px(160.), false)
    ]);
    let slot = |i, t| layout.rect(i, t, Default::default());
    assert!(slot(1, 0.).is_empty());
    assert_eq!(slot(2, 0.).origin, point(px(210.), px(0.)));
    assert_eq!(slot(3, 0.).top(), px(150.));
    assert_eq!(slot(2, 0.5).top(), px(55.));
    assert_eq!(slot(1, 0.5).size.height, px(50.));
    assert_eq!(slot(2, 1.).top(), px(110.));
    assert_eq!(slot(3, 1.).origin, point(px(0.), px(220.)));
    assert_eq!(layout.height, (px(310.), px(380.)));
}
