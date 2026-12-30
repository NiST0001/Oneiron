use super::*;

#[test]
fn profile_actions_float_over_the_scroll_and_clear_the_last_card() {
    use crate::controls::content_glass::{self, Frame, SurfaceLevel, visible_bounds};
    use oneiron_raytrace_lab::glass_surface::GlassPose;
    struct Host(Entity<BotPanel>, Frame);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            content_glass::collect(div().w(px(580.)).h(px(380.)).child(self.0.clone()), self.1.clone(), true)
        }
    }

    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        content_glass::install(cx);
        let frame = Frame::default();
        let panel = cx.new(|_| {
            let mut p = BotPanel::new(Default::default(), false);
            p.show(Page::Profile, json!({"botId":"a","name":"旅伴","settings":{"mode":"direct"}}));
            p
        });
        let handle = cx.open_window_sync(Default::default(), |window, cx| {
            let host = cx.new(|_| Host(panel.clone(), frame.clone()));
            cx.new(|cx| gpui_base::Root::new(host, window, cx))
        }).unwrap();
        let scroll = panel.read(cx).scroll.clone();
        let actions = || {
            let f = frame.borrow();
            f.surfaces.iter().filter(|(_, level)| *level == SurfaceLevel::SidebarOverlay)
                .map(|(face, _)| {
                    assert!(f.poses.contains(&(*face, GlassPose::default().sidebar_overlay())));
                    visible_bounds(*face).unwrap()
                }).collect::<Vec<_>>()
        };
        let before = actions();
        assert_eq!(before.len(), 2);
        assert_eq!(scroll.bounds().size.height, px(380.));
        assert_eq!(before[1].bottom(), scroll.bounds().bottom() - px(ACTION_INSET));
        assert!(before.iter().all(|b| b.size.height == px(ACTION_HEIGHT) && b.size.width == px(144.)));
        assert_eq!(before[0].union(&before[1]).center().x, scroll.bounds().center().x);
        assert!(scroll.max_offset().y > px(0.));
        scroll.set_offset(-scroll.max_offset());
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        assert_eq!(actions(), before);
        let last = frame.borrow().surfaces.iter().filter(|(_, level)| *level == SurfaceLevel::Raised)
            .filter_map(|(face, _)| visible_bounds(*face)).map(|b| b.bottom()).max().unwrap();
        assert!(last < before[1].top());
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

#[test]
fn creation_directory_belongs_to_the_original_form_and_only_the_create_request() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let draft = json!({"name":"旅伴", "settings":{"mode":"direct","contextTurns":12,"contextTokens":48000}});
        let panel = cx.new(|_| {
            let mut panel = BotPanel::new(Default::default(), false);
            panel.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
            panel.show(Page::Profile, draft.clone());
            panel
        });
        let window = cx.open_window_sync(Default::default(), |window, cx|
            cx.new(|cx| gpui_base::Root::new(panel.clone(), window, cx))).unwrap();
        gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        let Field::Line(name) = &panel.read(cx).fields["/name"] else { unreachable!() };
        let owner = name.entity_id();
        assert!(!panel.read(cx).profile_changed());
        assert!(!panel.read(cx).fields.contains_key("/instructions"));
        panel.update(cx, |p, _| {
            p.form["settings"]["contextTokens"] = json!(96000);
            assert!(p.profile_changed());
            p.form["settings"]["contextTokens"] = json!(48000);
            assert!(!p.profile_changed());
        });
        let sent = Rc::new(Cell::new(None));
        let sink = sent.clone();
        let sub = cx.subscribe(&panel, move |_, req: &BusinessRequest, _| sink.set(Some(req.params.clone())));
        cx.to_async().spawn(async move |cx| {
            let _sub = sub;
            let path = "/资料/智能体 空间";
            let selected = || PickerOutcome::Selected(vec![path.into()]);
            cx.update(|cx| panel.update(cx, |p, cx| {
                p.picked_directory(owner, selected());
                p.picked_directory(owner, PickerOutcome::Cancelled);
                assert_eq!(p.create_directory.as_deref(), Some(path));
                assert!(p.profile_changed());
                p.submit(cx);
            }));
            let request = sent.take().unwrap();
            assert_eq!(request["operation"], "create");
            assert_eq!(request["args"]["directory"], path);
            assert_eq!(request["args"]["draft"]["name"], "旅伴");
            assert_eq!(request["args"]["draft"]["settings"]["contextTurns"], 12);
            assert_eq!(request["args"]["draft"]["settings"]["contextTokens"], 48000);
            assert!(request["args"]["draft"].get("directory").is_none());
            cx.update(|cx| panel.update(cx, |p, _| {
                p.show(Page::Profile, draft);
                p.picked_directory(owner, selected());
                assert!(p.create_directory.is_none());
            }));
            cx.update(|cx| cx.quit());
        }).detach();
    });
}

