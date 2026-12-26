//! Project the current subtree once, keeping original indices for both card types.
use super::*;

pub(super) fn scope<'a>(data: &'a Value, form: &'a Value) -> Option<BTreeSet<&'a str>> {
    let root = form["assetFolder"].as_str().or(form["assetGroup"].as_str())?;
    (root != "folder:").then(|| folder_branch(data, root))
}

pub(in crate::creation) fn items(data: &Value, form: &Value, query: &str) -> (Vec<usize>, Vec<usize>) {
    let branch = scope(data, form);
    let matches = |item: &Value, parent: &str, entity: bool| {
        branch.as_ref().is_none_or(|ids| ids.contains(parent)
            || rows(&item["links"]).iter().any(|link| ids.contains(label(link))))
            && (query.is_empty() || tags(item).chain([label(&item["name"]), label(&item["path"]), label(&item["folder"]),
                label(&data["assetDirectories"][parent])]).any(|s| s.to_lowercase().contains(query))
                || rows(&item["links"]).iter().any(|link| label(&data["assetDirectories"][label(link)]).to_lowercase().contains(query))
                || entity && std::iter::once(item).chain(rows(&item["variants"]))
                    .any(|look| super::super::entities::matches_look(look, query)))
    };
    let entities = rows(&data["project"]["entities"]).iter().enumerate().filter_map(|(i, e)| {
        if !matches_filters(form, e, "entity") { return None; }
        let parent = e["folderId"].as_str().unwrap_or("entity:");
        matches(e, parent, true).then_some(i)
    }).collect();
    let assets = rows(&data["project"]["assets"]).iter().enumerate().filter_map(|(i, a)| {
        (matches_filters(form, a, label(&a["kind"])) && matches(a, &primary_folder(a), false)).then_some(i)
    }).collect();
    (entities, assets)
}

#[test]
fn flat_scope_includes_nested_media_and_entities_once_and_skips_folder_shortcuts() {
    let data = json!({
        "assetTree":[{"id":"entity:","parent":""},{"id":"folder:s","parent":"entity:"},
            {"id":"group:entity:a","parent":"folder:s"},{"id":"entity:a/","parent":"group:entity:a"},
            {"id":"folder:elsewhere","parent":"folder:s","shortcut":true}],
        "project":{"entities":[{"id":"a","folderId":"folder:s","variants":[{"name":"雨衣"}]},
            {"id":"b","links":["folder:s"]},{"id":"c"}],
            "assets":[{"id":"i","kind":"image","folderId":"entity:a/","links":["folder:s"]},
                {"id":"o","kind":"audio","links":["entity:a/"]},{"id":"x","folderId":"folder:elsewhere"}]}
    });
    let form = json!({"assetFolder":"folder:s"});
    assert_eq!(items(&data, &form, ""), (vec![0,1], vec![0,1]));
    assert_eq!(items(&data, &form, "雨衣"), (vec![0], vec![]));
    let group = json!({"assetGroup":"group:entity:a","assetKind":["image"]});
    assert!(matching_assets(&data, &group, "").is_empty());
    assert_eq!(matching_assets(&data, &json!({"assetFolder":"entity:a/"}), ""), [0, 1]);
    assert_eq!(items(&data, &group, ""), (vec![],vec![0]));
    assert_eq!(items(&data, &json!({"assetFolder":"folder:"}), ""), (vec![0,1,2],vec![0,1,2]));
}

impl CreationPanel {
    pub(in crate::creation) fn flat_library(&self) -> bool { self.form["flat"] == true }

    pub(in crate::creation) fn recursive_results(&self) -> bool {
        self.flat_library() || self.form["searchingLibrary"] == true || !rows(&self.form["assetTag"]).is_empty()
            || !rows(&self.form["assetKind"]).is_empty()
    }

    pub(in crate::creation) fn entity_target(&self) -> bool {
        if self.recursive_results() { self.form["flatEntity"] == true }
        else { self.page == CreationPage::Entities }
    }

    pub(in crate::creation) fn select_kind(&mut self, entity: bool) {
        if !self.recursive_results() || self.entity_target() == entity { return; }
        self.form["assetIds"] = Value::Null;
        self.form["flatEntity"] = json!(entity);
        self.reset_asset_editor();
    }

    pub(super) fn move_source(&self, exact: Option<String>) -> Value {
        if self.recursive_results() {
            json!({"tree":self.form["assetFolder"].as_str().or(self.form["assetGroup"].as_str()).unwrap_or("folder:")})
        } else { json!(exact) }
    }

    pub(super) fn locate_item(&mut self, id: &str) {
        let entity = self.entity_target();
        let Some(item) = studio::find(&self.data["project"][self.tag_items()], id) else { return };
        let parent = if entity { item["folderId"].as_str().unwrap_or("entity:").to_owned() }
            else { primary_folder(item) };
        self.visit_asset_folder(&parent);
        // A loose file can live directly in an entity or module grouping directory.
        if !entity {
            self.page = CreationPage::Assets;
            self.form["assetGroup"] = Value::Null;
            self.form["assetFolder"] = json!(parent);
        }
        self.form["assetIds"] = json!({(id):true});
        self.form["locateItem"] = json!(id);
    }

    pub(in crate::creation) fn locate_row(&mut self, grid: RowGrid, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(index) = index else { return };
        if self.form["locateItem"].is_null() { return; }
        self.form["locateItem"] = Value::Null;
        let slot = grid.bounds(index);
        let viewport = self.scroll.bounds();
        if slot.bottom() > viewport.bottom() || slot.top() < viewport.top() {
            let y = self.scroll.offset().y + viewport.center().y - slot.center().y;
            self.scroll.set_offset(point(px(0.), y.min(px(0.))));
            cx.notify();
        }
    }

    pub(in crate::creation) fn toggle_flat(&mut self) {
        self.form["flat"] = json!(!self.flat_library());
        self.form["expandedEntity"] = Value::Null;
        if self.entity_directory(label(&self.form["assetFolder"])) {
            self.page = if self.flat_library() { CreationPage::Assets } else { CreationPage::Entities };
        }
        self.reset_filter_selection();
    }
}
