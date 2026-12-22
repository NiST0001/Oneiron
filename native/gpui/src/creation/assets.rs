use oneiron_native_dev::scroll::SmoothViewport;
use super::*;
use crate::controls::{RowBand, RowGrid, StatusHint, primary_activation};
use gpui::{ExternalPaths, Pixels, ScrollDelta, ScrollEvent, canvas, fill, point, size};
use gpui_base::input::InputEvent;
use std::{collections::BTreeSet, path::PathBuf};

mod drag;
mod flat;
mod viewer;
pub(crate) use drag::dragging_asset;
mod references;
mod proxies;
mod transfer;
mod menu;
pub(super) use menu::Menu;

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

pub(super) const IMAGE_FOLDER: &str = "image";

fn primary_folder(asset: &Value) -> String {
    asset["folderId"].as_str().map(str::to_owned).unwrap_or_else(|| format!("folder:{}", label(&asset["folder"])))
}

#[derive(Default)]
pub(super) struct FolderCounts {
    total: usize,
    images: usize,
    texts: usize,
    entries: BTreeMap<String, (usize, usize)>,
}

pub(super) fn folder_counts<'a>(assets: impl Iterator<Item = &'a Value>) -> FolderCounts {
    let mut counts = FolderCounts::default();
    for asset in assets {
        counts.total += 1;
        counts.images += usize::from(asset["kind"] == "image");
        counts.texts += usize::from(asset["kind"] == "text");
        let home = primary_folder(asset);
        counts.entries.entry(home.clone()).or_default().0 += 1;
        for link in rows(&asset["links"]).iter().map(label).collect::<BTreeSet<_>>() {
            if link != home { counts.entries.entry(link.to_owned()).or_default().1 += 1; }
        }
    }
    counts
}

pub(super) fn project_directory(data: &Value) -> &str {
    std::path::Path::new(label(&data["entry"]["file"])).parent()
        .and_then(|dir| dir.file_name()).and_then(|name| name.to_str())
        .or_else(|| data["project"]["name"].as_str()).unwrap_or(crate::i18n::tr("素材库"))
}

pub(super) fn trail<'a>(data: &'a Value, mut key: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut path = Vec::new();
    while !key.is_empty() && key != "folder:" {
        let Some(item) = studio::find(&data["assetTree"], key) else { break };
        path.push((key, label(&item["name"])));
        key = label(&item["parent"]);
    }
    path.extend([("folder:", "assets"), ("", project_directory(data))]);
    path.reverse();
    path
}

fn original_crumbs(data: &Value, asset: &Value) -> String {
    let mut parts = label(&asset["path"]).split('/');
    parts.next_back();
    std::iter::once(project_directory(data)).chain(parts).collect::<Vec<_>>().join(" › ")
}

fn folder_title(folder: &Value) -> String {
    match label(&folder["name"]) { "" => "assets".to_owned(), name => name.to_owned() }
}

pub(super) fn folder_titles(data: &Value) -> impl Iterator<Item = (&str, String)> {
    let folders = rows(&data["assetFolders"]);
    let mut names = BTreeMap::<_, (usize, usize)>::new();
    for f in folders { names.entry(label(&f["name"])).or_default().0 += 1; }
    folders.iter().map(move |f| {
        let mut title = folder_title(f);
        let (total, number) = names.get_mut(label(&f["name"])).unwrap();
        if *total > 1 {
            *number += 1;
            title.push_str(&format!(" · #{number}"));
        }
        (studio::id(f), title)
    })
}

pub(super) fn in_folder(asset: &Value, id: &str) -> bool {
    asset["folderId"].as_str().map_or_else(|| id.strip_prefix("folder:") == Some(label(&asset["folder"])), |key| key == id)
        || rows(&asset["links"]).iter().any(|link| link == id)
}

pub(super) fn in_branch(asset: &Value, scope: &BTreeSet<&str>) -> bool {
    scope.contains(primary_folder(asset).as_str()) || rows(&asset["links"]).iter().any(|l| scope.contains(label(l)))
}

pub(super) fn folder_branch<'a>(data: &'a Value, id: &'a str) -> BTreeSet<&'a str> {
    let mut branch = BTreeSet::from([id]);
    for item in rows(&data["assetTree"]) {
        if item["shortcut"] != true && branch.contains(label(&item["parent"])) { branch.insert(studio::id(item)); }
    }
    branch
}

