use super::*;
use crate::{agent_wire::{AgentMethod, Response}, bots::BotOpen, business_wire::{BusinessRequest, BusinessScope},
    p4_models::panel_style::PanelGlass};
use gpui::{AnyWindowHandle, App, Bounds, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput,
    WindowBounds, WindowOptions, point, size};
use serde_json::{Value, json};

#[derive(Default)]
struct Faces(RefCell<Vec<(bool, Bounds<Pixels>)>>);
impl gpui::Global for Faces {}

fn face(card: bool) -> gpui::AnyElement {
    canvas(move |bounds, _, cx| cx.global::<Faces>().0.borrow_mut().push((card, bounds)), |_, _, _, _| {})
        .absolute().inset_0().into_any_element()
}

struct Host(Entity<SidebarView>);
impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = self.0.update(cx, |v, cx| v.row_menu_overlay(&Default::default(), &Default::default(), window, cx));
        div().size_full().child(self.0.clone()).children(menu)
    }
}

#[test]
fn bot_sidebar_selects_by_id_and_keeps_search_across_settings() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        cx.set_global(Faces::default());
        cx.set_global(PanelGlass {
            picker: |_, _, _| None, menu: |_, _, _| None, menu_item: |_, _| unreachable!(),
            regular: |_, _| face(false), selection: |radius, _| face(radius == 15.),
        });
        let panel = cx.new(|_| BotPanel::new(Default::default(), false));
        let requests = Rc::new(RefCell::new(Vec::new()));
        let opened = Rc::new(RefCell::new(Vec::new()));
        let mut rail = None;
        let win = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(360.), px(680.))))),
            ..Default::default()
        }, |window, cx| {
            let view = cx.new(|cx| {
                let mut view = SidebarView::new(window, cx, Default::default(), false);
                view.set_bot_panel(panel.clone(), window, cx);
                view.set_backend_sessions("/project", vec![]);
                view.project.headless_row_actions = true;
                let requests = requests.clone();
                cx.subscribe(&panel, move |_, _, request: &BusinessRequest, _| requests.borrow_mut().push(request.clone())).detach();
                let opened = opened.clone();
                cx.subscribe(&panel, move |_, _, bot: &BotOpen, _| opened.borrow_mut().push(bot.clone())).detach();
                view
            });
            rail = Some(view.clone());
            let host = cx.new(|_| Host(view));
            cx.new(|cx| gpui_base::Root::new(host, window, cx))
        }).unwrap();
        let rail = rail.unwrap();
        let win = AnyWindowHandle::from(win);
        let respond = |op: &str, args: Value, payload: Value, cx: &mut App| {
            let request = requests.borrow_mut().pop().expect("one directory action");
            assert_eq!(request.params["operation"], op);
            assert_eq!(request.params["args"], args);
            assert!(request.params["target"].is_null() && requests.borrow().is_empty());
            panel.update(cx, |p, cx| p.receive(&Response { connection_epoch: 1, ticket: request.ticket, id: request.ticket,
                method: AgentMethod::BusinessRequest, result: Ok(json!({"payload":payload})) }, cx));
        };
        let draw = |cx: &mut App| win.update(cx, |_, window, cx| {
            cx.global::<Faces>().0.borrow_mut().clear();
            window.refresh();
            window.draw(cx).clear(cx);
            cx.global::<Faces>().0.take()
        }).unwrap();
        let click = |bounds: Bounds<Pixels>, cx: &mut App| win.update(cx, |_, window, cx| {
            let position = bounds.center();
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
        }).unwrap();
        panel.update(cx, |p, cx| p.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true }, cx));
        let mut items = json!([
            {"botId":"other","name":"其他","status":"active","mode":"direct"},
            {"botId":"old","name":"Echo","status":"archived","mode":"direct"},
            {"botId":"current","name":"Echo","status":"active","mode":"cognition"}
        ]);
        let groups = json!([{"id":"first","name":"群甲","members":[]},{"id":"second","name":"群乙","members":[]}]);
        respond("list", json!({}), json!({"items":items,"groups":groups,"draft":{}}), cx);
        rail.read(cx).shared.borrow_mut().session_hover_tick = true;
        assert_eq!(draw(cx).iter().filter(|(card, _)| *card).count(), 5);
        assert!(!rail.read(cx).shared.borrow().session_hover_tick);
        let saved = Rc::new(RefCell::new(Vec::new()));
        let sink = saved.clone();
        let _sub = cx.subscribe(&rail, move |_, layout: &SidebarLayout, _| sink.borrow_mut().push(json!(layout)));
        let cards: Vec<_> = draw(cx).into_iter().filter_map(|(card, b)| card.then_some(b)).collect();
        let drag = |cards: &[Bounds<Pixels>], held: bool, cx: &mut App| {
            win.update(cx, |_, window, cx| {
                window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left, position: cards[0].center(), click_count: 1, ..Default::default() }), cx);
                if held {
                    rail.update(cx, |v, _| v.bots.drag.as_mut().unwrap().start -= crate::topbar::HOLD);
                }
            }).unwrap();
            draw(cx);
            win.update(cx, |_, window, cx| {
                let position = point(cards[1].center().x, cards[1].bottom() - px(8.));
                window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position, pressed_button: Some(MouseButton::Left), ..Default::default() }), cx);
                window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left, position, click_count: 1, ..Default::default() }), cx);
            }).unwrap();
        };
        drag(&cards[2..], false, cx);
        assert!(saved.borrow().is_empty());
        drag(&cards[2..], true, cx);
        assert_eq!(saved.borrow()[0]["bots"]["agents"], json!({"current":0,"other":1}));
        drag(&cards[..2], true, cx);
        let layout = saved.borrow()[1].clone();
        assert_eq!(layout["bots"]["groups"], json!({"second":0,"first":1}));
        assert_eq!(layout["bots"]["agents"], saved.borrow()[0]["bots"]["agents"]);
        assert!(requests.borrow().is_empty());
        rail.update(cx, |v, _| v.restore_layout(serde_json::from_value(layout).unwrap()));
        let search = rail.read(cx).bots.search().unwrap().clone();
        win.update(cx, |_, window, cx| search.update(cx, |s, cx| s.set_value("echo", window, cx))).unwrap();
        let faces = draw(cx);
        let cards: Vec<_> = faces.iter().filter_map(|(card, b)| card.then_some(*b)).collect();
        assert_eq!(cards.len(), 2);
        assert!(cards[0].size.width >= px(50.) && cards[0].bottom() < cards[1].top());
        click(cards[0], cx);
        assert!(opened.borrow().is_empty());
        respond("open", json!({"botId":"current"}), json!({"name":"Echo","cwd":"/bots/current/files",
            "sessionId":"permanent","sessionPath":"/bots/current/sessions/a.jsonl"}), cx);
        let bot = opened.borrow_mut().pop().unwrap();
        assert_eq!(bot.id, "current");
        assert_eq!(bot.target.session_id.as_deref(), Some("permanent"));
        rail.update(cx, |v, cx| v.set_active_bot(Some(&bot.id), cx));
        for settings in [true, false] {
            win.update(cx, |_, window, cx| rail.update(cx, |v, cx| v.set_settings(settings, window, cx))).unwrap();
            assert_eq!(draw(cx).iter().filter(|(card, _)| *card).count(), if settings { 0 } else { 2 });
        }
        assert_eq!(rail.read(cx).bots.active.as_deref(), Some("current"));
        assert_eq!(search.read(cx).value().as_ref(), "echo");
        assert!(panel.read(cx).chat_name("old").is_none());
        click(cards[0], cx);
        assert!(requests.borrow().is_empty(), "returning to the current chat reuses its session");
        let restore = draw(cx).into_iter().find(|(card, b)| !card && b.center().y == cards[1].center().y).unwrap().1;
        assert!(restore.left() >= cards[1].right() && restore.right() <= px(MIN_WIDTH + 1.));
        click(restore, cx);
        items[1]["status"] = json!("active");
        respond("archive", json!({"botId":"old","archived":false}), json!({"items":items}), cx);
        assert_eq!(panel.read(cx).chat_name("old"), Some("Echo"));
        assert!(opened.borrow().is_empty());

        // Both agents are named Echo. Menu actions keep the clicked ID, even
        // while the other agent is the current chat.
        let faces = draw(cx);
        let second = faces.iter().filter(|(card, _)| *card).nth(1).unwrap().1;
        let open_menu = |bounds: Bounds<Pixels>, cx: &mut App| {
            let anchor = point(bounds.left() + px(14.), bounds.center().y);
            win.update(cx, |_, window, cx| {
                window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Right, position: anchor, click_count: 1, ..Default::default() }), cx);
                window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Right, position: anchor, click_count: 1, ..Default::default() }), cx);
            }).unwrap();
            draw(cx);
            assert!(rail.read(cx).row_menu_open());
            assert!(requests.borrow().is_empty());
            anchor
        };
        let choose = |anchor: gpui::Point<Pixels>, y, cx: &mut App| {
            click(Bounds::new(anchor + point(px(20.), px(y)), size(px(2.), px(2.))), cx);
            draw(cx);
        };
        let at = open_menu(second, cx);
        choose(at, 79., cx); // Delete opens a separate confirmation.
        assert!(rail.read(cx).row_menu_open() && requests.borrow().is_empty());
        choose(at, 123., cx); // Cancel.
        assert!(!rail.read(cx).row_menu_open() && requests.borrow().is_empty());
        let at = open_menu(second, cx);
        choose(at, 79., cx);
        choose(at, 155., cx);
        respond("delete", json!({"botId":"old"}), json!({"items":[items[0],items[2]]}), cx);
        assert_eq!(panel.read(cx).chat_name("current"), Some("Echo"));
        assert!(panel.read(cx).chat_name("old").is_none());
        draw(cx);
        let at = open_menu(cards[0], cx);
        choose(at, 47., cx);
        let request = requests.borrow_mut().pop().unwrap();
        assert_eq!(request.params["operation"], "read");
        assert_eq!(request.params["args"], json!({"botId":"current"}));
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
