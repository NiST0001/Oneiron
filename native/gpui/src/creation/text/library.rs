//! Text folder navigation and the document list, sharing the library's asset operations.
use super::*;
use crate::controls::{content_glass, primary_activation, RowBand};
use crate::glass_window::SessionCards;
use crate::sidebar::CardFace;
use gpui::{AnyElement, Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent};
use oneiron_native_dev::scroll::SmoothViewport;
use std::collections::BTreeSet;

const TEXT_CARD_HEIGHT: f32 = 46.;
const TEXT_CARD_GAP: f32 = 6.;
const TEXT_FOLDER_STRIP: f32 = 34.;
const TEXT_CARD_LIGHT_BASE: u64 = 1 << 42;

fn attach_conversation_face(button: Button, key: ElementId, lift: f32, selected: bool,
    cards: Option<SessionCards>, palette: NativePalette) -> Button {
    let forced = palette == NativePalette::Contrast;
    let corners_key = key.clone();
    let overlay = gpui::canvas(move |slot, window, cx| {
        let viewport = window.viewport_size();
        let mask = window.content_mask().bounds.intersect(&gpui::bounds(gpui::point(px(0.), px(0.)), viewport));
        let row = mask.intersect(&slot);
        if row.size.width <= px(0.) || row.size.height <= px(0.) { return None; }
        let face = CardFace::new(slot);
        let (card, patch, pose) = face.projected(row, viewport, window.mouse_position(), lift)?;
        if let Some(cards) = &cards { cards.borrow_mut().push((patch, pose)); }
        if lift > 0. { style::project_label(slot, card.bounds()); }
        let clip = card.visible_clip(row)?;
        if !forced && let Some(frame) = content_glass::light_frame(window) {
            let hovering = !cx.has_active_drag() && window.is_window_active() && window.is_window_hovered()
                && row.contains(&window.mouse_position());
            let target = if selected { 1. } else if hovering { 0.09 } else { 0. };
            let timing = crate::controls::motion_timing(if target > 0. { 160 } else { 85 }, palette, window, cx);
            let gain = gpui_base::motion::transition((corners_key.clone(), "text-card-corners"), target,
                timing, window, cx);
            if gain > 0. {
                let mut frame = frame.borrow_mut();
                let first = TEXT_CARD_LIGHT_BASE + 4 * frame.lights.len() as u64;
                frame.lights.extend(crate::controls::accent_corner_lights_scaled(
                    card.bounds(), card.cut(), clip, viewport, first, [gain, 1.]));
            }
        }
        forced.then_some((card, clip))
    }, move |_, mark, window, _| {
        if let Some((card, clip)) = mark { card.paint_forced(clip, selected, window); }
    }).absolute().inset_0().size_full();
    button.relative().child(overlay)
}

enum TextEntry {
    Folder { id: String, depth: usize, expanded: bool, has_children: bool },
    Document { id: String, depth: usize },
}

fn markdown_file_name(name: &str) -> bool {
    std::path::Path::new(name).extension().and_then(|extension| extension.to_str())
        .is_none_or(|extension| extension.eq_ignore_ascii_case("md"))
}

impl CreationPanel {
    pub(in crate::creation) fn open_text_new(&mut self) {
        if !self.ready() { return; }
        self.form["textNew"] = json!(true);
        self.form["textNewFormat"] = json!("md");
        if self.form["textNewTemplate"].is_null() { self.form["textNewTemplate"] = json!("blank"); }
    }

    fn text_trail(&self) -> Vec<(String, String)> {
        let mut trail = Vec::new();
        let mut key = self.text.folder.clone();
        for _ in 0..64 {
            if key == "text" {
                trail.push(("text".to_owned(), crate::i18n::tr("文本").to_owned()));
                break;
            }
            let Some(item) = studio::find(&self.data["assetTree"], &key) else { break; };
            trail.push((key.clone(), label(&item["name"]).to_owned()));
            key = label(&item["parent"]).to_owned();
            if key == "group:text" {
                trail.push(("text".to_owned(), crate::i18n::tr("文本").to_owned()));
                break;
            }
        }
        trail.reverse();
        if trail.is_empty() { trail.push(("text".to_owned(), crate::i18n::tr("文本").to_owned())); }
        trail
    }

