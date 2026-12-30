use super::Orbit;
use std::{cell::Cell, rc::Rc};
use gpui::{Context, CursorStyle, Div, MouseButton, MouseDownEvent, PinchEvent, Pixels, Point, ScrollEvent, canvas, div, prelude::*, px};
use crate::controls::slider::SliderInput;
use crate::controls::slider::capture_pointer_for;


type Pos = Point<Pixels>;

#[derive(Default)]
pub(crate) struct Camera {
    pub(crate) bounds: Rc<Cell<gpui::Bounds<Pixels>>>,
    pub(crate) pan: Pos,
    zoom: Option<f32>,
    drag: Option<(MouseButton, Pos)>,
}

impl Camera {
    pub(crate) fn dragging(&self) -> bool { self.drag.is_some() }

    pub(crate) fn cancel(&mut self) { self.drag = None; }

    pub(crate) fn fit(&mut self) {
        self.cancel();
        self.zoom = None;
        self.pan = Pos::default();
    }

    pub(crate) fn scale(&self, orbit: Orbit) -> f32 {
        self.zoom.unwrap_or_else(|| orbit.fit(self.bounds.get().size))
    }

    fn zoom_at(&mut self, orbit: Orbit, at: Pos, factor: f32) {
        let old = self.scale(orbit);
        let bounds = self.bounds.get();
        let next = (old * factor).clamp((orbit.fit(bounds.size) * 0.25).min(old), 4.);
        let anchor = at - bounds.center() - self.pan;
        self.pan += anchor * (1. - next / old);
        self.zoom = Some(next);
    }

    pub(crate) fn step(&mut self, orbit: Orbit, factor: f32) {
        self.zoom_at(orbit, self.bounds.get().center(), factor);
    }

    fn motion(&mut self, input: SliderInput, at: Pos) -> bool {
        let Some((button, last)) = self.drag.take() else { return false };
        if !matches!(input, SliderInput::Cancel) { self.pan += at - last; }
        if matches!(input, SliderInput::Preview(_)) { self.drag = Some((button, at)); }
        true
    }
}

pub(crate) trait OrbitHost: Sized + 'static {
    fn camera(&self) -> &Camera;
    fn camera_mut(&mut self) -> &mut Camera;

    fn orbit_surface(&self, orbit: Orbit, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let camera = self.camera();
        let rect = camera.bounds.clone();
        let owner = cx.weak_entity();
        let measure = canvas(move |bounds, window, _| {
            if rect.replace(bounds).size != bounds.size { window.request_animation_frame(); }
        }, move |_, _, window, _| {
            let panel = owner.clone();
            capture_pointer_for(window, move |cx| Some(panel.upgrade()?.read(cx).camera().drag?.0),
                move |input, at, cx| owner.update(cx, |this, cx| {
                    let moved = this.camera_mut().motion(input, at);
                    if moved { cx.notify(); }
                    moved
                }).unwrap_or(false));
        }).absolute().inset_0().size_full();
        let mut surface = div().id("relation-canvas").relative().w_full().flex_1().min_h_0().overflow_hidden()
            .cursor(if camera.drag.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                let camera = this.camera_mut();
                if event.modifiers.shift || delta.x.abs() > delta.y.abs() {
                    camera.pan.x += if delta.x == px(0.) { delta.y } else { delta.x };
                } else { camera.zoom_at(orbit, event.position, (delta.y.as_f32() * 0.004).exp()); }
                window.prevent_default(); cx.stop_propagation(); cx.notify();
            }))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                this.camera_mut().zoom_at(orbit, event.position, 1. + event.delta);
                cx.stop_propagation(); cx.notify();
            }));
        for button in [MouseButton::Left, MouseButton::Middle] {
            surface = surface.on_mouse_down(button, cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                let camera = this.camera_mut();
                if button == MouseButton::Left && e.click_count == 2 { camera.fit(); }
                else { camera.drag = Some((button, e.position)); }
                window.prevent_default(); cx.stop_propagation(); cx.notify();
            }));
        }
        surface.child(measure)
    }
}

#[test]
fn zoom_keeps_the_pointer_anchor_and_fit_resets_after_pan() {
    use gpui::{size, point};
    let mut camera = Camera::default();
    camera.bounds.set(gpui::bounds(point(px(510.), px(60.)), size(px(340.), px(480.))));
    let orbit = Orbit::new(40);
    let scale = camera.scale(orbit);
    let at = point(px(710.), px(250.));
    camera.drag = Some((MouseButton::Middle, at));
    camera.motion(SliderInput::Release(px(740.)), at + point(px(30.), px(20.)));
    assert_eq!(camera.pan, point(px(30.), px(20.)));
    let anchor = at - camera.bounds.get().center() - camera.pan;
    camera.zoom_at(orbit, at, 2.);
    assert_eq!(camera.pan + anchor * 2. + camera.bounds.get().center(), at);
    assert_eq!(camera.scale(orbit), scale * 2.);
    camera.fit();
    assert_eq!(camera.pan, Pos::default());
    assert_eq!(camera.scale(orbit), scale);
}
