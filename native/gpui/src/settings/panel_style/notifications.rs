//! A single, pointer-transparent status strip per native window.
use super::*;
use gpui::{Context, Entity, Render, Role, WeakEntity, WindowId};
use std::collections::HashMap;

pub struct NotificationGlass(pub fn(&Window, &App, f32) -> Option<AnyElement>);
impl Global for NotificationGlass {}

#[derive(Default)]
struct Hosts(HashMap<WindowId, WeakEntity<Host>>);
impl Global for Hosts {}

struct Message { title: String, start: Instant, hold: Duration, _wake: gpui::Task<()> }
pub struct Host { current: Option<Message>, palette: NativePalette, top: f32 }

pub fn mount(palette: NativePalette, top: f32, window: &mut Window, cx: &mut App) -> Entity<Host> {
    let host = window.use_keyed_state("notification-host", cx, |window, cx| {
        let id = window.window_handle().window_id();
        let weak = cx.weak_entity();
        cx.default_global::<Hosts>().0.insert(id, weak);
        cx.on_release(move |_, cx| { cx.global_mut::<Hosts>().0.remove(&id); }).detach();
        Host { current: None, palette, top }
    });
    host.update(cx, |h, _| { h.palette = palette; h.top = top; });
    host
}

pub fn show(title: &str, window: &Window, cx: &mut App) {
    if title.is_empty() { return; }
    let Some(host) = cx.try_global::<Hosts>().and_then(|hosts| hosts.0.get(&window.window_handle().window_id()))
        .and_then(WeakEntity::upgrade) else { return };
    host.update(cx, |host, cx| {
        let start = cx.background_executor().now();
        let hold = Duration::from_millis((title.chars().count() as u64 * 65).clamp(1900, 8000));
        let delay = cx.background_executor().timer(hold);
        let wake = cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        host.current = Some(Message { title: title.to_owned(), start, hold, _wake: wake });
        cx.notify();
    });
}

// Projected state can survive many frames. Announce only its leading edge.
pub fn sync(key: &'static str, message: Option<&str>, window: &mut Window, cx: &mut App) {
    let title = message.unwrap_or_default();
    window.with_global_id(key.into(), |id, window| {
        window.with_element_state(id, |previous: Option<String>, window| {
            let mut last = previous.unwrap_or_default();
            if last != title {
                title.clone_into(&mut last);
                show(title, window, cx);
            }
            ((), last)
        });
    });
}

fn gain(ms: f32, hold: f32, animate: bool) -> Option<f32> {
    let leaving = ms - hold;
    if leaving >= 220. || (leaving >= 0. && !animate) { return None; }
    let t = if animate { (ms / 150.).min(1. - leaving / 220.).min(1.) } else { 1. };
    Some(t * t * (3. - 2. * t))
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = gpui::Empty.into_any_element();
        let Some(message) = &self.current else { return empty };
        let ms = cx.background_executor().now().saturating_duration_since(message.start).as_secs_f32() * 1000.;
        let forced = self.palette == NativePalette::Contrast;
        let hold = message.hold.as_millis() as f32;
        let Some(gain) = gain(ms, hold, !forced && !cx.reduce_motion()) else {
            self.current = None;
            return empty;
        };
        if gain < 1. || ms >= hold { window.request_animation_frame(); }
        let plate = cx.try_global::<NotificationGlass>().filter(|_| !forced).and_then(|g| (g.0)(window, cx, 22.));
        let accent = rgb(self.palette.selection_ink());
        let bar = div().id("floating-notification").role(Role::Status).aria_label(message.title.clone())
            .relative().flex().items_center().gap(px(10.)).max_w(px(640.)).min_w_0().min_h(px(44.))
            .pl(px(14.)).pr(px(18.)).py(px(10.)).rounded(px(22.))
            .when(forced, |d| d.bg(rgb(0)).border_1().border_color(accent))
            .when(!forced && plate.is_none(), |d| d.bg(rgb(self.palette.colors().panel).opacity(0.78)))
            .children(plate).child(div().size(px(8.)).flex_none().rounded_full().bg(accent))
            .child(div().min_w_0().whitespace_normal().text_size(px(16.)).line_height(px(22.))
                .text_color(rgb(self.palette.colors().text)).child(message.title.clone()));
        gpui::deferred(div().absolute().top(px(self.top + 10. + 8. * gain)).left_0().right_0().px_3()
            .flex().justify_center().opacity(gain).child(bar)).priority(100).into_any_element()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn repeated_frames_keep_one_measured_plate_and_new_receipts_replace_it() {
    use gpui::{AnyWindowHandle, WindowOptions};
    #[derive(Default)]
    struct Plates(std::cell::Cell<usize>);
    impl Global for Plates {}
    struct Page;
    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let host = mount(Default::default(), 0., window, cx);
            sync("receipt", Some("first"), window, cx);
            div().relative().size_full().child(host)
        }
    }
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        cx.set_global(Plates::default());
        cx.set_global(NotificationGlass(|_, _, _| Some(gpui::canvas(|bounds, _, cx| {
            assert!(bounds.size.width > px(20.) && bounds.size.height >= px(44.));
            let count = &cx.global::<Plates>().0;
            count.set(count.get() + 1);
        }, |_, _, _, _| {}).absolute().inset_0().into_any_element())));
        let win = cx.open_window_sync(WindowOptions::default(), |_, cx| cx.new(|_| Page)).unwrap();
        AnyWindowHandle::from(win).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            show("second", window, cx);
            cx.global::<Plates>().0.set(0);
            window.refresh();
            window.draw(cx).clear(cx);
            let host = cx.global::<Hosts>().0[&window.window_handle().window_id()].upgrade().unwrap();
            assert_eq!(host.read(cx).current.as_ref().unwrap().title, "second");
            assert_eq!(cx.global::<Plates>().0.get(), 1);
        }).unwrap();
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}

#[test]
fn strip_sleeps_during_hold_and_retires_without_motion() {
    assert_eq!(gain(150., 1900., true), Some(1.));
    assert_eq!(gain(2010., 1900., true), Some(0.5));
    assert_eq!(gain(2120., 1900., true), None);
    assert_eq!(gain(0., 1900., false), Some(1.));
    assert_eq!(gain(1900., 1900., false), None);
}
