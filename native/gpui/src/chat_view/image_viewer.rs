//! The viewer owns the clicked source even after its virtual row is recycled.
use gpui::{App, Bounds, ClickEvent, Context, FocusHandle, ImageSource, KeyDownEvent, ObjectFit,
    Render, StyledImage, Window, WindowBounds, WindowOptions, div, img, prelude::*, retain_all, rgb};
use crate::controls::{media_viewport::MediaViewport, primary_activation};

use oneiron_native_dev::{agent_client::HistoryReadPort, private_preview::decode_thumbnail};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Original {
    pub port: HistoryReadPort,
    pub epoch: u64,
    pub params: Arc<Value>,
}

impl std::fmt::Debug for Original {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("History image") }
}
impl PartialEq for Original {
    fn eq(&self, other: &Self) -> bool { self.epoch == other.epoch && self.params == other.params }
}
impl Eq for Original {}

impl Original {
    async fn read(self, part: u64) -> Option<Arc<gpui::RenderImage>> {
        let mut params = (*self.params).clone();
        params["imagePart"] = part.into();
        let response = self.port.read_page(params).await.ok()?;
        let page = response.result.ok()?;
        if response.connection_epoch != self.epoch || page["target"] != self.params["target"]
            || page["sourceRevision"] != self.params["sourceRevision"] { return None; }
        let entry = &page["page"]["entries"][0];
        if entry["id"] != self.params["imageEntry"] { return None; }
        let message = &entry["message"];
        let field = match message["role"].as_str()? {
            "user" => "_oneironUserImages",
            "toolResult" => "_oneironToolImages",
            _ => return None,
        };
        let item = message[field]["items"].as_array()?.iter().find(|item| item["partIndex"] == part)?;
        let pixels = decode_thumbnail(&item["thumbnail"])?.into_bgra()?;
        Some(Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)])))
    }
}

struct Viewer {
    viewport: MediaViewport,
    source: ImageSource,
    focus: FocusHandle,
}

pub(super) fn enlarge(source: impl Into<ImageSource>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    enlarge_part(source, None, 0)
}

pub(super) fn enlarge_part(source: impl Into<ImageSource>, original: Option<Original>, part: u64)
    -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let source = source.into();
    move |event, window, cx| {
        if event.click_count() == 2 && primary_activation(event) {
            cx.stop_propagation();
            open(source.clone(), original.clone().map(|read| (read, part)), window, cx);
        }
    }
}

fn open(source: ImageSource, original: Option<(Original, u64)>, window: &mut Window, cx: &mut App) {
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
                if let Some((read, part)) = original {
                    cx.spawn(async move |viewer, cx| {
                        let full = cx.background_executor().spawn(read.read(part)).await;
                        let _ = viewer.update(cx, |viewer: &mut Viewer, cx| {
                            if let Some(full) = full {
                                viewer.source = full.into();
                                cx.notify();
                            }
                        });
                    }).detach();
                }
                Viewer { source, focus, viewport: Default::default() }
            })
        }) {
            eprintln!("[oneiron] image viewer: {error}");
        }
    });
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().image_cache(retain_all("chat-fullscreen")).id("chat-image-viewer")
            .size_full().bg(rgb(0)).text_color(rgb(0xffffff)).track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                if this.viewport.key(event, w) {
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if !event.is_held && matches!(event.keystroke.key.as_str(), "escape" | "f11") {
                    cx.stop_propagation();
                    w.remove_window();
                }
            }))
            .on_click(|event, w, _| {
                if event.click_count() == 2 && primary_activation(event) { w.remove_window(); }
            })
            .child(self.viewport.layer(img(self.source.clone()).size_full().object_fit(ObjectFit::Contain)
                .with_fallback(|| div().child(crate::i18n::tr("原图读取失败")).into_any_element()),
                |view| &mut view.viewport, window, cx))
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
                open(std::sync::Arc::new(image).into(), None, w, cx);
            }).unwrap());
            cx.update(|cx| {
                let child = cx.windows().into_iter().find(|w| *w != parent).unwrap();
                child.update(cx, |root, w, cx| {
                    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, point, px};
                    let viewer = root.downcast::<Viewer>().ok().unwrap();
                    w.refresh(); w.draw(cx).clear(cx);
                    let position = point(px(60.), px(50.));
                    w.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                        position, delta: ScrollDelta::Pixels(point(px(0.), px(90.))), ..Default::default()
                    }), cx);
                    let zoomed = viewer.read(cx).viewport.clone();
                    assert_ne!(zoomed, MediaViewport::default());
                    w.draw(cx).clear(cx);
                    let button = MouseButton::Left;
                    w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, ..Default::default() }), cx);
                    let position = position + point(px(10.), px(8.));
                    w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {
                        position, pressed_button: Some(button), ..Default::default()
                    }), cx);
                    w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, ..Default::default() }), cx);
                    assert_ne!(viewer.read(cx).viewport, zoomed);
                    w.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: Keystroke::parse("0").unwrap(), is_held: false, prefer_character_input: false,
                    }), cx);
                    assert_eq!(viewer.read(cx).viewport, MediaViewport::default());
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