fn folder_destination(folder: &Value) -> Option<String> {
    if folder["group"] == true { folder["destination"].as_str().map(str::to_owned) }
    else { Some(studio::id(folder).to_owned()) }
}

pub(super) const MODULE_ROOTS: [&str; 5] = ["group:image", "group:text", "video:", "canvas:", "entity:"];

pub(super) fn matching_folders(tree: &[Value], parent: &str, form: &Value, query: &str) -> Vec<usize> {
    let kind = label(&form["assetKind"]);
    let mut folders: Vec<_> = tree.iter().enumerate().filter(|(_, f)| f["parent"] == parent
        && (kind.is_empty() || kind == "dedicated" && MODULE_ROOTS.contains(&studio::id(f)))
        && label(&f["name"]).to_lowercase().contains(query)).map(|(i, _)| i).collect();
    folders.sort_by_cached_key(|&i| {
        let rank = MODULE_ROOTS.iter().position(|&id| tree[i]["id"] == id).unwrap_or(MODULE_ROOTS.len());
        (rank, form["createdFolder"] != tree[i]["id"], label(&tree[i]["name"]).to_lowercase())
    });
    folders
}

pub(super) fn folder_icon(id: &str, side: f32, palette: NativePalette) -> gpui::AnyElement {
    if !MODULE_ROOTS.contains(&id) { return crate::sidebar::sized_entry_icon(true, side); }
    let ink = palette.selection_ink();
    // Pixel badges share the folder's projection and stay independent of the selected UI font.
    let badge: [u8; 7] = match id {
        "group:image" => [0x03, 0x03, 0x10, 0x38, 0x3a, 0x7f, 0x7f],
        "group:text" => [0x00, 0x7f, 0x00, 0x7f, 0x00, 0x7f, 0x00],
        "video:" => [0x40, 0x70, 0x7c, 0x7f, 0x7c, 0x70, 0x40],
        "canvas:" => [0x63, 0x63, 0x22, 0x3e, 0x08, 0x1c, 0x1c],
        _ => [0x1c, 0x1c, 0x08, 0x3e, 0x5d, 0x14, 0x36],
    };
    div().relative().flex_none().size(px(side))
        .child(crate::sidebar::place_icon(crate::sidebar::PlaceMark::Folder, ink).size(px(side)))
        .child(canvas(|_, _, _| (), move |bounds, _, window, _| {
            let bounds = style::projected_icon(bounds);
            let unit = bounds.size.width / 21.;
            for (y, bits) in badge.into_iter().enumerate() {
                for x in 0..7 {
                    if bits & (64 >> x) == 0 { continue; }
                    let origin = bounds.origin + point(unit * (7 + x) as f32, unit * (8.5 + y as f32));
                    window.paint_quad(fill(gpui::Bounds::new(origin, size(unit, unit)), rgb(ink)));
                }
            }
        }).absolute().inset_0().size_full()).into_any_element()
}

fn matching_assets(data: &Value, form: &Value, query: &str) -> Vec<usize> {
    let kind = label(&form["assetKind"]);
    let mut linked = BTreeSet::new();
    if !query.is_empty() {
        linked.extend(folder_titles(data).filter_map(|(id, name)| name.to_lowercase().contains(query).then_some(id)));
    }
    rows(&data["project"]["assets"]).iter().enumerate().filter(|(_, asset)| {
        (kind.is_empty() || asset["kind"] == kind)
            && form["assetFolder"].as_str().is_none_or(|folder| in_folder(asset, folder))
            && form["assetTag"].as_str().is_none_or(|tag| tags(asset).any(|t| t == tag))
            && (query.is_empty() || ["name", "folder", "path"].map(|key| label(&asset[key])).into_iter()
                .chain(tags(asset)).any(|s| s.to_lowercase().contains(query))
                || rows(&asset["links"]).iter().any(|link| linked.contains(label(link))))
    }).map(|(i, _)| i).collect()
}

