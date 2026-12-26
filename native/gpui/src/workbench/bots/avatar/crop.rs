use super::*;
use crate::controls::slider::{Edit, Rail, SliderInput, capture_pointer, drag_value};
use gpui::{Bounds, CursorStyle, MouseButton, MouseDownEvent, PinchEvent, Pixels, Point, ScrollEvent, point, relative};
use oneiron_ui::ValueRange;

const ZOOM: ValueRange = ValueRange { min: 1., max: 8., step: 0.01 };

// Coordinates in the oriented source, independent of DPI and pane width.
struct Frame {
    width: u32,
    height: u32,
    zoom: f32,
    x: f32,
    y: f32,
}

impl Frame {
    fn centered(width: u32, height: u32) -> Self {
        let side = width.min(height);
        Self { width, height, zoom: 1., x: (width - side) as f32 / 2., y: (height - side) as f32 / 2. }
    }
    fn side(&self) -> u32 { (self.width.min(self.height) as f32 / self.zoom).round().max(1.) as u32 }
    fn pan(&mut self, dx: f32, dy: f32) {
        self.x = (self.x + dx).clamp(0., (self.width - self.side()) as f32);
        self.y = (self.y + dy).clamp(0., (self.height - self.side()) as f32);
    }
    fn zoom_to(&mut self, zoom: f32, x: f32, y: f32) {
        let old = self.side();
        self.zoom = zoom.clamp(ZOOM.min, ZOOM.max);
        let delta = old as f32 - self.side() as f32;
        self.pan(delta * x, delta * y);
    }
    fn thumbnail(&self, source: &image::DynamicImage) -> Option<Picture> {
        let side = self.side();
        let square = source.crop_imm(self.x.round() as u32, self.y.round() as u32, side, side);
        let mut png = Cursor::new(Vec::new());
        square.resize_exact(160, 160, image::imageops::FilterType::Triangle).into_rgba8()
            .write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(picture(png.into_inner()))
    }
}

enum Drag { Photo(Point<Pixels>), Zoom(Bounds<Pixels>) }

pub(super) struct Crop {
    source: image::DynamicImage,
    preview: Arc<gpui::RenderImage>,
    frame: Frame,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    rail: Rail,
    drag: Option<Drag>,
}

impl Crop {
    pub(super) fn load(bytes: &[u8]) -> Option<(image::DynamicImage, Arc<gpui::RenderImage>)> {
        let source = decode_still(bytes).ok()?;
        let mut pixels = source.thumbnail(1536, 1536).into_rgba8();
        for pixel in pixels.pixels_mut() { pixel.0.swap(0, 2); }
        Some((source, Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]))))
    }
    pub(super) fn new((source, preview): (image::DynamicImage, Arc<gpui::RenderImage>), cx: &mut gpui::App) -> Self {
        let frame = Frame::centered(source.width(), source.height());
        Self { source, preview, frame, bounds: Default::default(), rail: Rail::new(ZOOM, 1., cx), drag: None }
    }
    fn zoom_at(&mut self, position: Point<Pixels>, factor: f32) {
        let bounds = self.bounds.get();
        let at = position - bounds.origin;
        self.frame.zoom_to(self.frame.zoom * factor, at.x / bounds.size.width, at.y / bounds.size.height);
    }
    fn input(&mut self, input: SliderInput, position: Point<Pixels>) -> bool {
        let Some(drag) = self.drag.take() else { return false; };
        if input == SliderInput::Cancel { return true; }
        let next = match drag {
            Drag::Photo(last) => {
                let delta = last - position;
                let scale = self.frame.side() as f32 / self.bounds.get().size.width.as_f32();
                self.frame.pan(delta.x.as_f32() * scale, delta.y.as_f32() * scale);
                Drag::Photo(position)
            }
            Drag::Zoom(bounds) => {
                if let Some(value) = drag_value(ZOOM, bounds, position.x) { self.frame.zoom_to(value, 0.5, 0.5); }
                Drag::Zoom(bounds)
            }
        };
        if matches!(input, SliderInput::Preview(_)) { self.drag = Some(next); }
        true
    }
    fn photo(&self) -> Div {
        let f = &self.frame;
        let side = f.side() as f32;
        div().relative().size_full().overflow_hidden().bg(gpui::rgb(0x252525))
            .child(img(self.preview.clone()).absolute().object_fit(ObjectFit::Fill)
                .left(relative(-f.x.round() / side)).top(relative(-f.y.round() / side))
                .w(relative(f.width as f32 / side)).h(relative(f.height as f32 / side)))
    }
}

