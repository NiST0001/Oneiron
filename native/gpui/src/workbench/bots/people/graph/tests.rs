use super::*;

#[test]
fn star_map_keeps_reciprocal_links_distinct_and_filters_isolated_people() {
    let people = json!([{"id":"self"},{"id":"one"},{"id":"other"}]);
    let links = json!([{"from":"one","to":"self"},{"from":"self","to":"one"}]);
    assert_eq!(members(rows(&people), rows(&links), ""), ["self","one","other"]);
    assert_eq!(members(rows(&people), rows(&links), "one"), ["one","self"]);
    let (_, positions) = Orbit::rings(1);
    let edges = [Edge::new(0,1,&positions,1.,true,"confirmed"), Edge::new(1,0,&positions,1.,true,"reported")];
    assert_eq!(edge::nearest(&edges,point(px(7.),px(-70.))), Some(0));
    assert_eq!(edge::nearest(&edges,point(px(-7.),px(-70.))), Some(1));
    assert_eq!(edge::nearest(&edges,point(px(0.),px(0.))), None);
}

#[cfg(target_os = "linux")]
#[test]
fn star_map_mounts_with_closed_roster_and_refocuses_on_click() {
    use gpui::{MouseDownEvent, MouseUpEvent, PlatformInput, WindowOptions, WindowBounds, size};
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| {
            let mut panel = BotPanel::status_panel(Default::default());
            panel.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
            panel.selected = json!({"botId":"sample"});
            panel.show(Page::Status, json!({"page":{"person":""}}));
            panel.facts = json!({"mind":{"people":true,"network":true},
                "directory":{"people":[{"id":"self","name":"A"},{"id":"one","name":"B"}],
                "links":[{"from":"self","to":"one","status":"confirmed","label":"朋友"}]}});
            panel
        });
        let win = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui::bounds(Point::default(), size(px(880.), px(940.))))),
            ..Default::default()
        }, |window,cx| cx.new(|cx| gpui_base::Root::new(panel.clone(),window,cx))).unwrap();
        let win = gpui::AnyWindowHandle::from(win);
        win.update(cx, |_, w, cx| {
            for _ in 0..3 { w.refresh(); w.draw(cx).clear(cx); }
            let view = panel.read(cx);
            assert!(!view.showing("person-roster"));
            let bounds = view.camera().bounds.get();
            assert_eq!(bounds.size.height, px(510.));
            let orbit = Orbit::new(1);
            let position = bounds.center() + orbit.position(0) * view.camera().scale(orbit);
            let button = MouseButton::Left;
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, click_count:1, ..Default::default() }),cx);
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, click_count:1, ..Default::default() }),cx);
        }).unwrap();
        assert_eq!(panel.read(cx).form["page"]["person"], "one");
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
