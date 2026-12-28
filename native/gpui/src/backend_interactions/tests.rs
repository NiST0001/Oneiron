use super::*;

#[test]
fn workspace_activation_requires_a_fresh_plain_non_ime_press() {
    let mut event = gpui::KeyDownEvent {
        keystroke: Keystroke::parse("enter").unwrap(), is_held: false, prefer_character_input: false,
    };
    assert_eq!(workspace_key_down(&event), Some(KeyboardButton::Enter));
    event.is_held = true;
    assert_eq!(workspace_key_down(&event), None);
    event.is_held = false;
    event.prefer_character_input = true;
    assert_eq!(workspace_key_down(&event), None);
    event.prefer_character_input = false;
    event.keystroke = Keystroke::parse("shift-enter").unwrap();
    assert_eq!(workspace_key_down(&event), None);
    event.keystroke = Keystroke::parse("space").unwrap();
    assert_eq!(workspace_key_down(&event), Some(KeyboardButton::Space));
}

#[test]
fn recovery_actions_stay_inside_status_drawer() {
    for action in [WorkspaceAction::RetryHistory, WorkspaceAction::EarlierHistory, WorkspaceAction::LaterHistory] {
        assert!(action.is_status_recovery() && action.is_command_drawer());
        assert!(!action.is_external());
    }
}

#[test]
fn auth_submit_uses_auth_revision_and_fresh_keyboard_press_rules() {
    let controls = WorkspaceControls {
        revision: 1, auth_revision: 2, history_pending: false,
        model_label: None, model_actions_enabled: false, model_choices_enabled: false,
        resume_label: None, auth_label: None, auth_text: None,
        queue_detail: None, actions: Vec::new(),
    };
    let submit = WorkspaceAction::SubmitAuthText;
    assert!(submit.is_auth() && submit.checks_keyboard_press());
    assert_eq!(controls.revision_for(submit), 2);
}

#[test]
fn model_rows_keep_their_identity_and_refresh_has_its_own_gate() {
    let opening = ModelSearch { opening: 3, kind: ModelSearchKind::Model };
    let id = |opening, action| model_row_key("backend-model-option", Some(opening), action);
    assert_eq!(id(opening, ModelAction::Choose(2)), id(opening, ModelAction::Current(2)));
    assert_ne!(id(opening, ModelAction::Choose(2)), id(opening, ModelAction::Choose(3)));
    assert_ne!(id(opening, ModelAction::Choose(2)), id(ModelSearch { opening: 4, ..opening }, ModelAction::Choose(2)));

    let refresh = WorkspaceAction::Model(9, ModelAction::Refresh);
    let choose = WorkspaceAction::Model(9, ModelAction::Choose(2));
    let current = WorkspaceAction::Model(9, ModelAction::Current(0));
    let mut controls = WorkspaceControls {
        revision: 1, auth_revision: 0, history_pending: false,
        model_label: Some("选择会话模型".into()), model_actions_enabled: true, model_choices_enabled: true,
        resume_label: None, auth_label: None, auth_text: None, queue_detail: None,
        actions: vec![(refresh, "刷新".into()), (choose, "候选".into()), (current, "当前模型".into())],
    };
    assert!(controls.action_enabled(refresh) && controls.action_enabled(choose));
    assert!(controls.action_enabled(current));
    controls.model_actions_enabled = false;
    assert!(!controls.action_enabled(refresh) && controls.action_enabled(choose));
    controls.model_actions_enabled = true;
    controls.model_choices_enabled = false;
    assert!(controls.action_enabled(refresh) && !controls.action_enabled(choose));
}

#[test]
fn inline_reference_progress_keeps_cancel_and_failure_remains_visible() {
    let mut controls = InlineReferenceControls { generation: 1, status: None,
        actions: vec![(InlineReferenceAction::Cancel, "取消".into())] };
    assert!(controls.present());
    assert!(controls.status.is_none());
    controls.actions.clear();
    assert!(!controls.present());
    controls.status = Some("引用操作未提交 · 草稿已保留".into());
    assert!(controls.present());
}

