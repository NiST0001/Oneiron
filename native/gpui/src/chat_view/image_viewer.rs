//! The viewer owns the clicked source even after its virtual row is recycled.
use gpui::{App, Bounds, ClickEvent, Context, FocusHandle, ImageSource, KeyDownEvent, ObjectFit,
    Render, StyledImage, Window, WindowBounds, WindowOptions, div, img, prelude::*, retain_all, rgb};
use crate::controls::primary_activation;

struct Viewer {
    source: ImageSource,
    focus: FocusHandle,
}

pub(super) fn enlarge(source: impl Into<ImageSource>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let source = source.into();
    move |event, window, cx| {
        if event.click_count() == 2 && primary_activation(event) {
            cx.stop_propagation();
            open(source.clone(), window, cx);
        }
    }
}

fn open(source: ImageSource, window: &mut Window, cx: &mut App) {
    let display_id = window.display(cx).map(|d| d.id());
    let bounds = Bounds::centered(display_id, window.viewport_size(), cx);
    let options = WindowOptions { display_id, window_bounds: Some(WindowBounds::Fullscreen(bounds)),
        app_id: Some("dev.oneiron.native".into()), ..Default::default() };
    let parent = window.window_handle();
    cx.defer(move |cx| {
        if let Err(error) = cx.open_window(options, move |w, cx| {
            w.set_window_title(crate::i18n::tr("消息中的图像"));
            cx.new(|cx| {
                let focus = cx.focus_handle();
                w.focus(&focus, cx);
                cx.on_release(move |_: &mut Viewer, cx| {
                    let _ = parent.update(cx, |_, w, _| w.activate_window());
                }).detach();
                Viewer { source, focus }
            })
        }) {
            eprintln!("[oneiron] image viewer: {error}");
        }
    });
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().image_cache(retain_all("chat-fullscreen")).id("chat-image-viewer")
            .size_full().bg(rgb(0)).text_color(rgb(0xffffff)).track_focus(&self.focus)
            .capture_key_down(|event: &KeyDownEvent, w, cx| {
                if !event.is_held && matches!(event.keystroke.key.as_str(), "escape" | "f11") {
                    cx.stop_propagation();
                    w.remove_window();
                }
            })
            .on_click(|event, w, _| {
                if event.click_count() == 2 && primary_activation(event) { w.remove_window(); }
            })
            .child(img(self.source.clone()).size_full().object_fit(ObjectFit::Contain)
                .with_fallback(|| div().child(crate::i18n::tr("原图读取失败")).into_any_element()))
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn chat_image_viewer_closes_only_the_preview() {
    use gpui::{AnyWindowHandle, Keystroke, PlatformInput, RenderImage};
    gpui_platform::headless().run(|cx| {
        let parent = AnyWindowHandle::from(cx.open_window(Default::default(), |_, cx| cx.new(|_| gpui::Empty)).unwrap());
        cx.to_async().spawn(async move |cx| {
            cx.update(|cx| parent.update(cx, |_, w, cx| {
                let image = RenderImage::new([image::Frame::new(image::RgbaImage::new(3, 5))]);
                open(std::sync::Arc::new(image).into(), w, cx);
            }).unwrap());
            cx.update(|cx| {
                let child = cx.windows().into_iter().find(|w| *w != parent).unwrap();
                child.update(cx, |_, w, cx| {
                    w.refresh(); w.draw(cx).clear(cx);
                    w.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false,
                    }), cx);
                }).unwrap();
            });
            cx.update(|cx| {
                assert_eq!(cx.windows(), vec![parent]);
                cx.quit();
            });
        }).detach();
    });
}