impl BotPanel {
    pub(in crate::bots) fn crop_page(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let crop = self.avatar.crop.as_ref()?;
        let owner = cx.weak_entity();
        let bounds = crop.bounds.clone();
        let photo = crop.photo().id("bot-photo-crop").w_full().h_auto().aspect_ratio(1.).flex_none()
            .cursor(if crop.drag.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .child(gpui::canvas(move |b, _, _| bounds.set(b), move |_, _, window, _| {
                capture_pointer(window, move |input, position, cx| owner.update(cx, |panel, cx| {
                    let changed = panel.avatar.crop.as_mut().is_some_and(|c| c.input(input, position));
                    if changed { cx.notify(); }
                    changed
                }).unwrap_or(false));
            }).absolute().inset_0().size_full())
            .on_mouse_down(MouseButton::Left, cx.listener(|p, e: &MouseDownEvent, _, cx| {
                if let Some(c) = &mut p.avatar.crop { c.drag = Some(Drag::Photo(e.position)); }
                cx.stop_propagation(); cx.notify();
            }))
            .on_scroll(cx.listener(|p, e: &ScrollEvent, w, cx| {
                let delta = e.delta.pixel_delta(w.line_height()).y.as_f32();
                if let Some(c) = &mut p.avatar.crop { c.zoom_at(e.position, (delta * 0.003).exp()); }
                cx.stop_propagation(); cx.notify();
            }))
            .on_pinch(cx.listener(|p, e: &PinchEvent, _, cx| {
                if let Some(c) = &mut p.avatar.crop { c.zoom_at(e.position, 1. + e.delta); }
                cx.stop_propagation(); cx.notify();
            }));
        let bar = crop.rail.render(crate::i18n::tr("缩放"), crop.frame.zoom, self.palette, self.ready(), true,
            |p: &Self| p.avatar.crop.as_ref().map(|c| c.frame.zoom), |p, edit, cx| {
                let Some(c) = &mut p.avatar.crop else { return; };
                match edit {
                    Edit::Begin(b, x) => { c.drag = Some(Drag::Zoom(b)); c.input(SliderInput::Preview(x), point(x, b.top())); }
                    Edit::Set(value) => c.frame.zoom_to(value, 0.5, 0.5),
                    Edit::Reset => c.frame.zoom_to(1., 0.5, 0.5),
                }
                cx.notify();
            }, window, cx);
        let content = style::settings_page(self.palette).max_w(px(466.)).pb(px(12.))
            .child(style::settings_header(crate::i18n::tr("裁剪头像"), "", self.palette)
                .child(div().size(px(56.)).flex_none().rounded(px(14.)).overflow_hidden().child(crop.photo())))
            .child(style::settings_hint(crate::i18n::tr("拖动图片调整位置，滚轮或双指缩放。"), self.palette))
            .child(photo)
            .child(div().flex().items_center().gap_3().child(div().flex_1().min_w_0().child(bar)).child(format!("{:.0}%", crop.frame.zoom * 100.)));
        let actions = style::actions().flex_none().justify_center().py_3()
            .child(self.action("crop-reset", crate::i18n::tr("重置"), window, cx, |p, _| {
                if let Some(c) = &mut p.avatar.crop { c.frame = Frame::centered(c.frame.width, c.frame.height); }
            }))
            .child(self.action("crop-cancel", crate::i18n::tr("取消"), window, cx, |p, _| p.avatar.crop = None))
            .child(self.action("crop-apply", crate::i18n::tr("完成"), window, cx, |p, cx| {
                let Some(crop) = p.avatar.crop.take() else { return; };
                let Some(Field::Line(name)) = p.fields.get("/name") else { return; };
                let owner = name.entity_id();
                p.avatar_job(owner, move || crop.frame.thumbnail(&crop.source), |editor, image, _| editor.current = Some(image), cx);
            }).text_color(gpui::rgb(self.palette.selection_ink())));
        Some(div().size_full().flex().flex_col()
            .child(div().id("crop-scroll").flex_1().min_h_0().flex().flex_col().smooth_y(window, cx, None)
                .child(style::scroll_body(px(0.), content))).child(actions).into_any_element())
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn crop_preview_tracks_drag_and_cancel_preserves_the_profile() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let mut source = Cursor::new(Vec::new());
        image::RgbaImage::new(600, 300).write_to(&mut source, image::ImageFormat::Png).unwrap();
        let panel = cx.new(|cx| {
            let mut p = BotPanel::new(Default::default(), false);
            p.show(Page::Profile, json!({"name":"A","settings":{"mode":"direct"}}));
            p.avatar.crop = Some(Crop::new(Crop::load(source.get_ref()).unwrap(), cx));
            p
        });
        let window = cx.open_window(Default::default(), |window, cx|
            cx.new(|cx| gpui_base::Root::new(panel.clone(), window, cx))).unwrap();
        gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        panel.update(cx, |p, _| {
            let c = p.avatar.crop.as_mut().unwrap();
            let b = c.bounds.get();
            assert!(b.size.width > px(0.));
            assert_eq!(b.size.width, b.size.height);
            c.drag = Some(Drag::Photo(b.center()));
            assert!(c.input(SliderInput::Release(b.left()), b.origin));
            assert_eq!(c.frame.x, 300.);
            p.avatar.crop = None;
            assert!(!p.profile_changed());
        });
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

#[test]
fn crop_preserves_anchor_and_exports_the_selected_edge() {
    let mut frame = Frame::centered(600, 300);
    assert_eq!(frame.x, 150.);
    frame.zoom_to(2., 0.25, 0.75);
    assert_eq!((frame.x, frame.y), (187.5, 112.5));
    frame.pan(1000., -500.);
    assert_eq!((frame.x, frame.y), (450., 0.));
    let source = image::RgbaImage::from_fn(600, 300, |x, _| image::Rgba([if x >= 450 { 255 } else { 0 }, 0, 0, 255]));
    let out = frame.thumbnail(&source.into()).unwrap();
    let pixels = image::load_from_memory(out.bytes()).unwrap().into_rgba8();
    assert_eq!(pixels.dimensions(), (160, 160));
    assert!(pixels.pixels().all(|p| p[0] == 255));
    frame.zoom_to(0., 0.5, 0.5);
    assert_eq!((frame.x, frame.y, frame.side()), (300., 0., 300));
}
