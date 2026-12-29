use super::*;
use gpui::{AnyWindowHandle, WindowOptions};
use oneiron_native_dev::agent_wire::AgentMethod;

#[test]
fn earlier_pages_merge_once_and_detached_tails_request_the_gap() {
    let mut rooms = Rooms::default();
    rooms.merge_page(&mut json!({"messages":[{"seq":20},{"seq":30}],"earlier":true}));
    let earlier = json!({"before":20,"messages":[{"seq":10}]});
    rooms.merge_page(&mut earlier.clone());
    rooms.merge_page(&mut earlier.clone());
    rooms.merge_page(&mut json!({"messages":[{"seq":30},{"seq":40}],"earlier":true}));
    assert!(!rooms.earlier);
    assert_eq!(rooms.messages.len(),4);
    assert_eq!(rooms.last(),40);
    rooms.merge_page(&mut json!({"messages":[{"seq":90}],"earlier":true}));
    assert!(rooms.sync.dirty);
    assert_eq!(rooms.last(),40);
}

#[test]
fn group_editor_chat_and_mode_share_the_room_but_not_the_private_draft() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
        use oneiron_native_dev::agent_wire::{AgentMode, validate_request};
        #[derive(Default)]
        struct Actions(Cell<Vec<gpui::Bounds<gpui::Pixels>>>);
        impl gpui::Global for Actions {}
        cx.set_global(Actions::default());
        let glass = |_, _| div().absolute().inset_0().into_any_element();
        cx.set_global(style::PanelGlass {
            regular: glass, selection: |_, _| gpui::canvas(|bounds, _, cx| {
                let actions = &cx.global::<Actions>().0;
                let mut slots = actions.take();
                slots.push(bounds);
                actions.set(slots);
            }, |_, _, _, _| {}).absolute().inset_0().into_any_element(),
            picker: |_, _, _| None, menu: |_, _, _| None, menu_item: |_, _| unreachable!(),
        });
        let tickets = Rc::new(Cell::new(0));
        let panel = cx.new(|_| BotPanel::new(tickets.clone(), false));
        use crate::controls::content_glass::{Frame, collect};
        struct Host(Entity<BotPanel>, Frame);
        impl gpui::Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                collect(div().size_full().child(self.0.clone()), self.1.clone(), true)
            }
        }
        let frame = Frame::default();
        frame.borrow_mut().lighting = true;
        let host = cx.new(|_| Host(panel.clone(), frame.clone()));
        let window = cx.open_window_sync(WindowOptions::default(), |window,cx|
            cx.new(|cx| gpui_base::Root::new(host,window,cx))).unwrap();
        let window = AnyWindowHandle::from(window);
        let respond = |payload: Value, cx: &mut gpui::App| panel.update(cx, |p,cx| {
            let ticket = tickets.get();
            p.receive(&Response { connection_epoch:1, ticket, id:ticket, method:AgentMethod::BusinessRequest,
                result: Ok(json!({"payload":payload})) },cx);
        });
        let draw = |cx: &mut gpui::App| window.update(cx, |_,window,cx| {
            window.refresh(); window.draw(cx).clear(cx);
        }).unwrap();
        let members = json!([{"botId":"a","name":"甲","status":"active","duty":"主持"},
            {"botId":"b","name":"乙","status":"active","duty":"审核"}]);
        let mut group = json!({"members":members,"id":"room","mode":"free","host":"a","name":"编辑部","announcement":"第一章"});
        panel.update(cx, |p,cx| p.set_scope(BusinessScope { epoch:1, selection:1, target:None, active:true },cx));
        respond(json!({"items":members,"groups":[],"draft":{}}),cx);
        let mut form = json!({"name":"","announcement":"","mode":"free","host":"","members":[]});
        panel.update(cx, |p,cx| p.edit_group(form.clone(),cx));
        draw(cx);
        window.update(cx, |_,window,cx| {
            let Field::Line(name) = &panel.read(cx).fields["/name"] else { unreachable!() };
            name.clone().update(cx, |input,cx| input.set_value("编辑部",window,cx));
        }).unwrap();
        let click = |index: usize, cx: &mut gpui::App| window.update(cx, |_,window,cx| {
            cx.global::<Actions>().0.take();
            window.refresh(); window.draw(cx).clear(cx);
            let position = cx.global::<Actions>().0.take()[index].center();
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left, position, click_count: 1, ..Default::default() }),cx);
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left, position, click_count: 1, ..Default::default() }),cx);
        }).unwrap();
        click(1, cx); // Create, after Back.
        form["name"] = json!("编辑部");
        form["parallel"] = json!(1);
        form["rounds"] = json!(1);
        form["budget"] = json!("0");
        let request = BusinessRequest { ticket: tickets.get(), method: AgentMethod::BusinessRequest,
            params: json!({"domain":"bots","target":null,"operation":"group.save","intentRevision":tickets.get(),"args":{"group":form}}) };
        assert!(panel.read(cx).can_dispatch(&request));
        validate_request(AgentMode::Interactive, request.method, &request.params).unwrap();
        form["id"] = json!("room");
        respond(json!({"groups":[form],"group":form,"messages":[]}),cx);
        draw(cx);
        assert!(panel.read(cx).page == Page::Group);
        assert_eq!(panel.read(cx).rooms.current, form);
        assert_eq!(panel.read(cx).rooms.list, [form]);
        let empty_height = frame.borrow().group_composer.unwrap().bounds.size.height;
        panel.update(cx, |p,cx| p.edit_group(group.clone(),cx));
        draw(cx);
        assert!(frame.borrow().group_composer.is_none());
        panel.update(cx, |p,cx| {
            assert_eq!(p.rooms.duties["b"].read(cx).value().as_ref(),"审核");
            p.remove_member("a");
            assert_eq!(p.form["host"], "b");
            p.remove_member("b");
            assert_eq!(p.form["host"], "");
            assert_eq!(p.form["members"], json!([]));
        });
        click(0, cx);
        assert_eq!(panel.read(cx).wire.pending_args("group.read").unwrap(), &json!({"groupId":"room"}));
        let empty = json!({"members":[],"id":"room","mode":"host","host":"","name":"编辑部","announcement":""});
        respond(json!({"group":empty,"messages":[{"seq":1,"text":"初稿"}]}),cx);
        draw(cx);
        panel.update(cx, |p,cx| p.send("group.save",json!({"group":group}),cx));
        respond(json!({"group":group,"messages":[{"seq":1,"text":"初稿"}]}),cx);
        draw(cx);
        let face = frame.borrow().group_composer.unwrap();
        assert!(face.bounds.size.height < empty_height);
        assert_eq!(face.corner_radius, 20.);
        assert!(!face.over_transcript);
        assert_eq!(crate::controls::accent_corner_lights(face.bounds, px(face.corner_radius),
            face.clip, face.bounds.size, 12_640, 1.).count(), 4);
        window.update(cx, |_,window,cx| panel.update(cx, |p,cx| {
            let draft = p.rooms.drafts["room"].editor.as_ref().unwrap();
            input::insert_token(draft,"@乙",true,window,cx);
            p.send_group_text(window,cx);
            assert_eq!(p.wire.pending_args("group.send").unwrap()["text"],"@乙 ");
        })).unwrap();
        respond(json!({"group":group,"after":1,"messages":[{"seq":2,"text":"@乙"}],"speakers":[{"botId":"b"}],"runningMode":"free"}),cx);
        draw(cx);
        panel.update(cx, |p,cx| {
            assert!(p.rooms.drafts["room"].editor.as_ref().unwrap().read(cx).value().is_empty());
        });
        window.update(cx, |_,window,cx| panel.update(cx, |p,cx| {
            let editor = p.rooms.drafts["room"].editor.clone().unwrap();
            editor.update(cx, |e,cx| e.set_value("下一条",window,cx));
            window.focus(&gpui::Focusable::focus_handle(&editor,cx),cx);
            p.mention_key("tab",window,cx);
            let args = p.wire.pending_args("group.send").unwrap();
            assert_eq!(args["queue"],true);
            assert_eq!(args["text"],"下一条");
        })).unwrap();
        respond(json!({"group":group,"after":2,"messages":[],"speakers":[{"botId":"b"}],"runningMode":"free",
            "queued":{"count":1,"next":"下一条"}}),cx);
        draw(cx);
        panel.update(cx, |p,cx| {
            assert_eq!(p.rooms.queued,Some((1,"下一条".into())));
            assert!(p.rooms.drafts["room"].editor.as_ref().unwrap().read(cx).value().is_empty());
            let mut args = p.group_args();
            args["mode"] = json!("host");
            p.send("group.mode",args,cx);
        });
        group["mode"] = json!("host");
        let cwd = std::env::temp_dir().join("bots").join("b");
        let path = cwd.join("private.jsonl");
        respond(json!({"group":group,"after":2,"messages":[],"runningMode":"free",
            "speakers":[{"botId":"b","stage":"action","cwd":cwd,"sessionPath":path}]}),cx);
        draw(cx);
        let p = panel.read(cx);
        assert_eq!(p.rooms.messages.len(),2);
        assert_eq!(p.rooms.current["mode"],"host");
        assert_eq!(p.rooms.running_mode,"free");
        assert!(p.chat_name("a").is_none());
        click(3, cx);
        let args = panel.read(cx).wire.pending_args("group.yolo").unwrap();
        assert_eq!(args["enabled"], true);
        assert_eq!(args["confirmed"], true);
        respond(json!({"group":group,"yolo":true,"after":2,"messages":[],"runningMode":"free",
            "speakers":[{"botId":"b","stage":"action","cwd":cwd,"sessionPath":path}]}),cx);
        assert!(panel.read(cx).rooms.yolo);
        click(6, cx); // Member usage after modes, YOLO, settings and refresh.
        let query = panel.read(cx).group_args();
        assert_eq!(query["usagePage"],json!({"view":"members","page":0}));
        click(7, cx); // Switch before the member page arrives.
        panel.update(cx, |p,cx| {
            let page = |view: &str| json!({"after":2,"messages":[],"runningMode":"free",
                "speakers":[{"botId":"b","stage":"action","cwd":cwd,"sessionPath":path}],
                "usage":{"view":view,"page":0,"pages":1,"entries":[]}});
            let rounds = p.group_args();
            assert_eq!(rounds["usagePage"],json!({"view":"rounds","page":0}));
            p.receive_group_background("group.read",&rounds,page("rounds"),true,cx);
            p.receive_group_background("group.read",&query,page("members"),true,cx);
            assert_eq!(p.rooms.usage["view"],"rounds");
        });
        click(7, cx);
        assert!(panel.read(cx).group_args().get("usagePage").is_none());
        let cards = window.update(cx, |_,window,cx|
            cx.new(|cx| crate::backend_interactions::InteractionPanel::new(window,cx))).unwrap();
        let sync = |cx: &mut gpui::App| panel.update(cx, |p,cx| p.sync_group_requests(&cards,cx));
        cards.update(cx, |v,cx| {
            v.set_scope("/other".into(), None, 1, 1, false, cx);
            v.update_permissions(1, &json!([{"id":"other","cwd":cwd.with_file_name("a"),"sessionPath":path}]), cx);
        });
        sync(cx);
        assert!(panel.read(cx).rooms.pending.is_empty());
        cards.update(cx, |v,cx| {
            v.update_permissions(1, &json!([{"id":"allow","cwd":cwd,"sessionPath":path}]), cx);
            v.update_questions(1, &json!([{"id":"ask","method":"input","cwd":cwd,"sessionPath":path}]), cx);
        });
        sync(cx);
        panel.update(cx, |p,cx| {
            let mut live = json!({"id":"room","revision":7,"runningMode":"free",
                "activity":{"id":"room","running":true,"speaking":["a","b"],"unread":0,"last":2},
                "speakers":[{"botId":"a","cwd":"/a","sessionPath":"/a/private","stage":"action","text":"# 草案"},
                    {"botId":"b","cwd":cwd,"sessionPath":path}]});
            p.group_event(&live,cx);
            p.sync_group_requests(&cards,cx);
            assert!(p.rooms.pending.is_empty()); // The second runtime has yet to accept this turn.
            live["revision"] = json!(8);
            live["speakers"][1]["stage"] = json!("action");
            p.group_event(&live,cx);
            p.group_event(&json!({"id":"room","revision":7,"speakers":[]}),cx);
            assert_eq!(p.group_sessions().len(),2);
            assert_eq!(p.rooms.speakers[0].text,"# 草案");
            assert!(p.rooms.speaking("a") && p.rooms.speaking("b"));
            let patch = json!({"id":"room","revision":10,"base":8,"activity":live["activity"],
                "deltas":[{"botId":"a","text":" 续写","tool":"read"}]});
            p.group_event(&patch,cx);
            p.group_event(&patch,cx);
            assert_eq!(p.rooms.speakers[0].text,"# 草案 续写");
            p.group_event(&json!({"id":"room","revision":11,"base":10,"activity":live["activity"],
                "deltas":[{"botId":"a","text":"不完整"},{"botId":"missing","text":"失配"}]}),cx);
            assert!(p.rooms.sync.dirty);
            assert_eq!(p.rooms.speakers[0].text,"# 草案 续写");
            p.rooms.sync.dirty = false;
            p.group_event(&json!({"id":"room","revision":14,"base":12,"activity":live["activity"],
                "deltas":[{"botId":"a","text":"缺段"}]}),cx);
            assert!(p.rooms.sync.dirty);
            assert_eq!(p.rooms.speakers[0].text,"# 草案 续写");
        });
        draw(cx);
        assert!(frame.borrow().lights.iter().any(|l| matches!(l.shape,
            oneiron_raytrace_lab::ui_material::UiLightShape::Ring { stroke: 1., .. } | oneiron_raytrace_lab::ui_material::UiLightShape::ClippedRing { stroke: 1., .. })));
        panel.update(cx, |p,cx| {
            let args = json!({"groupId":"room","after":2});
            let mut page = json!({"after":2,"messages":[{"seq":3,"text":"已落盘"}],"revision":8});
            p.receive_group_background("group.read",&args,page.clone(),true,cx);
            p.rooms.merge_page(&mut page);
            p.receive_group("group.read", json!({"group":group,"messages":[{"seq":2,"text":"旧尾页"}],
                "revision":8,"activity":{"id":"room","last":2}}),cx);
            assert_eq!(p.rooms.messages.len(),3);
            assert_eq!(p.rooms.last(),3);
            assert_eq!(p.rooms.speakers[0].text,"# 草案 续写");
            let seen = json!({"groupId":"room","after":3});
            p.receive_group_background("group.seen",&seen,Value::Null,false,cx);
            assert_eq!(p.rooms.sync.seen,0);
            assert_eq!(p.rooms.sync.failed_seen,Some(3));
            p.receive_group_background("group.seen",&json!({"groupId":"other","after":99}),Value::Null,true,cx);
            assert_eq!(p.rooms.sync.seen,0);
            p.receive_group_background("group.seen",&seen,json!({"activity":{
                "id":"room","revision":14,"last":4,"unread":1}}),true,cx);
            assert_eq!(p.rooms.sync.seen,3);
            p.group_activity(&json!([{"id":"room","revision":14,"last":4,"unread":3}]));
            assert_eq!(p.rooms.activity["room"].unread,1);
            assert!(!p.rooms.speaking("a"));
        });
        sync(cx);
        assert_eq!(panel.read(cx).rooms.pending[0].0, "b");
        let counts = panel.read(cx).rooms.pending[0].1.counts;
        assert_eq!((counts.permissions, counts.questions), (1, 1));
        click(6, cx); // Pending member shortcut follows modes, YOLO, settings and refresh.
        assert_eq!(panel.read(cx).wire.pending_args("open").unwrap()["botId"], "b");
        cards.update(cx, |v,cx| {
            v.update_permissions(1, &json!([]), cx);
            v.update_questions(1, &json!([]), cx);
        });
        sync(cx);
        assert!(panel.read(cx).rooms.pending.is_empty());
        respond(json!({"name":"乙","cwd":cwd,"sessionPath":path,"sessionId":"b-session"}),cx);
        assert_eq!(panel.read(cx).chat_name("b"), Some("乙"));
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