#[test]
fn pending_navigation_accepts_an_owner_snapshot_after_selection_but_fences_late_reads() {
    let mut model = Model { scope: Some(Scope { cwd: "/primary".into(), path: None, epoch: 4, selection: 1 }), ..Model::default() };
    let first = model.snapshot(InteractionKind::Permissions).unwrap();
    model.scope.as_mut().unwrap().selection += 1;
    model.scope_generation += 1;
    let background = json!([{"id":"request","cwd":"/other","sessionPath":"/sdk/background.jsonl"}]);
    assert!(model.apply_snapshot(&first, &background));
    assert_eq!(model.navigation.groups().next().unwrap().scope.cwd, "/other");
    assert!(!model.apply_snapshot(&first, &json!([])));
    let next = model.snapshot(InteractionKind::Permissions).unwrap();
    assert!(!model.apply_snapshot(&next, &json!({})));
    assert_eq!(model.navigation.groups().count(), 1);
    model.scope.as_mut().unwrap().epoch += 1;
    assert!(!model.apply_snapshot(&next, &json!([])));
}

#[test]
fn group_requests_follow_speakers_and_keep_the_parked_session_separate() {
    use gpui::{AnyWindowHandle, WindowOptions};
    use std::cell::RefCell;
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let win = cx.open_window_sync(WindowOptions::default(), |window, cx| {
            cx.new(|cx| InteractionPanel::new(window, cx))
        }).unwrap();
        let panel = win.entity(cx).unwrap();
        let events = Rc::new(RefCell::new(Vec::new()));
        let log = events.clone();
        cx.subscribe(&panel, move |source, event: &InteractionRequest, cx| {
            // The parked route changes after emission, before the host admits the intent.
            if event.method == AgentMethod::PermissionResolve {
                source.update(cx, |p, cx| p.set_scope("/other".into(), None, 8, 4, false, cx));
            }
            assert!(source.read(cx).admits(event));
            log.borrow_mut().push((event.method, event.group_member.clone(), event.params.clone()));
        }).detach();
        let a = PendingScope { cwd: "/bots/a".into(), path: "/sdk/a".into() };
        let b = PendingScope { cwd: "/bots/b".into(), path: "/sdk/b".into() };
        let window = AnyWindowHandle::from(win);
        let respond = |answer: Value, cx: &mut App| window.update(cx, |_, window, cx| {
            panel.update(cx, |panel, cx| {
                assert!(panel.external_scroll_id(window).is_none());
                let key = panel.model.front().unwrap().0.clone();
                let activation = Activation { scope_generation: panel.model.scope_generation,
                    input_generation: panel.input_generation, incarnation: panel.model.cards[&key].incarnation };
                if key.kind == InteractionKind::Questions {
                    // Chat becomes active again while the answer button is held.
                    panel.set_scope("/chat".into(), Some("/sdk/chat".into()), 8, 5, true, cx);
                }
                panel.dispatch(&key, activation, answer, window, cx);
            });
        }).unwrap();
        panel.update(cx, |p, cx| {
            p.headless_input = true;
            p.set_tickets(Rc::new(Cell::new(0)));
            p.set_scope("/chat".into(), Some("/sdk/chat".into()), 8, 3, true, cx);
            p.update_permissions(8, &json!([
                {"id":"parked", "cwd":"/chat", "sessionPath":"/sdk/chat"},
                {"id":"crossed", "cwd":a.cwd, "sessionPath":b.path},
                {"id":"grant", "cwd":a.cwd, "sessionPath":a.path}
            ]), cx);
            p.update_questions(8, &json!([{"id":"ask", "cwd":b.cwd, "sessionPath":b.path, "method":"confirm"}]), cx);
            p.set_group_sessions(vec![b.clone(), a.clone()], 8, cx);
            p.update_permissions(7, &json!([]), cx);
            assert_eq!(p.model.front().unwrap().1, 1);
        });
        respond(json!("allow-once"), cx);
        panel.update(cx, |p, cx| {
            p.set_group_sessions(vec![b.clone()], 8, cx);
            let mut receipt = Response { connection_epoch: 7, ticket: 1, id: 1,
                method: AgentMethod::PermissionResolve, result: Ok(Value::Null) };
            assert!(!p.model.receive(&receipt));
            receipt.connection_epoch = 8;
            assert!(p.model.receive(&receipt));
            assert_eq!(p.model.front().unwrap().0.id, "ask");
        });
        respond(json!({"confirmed":false}), cx);
        panel.update(cx, |p, cx| {
            p.set_group_sessions(Vec::new(), 8, cx);
            assert_eq!(p.model.front().unwrap().0.id, "parked");
        });
        window.update(cx, |_, window, cx| {
            assert_eq!(panel.read(cx).external_scroll_id(window).unwrap().1, Some(InteractionKind::Permissions));
        }).unwrap();
        assert_eq!(events.take(), [
            (AgentMethod::PermissionResolve, Some(a), json!({"requestId":"grant", "resolution":"allow-once"})),
            (AgentMethod::QuestionResolve, Some(b), json!({"requestId":"ask", "response":{"confirmed":false}})),
        ]);
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

#[test]
fn requests_advance_one_at_a_time_in_session_arrival_order() {
    use InteractionKind::{Permissions, Questions};
    let mut model = Model { active: true, scope: Some(Scope {
        cwd: "/work".into(), path: Some("/a".into()), epoch: 1, selection: 1,
    }), ..Default::default() };
    let update = |model: &mut Model, kind, values: Value| {
        let receipt = model.snapshot(kind).unwrap();
        assert!(model.apply_snapshot(&receipt, &values));
    };
    let first = json!({"id":"z", "cwd":"/work", "sessionPath":"/a", "createdAt":1});
    let second = json!({"id":"a", "cwd":"/work", "sessionPath":"/a", "createdAt":1});
    let other = json!({"id":"b", "cwd":"/work", "sessionPath":"/b"});
    let question = json!({"id":"q", "cwd":"/work", "sessionPath":"/a", "method":"confirm"});
    let front = |model: &Model| model.front().map(|(key, waiting)| (key.id.clone(), waiting));
    update(&mut model, Permissions, json!([other, first, second]));
    update(&mut model, Questions, json!([question]));
    assert_eq!(front(&model), Some(("z".into(), 2)));
    let key = model.front().unwrap().0.clone();
    let incarnation = model.cards[&key].incarnation;
    let click = Activation { scope_generation: 0, incarnation, input_generation: 0 };
    assert!(model.current(&key, click));
    assert!(!model.current(&Key { id: "a".into(), ..key.clone() }, click));
    model.cards.get_mut(&key).unwrap().expanded = false;
    update(&mut model, Permissions, json!([second, first, other]));
    model.scope.as_mut().unwrap().path = Some("/b".into());
    assert_eq!(front(&model), Some(("b".into(), 0)));
    model.scope.as_mut().unwrap().path = Some("/a".into());
    assert_eq!(front(&model), Some(("z".into(), 2)));
    assert!(!model.cards[&key].expanded);
    model.cards.get_mut(&key).unwrap().expanded = true;
    for (ticket, settlement) in [(1, Settlement::NotDispatched), (2, Settlement::Accepted)] {
        model.pending.insert(ticket, Pending { key: key.clone(), incarnation });
        assert!(model.locked(&key) && model.current(&key, click));
        model.finish(ticket, settlement);
    }
    assert!(!model.current(&key, click));
    assert_eq!(front(&model), Some(("a".into(), 1)));
    update(&mut model, Permissions, json!([other])); // Cancelled at the source.
    assert_eq!(front(&model), Some(("q".into(), 0)));
    update(&mut model, Questions, json!([]));
    assert_eq!(front(&model), None);
    assert_eq!(model.navigation.groups().count(), 1);
}
