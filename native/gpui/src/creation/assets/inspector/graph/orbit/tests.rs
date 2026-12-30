use super::*;

#[test]
fn graph_receives_wheel_pan_and_reset_in_the_library() {
    use gpui::{MouseDownEvent, AnyWindowHandle, MouseUpEvent, PlatformInput, ScrollDelta, WindowBounds, WindowOptions};
    type Pos = gpui::Point<gpui::Pixels>;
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
        assert!(panel.read(cx).asset_grid.inspector.camera.scale(Orbit::new(14)) > Orbit::new(14).fit(bounds.size));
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
            assert_eq!(camera.scale(Orbit::new(14)) == Orbit::new(14).fit(bounds.size), click_count == 2);
        }
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}
