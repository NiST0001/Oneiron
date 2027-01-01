//! Resolve the current directory, project-wide search and relation candidates.
use super::*;

pub(super) fn scoped(data: &Value, query: &str, images: bool, cast: bool, folder: Option<&str>, flat: bool) -> Vec<Choice> {
    let project = &data["project"];
    let query = query.trim().to_lowercase();
    let searching = !query.is_empty();
    let Some(root) = folder.or(searching.then_some("folder:")) else { return choices(project, "", images, cast, None); };
    let tree = rows(&data["assetTree"]);
    let mut items = Vec::new();
    if !flat && folder.is_some() {
        let parent = if root == "folder:" { "" } else { root };
        let children = assets::child_counts(tree);
        let in_entities = assets::entity_directory(&data["assetTree"], parent);
        let form = if searching { json!({"searchingLibrary":true,"assetKind":["folder"]}) } else { Value::Null };
        for i in assets::matching_folders(tree, parent, &form, &query) {
            let node = &tree[i];
            let key = id(node);
            if cast && key.starts_with("group:entity:") { continue; }
            let detail = if key == "entity:" || in_entities && key.starts_with("folder:") {
                assets::entity_count(&children, key)
            } else { crate::i18n::tr("文件夹").into() };
            items.push(Choice { directory: Some(key.to_owned()), title: label(&node["name"]).into(), detail, ..Default::default() });
        }
    }
    if flat || searching {
        let (entities, media) = assets::flat::items(data, &json!({"assetFolder":root}), &query);
        // The library can sort results by name, rating or date, not by source index.
        let media: std::collections::BTreeSet<_> = media.into_iter().collect();
        let ids: std::collections::BTreeSet<_> = entities.into_iter().map(|i| id(&project["entities"][i])).collect();
        items.extend(choices(project, "", images, cast, None).into_iter().filter(|item| {
            if let Some(key) = &item.entity { ids.contains(key.as_str()) }
            else { item.cover.is_some_and(|i| media.contains(&i)) }
        }));
    } else {
        items.extend(choices(project, &query, images, cast, folder));
    }
    if searching && cast {
        let terms: Vec<_> = assets::variant_terms(&query).collect();
        items.sort_by_cached_key(|item| {
            if item.entity.is_none() { return 3; }
            let name = item.title.to_lowercase();
            if name == query || terms.contains(&name.as_str()) { 0 }
            else if terms.iter().any(|term| name.contains(*term)) { 1 }
            else { 2 }
        });
    }
    items
}

fn eligible(asset: &Value, pictures: bool) -> bool {
    kind(asset) != "text" && (!pictures || kind(asset) == "image")
}

fn prefix(key: &str) -> &str { key.get(..8).unwrap_or(key) }

// Even hidden media and text assets participate in project-wide ID resolution.
fn marker_keys(assets: &[Value]) -> impl Fn(&Value) -> &str + use<'_> {
    let mut counts = BTreeMap::new();
    for asset in assets { *counts.entry(prefix(id(asset))).or_insert(0usize) += 1; }
    move |asset| {
        let key = id(asset);
        let short = prefix(key);
        if counts[short] == 1 { short } else { key }
    }
}

fn marker(asset: &Value, key: &str) -> (String, String) {
    let title = links::marker_title(assets::file_name(asset));
    let token = format!("@【{title}#{key}】");
    (title, token)
}

pub(super) fn drop_tokens(project: &Value, ids: &[String], pictures: bool) -> String {
    let assets = rows(&project["assets"]);
    let key = marker_keys(assets);
    let mut selected: BTreeMap<_, _> = ids.iter().map(|s| (s.as_str(), None)).collect();
    for asset in assets {
        if let Some(slot) = selected.get_mut(id(asset)) && eligible(asset, pictures) {
            *slot = Some(marker(asset, key(asset)).1);
        }
    }
    let mut result = String::new();
    for id in ids {
        if let Some(token) = &selected[id.as_str()] { result.push_str(token); result.push(' '); }
    }
    result
}

pub(super) fn pasted_asset(project: &Value, query: &str, pictures: bool) -> Option<String> {
    let asset = studio::find(&project["assets"], query)?;
    if !eligible(asset, pictures) { return None; }
    let key = marker_keys(rows(&project["assets"]));
    Some(marker(asset, key(asset)).1 + " ")
}

pub(super) fn choices(project: &Value, query: &str, images_only: bool, cast: bool, folder: Option<&str>) -> Vec<Choice> {
    let assets = rows(&project["assets"]);
    let query = query.to_lowercase();
    let matches = |s: &str| s.to_lowercase().contains(&query);
    let mut items = Vec::new();
    let key = marker_keys(assets);
    for (i, asset) in assets.iter().enumerate() {
        if !eligible(asset, images_only) { continue; }
        if folder.is_some_and(|key| !assets::in_folder(asset, key)) { continue; }
        let name = asset["name"].as_str().unwrap_or_else(|| assets::file_name(asset));
        let folder = label(&asset["folder"]);
        if !matches(name) && !matches(label(&asset["path"])) && !matches(folder)
            && !rows(&asset["tags"]).iter().any(|t| matches(label(t))) { continue; }
        let short = key(asset);
        let detail = format!("{} · {folder}  #{short}", images::media_title(kind(asset)));
        let (title, token) = marker(asset, short);
        items.push(Choice { token, title, detail, cover: Some(i), ..Default::default() });
    }
    if cast { entity_choices(project, &query, folder, &mut items); }
    items
}

pub(super) fn related_choices(data: &Value, owner: &str, query: &str, folder: Option<&str>, flat: bool) -> Vec<Choice> {
    let mut items = Vec::new();
    if folder.is_none() && query.trim().is_empty() {
        entity_choices(&data["project"], "", None, &mut items);
    } else {
        items = scoped(data, query, false, true, folder, flat);
    }
    items.retain(|c| c.directory.is_some() || c.entity.as_deref().is_some_and(|id| id != owner));
    items
}

fn entity_choices(project: &Value, query: &str, folder: Option<&str>, items: &mut Vec<Choice>) {
    let assets = rows(&project["assets"]);
    let matches = |s: &str| s.to_lowercase().contains(query);
    let mut linked = Vec::new();
    for entity in rows(&project["entities"]) {
        let name = label(&entity["name"]);
        let local = folder.is_some_and(|key| rows(&entity["links"]).iter().any(|v| v == key));
        if folder.is_some_and(|key| !local && entity["folderId"].as_str().unwrap_or("entity:") != key) { continue; }
        if !matches(name) && !rows(&entity["tags"]).iter().any(|t| matches(label(t)))
            && !entities::looks(entity).any(|v| matches(&format!("{name}·{}", entities::look_name(entity,v)))) { continue; }
        let cover = entities::featured_image(&project["assets"], entity, entities::display_look(entity))
            .and_then(|image| assets.iter().position(|a| a["id"] == image["id"]));
        let count = entities::looks(entity).count();
        let detail = crate::tr_format!("实体 · {count} 个变体", "Entity · {count} variants");
        let list = if local { &mut linked } else { &mut *items };
        list.push(Choice { directory: None, entity: Some(id(entity).to_owned()), start: None, token: String::new(), title: name.into(), detail, cover });
    }
    items.splice(..0, linked);
}