pub(super) fn media_info(asset: &Value) -> String {
    let mut info = match label(&asset["kind"]) {
        "image" => crate::i18n::tr("图像"), "audio" => crate::i18n::tr("音频"),
        "text" => super::text::format_label(label(&asset["textFormat"])),
        _ => crate::i18n::tr("视频"),
    }.to_owned();
    if let (Some(w), Some(h)) = (asset["width"].as_u64(), asset["height"].as_u64()) {
        info.push_str(&format!(" · {w}×{h}"));
    }
    if let Some(d) = asset["duration"].as_f64() { info.push_str(&crate::tr_format!(" · {d:.2} 秒", " · {d:.2} s")); }
    if let Some(fps) = asset["fps"].as_f64() { info.push_str(&format!(" · {fps:.2} fps")); }
    info
}

// Keep columns anchored to the whole glass face, sampling only its visible slice.
pub(super) fn waveform_canvas(color: u32, height: f32, max_columns: Option<usize>,
    sample: impl Fn(usize, usize) -> Option<f64> + 'static) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| {
        let columns = (bounds.size.width.as_f32() / 3.) as usize;
        let count = columns.min(max_columns.unwrap_or(columns)).max(1);
        let bounds = style::projected_icon(bounds);
        let shown = bounds.intersect(&window.content_mask().bounds);
        if shown.is_empty() { return; }
        let left = bounds.left().as_f32() as f64;
        let pitch = bounds.size.width.as_f32() as f64 / count as f64;
        let first = ((shown.left().as_f32() as f64 - left) / pitch).floor() as usize;
        let end = ((shown.right().as_f32() as f64 - left) / pitch).ceil() as usize;
        for i in first..end.min(count) {
            let Some(peak) = sample(i, count) else { continue };
            let height = (bounds.size.height * peak as f32).max(px(1.));
            let origin = point(px((left + i as f64 * pitch) as f32), bounds.center().y - height * 0.5);
            window.paint_quad(fill(gpui::Bounds::new(origin, size(px(pitch as f32 * 0.68), height)), rgb(color)));
        }
    }).w_full().h(px(height))
}

