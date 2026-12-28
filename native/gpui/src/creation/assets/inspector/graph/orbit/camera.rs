use super::*;
use crate::controls::slider::capture_pointer_for;
use sky::Orbit;

type Pos = Point<Pixels>;

#[derive(Default)]
pub(in crate::creation::assets::inspector) struct Camera {
    pub(super) bounds: Rc<Cell<gpui::Bounds<Pixels>>>,
    pub(super) pan: Pos,
    zoom: Option<f32>,
    drag: Option<(MouseButton, Pos)>,
}

impl Camera {
    pub(in crate::creation::assets::inspector) fn cancel(&mut self) { self.drag = None; }

    pub(super) fn fit(&mut self) {
        self.cancel();
        self.zoom = None;
        self.pan = Pos::default();
    }

    pub(super) fn scale(&self, orbit: Orbit) -> f32 {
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

    pub(super) fn step(&mut self, orbit: Orbit, factor: f32) {
        self.zoom_at(orbit, self.bounds.get().center(), factor);
    }

    fn motion(&mut self, input: SliderInput, at: Pos) -> bool {
        let Some((button, last)) = self.drag.take() else { return false };
        if !matches!(input, SliderInput::Cancel) { self.pan += at - last; }
        if matches!(input, SliderInput::Preview(_)) { self.drag = Some((button, at)); }
        true
    }
}

impl CreationPanel {
    pub(super) fn orbit_surface(&self, orbit: Orbit, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let camera = &self.asset_grid.inspector.camera;
        let rect = camera.bounds.clone();
        let owner = cx.weak_entity();
        let measure = canvas(move |bounds, window, _| {
            if rect.replace(bounds).size != bounds.size { window.request_animation_frame(); }
        }, move |_, _, window, _| {
            let panel = owner.clone();
            capture_pointer_for(window, move |cx| Some(panel.upgrade()?.read(cx).asset_grid.inspector.camera.drag?.0),
                move |input, at, cx| owner.update(cx, |this, cx| {
                    let moved = this.asset_grid.inspector.camera.motion(input, at);
                    if moved { cx.notify(); }
                    moved
                }).unwrap_or(false));
        }).absolute().inset_0().size_full();
        let mut surface = div().id("relation-canvas").relative().w_full().flex_1().min_h_0().overflow_hidden()
            .cursor(if camera.drag.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                let camera = &mut this.asset_grid.inspector.camera;
                if event.modifiers.shift || delta.x.abs() > delta.y.abs() {
                    camera.pan.x += if delta.x == px(0.) { delta.y } else { delta.x };
                } else { camera.zoom_at(orbit, event.position, (delta.y.as_f32() * 0.004).exp()); }
                window.prevent_default(); cx.stop_propagation(); cx.notify();
            }))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                this.asset_grid.inspector.camera.zoom_at(orbit, event.position, 1. + event.delta);
                cx.stop_propagation(); cx.notify();
            }));
        for button in [MouseButton::Left, MouseButton::Middle] {
            surface = surface.on_mouse_down(button, cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                let camera = &mut this.asset_grid.inspector.camera;
                if button == MouseButton::Left && e.click_count == 2 { camera.fit(); }
                else { camera.drag = Some((button, e.position)); }
                window.prevent_default(); cx.stop_propagation(); cx.notify();
            }));
        }
        surface.child(measure)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn graph_receives_wheel_pan_and_reset_in_the_library() {
    use gpui::{AnyWindowHandle, MouseUpEvent, PlatformInput, ScrollDelta, WindowBounds, WindowOptions};
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let mut view = None;
        let win = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui::bounds(Pos::default(), size(px(1100.), px(840.))))),
            ..Default::default()
        }, |window, cx| {
            let panel = cx.new(|_| {
                let mut p = CreationPanel::new(Default::default());
                p.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
                p.enabled = true;
                p.settings = json!({"installed":true,"enabled":true});
                p.page = CreationPage::Entities;
                let entities = (0..15).map(|i| json!({"id":i.to_string(),"name":format!("角色{i}"),"variants":[],
                    "relations":if i == 0 { json!([]) } else { json!([{"entityId":"0","label":"朋友"}]) }})).collect::<Vec<_>>();
                p.data = json!({"project":{"id":"p","revision":1,"name":"山海","entities":entities,"assets":[]}});
                p.form = json!({"assetIds":{"0":true},"assetFolder":"entity:"});
                p.show_graph(true);
                p
            });
            view = Some(panel.clone());
            cx.new(|cx| gpui_base::Root::new(panel, window, cx))
        }).unwrap();
        let win = AnyWindowHandle::from(win);
        let panel = view.unwrap();
        let draw = |cx: &mut App| win.update(cx, |_, w, cx| { w.refresh(); w.draw(cx).clear(cx); }).unwrap();
        for _ in 0..3 { draw(cx); }
        let state = &panel.read(cx).asset_grid.inspector;
        assert_eq!(state.index.orbit.as_ref().unwrap().len(), 14);
        let bounds = state.camera.bounds.get();
        assert!(!bounds.is_empty());
        let position = bounds.center();
        win.update(cx, |_, w, cx| {
            let delta = ScrollDelta::Lines(point(0., 2.));
            w.dispatch_event(PlatformInput::Scroll(ScrollEvent { position, delta, ..Default::default() }), cx);
        }).unwrap();
        draw(cx);
        assert!(panel.read(cx).asset_grid.inspector.camera.zoom.unwrap() > Orbit::new(14).fit(bounds.size));
        let button = MouseButton::Left;
        let delta = point(px(20.), px(10.));
        for click_count in [1, 2] {
            win.update(cx, |_, w, cx| {
                w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, click_count, ..Default::default() }), cx);
                w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position:position + delta, click_count, ..Default::default() }), cx);
            }).unwrap();
            draw(cx);
            let camera = &panel.read(cx).asset_grid.inspector.camera;
            assert_eq!(camera.pan, if click_count == 1 { delta } else { Pos::default() });
            assert_eq!(camera.zoom.is_none(), click_count == 2);
        }
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}

#[test]
fn zoom_keeps_the_pointer_anchor_and_fit_resets_after_pan() {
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
