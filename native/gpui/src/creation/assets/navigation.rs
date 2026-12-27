//! Pane-local library visits. Editing state, menus and the @ picker stay outside history.
use super::*;
use gpui::{Focusable, MouseButton, NavigationDirection as Direction, SharedString};

const SEARCH: &str = "asset-search";
const FIELDS: &[&str] = &[
    "assetFolder", "assetGroup", "flat", "flatEntity", "expandedEntity", "assetKind", "assetTag",
    "assetBrowse", "assetIds", "assetAnchor", "pickedFolder", "createdFolder",
];

struct Visit {
    page: CreationPage,
    form: Value,
    query: SharedString,
    offset: gpui::Point<Pixels>,
}

fn directory(form: &Value) -> &str {
    form["assetFolder"].as_str().or(form["assetGroup"].as_str()).unwrap_or_default()
}

impl Visit {
    fn exists(&self, data: &Value) -> bool {
        let id = directory(&self.form);
        matches!(id, "" | "folder:" | "entity:") || studio::find(&data["assetTree"], id).is_some()
            || studio::find(&data["assetFolders"], id).is_some()
    }
}

#[derive(Default)]
pub(in crate::creation) struct History {
    project: String,
    current: Option<Visit>,
    back: Vec<Visit>,
    forward: Vec<Visit>,
    reopen: bool,
    queries: Vec<String>,
    expanded: bool,
    input: Option<gpui::EntityId>,
    pub(super) focus: Option<gpui::FocusHandle>,
}

impl History {
    fn remember(&mut self, query: &str) {
        let query = query.trim();
        if query.is_empty() || self.queries.first().is_some_and(|q| q == query) { return; }
        self.queries.retain(|q| q != query);
        self.queries.insert(0, query.to_owned());
        self.queries.truncate(20);
    }

    fn update(&mut self, page: CreationPage, form: &Value, scroll: &ScrollHandle) -> &mut Visit {
        let visit = self.current.get_or_insert_with(|| Visit {
            page, form: json!({}), query: Default::default(), offset: Default::default(),
        });
        visit.page = page;
        visit.offset = scroll.offset();
        for &key in FIELDS {
            if visit.form[key] != form[key] { visit.form[key] = form[key].clone(); }
        }
        visit
    }

    fn step(&mut self, direction: Direction, data: &Value) -> Option<Visit> {
        let source = match direction {
            Direction::Back => &mut self.back,
            Direction::Forward => &mut self.forward,
        };
        let visit = std::iter::from_fn(|| source.pop()).find(|v| v.exists(data))?;
        let previous = self.leave();
        match direction {
            Direction::Back => self.forward.push(previous),
            Direction::Forward => self.back.push(previous),
        }
        Some(visit)
    }

    fn leave(&mut self) -> Visit {
        let visit = self.current.take().unwrap();
        self.remember(&visit.query);
        self.expanded = false;
        visit
    }
}

impl CreationPanel {
    pub(super) fn leave_library_folder(&mut self, target: &str) {
        let history = &mut self.asset_grid.navigation;
        if history.project != studio::id(&self.data["project"]) { return; }
        // switch_page clears the form before revisiting its parked directory.
        if !self.fields.contains_key(SEARCH) && self.form.get("assetFolder").is_none() {
            history.reopen = history.current.as_ref().is_some_and(|v| directory(&v.form) == target);
            return;
        }
        history.reopen = false;
        history.update(self.page, &self.form, &self.scroll);
        if directory(&self.form) != target || self.recursive_results() {
            let history = &mut self.asset_grid.navigation;
            let previous = history.leave();
            if previous.exists(&self.data) { history.back.push(previous); }
            history.forward.clear();
        }
    }

    fn apply_library_visit(&mut self, visit: Visit, window: &mut Window, cx: &mut Context<Self>) {
        self.audition.stop();
        self.reset_asset_editor();
        self.keys.pending = None;
        self.page = visit.page;
        for &key in FIELDS { self.form[key] = visit.form[key].clone(); }
        self.form["locateItem"] = Value::Null;
        self.form["searchingLibrary"] = json!(!visit.query.trim().is_empty());
        // Files may have moved while the user was browsing a different folder.
        if self.form["assetIds"].is_object() {
            let (entities, assets) = self.library_items(&visit.query.trim().to_lowercase());
            let indices = if self.entity_target() { entities } else { assets };
            let items = &self.data["project"][self.tag_items()];
            let visible: BTreeSet<_> = indices.into_iter().map(|i| studio::id(&items[i]))
                .filter(|id| self.form["assetIds"][*id] == true).collect();
            if let Some(ids) = self.form["assetIds"].as_object_mut() {
                ids.retain(|id, _| visible.contains(id.as_str()));
            }
        }
        let field = self.search_input(SEARCH, "", window, cx);
        if field.read(cx).value() != visit.query {
            field.update(cx, |input, cx| input.set_value(visit.query.clone(), window, cx));
        }
        self.scroll.set_offset(visit.offset);
        self.asset_grid.navigation.current = Some(visit);
    }

