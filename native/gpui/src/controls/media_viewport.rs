//! Transform the fitted presentation, leaving the decoder and window controls alone.
use gpui::{
    Context, CursorStyle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, PinchEvent,
    Pixels, Point, ScrollEvent, Size, Window, div, point, prelude::*, px, rgba,
};

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct MediaViewport {
    scale: f32,
    offset: Point<Pixels>,
    drag: Option<(MouseButton, Point<Pixels>)>,
}

impl Default for MediaViewport {
    fn default() -> Self {
        Self {
            scale: 1.,
            offset: Point::default(),
            drag: None,
        }
    }
}

impl MediaViewport {
    fn pan(&mut self, delta: Point<Pixels>, size: Size<Pixels>) {
        let limit = |extent: Pixels, value: Pixels| {
            let half = extent * (self.scale * 0.5);
            value.clamp(-half, half)
        };
        let next = self.offset + delta;
        self.offset = point(limit(size.width, next.x), limit(size.height, next.y));
    }

    fn zoom(&mut self, at: Point<Pixels>, factor: f32, size: Size<Pixels>) {
        let old = self.scale;
        self.scale = (old * factor).clamp(0.125, 16.);
        let anchor = at - point(size.width / 2., size.height / 2.) - self.offset;
        self.pan(anchor * (1. - self.scale / old), size);
    }

    pub(crate) fn key(&mut self, event: &KeyDownEvent, window: &Window) -> bool {
        let size = window.viewport_size();
        let center = point(size.width / 2., size.height / 2.);
        match event.keystroke.key.as_str() {
            "0" => *self = Self::default(),
            "+" | "=" => self.zoom(center, 1.25, size),
            "-" => self.zoom(center, 0.8, size),
            "left" => self.pan(point(px(-48.), px(0.)), size),
            "right" => self.pan(point(px(48.), px(0.)), size),
            "up" => self.pan(point(px(0.), px(-48.)), size),
            "down" => self.pan(point(px(0.), px(48.)), size),
            _ => return false,
        }
        true
    }

    pub(crate) fn layer<T: 'static>(
        &mut self,
        media: impl IntoElement,
        get: fn(&mut T) -> &mut Self,
        window: &Window,
        cx: &Context<T>,
    ) -> gpui::Stateful<gpui::Div> {
        let size = window.viewport_size();
        self.pan(Point::default(), size);
        let origin = point(size.width, size.height) * ((1. - self.scale) / 2.) + self.offset;
        let mut layer = div()
            .id("media-viewport")
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(if self.drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_scroll(cx.listener(move |view, event: &ScrollEvent, w, cx| {
                let delta = event.delta.pixel_delta(w.line_height()).y.as_f32();
                get(view).zoom(event.position, (delta * 0.003).exp(), w.viewport_size());
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |view, event: &PinchEvent, w, cx| {
                get(view).zoom(event.position, 1. + event.delta, w.viewport_size());
                cx.stop_propagation();
                cx.notify();
            }))
            .on_mouse_move(cx.listener(move |view, event: &MouseMoveEvent, w, cx| {
                let state = get(view);
                let Some((button, last)) = state.drag.take() else {
                    return;
                };
                if event.pressed_button == Some(button) {
                    state.pan(event.position - last, w.viewport_size());
                    state.drag = Some((button, event.position));
                }
                cx.notify();
            }));
        for button in [MouseButton::Left, MouseButton::Middle] {
            layer = layer
                .on_mouse_down(
                    button,
                    cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                        get(view).drag = Some((button, event.position));
                        cx.notify();
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(move |view, _, _, cx| {
                        get(view).drag = None;
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(move |view, _, _, cx| {
                        get(view).drag = None;
                        cx.notify();
                    }),
                );
        }
        layer
            .child(
                div()
                    .absolute()
                    .left(origin.x)
                    .top(origin.y)
                    .w(size.width * self.scale)
                    .h(size.height * self.scale)
                    .child(media),
            )
            .when(
                self.scale != 1. || self.offset != Point::default(),
                |layer| {
                    layer.child(
                        div()
                            .absolute()
                            .top_4()
                            .left_4()
                            .px_2()
                            .py_1()
                            .bg(rgba(0x000000aa))
                            .child(format!("{:.0}%  ·  0 ↺", self.scale * 100.)),
                    )
                },
            )
    }
}

#[test]
fn zoom_keeps_the_point_under_the_pointer_after_panning() {
    let size = gpui::size(px(800.), px(600.));
    let mut view = MediaViewport::default();
    view.pan(point(px(30.), px(-20.)), size);
    let at = point(px(600.), px(210.));
    view.zoom(at, 2., size);
    assert_eq!(view.offset, point(px(-140.), px(50.)));
    view.zoom(at, 0.5, size);
    assert_eq!(view.offset, point(px(30.), px(-20.)));
}
