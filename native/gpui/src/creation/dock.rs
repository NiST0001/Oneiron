//! Per-pane controls and drafts, shared project replies.
use super::*;

impl CreationPanel {
    pub(crate) fn route(&self) -> CreationPage {
        match self.page() {
            CreationPage::Permissions => CreationPage::Home,
            CreationPage::Entities => CreationPage::Assets,
            page => page,
        }
    }

    pub(crate) fn sibling(&self, tickets: Rc<Cell<u64>>) -> Self {
        let mut pane = Self::new(tickets);
        pane.palette = self.palette;
        pane.settings = self.settings.clone();
        pane.wire.set_scope(self.wire.scope().clone());
        #[cfg(feature = "creation")]
        {
            pane.hover.set_scope(self.wire.scope().clone());
            pane.activity = self.activity.clone();
            pane.library_location = self.library_location.clone();
        }
        pane.copy_project(&self.data);
        pane
    }

    pub(crate) fn forward_link(&mut self, from: CreationPage, target: &Entity<Self>, cx: &mut Context<Self>) {
        target.update(cx, |other, cx| {
            #[cfg(feature = "creation")]
            if self.page == CreationPage::Video && let Some(clip) = self.form["scriptClip"].as_str()
                && let Some(position) = self.video_position() {
                if let Err(error) = other.select_timeline_target(position["sequenceId"].as_str(), Some(clip), None, cx) {
                    other.error = Some(error);
                }
            } else if self.page == CreationPage::Nodes && !self.selected.is_empty() {
                other.locate_node(&self.selected, cx);
            } else if self.route() == CreationPage::Assets && self.selected.is_empty() && !other.editing_entity()
                && let Some(id) = self.form["assetGroup"].as_str().or(self.form["assetFolder"].as_str()) {
                other.visit_asset_folder(id);
            } else if self.page == CreationPage::Entities {
                if !other.editing_entity() {
                    other.switch_page(self.page, &self.selected, None);
                }
            } else if self.page == CreationPage::Text && !self.selected.is_empty() {
                let jump = self.form["scriptJump"].take();
                if jump.is_object() { other.show_jobs(false); }
                other.open_text_asset(&self.selected, cx);
                if jump.is_object() { other.form["scriptJump"] = jump; }
            } else if !self.selected.is_empty() {
                other.switch_page(self.page, &self.selected, None);
            } else if self.page == CreationPage::Video && let Some(position) = self.video_position() {
                other.show_jobs(false);
                other.locate_generation(label(&position["sequenceId"]), label(&position["trackId"]));
            }
            if self.route() == CreationPage::Home {
                if self.page != other.page { other.switch_page(self.page, "", None); }
                other.form["projectsOpen"] = self.form["projectsOpen"].take();
            }
            cx.notify();
        });
        self.mount_page(from, false, cx);
    }

    fn copy_project(&mut self, source: &Value) {
        #[cfg(feature = "creation")]
        if source.get("project").is_some() { self.invalidate_video_previews(); }
        for key in ["project", "entry", "entries", "recent", "assetFolders", "assetTree", "folderFavorites", "assetDirectories", "nodeOutputs", "videoPosition",
            "grants", "canUndo", "canRedo", "lastEdit"] {
            if let Some(value) = source.get(key) { self.data[key] = value.clone(); }
        }
    }

    pub(super) fn release_missing(&mut self, payload: &Value, cx: &mut Context<Self>) {
        if payload["removedProjects"].as_array().is_some_and(|ids| ids.contains(&self.data["project"]["id"])) {
            self.release(cx);
        }
    }

    pub(crate) fn share_reply(&mut self, payload: &Value, cx: &mut Context<Self>) {
        self.release_missing(payload, cx);
        if let Some(deleted) = payload.get("deletedProject") {
            if self.data["project"]["id"] == *deleted { self.release(cx); }
            self.copy_project(payload);
        } else if let Some(settings) = payload.get("settings") {
            self.settings = settings.clone();
            if !self.available() { self.release(cx); }
        } else if let Some(project) = payload.get("project") {
            if project["id"] != self.data["project"]["id"] {
                self.switch_page(self.page, "", project["id"].as_str());
            } else if self.editing_entity() {
                if let (Some(id), Some(revision)) = (project["id"].as_str(), project["revision"].as_u64()) {
                    self.project_changed(id, revision, cx);
                }
                return;
            }
            #[cfg(feature = "creation")]
            {
                self.select_delivered_image(payload);
                self.accept_nodes("open", project);
            }
            self.copy_project(payload);
            #[cfg(feature = "creation")]
            {
                self.text_sync_project();
                self.text_resume(cx);
            }
        } else if self.page == CreationPage::Permissions && let Some(people) = payload["people"].as_array() {
            self.people = people.clone();
        } else if payload.get("entries").is_some() || payload.get("grants").is_some() {
            self.copy_project(payload);
        } else { return; }
        cx.notify();
    }
}

