//! Search jumps use the settings viewport, including when the row is in a nested editor.
use super::*;
use gpui::{ScrollHandle, Stateful, WindowId};

#[derive(Default)]
struct Search(Option<Jump>);
impl Global for Search {}

struct Jump {
    window: WindowId,
    label: &'static str,
    expand: bool,
    viewport: Option<(ScrollHandle, Pixels)>,
    start: Option<Instant>,
}

pub fn request(label: Option<&'static str>, window: &Window, cx: &mut App) {
    cx.default_global::<Search>().0 = label.map(|label| Jump {
        window: window.window_handle().window_id(), label, expand: true, viewport: None, start: None,
    });
}

fn current<'a>(window: &Window, cx: &'a mut App) -> Option<&'a mut Jump> {
    let jump = cx.try_global::<Search>()?.0.as_ref()?;
    if jump.window != window.window_handle().window_id() { return None; }
    cx.global_mut::<Search>().0.as_mut()
}

pub fn expand(window: &Window, cx: &mut App, matches: impl FnOnce(&str) -> bool) -> Option<&'static str> {
    let jump = current(window, cx)?;
    if !jump.expand || !matches(jump.label) { return None; }
    jump.expand = false;
    Some(jump.label)
}

pub fn bind(handle: ScrollHandle, inset: Pixels, window: &Window, cx: &mut App) {
    if let Some(jump) = current(window, cx) { jump.viewport = Some((handle, inset)); }
}

pub fn viewport(view: Stateful<Div>, handle: Option<&ScrollHandle>, inset: Pixels,
    window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let id = gpui::Element::id(&view).unwrap();
    let wheel = SmoothScrollHandle::retained(id, handle, false, window, cx);
    bind(wheel.native(), inset, window, cx);
    view.overflow_y_scroll().track_scroll(&wheel.native()).child(wheel.wheel_listener(false, |_| None))
}

pub fn marker(label: &str, palette: NativePalette) -> impl IntoElement + use<> {
    let label = label.to_owned();
    gpui::canvas(move |bounds, window, cx| {
        let key = cx.try_global::<Search>()?.0.as_ref()?.label;
        if label != crate::i18n::tr(key) { return None; }
        let now = cx.background_executor().now();
        let jump = current(window, cx)?;
        let (scroll, inset) = jump.viewport.as_ref()?;
        let start = *jump.start.get_or_insert(now);
        let elapsed = now.duration_since(start).as_secs_f32();
        if elapsed >= 1.1 {
            request(None, window, cx);
            return None;
        }
        // Section heights settle after the first measured layout.
        if elapsed < 0.16 {
            let mut offset = scroll.offset();
            offset.y += scroll.bounds().top() + *inset + px(28.) - bounds.top();
            scroll.set_offset(offset);
        }
        window.request_animation_frame();
        Some(elapsed)
    }, move |bounds, elapsed, window, cx| {
        let Some(t) = elapsed else { return; };
        let contrast = palette == NativePalette::Contrast;
        let gain = if contrast || cx.reduce_motion() { 1. } else {
            (std::f32::consts::TAU * t / 1.1).sin().powi(2)
        };
        let color = if contrast { 0xffffff } else { palette.selection_ink() };
        window.paint_quad(gpui::fill(bounds, rgb(color).opacity(0.32 * gain)).corner_radii(px(8.)));
    }).absolute().inset_0().size_full()
}

#[cfg(target_os = "linux")]
#[test]
fn search_scrolls_to_measured_nested_row_and_restarts() {
    use gpui::{AnyWindowHandle, Context, Render, WindowOptions};
    struct Page(ScrollHandle);
    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            viewport(div().id("search-test").w(px(480.)).h(px(220.)).flex().flex_col(),
                Some(&self.0), px(60.), window, cx)
                .child(div().flex_none().flex().flex_col()
                    .child(div().flex_none().h(px(620.)))
                    .child(settings_row("背景模糊", "", NativePalette::default()))
                    .child(div().flex_none().h(px(620.))))
        }
    }
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let scroll = ScrollHandle::new();
        let win = cx.open_window_sync(WindowOptions::default(), |_, cx| cx.new(|_| Page(scroll.clone()))).unwrap();
        AnyWindowHandle::from(win).update(cx, |_, window, cx| {
            for _ in 0..2 {
                scroll.set_offset(Default::default());
                request(Some("背景模糊"), window, cx);
                assert!(expand(window, cx, |_| true).is_some());
                assert!(expand(window, cx, |_| true).is_none());
                for _ in 0..2 { window.refresh(); window.draw(cx).clear(cx); }
                assert_eq!(scroll.offset().y, px(-532.));
                assert!(current(window, cx).unwrap().start.is_some());
            }
        }).unwrap();
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}
