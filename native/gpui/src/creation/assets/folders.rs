//! Directory membership, breadcrumbs, filtering and navigation.
use super::*;

pub(in crate::creation) const IMAGE_FOLDER: &str = "image";

pub(super) fn primary_folder(asset: &Value) -> String {
    asset["folderId"].as_str().map(str::to_owned).unwrap_or_else(|| format!("folder:{}", label(&asset["folder"])))
}

pub(in crate::creation) fn child_counts(tree: &[Value]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for node in tree {
        *counts.entry(label(&node["parent"]).to_owned()).or_default() += 1;
    }
    counts
}

pub(in crate::creation) fn entity_directory<'a>(tree: &'a Value, mut id: &'a str) -> bool {
    while id != "folder:" && id.starts_with("folder:") {
        let Some(folder) = studio::find(tree, id) else { return false };
        id = label(&folder["parent"]);
    }
    id == "entity:"
}

pub(in crate::creation) fn entity_count(children: &BTreeMap<String, usize>, id: &str) -> String {
    crate::tr_format!("{} 项", "{} items", children.get(id).copied().unwrap_or_default())
}

#[derive(Default)]
pub(in crate::creation) struct FolderCounts {
    pub(super) total: usize,
    pub(super) images: usize,
    pub(super) texts: usize,
    pub(super) entries: BTreeMap<String, (usize, usize)>,
}

