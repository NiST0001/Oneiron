use oneiron_native_dev::{row_band::SquareSide, scroll::SmoothViewport};
use super::*;
use crate::controls::{RowBand, RowGrid, StatusHint, primary_activation};
use gpui::{ExternalPaths, Pixels, ScrollDelta, ScrollEvent, canvas, fill, point, size};
use gpui_base::input::InputEvent;
use std::{collections::BTreeSet, path::PathBuf};

mod drag;
pub(super) mod flat;
mod viewer;
pub(crate) use drag::dragging_asset;
mod references;
mod proxies;
mod transfer;
mod menu;
pub(super) use menu::Menu;

mod folders;
mod cards;
mod navigation;
mod layout;
mod marquee;
mod query;
mod organize;
mod inspector;
mod compare;
mod thumbs;
mod hover_video;
pub(super) use folders::*;
pub(super) use cards::{media_info, waveform, waveform_canvas};

const GAP: f32 = 12.;
const MIN_ZOOM: i32 = -2;
const MAX_ZOOM: i32 = 4;

#[derive(Clone, Copy, PartialEq)]
enum LibraryTools { Favorites, Filters, Tools }

#[derive(Default)]
pub(super) struct Grid {
    toolbar: Option<LibraryTools>,
    clipboard: Option<menu::clipboard::Selection>,
    library: Zoom,
    navigation: navigation::History,
    layout: layout::Layout,
    marquee: marquee::State,
    index: std::cell::RefCell<query::Index>,
    organize: organize::State,
    inspector: inspector::State,
    compare: compare::State,
    thumbs: thumbs::Cache,
    hover_video: hover_video::Preview,
    pub(super) entities: Zoom,
    pub(super) entity_media: Zoom,
    pub(super) gallery: Zoom,
    pub(super) references: Zoom,
    pub(super) video: Zoom,
    pub(super) list: Zoom,
}

#[derive(Default)]
pub(super) struct Zoom {
    pub(super) scroll: ScrollHandle,
    zoom: i32,
    anchor: Cell<Option<(usize, f32)>>,
    pixels: f32,
    pub(super) measured: Option<(RowGrid, usize, Pixels)>,
}

#[derive(Clone, Copy)]
pub(super) enum Surface { Library, Entities, EntityMedia, Gallery, References, Video, List }

impl Surface {
    fn state(self, grid: &mut Grid) -> &mut Zoom {
        match self {
            Self::Entities => &mut grid.entities, Self::EntityMedia => &mut grid.entity_media,
            Self::Library => &mut grid.library, Self::Gallery => &mut grid.gallery,
            Self::References => &mut grid.references, Self::Video => &mut grid.video, Self::List => &mut grid.list,
        }
    }

    fn size(self, zoom: i32) -> f32 {
        let base = match self {
            Self::Entities | Self::EntityMedia => 170.,
            Self::Library => 204., Self::Gallery => 124., Self::References => 108.,
            Self::Video => 96., Self::List => 62.,
        };
        base * 1.3_f32.powi(zoom)
    }

    pub(super) fn gap(self) -> f32 {
        match self { Self::Library | Self::Entities | Self::EntityMedia => GAP, Self::List => 4., _ => 8. }
    }

    pub(super) fn measure(self, panel: &mut CreationPanel, grid: RowGrid, count: usize, scroll: &ScrollHandle) {
        self.state(&mut panel.asset_grid).measured = Some((grid, count, scroll.offset().y));
    }

    pub(super) fn content(self, band: impl IntoElement, scroll: &ScrollHandle, cx: &mut Context<CreationPanel>) -> Div {
        let scroll = scroll.clone();
        div().w_full().flex_grow(1.).flex_shrink_0().flex().flex_col().child(band)
            .on_scroll(cx.listener(move |view, event, window, cx| view.asset_wheel(self, &scroll, event, window, cx)))
    }
}