    fn text_document_matches(&self, asset: &Value, query: &str) -> bool {
        query.is_empty()
            || ["name", "path", "folder"].iter().any(|key| label(&asset[*key]).to_lowercase().contains(query))
            || rows(&asset["tags"]).iter().any(|tag| label(tag).to_lowercase().contains(query))
    }

    fn text_folder_has_children(&self, id: &str) -> bool {
        rows(&self.data["assetTree"]).iter().any(|node| node["shortcut"] != true
                && studio::id(node).starts_with("folder:") && label(&node["parent"]) == id)
            || rows(&self.data["project"]["assets"]).iter().any(|asset|
                asset["kind"] == "text" && assets::in_folder(asset, id))
    }

    fn text_search_expansion(&self, folder: &str, query: &str, expand: &mut BTreeSet<String>) -> bool {
        let mut found = false;
        for node in rows(&self.data["assetTree"]) {
            if node["shortcut"] == true || label(&node["parent"]) != folder || !studio::id(node).starts_with("folder:") {
                continue;
            }
            let id = studio::id(node);
            let descendant = self.text_search_expansion(id, query, expand);
            if descendant { expand.insert(id.to_owned()); }
            if descendant || label(&node["name"]).to_lowercase().contains(query) { found = true; }
        }
        for asset in rows(&self.data["project"]["assets"]).iter() {
            if asset["kind"] == "text" && assets::in_folder(asset, folder) && self.text_document_matches(asset, query) {
                found = true;
            }
        }
        found
    }

    fn text_collect_entries(&self, folder: &str, depth: usize, query: &str, out: &mut Vec<TextEntry>) {
        let searching = !query.is_empty();
        for node in rows(&self.data["assetTree"]) {
            if node["shortcut"] == true || label(&node["parent"]) != folder || !studio::id(node).starts_with("folder:") {
                continue;
            }
            let id = studio::id(node);
            let open = self.text.expanded.contains(id);
            if searching {
                let mut children = Vec::new();
                self.text_collect_entries(id, depth + 1, query, &mut children);
                if label(&node["name"]).to_lowercase().contains(query) || !children.is_empty() {
                    let has_children = !children.is_empty();
                    out.push(TextEntry::Folder { id: id.to_owned(), depth, expanded: open, has_children });
                    if open { out.extend(children); }
                }
            } else {
                let has_children = self.text_folder_has_children(id);
                out.push(TextEntry::Folder { id: id.to_owned(), depth, expanded: open, has_children });
                if open { self.text_collect_entries(id, depth + 1, query, out); }
            }
        }
        for asset in rows(&self.data["project"]["assets"]).iter().rev() {
            if asset["kind"] != "text" || !assets::in_folder(asset, folder) { continue; }
            if searching && !self.text_document_matches(asset, query) { continue; }
            out.push(TextEntry::Document { id: studio::id(asset).to_owned(), depth });
        }
    }

    fn text_entries(&self, query: &str) -> Vec<TextEntry> {
        let mut entries = Vec::new();
        self.text_collect_entries(&self.text.folder, 0, query, &mut entries);
        entries
    }