#[test]
fn profile_save_keeps_the_default_separate_from_the_conversation_choice() {
    gpui_platform::headless().run(|cx| {
        let panel = cx.new(|_| BotPanel::new(Default::default(), false));
        let sent = Rc::new(Cell::new(None));
        let sink = sent.clone();
        let sub = cx.subscribe(&panel, move |_, req: &BusinessRequest, _| sink.set(Some(req.clone())));
        cx.to_async().spawn(async move |cx| {
            let _sub = sub;
            let choice = json!({"provider":"chat","id":"same"});
            for reset in [false, true] {
                cx.update(|cx| panel.update(cx, |p, cx| {
                    p.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
                    p.show(Page::Profile, json!({"botId":"a","settings":{"mode":"direct"},
                        "model":{"provider":"default","id":"same"},"conversationModel":choice}));
                    if reset { p.form["conversationModel"] = Value::Null; }
                    assert_eq!(p.profile_changed(), reset);
                    p.submit(cx);
                }));
                let req = sent.take().unwrap();
                let args = &req.params["args"];
                assert_eq!(args["draft"]["model"]["provider"], "default");
                assert!(args["draft"].get("conversationModel").is_none());
                assert_eq!(args.get("resetConversationModel"), reset.then_some(&choice));
                cx.update(|cx| panel.update(cx, |p, _| { p.wire.rejected(req.ticket); }));
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}

#[test]
fn confirmed_delete_announces_the_removed_bot_and_returns_to_the_list() {
    use oneiron_native_dev::agent_wire::AgentMethod;
    use std::cell::RefCell;
    gpui_platform::headless().run(|cx| {
        let tickets = Rc::new(Cell::new(0));
        let panel = cx.new(|_| BotPanel::new(tickets.clone(), false));
        let deleted = Rc::new(RefCell::new(Vec::new()));
        let deleted_sink = deleted.clone();
        let deleted_sub = cx.subscribe(&panel, move |_, event: &BotDeleted, _| deleted_sink.borrow_mut().push(event.id.clone()));
        let sent = Rc::new(RefCell::new(Vec::new()));
        let sent_sink = sent.clone();
        let request_sub = cx.subscribe(&panel, move |_, request: &BusinessRequest, _| sent_sink.borrow_mut().push(request.clone()));
        cx.to_async().spawn(async move |cx| {
            let _subs = (deleted_sub, request_sub);
            cx.update(|cx| panel.update(cx, |p, cx| {
                p.wire.set_scope(BusinessScope { epoch: 1, target: None, selection: 1, active: true });
                p.bots = Rc::from([json!({"botId":"a","name":"A","status":"active"})]);
                p.show(Page::Profile, json!({"botId":"a","name":"A","status":"active","settings":{"mode":"direct"}}));
                assert_eq!(tickets.get(), 0);
                p.delete_bot("a", cx);
            }));
            let request = sent.borrow_mut().pop().unwrap();
            assert_eq!(request.params["operation"], "delete");
            assert_eq!(request.params["args"], json!({"botId":"a"}));
            cx.update(|cx| panel.update(cx, |p, cx| {
                p.receive(&Response { connection_epoch: 1, ticket: request.ticket, id: request.ticket,
                    method: AgentMethod::BusinessRequest, result: Ok(json!({"payload":{"items":[]}})) }, cx);
                assert!(p.page == Page::List && p.bots.is_empty());
            }));
            assert_eq!(deleted.borrow().as_slice(), ["a".to_owned()].as_slice());
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