pub(super) fn waveform(samples: &[Value], color: u32, height: f32) -> impl IntoElement + use<> {
    let levels: Vec<_> = samples.iter().map(Value::as_f64).collect();
    waveform_canvas(color, height, Some(levels.len()), move |i, count| {
        levels[i * levels.len() / count..(i + 1) * levels.len() / count].iter().flatten().copied().reduce(f64::max)
    })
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

    fn asset_card(&self, asset: &Value, branch: Option<&BTreeSet<&str>>, slot: gpui::Bounds<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let side = slot.size.width.as_f32();
        let id = label(&asset["id"]).to_owned();
        let key = ElementId::from(format!("asset-{id}"));
        let selected = !self.entity_target() && self.form["assetIds"][&id] == true;
        let p = self.palette;
        let ink = p.colors().text;
        let forced = p == NativePalette::Contrast;
        let name = file_name(asset);
        let info = media_info(asset);
        let links = rows(&asset["links"]);
        let linked = if self.flat_library() {
            branch.is_some_and(|scope| !scope.contains(primary_folder(asset).as_str()))
        } else { self.form["assetFolder"].is_string() && links.contains(&self.form["assetFolder"]) };
        let mut location = Vec::new();
        let folder = label(&asset["folder"]);
        if !folder.is_empty() { location.push(folder.to_owned()); }
        for link in links {
            if let Some(f) = studio::find(&self.data["assetFolders"], label(link)) {
                location.push(format!("↗ {}", folder_title(f)));
            }
        }
        location.extend(tags(asset).map(str::to_owned));
        let location = location.join(" · ");
        let original = original_crumbs(&self.data, asset);
        let current = label(&self.form["assetFolder"]);
        let expected = self.data["assetDirectories"][current].as_str().unwrap_or("assets");
        let show_original = linked || label(&asset["path"]).rsplit_once('/').is_some_and(|(dir, _)| dir != expected);
        let hint = gpui::SharedString::from(crate::tr_format!("{name} · {info}\n原件：{original} › {name}\n{location}", "{name} · {info}\nOriginal: {original} › {name}\n{location}"));
        let lines = if show_original { [original, info] } else { [info, location] };
        let peaks = rows(&asset["waveform"]);
        let cover = label(&asset["thumbnail"]);
        let mut preview = div().w_full().min_h_0().flex_1().flex().flex_col().items_center().justify_center().gap_1();
        if asset["kind"] == "text" {
            preview = preview.child(div().flex_none().px_3().py_2().rounded(px(8.))
                .bg(rgb(p.colors().surface)).text_size(type_px(16.))
                .when(p == NativePalette::Contrast, |d| d.border_1().border_color(rgb(p.colors().text)))
                .child(super::text::short_badge(label(&asset["path"]), label(&asset["textFormat"]))));
        }
        let has_cover = !cover.is_empty() || asset["kind"] == "video";
        let details = if side < 150. { usize::from(show_original) } else if side < 192. { 1 } else { 2 };
        if has_cover {
            let waveform = if peaks.is_empty() { 0. } else { 26. };
            let height = (side - 58. - details as f32 * 20. - waveform).max(0.);
            preview = preview.child(self.hover_thumb(asset, slot, (side - 28.).max(0.), height, window, cx));
        }
        if !peaks.is_empty() {
            preview = preview.child(waveform(peaks, ink, if has_cover { 22. } else { 64. }));
        }
        let focus = window.use_keyed_state((key.clone(), "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let button = style::selection_card(Button::new(key.clone()).track_focus(&focus).disabled(!self.ready())
            .when(self.ready(), |b| b.cursor_pointer()).focus_visible(|s| s.underline())
            .accessibility_label(hint.clone()).tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into()), selected, p)
            .overflow_hidden().text_left().child(preview)
            .child(div().w_full().flex().items_center().gap_1()
                .children(tags(asset).take(if side < 150. { 1 } else { 3 }).map(|tag| self.item_tag_dot(tag, false)))
                .child(div().min_w_0().truncate().text_color(rgb(ink)).text_size(type_px(18.)).line_height(px(25.))
                    .when(linked, |d| d.child(crate::i18n::tr("↗ 链接 · "))).child(name.to_owned())))
            .children(lines.into_iter().take(details).map(|text| div().w_full().truncate().text_size(type_px(14.))
                .line_height(px(20.)).text_color(rgb(p.colors().muted)).child(text)));
        let target = id.clone();
        let trigger = focus.clone();
        let keyboard = id.clone();
        let button = self.asset_source(button, asset, cx);
        let folder = if self.flat_library() { primary_folder(asset) } else { self.asset_folder().unwrap_or_else(|| primary_folder(asset)) };
        let button = self.asset_destination(button, folder, cx);
        let card = self.asset_feedback(button, key, selected, window, cx)
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                this.select_kind(false);
                this.open_asset_menu(Some(&target), &trigger, event.position, false, window, cx);
            }))
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                if event.is_held || event.keystroke.modifiers != Default::default() { return; }
                if event.keystroke.key == "f11" {
                    this.view_original(&keyboard, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "f2" {
                    this.select_kind(false);
                    this.open_asset_menu(Some(&keyboard), &focus, slot.center(), true, window, cx);
                }
            }))
            .on_click(cx.listener(move |this, event, window, cx| {
                if !this.ready() || !primary_activation(event) { return; }
                if event.click_count() == 2 { return this.view_original(&id, window, cx); }
                this.form["pickedFolder"] = Value::Null;
                this.select_kind(false);
                this.form["assetIds"][&id] = json!(!selected);
                this.reset_asset_editor();
                cx.notify();
            })).with_images();
        if asset["kind"] != "audio" { return card.into_any_element(); }
        div().relative().size_full().child(card)
            .child(div().absolute().top_2().right_2().occlude()
                .child(self.audition_button(asset, "library", window, cx))).into_any_element()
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

    pub(super) fn module_folders(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let current = self.asset_folder()?;
        let tree = rows(&self.data["assetTree"]);
        let mut folders = tree.iter().filter(|f| f["parent"] == current && studio::id(f).starts_with("folder:")).peekable();
        let inside = current.starts_with("folder:") || !rows(&self.form["moduleFolders"]).is_empty();
        if !inside && folders.peek().is_none() { return None; }
        let focus = window.use_keyed_state("module-folders", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let mut row = div().id("module-directories").w_full().min_w_0().flex_none().flex().items_center().gap_2().track_focus(&focus);
        if inside {
            let name = studio::find(&self.data["assetTree"], &current).map(|f| label(&f["name"])).unwrap_or_default();
            row = row.child(self.action("module-parent", &format!("↑ {name}"), window, cx, |this, _| {
                this.visit_asset_folder("");
            }).accessibility_label(crate::i18n::tr("上一级")).flex_none().max_w(px(160.)).truncate());
        }
        let counts = folder_counts(rows(&self.data["project"]["assets"]).iter());
        let children = BTreeMap::new();
        for folder in folders {
            row = row.child(self.folder_card(folder, true, 0., &counts, &children, &focus, window, cx));
        }
        Some(div().w_full().flex_none().child(row.smooth_x(window, cx, None)))
    }

    pub(super) fn visit_asset_folder(&mut self, id: &str) {
        if self.page == CreationPage::Text {
            self.text_visit_folder(id);
            return;
        }
        if matches!(self.page, CreationPage::Images | CreationPage::Video) {
            if self.page == CreationPage::Video {
                self.form["assetFolder"] = json!(id);
            } else {
                let mut path = rows(&self.form["moduleFolders"]).to_vec();
                if id.is_empty() { path.pop(); } else { path.push(json!(id)); }
                self.form["assetFolder"] = path.last().cloned().unwrap_or_default();
                self.form["moduleFolders"] = json!(path);
            }
            self.form["assetIds"] = Value::Null;
            self.reset_asset_editor();
            if self.page == CreationPage::Video { self.video.reset_library(); }
            else { self.asset_grid.gallery.scroll.set_offset(Default::default()); }
            return;
        }
        self.audition.stop();
        self.form["flat"] = Value::Null;
        self.form["flatEntity"] = Value::Null;
        self.form["locateItem"] = Value::Null;
        let entities = self.entity_directory(id);
        self.page = if entities { CreationPage::Entities } else { CreationPage::Assets };
        self.fields.remove("entity-search");
        let group = !entities && studio::find(&self.data["assetTree"], id).is_some_and(|f| f["group"] == true);
        self.form["assetGroup"] = if group { json!(id) } else { Value::Null };
        self.form["expandedEntity"] = Value::Null;
        self.form["assetFolder"] = if group || id.is_empty() { Value::Null } else { json!(id) };
        for field in ["createdFolder", "pickedFolder", "assetBrowse", "assetTag", "assetKind", "assetIds"] { self.form[field] = Value::Null; }
        self.fields.remove("asset-search");
        self.reset_asset_editor();
        self.scroll.set_offset(Default::default());
    }

    pub(super) fn video_library_path(&self, current: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let tree = &self.data["assetTree"];
        let input = self.video.asset_folder();
        let root = format!("group:{input}");
        let output = format!("outputs:{input}");
        let video = studio::find(tree, &root)?;
        if !trail(&self.data, current).iter().any(|(key,_)| *key == root) {
            let title = label(&self.data["assetDirectories"][current]);
            return Some(style::actions().child(self.action("video-path-return", title, window, cx,
                move |this,_| this.visit_asset_folder(&input)).truncate()));
        }
        let mut trail = Vec::new();
        let mut key = current;
        while key != root && key != input && key != output {
            let Some(item) = studio::find(tree, key) else { break };
            trail.push((key, label(&item["name"])));
            key = label(&item["parent"]);
        }
        let mut row = div().id("video-library-path").min_w_0().flex_1().flex().items_center().gap_1();
        if key == input { trail.push((&input, crate::i18n::tr("素材"))); }
        if key == output { trail.push((&output, crate::i18n::tr("输出"))); }
        trail.push((&root, label(&video["name"])));
        for (index, (id, title)) in trail.into_iter().rev().enumerate() {
            let target = id.to_owned();
            let button = self.action(format!("video-crumb:{id}"), title, window, cx, move |this, _| {
                this.visit_asset_folder(&target);
            }).flex_none().max_w(px(if index == 0 { 116. } else { 160. })).truncate();
            if index > 0 { row = row.child("›"); }
            row = row.child(studio::active(button, id == current, self.palette, window, cx));
        }
        let mut bar = div().w_full().flex_none().flex().items_center().gap_1().child(row.smooth_x(window, cx, None));
        if key != root {
            let (sibling, title) = if key == output { (input, crate::i18n::tr("素材")) }
                else { (output, crate::i18n::tr("输出")) };
            bar = bar.child(self.action("video-library-sibling", title, window, cx, move |this, _| {
                this.visit_asset_folder(&sibling);
            }).flex_none());
        }
        Some(bar)
    }

    pub(super) fn library_folders(&self, counts: &FolderCounts, children: &BTreeMap<String, usize>, page_focus: &gpui::FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let current = label(&self.form["assetFolder"]);
        let group = label(&self.form["assetGroup"]);
        let p = self.palette;
        let tree = &self.data["assetTree"];
        let trail = trail(&self.data, if group.is_empty() { current } else { group });
        let entities = self.page == CreationPage::Entities;
        let destination = |id: &str| {
            if id.is_empty() || id == "folder:" { return Some("folder:".to_owned()); }
            folder_destination(studio::find(tree, id)?)
        };
        let mut crumbs = div().id("asset-path").w_full().min_w_0().flex().items_center().gap_1();
        for (index, (id, title)) in trail.iter().enumerate() {
            let target = id.to_string();
            let active = *id == if group.is_empty() { current } else { group };
            let button = self.action(format!("asset-crumb:{index}:{id}"), title, window, cx, move |this, _| {
                if !active { this.visit_asset_folder(&target); }
            }).flex_none().max_w(px(260.)).truncate();
            let button = if entities && self.entity_directory(id) { self.entity_drop(button, id.to_string(), cx) }
                else { button.when_some(destination(id), |b, folder| self.asset_destination(b, folder, cx)) };
            if index > 0 { crumbs = crumbs.child("›"); }
            crumbs = crumbs.child(studio::active(button, active, p, window, cx));
        }
        let path = div().flex().flex_col().gap_2().w_full().child(crumbs.smooth_x(window, cx, None));
        let mut favorites = div().id("asset-favorites").min_w_0().flex_1().flex().items_center().gap_2();
        for id in rows(&self.data["folderFavorites"]) {
            if let Some(folder) = studio::find(tree, label(id)) {
                favorites = favorites.child(self.folder_card(folder, true, 0., counts, children, page_focus, window, cx));
            }
        }
        path.child(div().flex().items_center().gap_3().child(studio::caption(crate::i18n::tr("收藏"), p).flex_none())
            .child(favorites.smooth_x(window, cx, None)))
    }

    pub(super) fn folder_card(&self, folder: &Value, favorite: bool, side: f32, counts: &FolderCounts,
        children: &BTreeMap<String, usize>, page_focus: &gpui::FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.palette;
        let id = studio::id(folder);
        let name = label(&folder["name"]).to_owned();
        let shortcut = folder["shortcut"] == true;
        let detail = if shortcut {
            format!("↗ {}", label(&self.data["assetDirectories"][id]))
        } else if self.entity_directory(id) {
            crate::tr_format!("{} 项", "{} items", children.get(id).copied().unwrap_or_default())
        } else if folder["group"] == true {
            crate::tr_format!("{} 个目录", "{} folders", children.get(id).copied().unwrap_or_default())
        } else {
            let (own, links) = counts.entries.get(id).copied().unwrap_or_default();
            crate::tr_format!("{} 项 · {links} 个链接", "{} items · {links} links", own + links)
        };
        let key = ElementId::from(format!("assetFolder:{favorite}:{id}"));
        let target = id.to_owned();
        let hint = gpui::SharedString::from(format!("{} · {detail}", label(&self.data["assetDirectories"][id])));
        let forced = p == NativePalette::Contrast;
        let focus = window.use_keyed_state((key.clone(), "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let selected = if favorite { self.form["assetFolder"] == id || self.form["assetGroup"] == id }
            else { self.form["pickedFolder"] == id };
        let button = style::selection_card(Button::new(key.clone()).track_focus(&focus).disabled(!self.ready())
            .accessibility_label(hint.clone()).tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into())
            .cursor_pointer().focus_visible(|s| s.underline()), selected, p)
            .rounded(px(12.)).items_center().gap_2().p_2()
            .when(favorite, |b| b.flex_none().flex_row().text_left()
                .when(self.page == CreationPage::Video, |b| b.size_full())
                .when(self.page != CreationPage::Video, |b| b.w(px(206.)).h(px(58.))))
            .when(!favorite, |b| b.size_full().flex_col().justify_center())
            .child(folder_icon(id, if favorite { 32. } else { (side * 0.4).clamp(32., 88.) }, p))
            .child(div().min_w_0().flex().flex_col().when(favorite, |d| d.flex_1()).when(!favorite, |d| d.w_full().items_center())
                .child(div().truncate().text_size(type_px(17.)).child(name))
                .when((favorite && self.page != CreationPage::Video) || side > 142., |d| d.child(studio::caption(&detail, p).truncate())));
        let button = {
            let folder = id.to_owned();
            button.on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                this.open_folder_menu(&folder, shortcut, &focus, event.position, window, cx);
            }))
        };
        let focus = page_focus.clone();
        let button = if self.page == CreationPage::Entities && self.entity_directory(id) { self.entity_drop(button, target.clone(), cx) }
            else { button.when_some(folder_destination(folder), |b, folder| self.asset_destination(b, folder, cx)
                .drag_over::<drag::Drag>(|s, _, _, _| s.underline())) }
            .on_click(cx.listener(move |this, event, window, cx| {
                let mods = window.modifiers();
                if matches!(this.page, CreationPage::Assets | CreationPage::Entities) && this.ready() && !shortcut && target.starts_with("folder:") && (mods.control || mods.platform) {
                    this.form["assetIds"] = Value::Null;
                    this.form["pickedFolder"] = if this.form["pickedFolder"] == target { Value::Null } else { json!(target) };
                    this.reset_asset_editor();
                    cx.stop_propagation();
                    cx.notify();
                } else if this.ready() && primary_activation(event) {
                    this.visit_asset_folder(&target);
                    window.focus(&focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        style::selection_feedback(button, key.clone(), self.wire.scope().epoch, self.ready(), 12., p, window, cx)
            .relative().when(!favorite, |b| b.child(crate::controls::selection_corners(key, selected, p))).into_any_element()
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
        let mut children = BTreeMap::new();
        for node in rows(&self.data["assetTree"]) {
            *children.entry(label(&node["parent"]).to_owned()).or_insert(0usize) += 1;
        }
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
        let (entities, visible) = if group && parent.starts_with("group:entity:") {
            let branch = folder_branch(&self.data, parent);
            let images = rows(&self.data["project"]["assets"]).iter().enumerate().filter_map(|(i, a)|
                (a["kind"] == "image" && branch.contains(primary_folder(a).as_str())).then_some(i)).collect();
            (Vec::new(), images)
        } else if flat { flat::items(&self.data, &self.form, &query) }
            else { (Vec::new(), if group { Vec::new() } else { matching_assets(&self.data, &self.form, &query) }) };
        let entities = self.entity_tiles(entities);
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
                        view.entity_card(index, start, None, slot.size.width.as_f32(), window, cx)
                    } else {
                        view.asset_card(&view.data["project"]["assets"][visible[i - folders.len() - entities.len()]], branch.as_ref(), slot, window, cx)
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
mod tests {
    use super::*;

    #[test]
    fn moves_follow_output_links_in_merged_views_only() {
        let mut panel = CreationPanel::new(Default::default());
        panel.data = json!({"assetTree":[{"id":"output:node:n","parent":"outputs:canvas:a"},
            {"id":"output:node:other","parent":"outputs:canvas:b"},
            {"id":"video:v","parent":"group:video:v"}]});
        let mut asset = json!({"id":"i","folderId":"entity:hero/",
            "links":["output:node:other","output:image","output:node:n"]});
        panel.page = CreationPage::Images;
        assert_eq!(panel.entry_folder(&asset).as_deref(), Some("output:image"));
        asset["links"].as_array_mut().unwrap().push(json!("image"));
        assert_eq!(panel.entry_folder(&asset).as_deref(), Some("image"));
        panel.page = CreationPage::Nodes;
        panel.board.canvas = "a".into();
        assert_eq!(panel.entry_folder(&asset).as_deref(), Some("output:node:n"));
        panel.page = CreationPage::Video;
        panel.form["assetFolder"] = json!("video:v");
        assert_eq!(panel.entry_folder(&asset), None);
        asset["links"].as_array_mut().unwrap().push(json!("video:v"));
        assert_eq!(panel.entry_folder(&asset).as_deref(), Some("video:v"));
    }

    #[test]
    fn module_library_subfolders_keep_links_scoped_to_the_current_directory() {
        let mut panel = CreationPanel::new(Default::default());
        panel.page = CreationPage::Images;
        panel.data = json!({"assetTree":[{"id":"folder:a","parent":"image"},{"id":"folder:b","parent":"folder:a"}],
            "project":{"assets":[{"id":"one","folderId":"output:image"},{"id":"two","links":["folder:b"]}]}});
        panel.visit_asset_folder("folder:a");
        panel.visit_asset_folder("folder:b");
        assert_eq!(panel.page_assets().map(|(_, a)| studio::id(a)).collect::<Vec<_>>(), ["two"]);
        panel.visit_asset_folder("");
        assert_eq!(panel.asset_folder().as_deref(), Some("folder:a"));
        panel.visit_asset_folder("");
        assert_eq!(panel.asset_folder().as_deref(), Some("image"));
        assert_eq!(panel.page_assets().map(|(_, a)| studio::id(a)).collect::<Vec<_>>(), ["one"]);
    }

    #[test]
    fn context_target_keeps_a_batch_or_replaces_it_and_retires_the_editor() {
        let mut panel = CreationPanel::new(Rc::new(Cell::new(0)));
        panel.data = json!({"project":{"assets":[{"id":"a"},{"id":"b"},{"id":"c"}]}});
        panel.form = json!({"assetIds":{"b":true,"a":true},"assetPanel":"edit"});
        panel.target_asset("b");
        assert_eq!(panel.selected_assets(), ["a", "b"]);
        panel.target_asset("c");
        assert_eq!(panel.selected_assets(), ["c"]);
        assert!(panel.form["assetPanel"].is_null());
    }

    #[test]
    fn original_path_starts_at_project_directory() {
        let data = json!({"entry":{"file":"/home/example/创作/海风/film.oneiron"}});
        let linked = json!({"path":"assets/图像/浪.png","links":["video:a"]});
        assert_eq!(original_crumbs(&data, &linked), "海风 › assets › 图像");
        assert_eq!(original_crumbs(&data, &json!({"path":"assets/旧.png"})), "海风 › assets");
    }

    #[test]
    fn dedicated_folders_stay_first_even_when_favorited() {
        let tree = json!([
            {"id":"folder:x","name":"外部参考","parent":""},
            {"id":"entity:","name":"实体","parent":""},
            {"id":"group:image","name":"图像","parent":""},
            {"id":"video:","name":"视频","parent":""},
            {"id":"canvas:","name":"画布","parent":""},
            {"id":"image","name":"素材","parent":"group:image"}]);
        let mut form = json!({"createdFolder":"folder:x"});
        assert_eq!(matching_folders(rows(&tree), "", &form, ""), [2,3,4,1,0]);
        form["assetKind"] = json!("dedicated");
        assert_eq!(matching_folders(rows(&tree), "", &form, ""), [2,3,4,1]);
        assert_eq!(matching_folders(rows(&tree), "", &form, "画"), [4]);
        form["assetKind"] = json!("image");
        assert!(matching_folders(rows(&tree), "", &form, "").is_empty());
    }

    #[test]
    fn asset_search_combines_kind_exact_folder_tag_and_case_insensitive_query() {
        let data = json!({"assetFolders":[{"id":"video:v","name":"视频/远景"}],"project":{"assets":[
            {"kind":"video", "folder":"", "name":"Day 01.mov", "tags":["海边", "Wide Shot"], "links":["video:v"]}
        ]}});
        let mut form = json!({"assetFolder":"folder:", "assetTag":"海边", "assetKind":"video"});
        assert_eq!(matching_assets(&data, &form, "day"), [0]);
        assert_eq!(matching_assets(&data, &form, "wide shot"), [0]);
        form["assetFolder"] = json!("video:v");
        assert_eq!(matching_assets(&data, &form, "远景"), [0]);
        form["assetFolder"] = json!("folder:海边");
        assert!(matching_assets(&data, &form, "").is_empty());
        form["assetFolder"] = Value::Null;
        form["assetKind"] = json!("audio");
        assert!(matching_assets(&data, &form, "").is_empty());
    }
}
