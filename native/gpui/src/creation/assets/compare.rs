//! One shared media gesture surface; each original keeps its own fitted, clipped cell.
use super::*;
use crate::controls::media_viewport::MediaViewport;
use crate::i18n::tr;
use gpui::{AvailableSpace, Bounds, KeyDownEvent, ObjectFit, Point, StyledImage, img, retain_all};

#[derive(Default)]
pub(in crate::creation) struct State {
    viewport: MediaViewport,
    frame: Rc<Cell<Frame>>,
    page: usize,
    focus_on_open: bool,
    scroll: Point<Pixels>,
}

#[derive(Default, Copy, Clone)]
struct Frame {
    scale: f32,
    window_pan: Point<Pixels>,
    cell_pan: Point<Pixels>,
    centered: bool,
}

impl Frame {
    // MediaViewport transforms a window-sized rectangle. Apply its pan in logical
    // pixels, but anchor each zoom at the same point inside every fitted cell.
    fn update(&mut self, scale: f32, pan: Point<Pixels>, cell: Bounds<Pixels>, pointer: Point<Pixels>) {
        if self.scale == 0. {
            self.cell_pan = pan;
        } else if (scale - self.scale).abs() < 0.0001 {
            self.cell_pan += pan - self.window_pan;
        } else {
            let anchor = if self.centered { Point::default() } else { pointer - cell.center() };
            self.cell_pan = anchor + (self.cell_pan - anchor) * (scale / self.scale);
        }
        let limit = |value: Pixels, extent: Pixels| {
            let half = extent * (scale * 0.5);
            value.clamp(-half, half)
        };
        self.cell_pan = point(limit(self.cell_pan.x, cell.size.width), limit(self.cell_pan.y, cell.size.height));
        self.centered = false;
        self.scale = scale;
        self.window_pan = pan;
    }
}

fn picture(original: Option<PathBuf>, thumbnail: PathBuf) -> gpui::AnyElement {
    let fallback = move || {
        if thumbnail.as_os_str().is_empty() {
            return div().child(tr("原图读取失败")).into_any_element();
        }
        div().size_full().relative()
            .child(img(thumbnail.clone()).size_full().object_fit(ObjectFit::Contain)
                .with_fallback(|| div().child(tr("预览图读取失败")).into_any_element()))
            .child(div().absolute().bottom_1().left_1().child(tr("缩略图"))).into_any_element()
    };
    match original {
        Some(path) => img(path).size_full().object_fit(ObjectFit::Contain).with_fallback(fallback).into_any_element(),
        None => fallback(),
    }
}

impl CreationPanel {
    fn compared_images(&self) -> impl Iterator<Item = &Value> {
        rows(&self.data["project"]["assets"]).iter().filter(|asset| {
            asset["kind"] == "image" && self.form["assetIds"][studio::id(asset)] == true
        })
    }

    pub(super) fn compare_button(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let enabled = self.ready() && !self.entity_target() && self.compared_images().nth(1).is_some();
        style::action("compare-library-images", tr("多图对比"), enabled, self.wire.scope().epoch, self.palette, window, cx)
            .on_click(cx.listener(move |this, event, _, cx| {
                if !enabled || !primary_activation(event) { return; }
                this.begin_comparison();
                cx.stop_propagation();
                cx.notify();
            }))
    }

    pub(in crate::creation) fn begin_comparison(&mut self) {
        self.audition.stop();
        self.asset_grid.compare = State { focus_on_open: true, scroll: self.scroll.offset(), ..Default::default() };
        self.scroll.set_offset(Default::default());
        self.form["comparingImages"] = json!(true);
    }

    pub(in crate::creation) fn end_comparison(&mut self) {
        self.form["comparingImages"] = Value::Null;
        self.scroll.set_offset(std::mem::take(&mut self.asset_grid.compare).scroll);
    }