impl Zoom {
    pub(super) fn sample(&self, surface: Surface, scroll: &ScrollHandle, count: usize, palette: NativePalette,
        window: &mut Window, cx: &mut App) -> SquareSide {
        let target = self.zoom as f32;
        let timing = motion::timing(190, palette, window, cx).ease(|t| 1. - (1. - t).powi(3));
        let level = gpui_base::motion::transition((ElementId::from(surface as usize), "asset-zoom"), target, timing, window, cx);
        let lower = level.floor() as i32;
        let side = SquareSide::between(surface.size(lower), surface.size(lower + 1), level - lower as f32);
        // Correct only this frame's size change, keeping ordinary scrolling independent.
        if let Some((index, fraction)) = self.anchor.get()
            && let Some((grid, previous_count, offset)) = self.measured
            && previous_count == count && scroll.offset().y == offset
        {
            let from = grid.bounds(index);
            let dy = if matches!(surface, Surface::List) {
                let scale = window.scale_factor();
                let height = px((side.height() * scale - 0.5).ceil() / scale);
                (from.size.height - height) * (index as f32 + fraction)
            } else {
                let to = grid.resized_squares(side, surface.gap()).bounds(index);
                from.top() - to.top() + (from.size.height - to.size.height) * fraction
            };
            if dy != px(0.) { scroll.set_offset(point(px(0.), (offset + dy).min(px(0.)))); }
        } else { self.anchor.set(None); }
        if level == target { self.anchor.set(None); }
        side
    }

    fn steps(&mut self, delta: ScrollDelta) -> i32 {
        match delta {
            ScrollDelta::Lines(lines) => {
                self.pixels = 0.;
                if lines.y == 0. { 0 } else { lines.y.signum() as i32 }
            }
            ScrollDelta::Pixels(delta) => {
                self.pixels += delta.y.as_f32();
                let steps = (self.pixels / 32.).trunc() as i32;
                self.pixels %= 32.;
                steps
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit { Name, NewTag, RenameTag, Relink, NewFolder }

impl Edit {
    const FIELDS: [Self; 2] = [Self::Name, Self::Relink];

    fn labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Name => ("name", crate::i18n::tr("文件名"), crate::i18n::tr("重命名")),
            Self::NewFolder => ("new-folder", crate::i18n::tr("文件夹名称"), crate::i18n::tr("创建")),
            Self::NewTag => ("new-tag", crate::i18n::tr("标签名称"), crate::i18n::tr("新建并添加")),
            Self::RenameTag => ("rename-tag", crate::i18n::tr("标签名称"), crate::i18n::tr("修改标签")),
            Self::Relink => ("asset-relink", crate::i18n::tr("新文件的完整路径"), crate::i18n::tr("重新链接")),
        }
    }


    fn initial(self, asset: &Value) -> String {
        match self {
            Self::NewTag | Self::RenameTag => String::new(),
            Self::Relink => String::new(),
            Self::Name => file_name(asset).to_owned(),
            _ => label(&asset[self.labels().0]).to_owned(),
        }
    }

    fn request(self, ids: &[String], value: &str) -> (&'static str, Value) {
        if self == Self::Relink { return ("assets.relink", json!({"id":ids[0], "path":value})); }
        let value = value.trim();
        ("assets.update", json!({"ids":ids, (self.labels().0):value}))
    }
}

pub(super) fn file_name(asset: &Value) -> &str {
    std::path::Path::new(label(&asset["path"])).file_name()
        .and_then(|name| name.to_str()).unwrap_or_else(|| label(&asset["name"]))
}

fn filter_has(form: &Value, key: &str, value: &str) -> bool {
    rows(&form[key]).iter().any(|item| item == value)
}

fn matches_filters(form: &Value, item: &Value, kind: &str) -> bool {
    (rows(&form["assetKind"]).is_empty() || filter_has(form, "assetKind", kind))
        && (rows(&form["assetTag"]).is_empty() || tags(item).any(|t| filter_has(form, "assetTag", t)))
}

fn tags(asset: &Value) -> impl Iterator<Item = &str> {
    rows(&asset["tags"]).iter().map(label)
}

impl CreationPanel {
    pub(super) fn original_path(&self, asset: &Value) -> Option<PathBuf> {
        let project = std::path::Path::new(self.data["entry"]["file"].as_str()?);
        Some(project.parent()?.join(asset["path"].as_str()?))
    }

    pub(super) fn search_input(&mut self, key: &str, placeholder: &'static str, window: &mut Window,
        cx: &mut Context<Self>) -> Entity<InputState> {
        self.fields.entry(key.to_owned()).or_insert_with(|| {
            let library = key == "asset-search";
            let hint = if library { crate::i18n::tr("搜索名称、路径、目录和标签") } else { placeholder };
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let path = key == super::mentions::PATH;
            cx.subscribe(&field, move |this, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if path { this.keys.path = None; this.keys.paths.set_offset(Default::default()); }
                    if library {
                        this.form["searchingLibrary"] = json!(!field.read(cx).value().trim().is_empty());
                        this.reset_filter_selection();
                    }
                    cx.notify();
                }
            }).detach();
            field
        }).clone()
    }