    pub(in crate::creation) fn restore_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = studio::id(&self.data["project"]);
        let history = &mut self.asset_grid.navigation;
        if history.project != project {
            *history = History { project: project.to_owned(), ..Default::default() };
        }
        if std::mem::take(&mut history.reopen) && let Some(visit) = history.current.take()
            && visit.exists(&self.data) && self.selected.is_empty() && self.form["assetIds"].is_null() {
            self.apply_library_visit(visit, window, cx);
        }
        let field = self.search_input(SEARCH, "", window, cx);
        let history = &mut self.asset_grid.navigation;
        if history.input != Some(field.entity_id()) {
            history.input = Some(field.entity_id());
            cx.subscribe(&field, |this, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                    && this.fields.get(SEARCH) == Some(&field) {
                    this.asset_grid.navigation.remember(&field.read(cx).value());
                    cx.notify();
                }
            }).detach();
        }
        history.update(self.page, &self.form, &self.scroll).query = field.read(cx).value();
    }

    fn travel_library(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() || self.asset_menu.is_some() || self.mention.is_some() || self.managing_projects()
            || self.fields.contains_key(mentions::PATH) || self.settings_composing(window, cx) { return; }
        let history = &mut self.asset_grid.navigation;
        history.update(self.page, &self.form, &self.scroll);
        let Some(visit) = history.step(direction, &self.data) else { cx.notify(); return };
        if let Some(focus) = &history.focus { window.focus(focus, cx); }
        self.apply_library_visit(visit, window, cx);
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn navigation_keys(&self, page: Div, cx: &Context<Self>) -> Div {
        page.capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
            if event.is_held || event.prefer_character_input || event.keystroke.modifiers != gpui::Modifiers::alt()
                || this.fields.values().any(|f| f.focus_handle(cx).is_focused(window)) { return; }
            let direction = match event.keystroke.key.as_str() {
                "left" => Direction::Back, "right" => Direction::Forward, _ => return,
            };
            this.travel_library(direction, window, cx);
        })).capture_any_mouse_down(cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
            if let MouseButton::Navigate(direction) = event.button { this.travel_library(direction, window, cx); }
        }))
    }

    pub(super) fn navigation_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let history = &self.asset_grid.navigation;
        let mut bar = style::actions();
        for (direction, key, title, visits) in [
            (Direction::Back, "asset-back", crate::tr_format!("← 后退", "← Back"), &history.back),
            (Direction::Forward, "asset-forward", crate::tr_format!("前进 →", "Forward →"), &history.forward),
        ] {
            let enabled = self.ready() && !visits.is_empty();
            bar = bar.child(style::action(key, if matches!(direction, Direction::Back) { "←" } else { "→" }, enabled, self.wire.scope().epoch, self.palette, window, cx)
                .accessibility_label(title).px_2().h(px(34.)).on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.travel_library(direction, window, cx))));
        }
        bar
    }

    pub(super) fn search_history(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let history = &self.asset_grid.navigation;
        let open = history.expanded;
        let bar = style::actions().child(self.action("asset-search-history", &crate::tr_format!("搜索历史", "Search history"), window, cx, move |this, _| {
            this.asset_grid.navigation.expanded = !open;
        }).aria_expanded(open).selected(open));
        if !open { return bar; }
        if history.queries.is_empty() {
            return bar.child(crate::tr_format!("暂无搜索记录", "No recent searches"));
        }
        let mut recent = div().id("asset-recent-queries").min_w(px(160.)).flex_1().flex().gap_2();
        for query in &history.queries {
            let text = query.clone();
            recent = recent.child(style::action(format!("asset-query:{query}"), query.clone(), self.ready(),
                self.wire.scope().epoch, self.palette, window, cx).flex_none().max_w(px(260.)).truncate()
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let field = this.search_input(SEARCH, "", window, cx);
                    field.update(cx, |input, cx| input.set_value(text.clone(), window, cx));
                    this.form["searchingLibrary"] = json!(true);
                    this.reset_filter_selection();
                    this.asset_grid.navigation.remember(&text);
                    this.asset_grid.navigation.expanded = false;
                    if let Some(focus) = &this.asset_grid.navigation.focus { window.focus(focus, cx); }
                    cx.stop_propagation(); cx.notify();
                })));
        }
        bar.child(recent.smooth_x(window, cx, None))
            .child(self.action("clear-asset-queries", &crate::tr_format!("清空历史", "Clear history"), window, cx, |this, _| {
                this.asset_grid.navigation.queries.clear();
                this.asset_grid.navigation.expanded = false;
            }))
    }
}

#[test]
fn library_history_skips_removed_folders_and_preserves_the_original_selection() {
    let data = json!({"assetTree":[{"id":"folder:a"},{"id":"folder:c"}]});
    let mut history = History::default();
    let scroll = ScrollHandle::default();
    scroll.set_offset(point(px(0.), px(-360.)));
    let selected = json!({"assetFolder":"folder:a","assetIds":{"a":true},"assetTag":["夜景"],"assetPanel":"edit"});
    history.update(CreationPage::Assets, &selected, &scroll).query = "海".into();
    for id in ["folder:b", "folder:c"] {
        let previous = history.leave();
        history.back.push(previous);
        scroll.set_offset(Default::default());
        history.update(CreationPage::Assets, &json!({"assetFolder":id}), &scroll);
    }
    let first = history.step(Direction::Back, &data).unwrap();
    assert_eq!(first.form["assetIds"], selected["assetIds"]);
    assert_eq!(first.form["assetTag"], selected["assetTag"]);
    assert!(first.form["assetPanel"].is_null());
    assert_eq!(first.query.as_ref(), "海");
    assert_eq!(first.offset.y, px(-360.));
    history.current = Some(first);
    let last = history.step(Direction::Forward, &data).unwrap();
    assert_eq!(directory(&last.form), "folder:c");
    assert_eq!(history.queries, ["海"]);
}
