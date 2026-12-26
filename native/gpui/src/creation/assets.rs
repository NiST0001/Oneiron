use oneiron_native_dev::scroll::SmoothViewport;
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
pub(super) use folders::*;
pub(super) use cards::{media_info, waveform, waveform_canvas};

const GAP: f32 = 12.;
const MIN_ZOOM: i32 = -2;
const MAX_ZOOM: i32 = 4;

#[derive(Default)]
pub(super) struct Grid {
    clipboard: Option<menu::clipboard::Selection>,
    library: Zoom,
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
    pub(super) fn size(&self, surface: Surface) -> f32 { surface.size(self.zoom) }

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
            let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) { cx.notify(); }
            }).detach();
            field
        }).clone()
    }

    pub(super) fn directory_search(&mut self, key: &str, title: &str, window: &mut Window,
        cx: &mut Context<Self>) -> (Div, String) {
        let search = self.search_input(key, "", window, cx);
        (self.field(key, title, "", window, cx), search.read(cx).value().trim().to_lowercase())
    }

    pub(super) fn directory_kinds(&self, key: &'static str, choices: &[(&'static str, &str)],
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        style::actions().children(choices.iter().map(|&(kind, name)| {
            let selected = label(&self.form[key]) == kind;
            let action = self.action(format!("{key}-{kind}"), crate::i18n::tr(name), window, cx, move |this, _| {
                this.form[key] = json!(kind);
                if this.flat_library() {
                    this.form["assetIds"] = Value::Null;
                    this.select_kind(kind == "entity");
                    this.reset_asset_editor();
                    this.scroll.set_offset(Default::default());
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

    fn select_matching(&mut self, query: &str) {
        self.form["pickedFolder"] = Value::Null;
        self.form["assetIds"] = Value::Null;
        if self.flat_library() {
            let (entities, assets) = flat::items(&self.data, &self.form, query);
            let entity = self.entity_target() && !entities.is_empty() || assets.is_empty();
            self.select_kind(entity);
            let key = self.tag_items();
            for i in if entity { entities } else { assets } {
                self.form["assetIds"][studio::id(&self.data["project"][key][i])] = json!(true);
            }
            self.reset_asset_editor();
            return;
        }
        for index in matching_assets(&self.data, &self.form, query) {
            self.form["assetIds"][studio::id(&self.data["project"]["assets"][index])] = json!(true);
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
            surface.state(&mut self.asset_grid).pixels = 0.;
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
        let next = layout(zoom);
        // Work from the last painted grid even if several wheel events arrive before redraw.
        // GPUI clamps to the new scroll range during the next layout.
        if event.position.y >= grid.bounds(0).top() {
            let from = grid.bounds(index);
            let to = next.bounds(index);
            let fraction = ((event.position.y - from.top()) / from.size.height).clamp(0., 1.);
            let dy = if list {
                let scale = window.scale_factor();
                let height = px((surface.size(zoom) * scale - 0.5).ceil() / scale);
                (from.size.height - height) * (index as f32 + fraction)
            } else { from.top() - to.top() + (from.size.height - to.size.height) * fraction };
            scroll.set_offset(point(px(0.), (offset + dy).min(px(0.))));
        }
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
        div().track_focus(focus)
            .capture_any_mouse_down(cx.listener(move |_, event: &gpui::MouseDownEvent, window, cx| {
                if event.button == gpui::MouseButton::Left && !page_focus.contains_focused(window, cx) { window.focus(&page_focus, cx); }
            }))
            .capture_key_down(cx.listener(Self::library_key)).w_full().min_w_0().flex().flex_col().flex_grow(1.).flex_shrink_0().gap_3()
            .children(self.asset_popup(count, window, cx))
            .children(self.folder_picker(window, cx))
    }

    pub(super) fn tag_filters(&self, tools: Div, filters: Div, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let open = self.form["assetBrowse"] == "assetTag";
        let active = open || self.form["assetTag"].is_string();
        let title = self.form["assetTag"].as_str().map_or_else(|| crate::i18n::tr("标签").to_owned(), |tag| crate::tr_format!("标签 · {tag}", "Tag · {tag}"));
        let toggle = self.action("assetTag", &title, window, cx, move |this, _| {
            this.form["assetBrowse"] = if open { Value::Null } else { json!("assetTag") };
        });
        let filters = filters
            .child(studio::active(toggle, active, self.palette, window, cx).when(active, |b| b.underline())
                .gap_2().children(self.form["assetTag"].as_str().map(|tag| self.tag_dot(tag))));
        let facets = open.then(|| {
            let mut choices = style::actions().child(self.action("all-asset-values", crate::i18n::tr("全部"), window, cx, |this, _| {
                this.form["assetTag"] = Value::Null; this.form["assetBrowse"] = Value::Null;
            }));
            for tag in self.library_tags() {
                let choice = tag.to_owned();
                choices = choices.child(self.action(format!("assetTag:{tag}"), tag, window, cx, move |this, _| {
                    this.form["assetTag"] = json!(choice); this.form["assetBrowse"] = Value::Null;
                }).selected(self.form["assetTag"] == tag).gap_2().child(self.tag_dot(tag)));
            }
            (1, choices)
        });
        tools.child(filters).children(motion::drawer("asset-filters", facets, self.palette, window, cx))
    }

    pub(super) fn assets_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.selected.is_empty() {
            let id = std::mem::take(&mut self.selected);
            self.target_asset(&id);
        }
        if let Some(folder) = self.form["assetFolder"].as_str()
            && studio::find(&self.data["assetFolders"], folder).is_none() && !(self.flat_library() && folder == "entity:") {
            self.form["assetFolder"] = Value::Null;
        }
        if let Some(group) = self.form["assetGroup"].as_str()
            && studio::find(&self.data["assetTree"], group).is_none() {
            self.visit_asset_folder("");
        }
        let focus = window.use_keyed_state("asset-page-keys", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let counts = folder_counts(rows(&self.data["project"]["assets"]).iter());
        let children = child_counts(rows(&self.data["assetTree"]));
        let mut tools = style::settings_surface(self.palette, cx).child(self.library_folders(&counts, &children, &focus, window, cx));
        let selected = self.selected_assets();
        let mut page = self.library_page(&focus, selected.len(), window, cx);
        let flat = self.flat_library();
        let group = self.form["assetGroup"].is_string() && !flat;
        let area = if group { div().w_full().flex().flex_col() } else { self.asset_grid_area(window, cx) };
        let (search, query) = self.directory_search("asset-search", crate::i18n::tr("搜索名称、路径、目录和标签"), window, cx);
        let parent = self.form["assetFolder"].as_str().or(self.form["assetGroup"].as_str()).unwrap_or("");
        let parent = if parent == "folder:" { "" } else { parent };
        let tree = rows(&self.data["assetTree"]);
        let root = parent.is_empty();
        let folders = if flat { Vec::new() } else { matching_folders(tree, parent, &self.form, &query) };
        let (entities, visible) = if flat { flat::items(&self.data, &self.form, &query) }
            else { (Vec::new(), matching_assets(&self.data, &self.form, &query)) };
        let entities = Rc::new(self.entity_tiles(entities));
        let visible = Rc::new(visible);
        let count = folders.len() + entities.len() + visible.len();
        let locate = self.form["locateItem"].as_str().and_then(|id|
            visible.iter().position(|&i| self.data["project"]["assets"][i]["id"] == id))
            .map(|i| folders.len() + i);
        let owner = cx.weak_entity();
        let side = self.asset_grid.library.size(Surface::Library);
        let grid = RowBand::squares(count, side, GAP, move |range, grid, window, cx| {
            owner.update(cx, |view, cx| {
                view.asset_grid.library.measured = Some((grid, count, view.scroll.offset().y));
                view.locate_row(grid, locate, cx);
                let branch = if flat { flat::scope(&view.data, &view.form) } else { None };
                range.map(|i| {
                    let slot = grid.bounds(i);
                    if let Some(&index) = folders.get(i) {
                        view.folder_card(&view.data["assetTree"][index], false, slot.size.width.as_f32(), &counts, &children, &focus, window, cx)
                    } else if let Some(&(index, start)) = entities.get(i - folders.len()) {
                        view.entity_card(index, start, entities.clone(), None, slot.size.width.as_f32(), window, cx)
                    } else {
                        view.asset_card(&view.data["project"]["assets"][visible[i - folders.len() - entities.len()]], visible.clone(), branch.as_ref(), slot, window, cx)
                    }
                }).collect()
            }).unwrap_or_default()
        });
        let scroll = self.scroll.clone();
        let area = area.child(grid);
        page = page.on_scroll(cx.listener(move |view, event, window, cx|
            view.asset_wheel(Surface::Library, &scroll, event, window, cx)));
        if group || !flat && !root && rows(&self.data["project"]["assets"]).is_empty() {
            return page.child(tools).child(area);
        }

        let mut kinds = vec![("", "全部"), ("image", "图像"), ("video", "视频"), ("audio", "音频"), ("text", "文本")];
        if flat { kinds.insert(1, ("entity", "实体")); }
        else if root { kinds.insert(1, ("dedicated", "专属文件夹")); }
        let filters = self.directory_kinds("assetKind", &kinds, window, cx);
        tools = if flat { tools.child(search).child(filters) } else { self.tag_filters(tools.child(search), filters, window, cx) };
        let mut actions = style::actions().child(crate::tr_format!("{} 项 · 已选 {}", "{} items · {} selected", count, selected.len()))
            .child(self.action("select-matching-assets", crate::i18n::tr("全选结果"), window, cx, move |this, _| {
                this.select_matching(&query);
            }));
        if !selected.is_empty() {
            actions = actions.child(self.action("clear-assets", crate::i18n::tr("清空选择"), window, cx, |this, _| {
                this.form["assetIds"] = Value::Null;
                this.reset_asset_editor();
            }));
            if self.entity_target() { return page.child(tools.child(actions)).child(area); }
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
        page = page.child(tools.child(actions));
        let detail = if self.form["assetPanel"] == "edit" && !selected.is_empty() {
            Some((0, self.asset_editor(&selected, window, cx)))
        } else if self.form["assetPanel"] == "references"
            && let Some(id) = self.form["assetReference"].as_str().or_else(|| selected.first().map(String::as_str)) {
            Some((1, self.asset_references(id, window, cx)))
        } else { None };
        page = page.children(motion::drawer("asset-details", detail, self.palette, window, cx));
        page.child(area)
    }
}

#[cfg(test)]
mod tests;