    pub(super) fn directory_search(&mut self, key: &str, title: &str, window: &mut Window,
        cx: &mut Context<Self>) -> (Div, String) {
        let search = self.search_input(key, "", window, cx);
        (self.field(key, title, "", window, cx), search.read(cx).value().trim().to_lowercase())
    }

    fn reset_filter_selection(&mut self) {
        self.form["assetIds"] = Value::Null;
        self.form["pickedFolder"] = Value::Null;
        self.form["assetAnchor"] = Value::Null;
        self.form["flatEntity"] = json!(filter_has(&self.form, "assetKind", "entity"));
        self.reset_asset_editor();
        self.scroll.set_offset(Default::default());
    }

    pub(super) fn directory_kinds(&self, key: &'static str, choices: &[(&'static str, &str)],
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        style::actions().children(choices.iter().map(|&(kind, name)| {
            let selected = if key != "assetKind" { label(&self.form[key]) == kind }
                else if kind.is_empty() { self.flat_library() } else { filter_has(&self.form, key, kind) };
            let action = self.action(format!("{key}-{kind}"), crate::i18n::tr(name), window, cx, move |this, _| {
                if key != "assetKind" { this.form[key] = json!(kind); }
                else if kind.is_empty() { this.toggle_flat(); }
                else {
                    images::toggle(&mut this.form[key], &json!(kind));
                    this.reset_filter_selection();
                }
            })
                .when(self.page == CreationPage::Images, |b| b.px(px(6.)).flex_grow(1.));
            studio::active(action, selected, self.palette, window, cx).when(selected, |b| b.underline())
        }))
    }

    pub(super) fn asset_folder(&self) -> Option<String> {
        let current = || self.form["assetFolder"].as_str()
            .filter(|id| *id == "folder:" || studio::find(&self.data["assetTree"], id).is_some()).map(str::to_owned);
        match self.page {
            CreationPage::Images => current().or_else(|| Some(IMAGE_FOLDER.into())),
            CreationPage::Video => current().or_else(|| Some(self.video.asset_folder())),
            CreationPage::Nodes => Some(format!("canvas:{}", self.board.canvas)),
            CreationPage::Text => Some(if self.text.folder.is_empty() { "text".into() } else { self.text.folder.clone() }),
            CreationPage::Assets => self.form["assetFolder"].as_str().map(str::to_owned),
            CreationPage::Entities => Some(current().unwrap_or_else(|| "entity:".into())),
            _ => None,
        }
    }

    // Merged galleries render a single card. Keep its move tied to a visible
    // entry, including links that exist only in an output directory.
    fn entry_folder(&self, asset: &Value) -> Option<String> {
        let folder = self.asset_folder()?;
        if in_folder(asset, &folder) { return Some(folder); }
        let links = rows(&asset["links"]);
        if links.is_empty() { return None; }
        let outputs = self.module_outputs(&folder);
        links.iter().map(label).find(|id| outputs.contains(id)).map(str::to_owned)
    }

    // Pickers retain access to their own outputs; library navigation stays exact.
    pub(super) fn page_assets(&self) -> impl DoubleEndedIterator<Item = (usize, &Value)> {
        let folder = self.form["browserFolder"].as_str().map(str::to_owned).or_else(|| self.asset_folder());
        let outputs = self.module_outputs(folder.as_deref().unwrap_or_default());
        let branch = folder.as_deref().filter(|_| self.page != CreationPage::Video)
            .and_then(|key| studio::find(&self.data["assetTree"], key)).filter(|f| f["group"] == true)
            .map(|f| folder_branch(&self.data, studio::id(f)));
        rows(&self.data["project"]["assets"]).iter().enumerate()
            .filter(move |(_, a)| folder.as_deref().is_none_or(|key| in_folder(a, key))
                || branch.as_ref().is_some_and(|scope| in_branch(a, scope))
                || a["folderId"].as_str().is_some_and(|k| outputs.contains(k))
                || rows(&a["links"]).iter().any(|l| outputs.contains(label(l))))
    }

    pub(super) fn module_outputs(&self, key: &str) -> BTreeSet<&str> {
        if matches!(self.page, CreationPage::Assets | CreationPage::Video) { return BTreeSet::new(); }
        if key == IMAGE_FOLDER { return BTreeSet::from(["output:image"]); }
        let parent = format!("outputs:{key}");
        rows(&self.data["assetTree"]).iter().filter(|f| f["parent"] == parent).map(studio::id).collect()
    }

    pub(super) fn asset_import(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.import_target(style::actions().child(self.path_button(Choose::Import, window, cx)), cx)
    }

    pub(super) fn import_target(&self, area: Div, cx: &mut Context<Self>) -> Div {
        area.on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
            this.import = Some(AssetImport::Selected(paths.paths().to_vec(), this.asset_folder()));
            cx.notify();
        }))
    }

    pub(super) fn asset_feedback(&self, card: Button, key: ElementId, selected: bool,
        window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        style::selection_feedback(card, key.clone(), self.wire.scope().epoch, self.ready(), 15., self.palette, window, cx)
            .relative().child(crate::controls::selection_corners(key, selected, self.palette))
    }

    pub(super) fn pick_directory(&mut self, index: usize) {
        self.form["pickedFolder"] = self.data["assetTree"][index]["id"].clone();
        self.form["assetIds"] = Value::Null;
        self.reset_asset_editor();
    }

    pub(super) fn pick_entity_key(&mut self, index: usize, mods: gpui::Modifiers, order: &[(usize, Option<usize>)]) {
        let id = studio::id(&self.data["project"]["entities"][index]).to_owned();
        self.select_kind(true);
        self.pick_library_item(&id, mods, order.iter().filter_map(|&(i, start)| start.is_none().then_some(i)));
    }

    pub(super) fn pick_library_item(&mut self, id: &str, mods: gpui::Modifiers, order: impl Iterator<Item = usize> + Clone) {
        self.form["pickedFolder"] = Value::Null;
        self.reset_asset_editor();
        let items = &self.data["project"][self.tag_items()];
        let anchor = &self.form["assetAnchor"];
        if mods.shift && let Some(start) = anchor.as_str()
            && self.form["assetIds"][start] == true
            && let Some(a) = order.clone().position(|i| items[i]["id"] == start)
            && let Some(b) = order.clone().position(|i| items[i]["id"] == id)
        {
            for i in order.skip(a.min(b)).take(a.abs_diff(b) + 1) {
                self.form["assetIds"][studio::id(&items[i])] = json!(true);
            }
            return;
        }
        if mods.control || mods.platform || mods.shift {
            let add = mods.shift || self.form["assetIds"][id] != true;
            self.form["assetIds"][id] = json!(add);
            if !add { return; }
        } else {
            self.form["assetIds"] = json!({(id):true});
        }
        self.form["assetAnchor"] = json!(id);
    }

    fn library_items(&self, query: &str) -> (Vec<usize>, Vec<usize>) {
        let (entities, items) = self.query_library(query);
        (entities, self.grouped_assets(items))
    }

    fn select_matching(&mut self, query: &str) {
        self.form["pickedFolder"] = Value::Null;
        self.form["assetIds"] = Value::Null;
        let (entities, assets) = self.library_items(query);
        let entity = self.entity_target() && !entities.is_empty() || assets.is_empty();
        self.select_kind(entity);
        let key = self.tag_items();
        for i in if entity { entities } else { assets } {
            self.form["assetIds"][studio::id(&self.data["project"][key][i])] = json!(true);
        }
        self.reset_asset_editor();
    }

    pub(super) fn selected_assets(&self) -> Vec<String> {
        rows(&self.data["project"][self.tag_items()]).iter().map(|a| label(&a["id"]))
            .filter(|&id| self.form["assetIds"][id] == true).map(str::to_owned).collect()
    }

    // A secondary click inside a batch keeps the batch. Outside it, target just that card.
    fn target_asset(&mut self, id: &str) {
        self.form["pickedFolder"] = Value::Null;
        if self.form["assetIds"][id] == true { return; }
        self.form["assetIds"] = json!({(id):true});
        self.form["assetAnchor"] = json!(id);
        self.reset_asset_editor();
    }

    pub(super) fn reset_asset_editor(&mut self) {
        self.close_transfer();
        self.close_asset_menu();
        self.form["assetPanel"] = Value::Null;
        self.form["assetReference"] = Value::Null;
        for edit in Edit::FIELDS { self.fields.remove(edit.labels().0); }
    }

    fn asset_editor(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let single = if let [id] = ids { studio::find(&self.data["project"]["assets"], id) } else { None };
        let values = Edit::FIELDS.map(|edit| (edit, single.map(|asset| edit.initial(asset)).unwrap_or_default()));
        let mut editor = style::settings_card(&crate::tr_format!("整理所选 · {} 项", "Organize selection · {} items", ids.len()), "", self.palette, cx);
        for (edit, initial) in values {
            if ids.len() != 1 { continue; }
            let (key, title, action) = edit.labels();
            let ids = ids.to_vec();
            let mut line = style::actions().items_end().child(self.field(key, title, &initial, window, cx).flex_1());
            if edit == Edit::Relink { line = line.child(self.path_button(Choose::File(key), window, cx)); }
            editor = editor.child(line.child(self.action(format!("update-asset-{key}"), action, window, cx, move |this, cx| {
                let (op, args) = edit.request(&ids, &this.value(key, cx));
                this.send(op, args, cx);
            })));
        }
        editor.child(style::action("asset-move", crate::i18n::tr("移动到目录…"), self.ready(), self.wire.scope().epoch, self.palette, window, cx)
            .on_click(cx.listener(|this, event, window, cx| {
                if primary_activation(event) { this.open_move(window, cx); }
            }))).child(self.tag_editor(window, cx))
    }

    fn asset_wheel(&mut self, surface: Surface, scroll: &ScrollHandle, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.modifiers != gpui::Modifiers::control() {
            let state = surface.state(&mut self.asset_grid);
            state.pixels = 0.;
            state.anchor.set(None);
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        if !self.enabled || self.asset_menu.is_some() { return; }
        let state = surface.state(&mut self.asset_grid);
        let Some((grid, count, offset)) = state.measured else { return };
        let Some(index) = grid.nearest(event.position, count) else { return };
        let steps = state.steps(event.delta);
        if steps == 0 { return; }
        let layout = |level| grid.resized_squares(surface.size(level), surface.gap());
        let list = matches!(surface, Surface::List);
        // Collapse levels that all fill a narrow pane, including after a resize.
        let mut limit = MAX_ZOOM;
        while !list && limit > MIN_ZOOM && layout(limit - 1).bounds(0).size == layout(limit).bounds(0).size {
            limit -= 1;
        }
        let zoom = (state.zoom.min(limit) + steps).clamp(if list { 0 } else { MIN_ZOOM }, limit);
        if zoom == state.zoom { return; }
        state.zoom = zoom;
        let from = grid.bounds(index);
        state.anchor.set((event.position.y >= grid.bounds(0).top() && offset == scroll.offset().y).then(||
            (index, ((event.position.y - from.top()) / from.size.height).clamp(0., 1.))));
        cx.notify();
    }

    pub(super) fn library_media(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let selected = self.selected_assets();
        let ids = selected.clone();
        let maintenance = style::actions().child(self.action("rebuild-previews", if ids.is_empty() { crate::i18n::tr("补齐预览") } else { crate::i18n::tr("补齐所选预览") },
            window, cx, move |this, cx| this.send("previews.rebuild", if ids.is_empty() { json!({}) } else { json!({"ids":ids}) }, cx)));
        div().flex().flex_col().gap_2().child(maintenance).child(self.proxy_controls(&selected, window, cx))
    }

    pub(super) fn library_page(&mut self, focus: &gpui::FocusHandle, count: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let page_focus = focus.clone();
        let keys = focus.clone();
        div().track_focus(focus).tab_stop(true)
            .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                if this.ready() && keys.is_focused(window) && !e.keystroke.modifiers.modified()
                    && matches!(e.keystroke.key.as_str(), "home" | "right" | "down") {
                    this.keys.pending = Some(("library-keys", 0, Default::default()));
                    window.prevent_default(); cx.stop_propagation(); cx.notify();
                }
            }))
            .capture_any_mouse_down(cx.listener(move |_, event: &gpui::MouseDownEvent, window, cx| {
                if event.button == gpui::MouseButton::Left && !page_focus.contains_focused(window, cx) { window.focus(&page_focus, cx); }
            }))
            .capture_key_down(cx.listener(Self::library_key)).w_full().min_w_0().flex().flex_col().flex_grow(1.).flex_shrink_0().gap_3()
            .children(self.asset_popup(count, window, cx))
            .children(self.folder_picker(window, cx))
    }

    pub(super) fn library_filters(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.directory_kinds("assetKind", &[("", "全部"), ("folder", "文件夹"), ("entity", "实体"),
            ("image", "图像"), ("video", "视频"), ("audio", "音频"), ("text", "文本")], window, cx)
    }

    pub(super) fn tag_filters(&self, tools: Div, filters: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let open = self.form["assetBrowse"] == "assetTag";
        let selected = rows(&self.form["assetTag"]);
        let active = open || !selected.is_empty();
        let title = match selected {
            [] => crate::i18n::tr("标签").to_owned(),
            [tag] => crate::tr_format!("标签 · {}", "Tag · {}", label(tag)),
            _ => format!("{} · {}", crate::i18n::tr("标签"), selected.len()),
        };
        let toggle = self.action("assetTag", &title, window, cx, move |this, _| {
            this.form["assetBrowse"] = if open { Value::Null } else { json!("assetTag") };
        });
        let filters = filters
            .child(studio::active(toggle, active, self.palette, window, cx).when(active, |b| b.underline())
                .gap_2().children(selected.iter().map(|tag| self.tag_dot(label(tag)))));
        let facets = open.then(|| {
            let mut choices = style::actions().child(self.action("all-asset-values", crate::i18n::tr("全部"), window, cx, |this, _| {
                this.form["assetTag"] = Value::Null; this.form["assetBrowse"] = Value::Null;
                this.reset_filter_selection();
            }));
            let mut tags = self.tags_for(false);
            tags.extend(self.tags_for(true));
            for tag in tags {
                let choice = tag.to_owned();
                let checked = filter_has(&self.form, "assetTag", tag);
                let button = self.action(format!("assetTag:{tag}"), tag, window, cx, move |this, _| {
                    images::toggle(&mut this.form["assetTag"], &json!(choice));
                    this.reset_filter_selection();
                }).gap_2().child(self.tag_dot(tag));
                choices = choices.child(studio::active(button, checked, self.palette, window, cx).when(checked, |b| b.underline()));
            }
            (1, choices)
        });
        tools.child(filters).children(motion::drawer("asset-filters", facets, self.palette, window, cx))
    }

    fn library_actions(&self, selected: &[String], query: String, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut actions = style::actions()
            .child(self.action("select-matching-assets", crate::i18n::tr("全选结果"), window, cx, move |this, _| {
                this.select_matching(&query);
            }));
        if !selected.is_empty() {
            actions = actions.child(self.action("clear-assets", crate::i18n::tr("清空选择"), window, cx, |this, _| {
                this.form["assetIds"] = Value::Null;
                this.reset_asset_editor();
            }));
            if self.entity_target() { return actions; }
            for (key, title) in [("edit", crate::i18n::tr("整理")), ("references", crate::i18n::tr("查看引用"))] {
                let active = self.form["assetPanel"] == key;
                if key == "references" && selected.len() != 1 && !active { continue; }
                actions = actions.child(self.action(format!("{key}-assets"), title, window, cx, move |this, _| {
                    this.reset_asset_editor();
                    if !active { this.form["assetPanel"] = json!(key); }
                }).selected(active).when(active, |b| b.underline()));
            }
            actions = actions.child(self.transfer_row(json!({"assetIds": selected}), window, cx));
        }
        actions
    }

    pub(super) fn assets_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.restore_navigation(window, cx);
        if let Some(compare) = self.comparison(window, cx) { return compare; }
        if !self.selected.is_empty() {
            let id = std::mem::take(&mut self.selected);
            self.target_asset(&id);
        }
        if let Some(folder) = self.form["assetFolder"].as_str()
            && folder != "entity:" && studio::find(&self.data["assetFolders"], folder).is_none()
            && studio::find(&self.data["assetTree"], folder).is_none() {
            self.form["assetFolder"] = Value::Null;
        }
        if let Some(group) = self.form["assetGroup"].as_str()
            && studio::find(&self.data["assetTree"], group).is_none() {
            self.visit_asset_folder("");
        }
        let focus = window.use_keyed_state("asset-page-keys", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let counts = folder_counts(rows(&self.data["project"]["assets"]).iter());
        let children = child_counts(rows(&self.data["assetTree"]));
        let selected = self.selected_assets();
        let mut page = self.library_page(&focus, selected.len(), window, cx);
        page = self.navigation_keys(page, cx);
        let group = self.form["assetGroup"].is_string() && !self.flat_library();
        let area = if group { div().w_full().flex().flex_col() } else { self.asset_grid_area(window, cx) };
        use crate::i18n::tr;
        let query = self.value("asset-search", cx).trim().to_lowercase();
        let regular = self.page != CreationPage::Entities || self.recursive_results();
        let open = self.asset_grid.toolbar;
        let mut bar = style::actions().gap_1().child(self.navigation_bar(window, cx))
            .child(self.library_path(&focus, window, cx))
            .child(self.line_input("asset-search", "", window, cx).w(px(290.)).max_w_full().min_w(px(136.)));
        if self.page == CreationPage::Entities {
            bar = bar.child(self.action("entity-new", tr("新建实体"), window, cx, |this, _| this.new_entity()))
                .child(self.new_folder_button(window, cx));
        }
        let active = rows(&self.form["assetKind"]).len() + rows(&self.form["assetTag"]).len() + usize::from(self.flat_library());
        for (group, title) in [(LibraryTools::Favorites, tr("收藏")), (LibraryTools::Filters, tr("筛选")), (LibraryTools::Tools, tr("工具"))] {
            let expanded = open == Some(group);
            let count = if group == LibraryTools::Filters && active > 0 { format!(" · {active}") } else { String::new() };
            let title = format!("{title}{count} {}", if expanded { "▴" } else { "▾" });
            let button = self.action(format!("library-tools-{}", group as usize), &title, window, cx, move |this, _| {
                this.asset_grid.toolbar = (!expanded).then_some(group);
            }).aria_expanded(expanded).px_2().h(px(34.)).text_size(type_px(16.));
            bar = bar.child(studio::active(button, expanded, self.palette, window, cx));
        }
        bar = bar.child(self.inspector_controls(window, cx));
        let extra = open.map(|group| {
            let panel = match group {
                LibraryTools::Favorites => self.library_favorites(&counts, &children, &focus, window, cx),
                LibraryTools::Filters => self.tag_filters(div().flex().flex_col().gap_1(), self.library_filters(window, cx), window, cx),
                LibraryTools::Tools => {
                    let mut row = style::actions().child(self.query_controls(window, cx));
                    if regular { row = row.child(self.layout_controls(window, cx)).child(self.compare_button(window, cx)); }
                    row = row.child(self.search_history(window, cx));
                    let mut panel = div().flex().flex_col().gap_1().child(row);
                    if regular {
                        panel = panel.child(self.library_actions(&selected, query.clone(), window, cx))
                            .child(self.organize_panel(window, cx));
                    }
                    panel
                }
            };
            (group as usize, panel.pt_1())
        });
        let tools = style::settings_surface(self.palette, cx).p_2().gap_0().child(bar)
            .children(motion::drawer("library-tools", extra, self.palette, window, cx));
        let parent = self.form["assetFolder"].as_str().or(self.form["assetGroup"].as_str()).unwrap_or("");
        let parent = if parent == "folder:" { "" } else { parent };
        let tree = rows(&self.data["assetTree"]);
        let flat = self.recursive_results();
        let folders = matching_folders(tree, parent, &self.form, &query);
        let (entities, visible) = self.library_items(&query);
        if !flat && self.page == CreationPage::Entities {
            let area = if entities.is_empty() && folders.is_empty() {
                area.child(creation_hint(crate::i18n::tr("没有匹配的实体。"), self.palette))
            } else {
                area.child(self.entity_grid(entities, None, Some((folders, children, focus)), window, cx))
            };
            let area = self.library_motion(area, window, cx);
            let area = self.with_inspector(area, window, cx);
            return page.child(tools).child(Surface::Entities.content(area, &self.scroll, cx));
        }
        let fold = motion::Variants::sample("entity-variants", self.form["expandedEntity"].as_str(), self.palette, window, cx);
        let entities = Rc::new(self.entity_tiles(entities, fold.id.as_deref()));
        let visible = Rc::new(visible);
        let count = folders.len() + entities.len() + visible.len();
        let locate = self.form["locateItem"].as_str().and_then(|id|
            visible.iter().position(|&i| self.data["project"]["assets"][i]["id"] == id))
            .map(|i| folders.len() + entities.len() + i);
        let owner = cx.weak_entity();
        let side = self.asset_grid.library.sample(Surface::Library, &self.scroll, count, self.palette, window, cx);
        let status = self.library_status(count, &visible, window, cx);
        let first = folders.len() + entities.len();
        let keys = folders.iter().map(|&i| format!("folder:{}", studio::id(&tree[i])))
            .chain(entities.iter().map(|&(i, start)| format!("entity:{}:{start:?}", studio::id(&self.data["project"]["entities"][i]))))
            .chain(visible.iter().map(|&i| studio::id(&self.data["project"]["assets"][i]).to_owned())).collect();
        let grid = self.library_band(keys, side, move |range, grid, window, cx| {
            owner.update(cx, |view, cx| {
                view.asset_grid.library.measured = Some((grid, count, view.scroll.offset().y));
                view.marquee_layout(grid, first, visible.clone(), window, cx);
                view.preload_thumbs(grid, range.clone(), first, &visible, window, cx);
                view.locate_row(grid, locate, cx);
                let nav = keyboard::Grid::new("library-keys", count, grid, &view.scroll, &mut view.keys);
                if let Some((i, mods)) = nav.arrival.filter(|(i, _)| range.contains(i)) {
                    if let Some(&index) = folders.get(i) { view.pick_directory(index); }
                    else if let Some(&(index, _)) = entities.get(i - folders.len()) { view.pick_entity_key(index, mods, &entities); }
                    else {
                        let index = visible[i - folders.len() - entities.len()];
                        let id = studio::id(&view.data["project"]["assets"][index]).to_owned();
                        view.select_kind(false);
                        view.pick_library_item(&id, mods, visible.iter().copied());
                    }
                }
                let branch = if flat { flat::scope(&view.data, &view.form) } else { None };
                range.map(|i| nav.cell(i, window, cx, |handle, _, window, cx| {
                    let slot = view.asset_grid.layout.slot(grid, i);
                    if let Some(&index) = folders.get(i) {
                        view.folder_card(&view.data["assetTree"][index], false, slot.size.width.as_f32(), slot.size.height.as_f32(), &counts, &children, &focus, Some(handle), window, cx)
                    } else if let Some(&(index, start)) = entities.get(i - folders.len()) {
                        view.entity_card(index, start, entities.clone(), &fold, None, slot.size.height.as_f32(), handle, window, cx)
                    } else {
                        let index = visible[i - folders.len() - entities.len()];
                        view.asset_card(&view.data["project"]["assets"][index], visible.clone(), branch.as_ref(), slot, handle, window, cx)
                    }
                })).collect()
            }).unwrap_or_default()
        }, window, cx);
        let scroll = self.scroll.clone();
        let area = self.marquee_area(area.child(grid), window, cx);
        let area = self.library_motion(area, window, cx);
        let area = self.with_inspector(area, window, cx);
        page = page.on_scroll(cx.listener(move |view, event, window, cx|
            view.asset_wheel(Surface::Library, &scroll, event, window, cx)));
        page = page.child(tools);
        if self.entity_target() { return page.child(area).child(status); }
        let detail = if self.form["assetPanel"] == "edit" && !selected.is_empty() {
            Some((0, self.asset_editor(&selected, window, cx)))
        } else if self.form["assetPanel"] == "references"
            && let Some(id) = self.form["assetReference"].as_str().or_else(|| selected.first().map(String::as_str)) {
            Some((1, self.asset_references(id, window, cx)))
        } else { None };
        page = page.children(motion::drawer("asset-details", detail, self.palette, window, cx));
        page.child(area).child(status)
    }
}

#[cfg(test)]
mod tests;