    fn text_list_row(&mut self, entry: &TextEntry, focus: &gpui::FocusHandle, slot: gpui::Bounds<gpui::Pixels>, window: &mut Window,
        cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let ready = self.ready();
        match entry {
            TextEntry::Folder { id, depth, expanded, has_children } => {
                let depth = *depth;
                let expanded = *expanded;
                let has_children = *has_children;
                let Some(node) = studio::find(&self.data["assetTree"], id).cloned() else {
                    return div().into_any_element();
                };
                let name = label(&node["name"]).to_owned();
                let path = self.data["assetDirectories"][id.as_str()].as_str().unwrap_or("");
                let path = path.strip_prefix("assets/").unwrap_or(path).to_owned();
                let selected = self.form["pickedFolder"] == id.as_str();
                let key = ElementId::from(format!("text-folder-{id}"));
                let hint: gpui::SharedString = format!("{name} · {path}").into();
                let target = id.to_string();
                let click_target = id.to_string();
                let focus_click = focus.clone();
                let menu_id = id.to_string();
                let focus_menu = focus.clone();
                let inset = depth.min(8) as f32 * 12.;
                let chevron = if !has_children { "" } else if expanded { "▾" } else { "›" };
                let button = Button::new(key.clone()).track_focus(&focus).disabled(!ready)
                    .when(ready, |b| b.cursor_pointer()).focus_visible(|s| s.underline())
                    .aria_expanded(expanded).aria_toggled(selected.into()).accessibility_label(hint)
                    .flex_1().min_w_0().h(px(TEXT_FOLDER_STRIP)).flex_row().items_center().gap_2()
                    .pl(px(8.)).pr(px(10.)).rounded(px(8.))
                    .text_size(type_px(16.)).text_color(rgb(if selected { p.selection_ink() } else { p.colors().text }))
                    .when(selected, |b| b.font_weight(FontWeight::MEDIUM))
                    .child(div().w(px(12.)).flex_none().text_center().text_size(type_px(14.)).text_color(rgb(p.colors().muted))
                        .child(chevron))
                    .child(crate::sidebar::sized_entry_icon(true, 18.))
                    .child(div().min_w_0().flex_1().truncate().child(name));
                let button = self.asset_destination(button, target.clone(), cx)
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if !this.ready() { return; }
                        this.open_folder_menu(&menu_id, false, &focus_menu, event.position, window, cx);
                    }))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if !this.ready() || !primary_activation(event) { return; }
                        if event.click_count() > 1 || matches!(event, ClickEvent::Keyboard(_)) {
                            this.text_visit_folder(&click_target);
                            if matches!(event, ClickEvent::Keyboard(_)) { this.keys.pending = Some(("text-keys", 0, Default::default())); }
                        } else {
                            this.text_toggle_folder(&click_target);
                        }
                        window.focus(&focus_click, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }));
                div().w_full().h_full().flex().items_center().pl(px(inset))
                    .child(style::selection_feedback(button, key, self.wire.scope().epoch, ready, 8., p, window, cx))
                    .into_any_element()
            }
            TextEntry::Document { id, depth } => {
                let depth = *depth;
                let Some(asset) = studio::find(&self.data["project"]["assets"], id).cloned() else {
                    return div().into_any_element();
                };
                let name = assets::file_name(&asset).to_owned();
                let path = label(&asset["path"]).to_owned();
                let folder = label(&asset["folder"]);
                let folder = folder.strip_prefix("assets/").unwrap_or(folder).to_owned();
                let format = label(&asset["textFormat"]).to_owned();
                let badge = short_badge(&path, &format);
                let selected = self.text.selected == id.as_str();
                let dirty = (self.text.loaded == id.as_str() && self.text.dirty) || self.text.drafts.contains_key(id.as_str());
                let key = ElementId::from(format!("text-doc-{id}"));
                let click_id = id.to_string();
                let menu_id = id.to_string();
                let menu_focus = focus.clone();
                let key_id = id.to_string();
                let key_focus = focus.clone();
                let click_focus = focus.clone();
                let button = Button::new(key.clone()).track_focus(&focus).disabled(!ready)
                    .when(ready, |b| b.cursor_pointer()).focus_visible(|s| s.underline())
                    .aria_toggled(selected.into()).accessibility_label(format!("{name} · {path} · {badge}"));
                let (button, lift) = style::feedback(button, key.clone(), self.wire.scope().epoch, ready, p, window, cx);
                let cards = crate::glass_window::RootView::creation_card_glass(window, cx);
                let mut button = button.flex_1().min_w_0().h_full().flex_row().items_center().gap_2()
                    .pl(px(10.)).pr(px(10.)).text_color(rgb(p.colors().text));
                button = attach_conversation_face(button, key.clone(), lift, selected, cards, p);
                button = button
                    .child(crate::sidebar::sized_entry_icon(false, 20.))
                    .child(div().min_w_0().flex_1().flex().flex_col().justify_center().overflow_hidden()
                        .child(div().w_full().truncate().text_size(type_px(19.)).line_height(px(27.))
                            .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD)).child(name))
                        .child(div().w_full().truncate().text_size(type_px(13.)).line_height(px(16.))
                            .text_color(rgb(p.colors().muted)).child(folder)))
                    .when(dirty, |d| d.child(div().flex_none().size(px(8.)).rounded_full()
                        .bg(rgb(if p == NativePalette::Contrast { 0xffffff } else { p.selection_ink() }))))
                    .when(!dirty, |d| d.child(crate::sidebar::session_card_arrow(p == NativePalette::Contrast)));
                let button = self.asset_source(button, &asset, cx)
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if !this.ready() { return; }
                        this.select_kind(false);
                        if this.form["assetIds"][menu_id.as_str()] != true {
                            this.form["assetIds"] = json!({(menu_id.clone()):true});
                            this.reset_asset_editor();
                            this.text_select(&menu_id, cx);
                        }
                        this.open_asset_menu(Some(&menu_id), &menu_focus, event.position, false, window, cx);
                    }))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if event.is_held || event.keystroke.modifiers != Default::default() { return; }
                        if event.keystroke.key == "f2" {
                            this.select_kind(false);
                            this.open_asset_menu(Some(&key_id), &key_focus, slot.center(), true, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if !this.ready() || !primary_activation(event) { return; }
                        let mods = window.modifiers();
                        if mods.control || mods.platform {
                            if !this.form["assetIds"].is_object() { this.form["assetIds"] = json!({}); }
                            let on = this.form["assetIds"][click_id.as_str()] != true;
                            this.form["assetIds"][click_id.as_str()] = json!(on);
                            if on {
                                this.select_kind(false);
                                this.reset_asset_editor();
                                this.text_select(&click_id, cx);
                            }
                        } else {
                            this.select_kind(false);
                            this.form["assetIds"] = json!({(click_id.clone()):true});
                            this.reset_asset_editor();
                            this.text_select(&click_id, cx);
                            window.focus(&click_focus, cx);
                        }
                        cx.notify();
                    }));
                let inset = depth.min(8) as f32 * 12.;
                div().w_full().h_full().flex().items_center().pl(px(inset))
                    .child(style::Projected(button)).into_any_element()
            }
        }
    }

    fn text_submit_new(&mut self, cx: &mut Context<Self>) {
        let name = self.value("text-new-name", cx).trim().to_owned();
        if name.is_empty() {
            self.error = Some(crate::i18n::tr("请填写文本名称").into());
            cx.notify();
            return;
        }
        if !markdown_file_name(&name) {
            self.error = Some(crate::i18n::tr("文本仅支持 Markdown（.md）格式").into());
            cx.notify();
            return;
        }
        let template = label(&self.form["textNewTemplate"]).to_owned();
        let content = text_template(&template).map(str::to_owned);
        self.text_create(name, "md".to_owned(), content, cx);
    }

    fn text_new_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let input = self.search_input("text-new-name", crate::i18n::tr("文件名（如 笔记.md）"), window, cx);
        let template = label(&self.form["textNewTemplate"]).to_owned();
        let template = if template.is_empty() { "blank".to_owned() } else { template };
        let mut templates = style::actions();
        for (key, title) in [
            ("blank", crate::i18n::tr("空白")),
            ("outline", crate::i18n::tr("故事大纲")),
            ("script", crate::i18n::tr("剧本")),
        ] {
            let selected = template == key;
            let button = self.action(format!("text-new-template-{key}"), title, window, cx, move |this, _| {
                this.form["textNewTemplate"] = json!(key);
            }).h(px(28.)).px_2().text_size(type_px(13.));
            templates = templates.child(studio::active(button, selected, p, window, cx));
        }
        let submit = style::actions()
            .child(self.action("text-new-cancel", crate::i18n::tr("取消"), window, cx, |this, _| {
                this.form["textNew"] = Value::Null;
            }).h(px(32.)).px_3().text_size(type_px(15.)))
            .child(self.action("text-new-create", crate::i18n::tr("创建"), window, cx,
                |this, cx| this.text_submit_new(cx)).h(px(32.)).px_3().text_size(type_px(15.)));
        style::raised(div().w_full().flex_none().flex().flex_col().gap_2().p_2(), p, p.colors().raised, 10., cx)
            .child(style::input(&input, p, cx))
            .child(studio::caption(crate::i18n::tr("模板"), p))
            .child(div().w_full().overflow_hidden().child(templates))
            .child(submit)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.is_held || event.keystroke.modifiers != Default::default()
                    || !matches!(event.keystroke.key.as_str(), "escape" | "enter")
                    || this.settings_composing(window, cx) { return; }
                if event.keystroke.key == "escape" { this.form["textNew"] = Value::Null; }
                else if this.fields.get("text-new-name").is_some_and(|field| field.focus_handle(cx).is_focused(window)) {
                    this.text_submit_new(cx);
                } else { return; }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
    }

    pub(super) fn text_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        if self.text.folder != "text" && !self.text_folder_in(&self.text.folder) {
            self.text.folder = "text".into();
        }
        let search = self.search_input("text-search", crate::i18n::tr("搜索文本"), window, cx);
        let query = search.read(cx).value().trim().to_lowercase();
        let current = self.text.folder.clone();
        if self.text.search_query != query || self.text.search_root != current {
            self.text.search_query = query.clone();
            self.text.search_root = current.clone();
            if !query.is_empty() {
                let mut expand = BTreeSet::new();
                self.text_search_expansion(&current, &query, &mut expand);
                self.text.expanded.extend(expand);
            }
        }
        let entries = self.text_entries(&query);
        let mut top = style::actions();
        top = top.child(self.action("text-new", crate::i18n::tr("新建文本"), window, cx, |this, _| this.open_text_new())
            .h(px(32.)).px_2().text_size(type_px(15.)));
        top = top.child(self.path_button(Choose::Import, window, cx));
        top = top.child(self.new_folder_button(window, cx));
        let mut crumbs = div().w_full().min_w_0().flex().flex_wrap().items_center().gap_1();
        let trail = self.text_trail();
        for (index, (id, title)) in trail.iter().enumerate() {
            let target = id.to_string();
            let active = target == self.text.folder;
            let button = self.action(format!("text-crumb-{index}-{id}"), title, window, cx, move |this, _| {
                this.text_visit_folder(&target);
            }).flex_none().max_w(px(140.)).truncate().h(px(28.)).px_1().text_size(type_px(14.));
            if index > 0 { crumbs = crumbs.child("›"); }
            crumbs = crumbs.child(studio::active(button, active, p, window, cx));
        }
        let list = if entries.is_empty() {
            let detail = if query.is_empty() {
                crate::i18n::tr("还没有文本，点击「新建文本」或导入 Markdown 文件。")
            } else { crate::i18n::tr("没有匹配的文本。") };
            div().w_full().flex_1().min_h_0().flex().items_center().justify_center().p_4()
                .child(creation_hint(detail, p).text_center()).into_any_element()
        } else {
            let count = entries.len();
            let entries = Rc::new(entries);
            let owner = cx.weak_entity();
            let band = RowBand::new(count, TEXT_CARD_HEIGHT, TEXT_CARD_GAP, move |visible, grid, window, cx| {
                owner.update(cx, |view, cx| {
                    let nav = keyboard::Grid::new("text-keys", count, grid, &view.text.docs_scroll, &mut view.keys);
                    visible.map(|index| nav.cell(index, window, cx, |focus, _, window, cx|
                        view.text_list_row(&entries[index], focus, grid.bounds(index), window, cx))).collect()
                }).unwrap_or_default()
            });
            div().id("creation-text-doc-scroll").w_full().flex_1().min_h_0().flex().flex_col()
                .smooth_y(window, cx, Some(&self.text.docs_scroll)).child(band).into_any_element()
        };
        let list_focus = window.use_keyed_state("creation-text-list-focus", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let list = div().w_full().flex_1().min_h_0().flex().flex_col().child(list);
        let list = self.folder_motion("text-navigation", &current, self.text.expanded.len().to_string(), list, window, cx);
        let list = self.asset_destination(list, current, cx)
            .track_focus(&list_focus)
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                if !this.ready() { return; }
                this.open_asset_menu(None, &list_focus, event.position, false, window, cx);
            }));
        let mut panel = div().w(px(288.)).flex_none().min_h_0()
            .flex().flex_col().gap_2().p_3();
        if p == NativePalette::Contrast { panel = panel.rounded(px(14.)).border_1().border_color(rgb(p.colors().border)); }
        panel = panel.child(top).child(crumbs).child(style::input(&search, p, cx));
        if self.form["textNew"] == true { panel = panel.child(self.text_new_form(window, cx)); }
        let panel = panel.child(list);
        self.import_target(panel, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(entry: &TextEntry) -> (&str, usize, bool, bool) {
        match entry {
            TextEntry::Folder { id, depth, expanded, has_children } => (id.as_str(), *depth, *expanded, *has_children),
            TextEntry::Document { .. } => panic!("expected folder"),
        }
    }

    fn document(entry: &TextEntry) -> (&str, usize) {
        match entry {
            TextEntry::Document { id, depth } => (id.as_str(), *depth),
            TextEntry::Folder { .. } => panic!("expected document"),
        }
    }

    #[test]
    fn new_text_names_only_accept_markdown() {
        for name in ["笔记", "笔记.md", "笔记.MD"] { assert!(markdown_file_name(name), "{name}"); }
        for name in ["笔记.txt", "笔记.rst", "笔记.org", "笔记.md.txt", "笔记."] {
            assert!(!markdown_file_name(name), "{name}");
        }
    }

    #[test]
    fn text_docs_use_conversation_card_geometry() {
        assert_eq!((TEXT_CARD_HEIGHT, TEXT_CARD_GAP, TEXT_FOLDER_STRIP), (46., 6., 34.));
        let face = CardFace::new(gpui::bounds(gpui::point(px(10.), px(20.)), gpui::size(px(264.), px(TEXT_CARD_HEIGHT))));
        assert_eq!(face.cut(), px(9.));
    }

    #[test]
    fn text_tree_folders_expand_and_enter_keep_depth() {
        let mut panel = CreationPanel::new(Default::default());
        panel.data = json!({
            "assetTree": [
                {"id":"group:text","parent":"","group":true},
                {"id":"text","name":"素材","parent":"group:text"},
                {"id":"folder:a","name":"甲","parent":"text"},
                {"id":"folder:b","name":"乙","parent":"folder:a"},
                {"id":"folder:c","name":"丙","parent":"text"}
            ],
            "project": {"assets": [
                {"id":"doc","name":"笔记.md","kind":"text","path":"assets/文本/素材/甲/乙/笔记.md",
                    "folderId":"folder:b","folder":"assets/文本/素材/甲/乙","tags":[]}
            ]}
        });
        panel.text.folder = "text".into();

        let rows = panel.text_entries("");
        assert_eq!(rows.len(), 2);
        assert_eq!(folder(&rows[0]), ("folder:a", 0, false, true));
        assert_eq!(folder(&rows[1]), ("folder:c", 0, false, false));

        panel.text_toggle_folder("folder:a");
        let rows = panel.text_entries("");
        assert_eq!(rows.len(), 3);
        assert_eq!(folder(&rows[0]), ("folder:a", 0, true, true));
        assert_eq!(folder(&rows[1]), ("folder:b", 1, false, true));
        assert_eq!(folder(&rows[2]), ("folder:c", 0, false, false));

        panel.text_toggle_folder("folder:b");
        let rows = panel.text_entries("");
        assert_eq!(rows.len(), 4);
        assert_eq!(folder(&rows[0]), ("folder:a", 0, true, true));
        assert_eq!(folder(&rows[1]), ("folder:b", 1, true, true));
        assert_eq!(document(&rows[2]), ("doc", 2));
        assert_eq!(folder(&rows[3]), ("folder:c", 0, false, false));

        panel.text_toggle_folder("folder:a");
        let rows = panel.text_entries("");
        assert_eq!(rows.len(), 2);
        assert_eq!(folder(&rows[0]), ("folder:a", 0, false, true));

        let mut expand = BTreeSet::new();
        assert!(panel.text_search_expansion("text", "笔", &mut expand));
        assert!(expand.contains("folder:a"));
        assert!(expand.contains("folder:b"));
        panel.text.expanded.extend(expand);
        let rows = panel.text_entries("笔");
        assert_eq!(rows.len(), 3);
        assert_eq!(folder(&rows[0]), ("folder:a", 0, true, true));
        assert_eq!(folder(&rows[1]), ("folder:b", 1, true, true));
        assert_eq!(document(&rows[2]), ("doc", 2));

        panel.text_visit_folder("folder:b");
        let rows = panel.text_entries("");
        assert_eq!(rows.len(), 1);
        assert_eq!(document(&rows[0]), ("doc", 0));
    }
}
