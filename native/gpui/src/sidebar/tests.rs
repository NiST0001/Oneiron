use super::*;

#[test]
fn latest_click_survives_reprojection_until_the_exact_row_is_replaced() {
    use crate::project_catalog::{CatalogBranch, CatalogProject, CatalogSession, ProjectCatalog};
    use gpui::WindowOptions;

    const CWD: &str = "/fixture";
    const OTHER: &str = "/fixture/linked";
    const A: &str = "session:/fixture/a.jsonl\0a";
    const B_PATH: &str = "/fixture/b.jsonl";
    const C_PATH: &str = "/fixture/c.jsonl";
    let mut catalog = ProjectCatalog { standalone: Default::default(), projects: vec![CatalogProject { cwd: CWD.into(), name: "Project".into(),
        topology_unavailable: false, branches: vec![CatalogBranch { cwd: OTHER.into(), name: "linked".into(), git_branch: true,
            unavailable: false, sessions: [(B_PATH, "b"), (C_PATH, "c")].into_iter().map(|(path, id)| CatalogSession {
                target: ConversationTarget { cwd: OTHER.into(), session_path: Some(path.into()), session_id: Some(id.into()) },
                route: crate::backend_chat::session_route(path, id), registered: false,
                label: "Shared title".into(), mtime: None, tokens: None,
            }).collect() }] }] };
    let key = |path, id| SessionKey::Backend { project: Rc::from(OTHER), route: Rc::from(format!("session:{path}\0{id}")) };
    gpui_platform::headless().run(move |cx| {
        gpui_base::init(cx);
        let win = cx.open_window_sync(WindowOptions::default(), |window, cx|
            cx.new(|cx| SidebarView::new(window, cx, Default::default(), false))).unwrap();
        win.update(cx, |view, _, _| {
            view.set_backend_sessions(CWD, vec![(A.into(), "Source".into())]);
            view.set_project_catalog(&catalog, &Default::default());
            // Exercise the post-input capture in a Sidebar-only fixture.
            assert!(view.request_session_chat(&key(B_PATH, "b")));
            let old_c = key(C_PATH, "c");
            let mut unread = footer_unread::UnreadSessions::default();
            unread.observe(&serde_json::json!({"entries":[{
                "sessionPath":C_PATH, "sessionId":"c", "cwd":OTHER, "generation":9
            }]}));
            view.unread = unread.summary();
            assert!(!view.open_completion(C_PATH, 8));
            assert!(view.open_completion(C_PATH, 9));
            assert_eq!(view.shared.borrow().request_chat.as_ref().unwrap().latest.as_ref(),
                Some(&catalog.projects[0].branches[0].sessions[1].target));
            assert!(view.active_session().is_none()); // Foreign click has no legacy route.
            let target = catalog.projects[0].branches[0].sessions[1].target.clone();
            view.select_backend_route(Some(A));
            let pressed_row = view.tree.rows().into_iter().find(|row|
                matches!(row, tree::Row::Session { key, .. } if key == &old_c)).unwrap();
            view.row_press = Some((pressed_row, gpui::point(gpui::px(10.), gpui::px(10.))));
            catalog.projects[0].branches[0].sessions[1].label = "Renamed".into();
            view.set_project_catalog(&catalog, &Default::default());
            assert!(view.row_press.is_some());
            let captured = view.shared.borrow().request_chat.clone().unwrap();
            assert!(captured.route.is_none());
            assert_eq!(captured.catalog, Some((target, "Shared title".into())));
            // A partial result gives no negative evidence. A new SDK ID at
            // the same path does, even with the same label.
            let branch = &mut catalog.projects[0].branches[0];
            let mut c = branch.sessions.pop().unwrap();
            branch.unavailable = true;
            view.set_project_catalog(&catalog, &Default::default());
            assert!(view.shared.borrow().request_chat.is_some());
            c.target.session_id = Some("replacement".into());
            c.route = crate::backend_chat::session_route(C_PATH, "replacement");
            let replacement = c.target.clone();
            catalog.projects[0].branches[0].sessions.push(c);
            view.set_project_catalog(&catalog, &Default::default());
            assert!(view.shared.borrow().request_chat.is_none());
            assert!(view.row_press.is_none());
            assert!(!view.open_completion(C_PATH, 9));
            assert!(!view.request_session_chat(&old_c));

            let replacement_key = key(C_PATH, "replacement");
            let row = view.tree.rows().into_iter().find(|row|
                matches!(row, tree::Row::Session { key, .. } if key == &replacement_key)).unwrap();
            assert!(view.row_is_action_target(&row));
            assert!(view.request_session_chat(&replacement_key));
            assert_eq!(view.shared.borrow().request_chat.as_ref().unwrap().catalog,
                Some((replacement, "Renamed".into())));
            let branch = &mut catalog.projects[0].branches[0];
            branch.sessions.pop();
            branch.unavailable = false;
            view.set_project_catalog(&catalog, &Default::default());
            assert!(view.shared.borrow().request_chat.is_none());
            assert!(!view.row_is_action_target(&row));
            assert!(!view.request_session_chat(&replacement_key));

            // The saved index and unread jump both retain the original UUID route.
            let draft = "local-draft:12345678-1234-4abc-8def-1234567890ab";
            let branch = &mut catalog.projects[0].branches[0];
            let mut saved = branch.sessions[0].clone();
            saved.target.session_path = Some(C_PATH.into());
            saved.target.session_id = Some("c".into());
            saved.route = draft.into();
            branch.sessions.push(saved);
            view.set_project_catalog(&catalog, &Default::default());
            view.set_backend_scope(OTHER);
            assert!(view.open_completion(C_PATH, 9));
            assert_eq!(view.shared.borrow().request_chat.as_ref().unwrap().route.as_deref(), Some(draft));
        }).unwrap();
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

#[test]
fn footer_layout_preserves_scroll_clearance_and_separates_pending() {
    for height in [0., 100., 240., 800.] {
        let layout = super::FooterLayout::new(height);
        assert!(layout.content_top <= layout.content_bottom);
        assert!(layout.content_bottom <= layout.footer_top());
        assert!(layout.footer_top() + layout.footer_height <= height);
    }
}

#[test]
fn session_route_uses_the_exact_cwd_and_path() {
    use super::{SessionKey, session_route};
    let one = SessionKey::Local { cwd: "/demo", path: "/work/session".into() };
    let two = SessionKey::Local { cwd: "/demo/work", path: "/session".into() };
    assert_eq!(session_route(&one), "5:/demo/work/session");
    assert_ne!(session_route(&one), session_route(&two));
}

#[test]
fn backend_refresh_preserves_routes_selection_and_local_drafts() {
    use super::tree::Row;
    use super::{Tree, session_route};
    let mut tree = Tree::demo();
    tree.set_backend_sessions("workspace", vec![]);
    assert!(tree.is_backend() && tree.sessions().is_empty());

    let route = "/exact/会话.jsonl";
    tree.set_backend_sessions("workspace", vec![(route.into(), "旧标题".into())]);
    let key = tree.sessions()[0].key.clone();
    tree.select(key.clone());
    tree.set_backend_sessions("workspace", vec![
        ("other".into(), "另一个".into()),
        (route.into(), "新标题".into()),
        (route.into(), "重复".into()),
        ("local-draft:1".into(), "保留路由".into()),
    ]);
    assert_eq!(tree.sessions().len(), 2);
    assert_eq!(tree.selected().map(session_route).as_deref(), Some(route));
    assert!(matches!(tree.rows().last(), Some(Row::Session { key: current, name, .. })
        if current == &key && &**name == "新标题"));

    tree.set_backend_sessions("workspace", vec![]);
    assert!(tree.selected().is_none());
    let draft = "local-draft:12345678-1234-4abc-8def-1234567890ab";
    tree.merge_backend_local_drafts(&[draft.into()]);
    assert!(tree.select_backend_route(Some(draft)));
    tree.set_backend_sessions("workspace", vec![(route.into(), "新标题".into())]);
    assert_eq!(tree.selected().map(session_route).as_deref(), Some(draft));
    tree.set_backend_sessions("other workspace", vec![]);
    assert!(tree.selected().is_none() && tree.sessions().is_empty());
}

#[test]
fn new_draft_routes_never_reuse_archived_drafts_or_the_empty_route() {
    let mut tree = super::Tree::demo();
    let first = tree.new_draft().unwrap();
    tree.set_archived(&first, true);
    let second = tree.new_draft().unwrap();
    assert_eq!(super::session_route(&first), "local-draft:1");
    assert_eq!(super::session_route(&second), "local-draft:2");
    assert_eq!(tree.demo_archive_count(), 1);
    assert!(tree.session(&first).is_some());
}

#[test]
fn settings_navigation_orders_all_business_pages_without_changing_indices() {
    let local = super::settings_navigation(false);
    assert_eq!(local.iter().map(|&(section, _)| section).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(local.iter().all(|&(_, group)| group.is_none()));
    let business = super::settings_navigation(true);
    let mut sections = business.iter().map(|&(section, _)| section).collect::<Vec<_>>();
    assert_eq!(sections.last(), Some(&2));
    sections.sort_unstable();
    assert_eq!(sections, (0..super::SECTIONS.len() + super::BUSINESS_SECTIONS.len()).collect::<Vec<_>>());
    assert_eq!(business.iter().filter(|&&(_, group)| group.is_some()).count(), 4);
    // Motion uses the display ordinal; button identity and host requests use section.
    for (visible, &(section, _)) in business.iter().enumerate() {
        assert_eq!(business[visible].0, super::destination_section(super::section_destination(section).unwrap()));
    }
    assert_eq!([3, 4, 5, 6, 7].map(super::section_title), ["模型", "工具与能力", "插件", "使用总览", "提供商"]);
}

#[test]
fn settings_selection_moves_one_raised_face_and_retires_on_close() {
    use super::*;
    use crate::controls::content_glass::{Frame, SurfaceLevel, collect};
    struct Host(gpui::Entity<SidebarView>, Frame);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            collect(self.0.clone(), self.1.clone(), true)
        }
    }
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let frame = Frame::default();
        let win = cx.open_window_sync(gpui::WindowOptions::default(), |window, cx| {
            let view = cx.new(|cx| SidebarView::new(window, cx, Default::default(), false));
            cx.new(|_| Host(view, frame.clone()))
        }).unwrap();
        let mut previous = None;
        for section in [Some(0), Some(1), None] {
            win.update(cx, |host, window, cx| host.0.update(cx, |view, cx| {
                view.shared.borrow_mut().section = section.unwrap_or_default();
                view.set_settings(section.is_some(), window, cx);
                view.advance(window, true, false, false, cx);
                cx.notify();
            })).unwrap();
            cx.update_window(win.into(), |_, window, cx| { window.refresh(); window.draw(cx).clear(cx); }).unwrap();
            let rows: Vec<_> = frame.borrow().surfaces.iter().filter_map(|(patch, level)|
                (*level == SurfaceLevel::Raised && patch.surface.corner_radius == 11.).then_some(patch.surface.y)).collect();
            assert_eq!(rows.len(), usize::from(section.is_some()));
            if let Some(&y) = rows.first() {
                if let Some(old) = previous { assert!(y > old); }
                previous = Some(y);
            }
        }
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

#[test]
fn settings_sections_have_stable_titles() {
    assert_eq!([0, 1, 2].map(super::section_title), ["通用", "外观", "关于"]);
    assert_eq!(super::section_title(usize::MAX), "通用");
    assert_eq!([0, 1, 2].map(super::section_destination), [
        Some(super::Destination::General), Some(super::Destination::Appearance), Some(super::Destination::About),
    ]);
    assert_eq!(super::section_destination(usize::MAX), None);
    for section in 0..super::SECTIONS.len() {
        assert_eq!(super::destination_section(super::section_destination(section).unwrap()), section);
    }
    for (index, (title, destination)) in super::BUSINESS_SECTIONS.into_iter().enumerate() {
        let section = super::SECTIONS.len() + index;
        assert_eq!(super::section_title(section), title);
        assert_eq!(super::section_destination(section), Some(destination));
        assert_eq!(super::destination_section(destination), section);
    }
}