pub(in crate::creation) fn folder_counts<'a>(assets: impl Iterator<Item = &'a Value>) -> FolderCounts {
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

pub(in crate::creation) fn project_directory(data: &Value) -> &str {
    std::path::Path::new(label(&data["entry"]["file"])).parent()
        .and_then(|dir| dir.file_name()).and_then(|name| name.to_str())
        .or_else(|| data["project"]["name"].as_str()).unwrap_or(crate::i18n::tr("素材库"))
}

pub(in crate::creation) fn trail<'a>(data: &'a Value, mut key: &'a str) -> Vec<(&'a str, &'a str)> {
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

pub(super) fn original_crumbs(data: &Value, asset: &Value) -> String {
    let mut parts = label(&asset["path"]).split('/');
    parts.next_back();
    std::iter::once(project_directory(data)).chain(parts).collect::<Vec<_>>().join(" › ")
}

pub(super) fn folder_title(folder: &Value) -> String {
    match label(&folder["name"]) { "" => "assets".to_owned(), name => name.to_owned() }
}

pub(in crate::creation) fn folder_titles(data: &Value) -> impl Iterator<Item = (&str, String)> {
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

pub(in crate::creation) fn in_folder(asset: &Value, id: &str) -> bool {
    asset["folderId"].as_str().map_or_else(|| id.strip_prefix("folder:") == Some(label(&asset["folder"])), |key| key == id)
        || rows(&asset["links"]).iter().any(|link| link == id)
}

pub(in crate::creation) fn in_branch(asset: &Value, scope: &BTreeSet<&str>) -> bool {
    scope.contains(primary_folder(asset).as_str()) || rows(&asset["links"]).iter().any(|l| scope.contains(label(l)))
}

pub(in crate::creation) fn folder_branch<'a>(data: &'a Value, id: &'a str) -> BTreeSet<&'a str> {
    let mut branch = BTreeSet::from([id]);
    for item in rows(&data["assetTree"]) {
        if item["shortcut"] != true && branch.contains(label(&item["parent"])) { branch.insert(studio::id(item)); }
    }
    branch
}

pub(super) fn folder_destination(folder: &Value) -> Option<String> {
    if folder["group"] == true { folder["destination"].as_str().map(str::to_owned) }
    else { Some(studio::id(folder).to_owned()) }
}

pub(in crate::creation) const MODULE_ROOTS: [&str; 5] = ["group:image", "group:text", "video:", "canvas:", "entity:"];

pub(in crate::creation) fn matching_folders(tree: &[Value], parent: &str, form: &Value, query: &str) -> Vec<usize> {
    let include_folders = filter_has(form, "assetKind", "folder");
    let recursive = form["searchingLibrary"] == true || include_folders;
    if !include_folders && (form["flat"] == true || !rows(&form["assetKind"]).is_empty()
        || !rows(&form["assetTag"]).is_empty()) { return Vec::new(); }
    let mut scope = BTreeSet::from([parent]);
    let mut folders: Vec<_> = tree.iter().enumerate().filter(|(_, f)| {
        if !scope.contains(label(&f["parent"])) { return false; }
        if recursive && f["shortcut"] != true { scope.insert(studio::id(f)); }
        (form.is_null() || include_folders || !studio::id(f).starts_with("group:entity:"))
            && label(&f["name"]).to_lowercase().contains(query)
    }).map(|(i, _)| i).collect();
    folders.sort_by_cached_key(|&i| {
        let rank = MODULE_ROOTS.iter().position(|&id| tree[i]["id"] == id).unwrap_or(MODULE_ROOTS.len());
        (rank, form["createdFolder"] != tree[i]["id"], label(&tree[i]["name"]).to_lowercase())
    });
    folders
}

pub(in crate::creation) fn folder_icon(id: &str, side: f32, palette: NativePalette) -> gpui::AnyElement {
    if !MODULE_ROOTS.contains(&id) { return crate::sidebar::sized_entry_icon(true, side); }
    let ink = palette.icon_ink();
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

pub(super) fn matching_assets(data: &Value, form: &Value, query: &str) -> Vec<usize> {
    let folder = form["assetFolder"].as_str().or(form["assetGroup"].as_str());
    let mut linked = BTreeSet::new();
    if !query.is_empty() {
        linked.extend(folder_titles(data).filter_map(|(id, name)| name.to_lowercase().contains(query).then_some(id)));
    }
    rows(&data["project"]["assets"]).iter().enumerate().filter(|(_, asset)| {
        matches_filters(form, asset, label(&asset["kind"]))
            && folder.is_none_or(|folder| in_folder(asset, folder))
            && (query.is_empty() || ["name", "folder", "path"].map(|key| label(&asset[key])).into_iter()
                .chain(tags(asset)).any(|s| s.to_lowercase().contains(query))
                || rows(&asset["links"]).iter().any(|link| linked.contains(label(link))))
    }).map(|(i, _)| i).collect()
}

impl CreationPanel {
    pub(in crate::creation) fn module_folders(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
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
            row = row.child(self.folder_card(folder, true, 0., 0., &counts, &children, &focus, None, window, cx));
        }
        Some(div().w_full().flex_none().child(row.smooth_x(window, cx, None)))
    }

    pub(in crate::creation) fn visit_asset_folder(&mut self, id: &str) {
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
        self.leave_library_folder(id);
        self.audition.stop();
        self.form["flat"] = Value::Null;
        self.form["flatEntity"] = Value::Null;
        self.form["locateItem"] = Value::Null;
        let entities = self.entity_directory(id);
        self.page = if entities { CreationPage::Entities } else { CreationPage::Assets };
        self.form["searchingLibrary"] = Value::Null;
        let group = !entities && studio::find(&self.data["assetTree"], id).is_some_and(|f| f["group"] == true);
        self.form["assetGroup"] = if group { json!(id) } else { Value::Null };
        self.form["expandedEntity"] = Value::Null;
        self.form["assetFolder"] = if group || id.is_empty() { Value::Null } else { json!(id) };
        for field in ["createdFolder", "pickedFolder", "assetBrowse", "assetTag", "assetKind", "assetIds", "assetAnchor"] { self.form[field] = Value::Null; }
        self.fields.remove("asset-search");
        self.reset_asset_editor();
        self.scroll.set_offset(Default::default());
    }

    pub(in crate::creation) fn video_library_path(&self, current: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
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

    pub(in crate::creation) fn library_path(&mut self, page_focus: &gpui::FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.asset_grid.navigation.focus = Some(page_focus.clone());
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
        div().min_w(px(140.)).flex_1().child(crumbs.smooth_x(window, cx, None))
    }

    pub(super) fn library_favorites(&self, counts: &FolderCounts, children: &BTreeMap<String, usize>, page_focus: &gpui::FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let tree = &self.data["assetTree"];
        let mut favorites = div().id("asset-favorites").min_w_0().flex_1().flex().items_center().gap_2();
        for id in rows(&self.data["folderFavorites"]) {
            if let Some(folder) = studio::find(tree, label(id)) {
                favorites = favorites.child(self.folder_card(folder, true, 0., 0., counts, children, page_focus, None, window, cx));
            }
        }
        div().flex().items_center().child(favorites.smooth_x(window, cx, None))
    }

}