#[cfg(all(test, feature = "creation"))]
#[test]
fn split_editors_share_the_first_open_and_route_replies_back_to_their_own_controls() {
    use crate::{backend_interactions::InteractionPanel, business_workbench::BusinessWorkbench};
    use CreationPage::{Assets, Entities, Nodes};
    use gpui::{AnyWindowHandle, WindowBounds, WindowOptions, bounds, size};
    use std::cell::RefCell;

    struct Pair(Entity<BusinessWorkbench>);
    impl Render for Pair {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().flex().children(self.0.read(cx).creation_panes().into_iter().map(|(_, panel)|
                div().flex_1().min_w_0().h_full().child(panel)))
        }
    }
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let mut workbench = None;
        let win = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds(Default::default(), size(px(1400.), px(840.))))),
            ..Default::default()
        }, |window, cx| {
            let auth = cx.new(|cx| InteractionPanel::new(window, cx));
            let view = cx.new(|cx| BusinessWorkbench::new(Default::default(), auth, window, cx));
            workbench = Some(view.clone());
            let pair = cx.new(|_| Pair(view));
            cx.new(|cx| gpui_base::Root::new(pair, window, cx))
        }).unwrap();
        let view = workbench.unwrap();
        let requests = Rc::new(RefCell::new(Vec::new()));
        let sink = requests.clone();
        let _sub = cx.subscribe(&view, move |_, r: &BusinessRequest, _| sink.borrow_mut().push(r.clone()));
        let reply = |op: &str, payload: Value, cx: &mut App| {
            let req = requests.borrow_mut().pop().unwrap();
            assert_eq!(req.params["operation"], op);
            assert!(requests.borrow().is_empty());
            view.update(cx, |p, cx| p.receive(&Response { connection_epoch: 1, ticket: req.ticket, id: req.ticket,
                method: req.method, result: Ok(json!({"payload":payload})) }, cx));
        };
        let pages = |pages: &[CreationPage], cx: &mut App| view.update(cx, |p, cx| p.set_creation_pages(pages, cx));
        view.update(cx, |p, cx| p.set_creation_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true }, cx));
        reply("settings", json!({"settings":{"installed":true,"enabled":true}}), cx);
        pages(&[CreationPage::Home, Assets], cx);
        pages(&[Nodes, CreationPage::Home, Assets], cx);
        reply("home", json!({"entries":[{"id":"a","openedAt":1}]}), cx);
        let project = |revision| json!({"project":{"id":"a","name":"剪辑","revision":revision,"assets":[],"entities":[],"types":[]}});
        reply("open", project(5), cx);
        pages(&[Nodes, Assets], cx);
        let panel = |page, cx: &App| view.read(cx).creation_panes().into_iter().find(|&(p, _)| p == page).unwrap().1;
        let nodes = panel(Nodes, cx);
        let entities = panel(Assets, cx);
        assert_ne!(nodes, entities);
        assert_eq!(nodes.read(cx).data["project"]["revision"], 5);
        AnyWindowHandle::from(win).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        entities.update(cx, |p, _| p.selected = "local".into());
        nodes.update(cx, |p, cx| p.send("save", json!({}), cx));
        pages(&[Assets, Nodes], cx);
        assert!(entities.read(cx).ready() && !nodes.read(cx).ready());
        let ui = |request: Value, cx: &mut App| AnyWindowHandle::from(win).update(cx, |_, window, cx| {
            view.update(cx, |v, cx| v.creation_ui(&request, window, cx))
        }).unwrap();
        let selection = |id: &str, revision: u64, cx: &mut App| ui(json!({"op":"ui.selection", "projectId":id, "revision":revision}), cx);
        view.update(cx, |v, _| v.set_current_creation_page(Some(Assets)));
        let navigate = |revision: u64, cx: &mut App| ui(json!({"op":"ui.navigate", "projectId":"a", "revision":revision, "page":"nodes"}), cx);
        assert!(navigate(5, cx).is_err());
        assert!(selection("other", 5, cx).is_err());
        assert!(selection("a", 6, cx).is_err());
        assert_eq!(rows(&selection("a", 5, cx).unwrap()["panes"]).len(), 2);
        assert!(!nodes.read(cx).ready());
        reply("save", project(6), cx);
        assert!(nodes.read(cx).notice.as_deref().is_some_and(|title| title.contains('6')));
        assert!(entities.read(cx).notice.is_none());
        assert_eq!(panel(Assets, cx), entities);
        assert_eq!(entities.read(cx).selected, "local");
        assert_eq!(entities.read(cx).data["project"]["revision"], 6);
        assert!(nodes.read(cx).ready());
        assert_eq!(navigate(6, cx).unwrap()["page"], "nodes");
        assert_eq!(entities.read(cx).selected, "local");

        let reading = |pane: &Entity<CreationPanel>, cx: &App| {
            let pane = pane.read(cx);
            pane.activity.reading(pane.page, cx)
        };
        let draw = |cx: &mut App| AnyWindowHandle::from(win).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        nodes.update(cx, |p, cx| p.send("assets.import", json!({"paths":["a","b"]}), cx));
        let ticket = requests.borrow().last().unwrap().ticket;
        let measure = |ticket, cx: &mut App| view.update(cx, |w, cx|
            w.creation_progress(&json!({"ticket":ticket,"frame":1,"total":2}), cx));
        assert_eq!(reading(&entities, cx), Some(("导入中", None)));
        draw(cx);
        measure(ticket + 1, cx);
        assert_eq!(reading(&nodes, cx), Some(("导入中", None)));
        measure(ticket, cx);
        assert_eq!(reading(&entities, cx), Some(("导入中", Some(50.))));
        draw(cx);
        pages(&[Assets], cx);
        assert_eq!(rows(&selection("a", 6, cx).unwrap()["panes"]).len(), 1);
        reply("assets.import", json!({"error":"导入失败"}), cx);
        measure(ticket, cx);
        assert!(reading(&entities, cx).is_none());
        pages(&[Assets, Nodes], cx);
        let notice = |id: &str, revision, text: &str, cx: &mut App| view.update(cx, |w, cx|
            w.creation_changed(id, revision, &json!({"notice":text}), cx));
        notice("a", 7, "部分文件同步失败", cx);
        reply("open", project(7), cx);
        assert_eq!(entities.read(cx).sync_notice(cx), Some("部分文件同步失败"));
        notice("a", 7, "角色/entity.json：格式错误", cx);
        notice("b", 9, "其他工程", cx);
        notice("a", 6, "旧版本", cx);
        assert_eq!(nodes.read(cx).sync_notice(cx), Some("角色/entity.json：格式错误"));
        assert!(requests.borrow().is_empty());
        draw(cx);
        entities.update(cx, |p, cx| p.set_input_enabled(false, cx));
        entities.update(cx, |p, cx| { p.project_changed("a", 8, cx); });
        assert!(requests.borrow().is_empty());
        entities.update(cx, |p, cx| p.set_input_enabled(true, cx));
        reply("open", project(8), cx);
        assert_eq!(entities.read(cx).data["project"]["revision"], 8);
        assert_eq!(nodes.read(cx).data["project"]["revision"], 8);
        assert_eq!(nodes.read(cx).sync_notice(cx), None);

        let links = Rc::new(RefCell::new(Vec::new()));
        let log = links.clone();
        let _link = cx.subscribe(&view, move |_, link: &crate::business_workbench::CreationLink, _|
            log.borrow_mut().push((link.from, link.to)));
        nodes.update(cx, |p, cx| p.open_project("a", Entities, "actor", cx));
        reply("open", project(8), cx);
        assert_eq!(links.take(), [(Nodes, Assets)]);
        assert_eq!(nodes.read(cx).page(), Nodes);
        assert_eq!(entities.read(cx).selected, "actor");
        assert_eq!(entities.read(cx).page(), Entities);
        assert_eq!(entities.read(cx).route(), Assets);
        pages(&[Assets], cx);
        assert!(!nodes.read(cx).enabled);
        entities.update(cx, |p, cx| p.refresh(cx));
        let mut active = project(8);
        active["project"]["jobs"] = json!([{"id":"j","input":{"kind":"image","provider":"evolink"},"status":"submitted"}]);
        reply("open", active, cx);
        entities.update(cx, |p, _| p.form["entity"] = json!({"name":"未保存"}));
        assert_eq!(rows(&selection("a", 8, cx).unwrap()["panes"]).len(), 1);
        assert_eq!(entities.read(cx).form["entity"]["name"], "未保存");
        assert!(reading(&entities, cx).is_none());
        let image_active = |cx: &mut App| entities.update(cx, |pane, cx| pane.image_generation(cx).is_some());
        assert!(image_active(cx));
        draw(cx);
        notice("a", 8, "文件尚未齐全", cx);
        assert_eq!(entities.read(cx).sync_notice(cx), Some("文件尚未齐全"));
        notice("a", 8, "", cx);
        assert_eq!(entities.read(cx).sync_notice(cx), None);
        view.update(cx, |w, cx| w.creation_changed("a", 9, &json!({"job":{"id":"j","running":true,"progress":"35"}}), cx));
        assert!(image_active(cx));
        assert_eq!(entities.read(cx).data["project"]["revision"], 8);
        view.update(cx, |w, cx| w.creation_changed("a", 10, &json!({"job":{"id":"j","running":false},"notice":"读取失败"}), cx));
        assert_eq!(entities.read(cx).sync_notice(cx), Some("读取失败"));
        assert_eq!(entities.read(cx).form["entity"]["name"], "未保存");
        assert_eq!(entities.read(cx).data["project"]["revision"], 8);
        assert!(!image_active(cx));
        let removed = json!({"removedProjects":["a"],"entries":[{"id":"b"}],"recent":[]});
        entities.update(cx, |pane, cx| pane.share_reply(&removed, cx));
        assert!(!entities.read(cx).has_project());
        assert_eq!(entities.read(cx).data["entries"][0]["id"], "b");
        assert!(requests.borrow().is_empty());
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