    pub(super) fn comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.form["comparingImages"] != true { return None; }
        let count = self.compared_images().count();
        if count < 2 || self.entity_target() {
            self.end_comparison();
            return None;
        }
        let pages = count.div_ceil(4);
        let page = self.asset_grid.compare.page.min(pages - 1);
        self.asset_grid.compare.page = page;
        // Keep a pair even when the last page would otherwise have one image.
        let first = (page * 4).min(count - 2);
        let images = self.compared_images().skip(first).take(4).map(|asset| {
            let title = format!("{}  ·  {}", file_name(asset), media_info(asset));
            let image = picture(self.original_path(asset), PathBuf::from(label(&asset["thumbnail"])));
            (title, image)
        }).collect::<Vec<_>>();
        let focus = window.use_keyed_state("asset-page-keys", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        if std::mem::take(&mut self.asset_grid.compare.focus_on_open) { window.focus(&focus, cx); }
        let p = self.palette;
        let mut bar = style::actions().items_center()
            .child(self.action("compare-exit", tr("结束对比"), window, cx, |this, _| this.end_comparison()))
            .child(self.action("compare-fit", tr("适窗"), window, cx, |this, _| this.asset_grid.compare.fit()));
        if pages > 1 {
            bar = bar.child(self.action("compare-prev", tr("上一页"), window, cx, move |this, _| {
                this.asset_grid.compare.page = (page + pages - 1) % pages;
            })).child(format!("{} / {pages}", page + 1))
                .child(self.action("compare-next", tr("下一页"), window, cx, move |this, _| {
                    this.asset_grid.compare.page = (page + 1) % pages;
                }));
        }
        let state = &mut self.asset_grid.compare;
        let frame = state.frame.clone();
        let slot = Rc::new(Cell::new(Bounds::default()));
        let measured = slot.clone();
        let measure = canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {}).absolute().inset_0();
        let content = canvas(move |scaled, window, cx| {
            let bounds = slot.get();
            let screen = window.viewport_size();
            let scale = scaled.size.width / screen.width;
            let pan = scaled.center() - bounds.origin - point(screen.width * 0.5, screen.height * 0.5);
            let cols = if images.len() == 2 && bounds.size.height > bounds.size.width { 1 } else { 2 };
            let lines = images.len().div_ceil(cols);
            let pitch = size(bounds.size.width / cols as f32, bounds.size.height / lines as f32);
            let cell_size = size((pitch.width - px(8.)).max(px(1.)), (pitch.height - px(32.)).max(px(1.)));
            let cell = |index: usize| Bounds::new(bounds.origin + point(pitch.width * (index % cols) as f32 + px(4.),
                pitch.height * (index / cols) as f32), cell_size);
            let pointer = window.mouse_position();
            let active = (0..images.len()).map(cell).find(|rect| rect.contains(&pointer)).unwrap_or_else(|| cell(0));
            let mut transform = frame.get();
            transform.update(scale, pan, active, pointer);
            frame.set(transform);
            let origin = transform.cell_pan + point(cell_size.width, cell_size.height) * ((1. - scale) * 0.5);
            let mut grid = div().relative().size_full().overflow_hidden();
            for (i, (caption, image)) in images.into_iter().enumerate() {
                let pos = cell(i).origin - bounds.origin;
                let well = studio::media_well().h(cell_size.height).child(div().absolute()
                    .left(origin.x).top(origin.y).w(cell_size.width * scale).h(cell_size.height * scale).child(image));
                grid = grid.child(div().absolute().left(pos.x).top(pos.y).w(cell_size.width)
                    .child(well).child(studio::caption(&caption, p).truncate()));
            }
            let mut grid = grid.into_any_element();
            grid.prepaint_as_root(bounds.origin, bounds.size.map(AvailableSpace::Definite), window, cx);
            grid
        }, |_, mut grid, window, cx| grid.paint(window, cx)).size_full();
        let layer = state.viewport.layer(content, |this| &mut this.asset_grid.compare.viewport, window, cx);
        Some(div().w_full().min_w_0().flex_grow(1.).flex().flex_col().gap_2().track_focus(&focus).tab_stop(true)
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let state = &mut this.asset_grid.compare;
                match event.keystroke.key.as_str() {
                    "escape" => this.end_comparison(),
                    "0" => state.fit(),
                    "pageup" => state.page = (page + pages - 1) % pages,
                    "pagedown" => state.page = (page + 1) % pages,
                    _ if state.viewport.key(event, window) => {
                        state.frame.set(Frame { centered: true, ..state.frame.get() });
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(bar).child(div().relative().w_full().min_h(px(220.)).flex_1().overflow_hidden()
                .image_cache(retain_all(format!("compare-images-{page}"))).child(measure).child(layer)))
    }
}

impl State {
    fn fit(&mut self) {
        self.viewport = MediaViewport::default();
        self.frame.set(Frame::default());
    }
}

#[test]
fn zoom_uses_the_point_within_the_hovered_image_and_drag_preserves_pixel_distance() {
    let cell = Bounds::new(point(px(500.), px(100.)), size(px(300.), px(200.)));
    let pointer = cell.center() + point(px(30.), px(-15.));
    let mut frame = Frame::default();
    frame.update(1., Point::default(), cell, pointer);
    let pan = point(px(-180.), px(115.));
    frame.update(2., pan, cell, pointer);
    assert_eq!(frame.cell_pan, point(px(-30.), px(15.)));
    frame.update(2., pan + point(px(10.), px(5.)), cell, pointer);
    assert_eq!(frame.cell_pan, point(px(-20.), px(20.)));
}
