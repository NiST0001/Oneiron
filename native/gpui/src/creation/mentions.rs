//! Inline project references. The original editor keeps focus and owns undo and IME.
use super::*;
use crate::controls::{RowBand, primary_activation};
use gpui::{AnyElement, Focusable, Keystroke, point};
use gpui_base::input::{InputBaseState, InputEvent, InputModeKind, Rope};
use std::ops::Range;
use oneiron_native_dev::scroll::SmoothViewport;
use studio::{id, kind};

const HEIGHT: f32 = 196.;
const GAP: f32 = 12.;
pub(super) const RELATION: &str = "entity.relation";
pub(super) const PATH: &str = "mention-directory";

fn normalized(value: &str) -> String {
    value.trim().replace('\\', "/").trim_start_matches("./").trim_end_matches('/').to_owned()
}

fn folders(data: &Value) -> Vec<(String, String)> {
    std::iter::once(("folder:".to_owned(), "assets".to_owned()))
        .chain(rows(&data["assetTree"]).iter().filter(|f| f["shortcut"] != true && id(f) != "folder:").filter_map(|f| {
            let key = id(f);
            Some((key.to_owned(), data["assetDirectories"][key].as_str()?.to_owned()))
        })).collect()
}

fn scoped(data: &Value, query: &str, images: bool, cast: bool, folder: Option<&str>, flat: bool) -> Vec<Choice> {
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

#[derive(Clone, Default)]
struct Choice {
    directory: Option<String>,
    entity: Option<String>,
    start: Option<usize>,
    title: String,
    detail: String,
    token: String,
    cover: Option<usize>,
}

// Only the open picker needs to retain inputs of different modes.
trait MentionInput: Focusable {
    fn id(&self) -> gpui::EntityId;
    fn selection(&self, cx: &App) -> Range<usize>;
    fn marked(&self, window: &mut Window, cx: &mut App) -> bool;
    fn insert(&self, picker: &Picker, token: &str, window: &mut Window, cx: &mut App) -> bool;
}

impl<M: InputModeKind> MentionInput for Entity<InputBaseState<M>> {
    fn id(&self) -> gpui::EntityId { self.entity_id() }
    fn selection(&self, cx: &App) -> Range<usize> { self.read(cx).selected_range() }
    fn marked(&self, window: &mut Window, cx: &mut App) -> bool {
        self.update(cx, |e,cx| e.marked_text_range(window,cx).is_some())
    }
    fn insert(&self, picker: &Picker, token: &str, window: &mut Window, cx: &mut App) -> bool {
        let text = self.read(cx).text();
        let len = text.len();
        let Some((range, query)) = trigger(text, self.selection(cx)) else { return false };
        if range != picker.range || query != picker.query || self.marked(window, cx) { return false; }
        if picker.key == RELATION { replace_trigger(self, 0..len, "", window, cx); }
        else { replace_trigger(self, range, &format!("{token} "), window, cx); }
        true
    }
}

pub(super) struct Picker {
    _keys: gpui::Subscription,
    key: String,
    input: Box<dyn MentionInput>,
    range: Range<usize>,
    query: String,
    filter: String,
    search: Option<Entity<InputState>>,
    folder: Option<String>,
    flat: bool,
    revision: Value,
    path_return: Option<gpui::FocusHandle>,
    cell: usize,
    relation_owner: Option<String>,
    images_only: bool,
    cast: bool,
    choices: Rc<Vec<Choice>>,
    columns: usize,
    active: usize,
    scroll: ScrollHandle,
}

impl Picker {
    fn reveal_active(&self, window: &Window) {
        let top = (window.pixel_snap(px(HEIGHT)) + window.pixel_snap(px(GAP))) * (self.active / self.columns) as f32;
        let height = self.scroll.bounds().size.height;
        let y = (-self.scroll.offset().y).min(top).max(top + px(HEIGHT).min(height) - height);
        self.scroll.set_offset(point(px(0.), -y));
    }

    fn refresh(&mut self, data: &Value) {
        self.revision = data["project"]["revision"].clone();
        self.choices = Rc::new(if let Some(owner) = &self.relation_owner {
            related_choices(data, owner, &self.filter, self.folder.as_deref(), self.flat)
        } else { scoped(data, &self.filter, self.images_only, self.cast, self.folder.as_deref(), self.flat) });
        self.active = 0;
        self.cell = 0;
        self.scroll.set_offset(Default::default());
    }
}

fn trigger(text: &Rope, selection: Range<usize>) -> Option<(Range<usize>, String)> {
    if !selection.is_empty() || selection.start > text.len() { return None; }
    let before = text.try_slice(..selection.start).ok()?;
    let mut chars = before.char_indices_at(before.len()).reversed();
    while let Some((at, c)) = chars.next() {
        if c == '@' {
            let query = before.slice(at + 1..).to_string();
            return links::mention_boundary(chars.next().map(|(_, c)| c), &query)
                .then_some((at..selection.start, query));
        }
        if c.is_whitespace() || "【】〔〕，。！？,!?".contains(c) { break; }
    }
    None
}

pub(super) fn referenced(text: &str, id: &Value) -> bool {
    text.split("@【").skip(1).filter_map(|s| s.split_once('】')?.0.rsplit_once('#'))
        .any(|(_, key)| !key.is_empty() && label(id).starts_with(key))
}

fn matching_variant(entity: &Value, filter: &str) -> usize {
    let query = filter.trim().to_lowercase();
    if query.is_empty() { return 0; }
    let name = label(&entity["name"]).to_lowercase();
    let terms: Vec<_> = assets::variant_terms(&query).filter(|term| *term != name).collect();
    let mut best = (0, 0, 0);
    let mut selected = 0;
    for (i, look) in entities::looks(entity).enumerate() {
        let variant = entities::look_name(entity, look).to_lowercase();
        let full = format!("{name}·{variant}");
        if variant == query || full == query { return i; }
        let score = (
            terms.iter().any(|&term| term == variant || term == full) as usize,
            terms.iter().filter(|&&term| variant.contains(term)).count(),
            terms.iter().filter(|&&term| full.contains(term)).count(),
        );
        if score > best { best = score; selected = i; }
    }
    selected
}

fn variant_token(entity: &Value, index: usize) -> Option<String> {
    let look = entities::looks(entity).nth(index)?;
    Some(format!("@{}·{}", label(&entity["name"]), entities::look_name(entity, look)))
}

fn replace_trigger<M: InputModeKind>(input: &Entity<InputBaseState<M>>, range: Range<usize>, token: &str, window: &mut Window, cx: &mut App) {
    input.update(cx, |editor, cx| {
        let Some(utf16) = crate::controls::to_utf16(editor.text(), range) else { return; };
        window.focus(&editor.focus_handle(cx), cx);
        crate::controls::replace_explicit_text(editor, Some(utf16), token, window, cx);
    });
}

fn mention_field(key: &str) -> Option<bool> {
    let cast = key == RELATION || key == "image.prompt" || matches!(key, "text.editor" | "text.rich" | "text.side") || key.starts_with("node:") || key.starts_with("video:[");
    (cast || key.ends_with(":description") || key.contains(":value:")).then_some(cast)
}

fn images_only(project: &Value, key: &str) -> bool {
    key == "image.prompt" || key.strip_prefix("node:").is_some_and(|node|
        studio::find(&project["nodes"], node).is_some_and(|n| kind(n) == "image"))
}

fn drop_tokens(project: &Value, ids: &[String], pictures: bool) -> String {
    let assets = rows(&project["assets"]);
    let tokens: BTreeMap<_, _> = choices(project, "", pictures, false, None).into_iter()
        .filter_map(|item| Some((id(&assets[item.cover?]), item.token))).collect();
    let mut result = String::new();
    for key in ids {
        if let Some(token) = tokens.get(key.as_str()) { result.push_str(token); result.push(' '); }
    }
    result
}

fn pasted_asset(project: &Value, query: &str, pictures: bool) -> Option<String> {
    let asset = studio::find(&project["assets"], query)?;
    if kind(asset) == "text" || (pictures && kind(asset) != "image") { return None; }
    Some(drop_tokens(project, &[query.to_owned()], pictures))
}

#[test]
fn text_editor_mentions_offer_cast_and_all_project_assets() {
    assert_eq!(mention_field("text.editor"), Some(true));
    assert_eq!(mention_field("image.prompt"), Some(true));
    assert_eq!(mention_field("entity:value:note"), Some(false));
    let project = json!({"nodes": []});
    assert!(!images_only(&project, "text.editor"));
}

#[test]
fn dropped_assets_use_global_ids_in_drag_order() {
    let project = json!({"assets":[{"id":"12345678a","name":"海","kind":"image"},{"id":"12345678b","name":"风","kind":"audio"}]});
    let ids = ["12345678b".to_owned(), "12345678a".to_owned()];
    assert_eq!(drop_tokens(&project, &ids, false), "@【风#12345678b】 @【海#12345678a】 ");
    assert_eq!(drop_tokens(&project, &ids, true), "@【海#12345678a】 ");
    assert_eq!(pasted_asset(&project, "12345678a", true).as_deref(), Some("@【海#12345678a】 "));
    assert_eq!(pasted_asset(&project, "12345678", false), None);
    assert_eq!(pasted_asset(&project, "12345678b", true), None);
}

fn choices(project: &Value, query: &str, images_only: bool, cast: bool, folder: Option<&str>) -> Vec<Choice> {
    let assets = rows(&project["assets"]);
    let query = query.to_lowercase();
    let matches = |s: &str| s.to_lowercase().contains(&query);
    let mut items = Vec::new();
    let mut prefixes = BTreeMap::new();
    for a in assets {
        let key = id(a);
        *prefixes.entry(key.get(..8).unwrap_or(key)).or_insert(0) += 1;
    }
    for (i, asset) in assets.iter().enumerate() {
        if kind(asset) == "text" { continue; }
        if images_only && kind(asset) != "image" { continue; }
        if folder.is_some_and(|key| !assets::in_folder(asset, key)) { continue; }
        let name = asset["name"].as_str().unwrap_or_else(|| assets::file_name(asset));
        let folder = label(&asset["folder"]);
        if !matches(name) && !matches(label(&asset["path"])) && !matches(folder)
            && !rows(&asset["tags"]).iter().any(|t| matches(label(t))) { continue; }
        let key = id(asset);
        let short = key.get(..8).unwrap_or(key);
        let short = if prefixes[short] == 1 { short } else { key };
        let detail = format!("{} · {folder}  #{short}", images::media_title(kind(asset)));
        let title = links::marker_title(assets::file_name(asset));
        items.push(Choice { directory: None, entity: None, start: None, token: format!("@【{title}#{short}】"), title, detail, cover: Some(i) });
    }
    if cast { entity_choices(project, &query, folder, &mut items); }
    items
}

fn related_choices(data: &Value, owner: &str, query: &str, folder: Option<&str>, flat: bool) -> Vec<Choice> {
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

#[cfg(test)]
#[test]
fn variant_media_only_appears_inside_the_variant_or_in_flat_view() {
    let data = json!({"assetTree":[{"id":"group:entity:e","group":true},{"id":"look","parent":"group:entity:e","name":"常服"}],
        "project":{"assets":[{"id":"img","kind":"image","folderId":"look","path":"look/a.png"}]}});
    let list = |folder, flat| scoped(&data, "", false, true, Some(folder), flat);
    assert_eq!(list("group:entity:e", false).len(), 1);
    assert_eq!(list("look", false)[0].cover, Some(0));
    assert_eq!(list("group:entity:e", true)[0].cover, Some(0));
}

#[test]
fn relation_mentions_skip_self_and_media_and_resolve_variant_search_to_owner() {
    let data = json!({"project":{"assets":[{"id":"pic","kind":"image","name":"雪"}],
        "entities":[{"id":"a","name":"雪"},{"id":"b","name":"山","variants":[{"id":"v","name":"雪"}]}]}});
    let list = related_choices(&data, "a", "雪", None, false);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].entity.as_deref(), Some("b"));
}

#[test]
fn exact_entity_names_precede_description_and_path_hits() {
    let data = json!({"project":{"entities":[
        {"id":"a","name":"李","description":"程的朋友"},
        {"id":"b","name":"小程","tags":["角色"]},
        {"id":"c","name":"程","tags":["角色"]}]}});
    let names = |query: &str| scoped(&data, query, false, true, Some("entity:"), false)
        .into_iter().map(|c| c.title).collect::<Vec<_>>();
    assert_eq!(names("程"), ["程", "小程", "李"]);
    assert_eq!(names("标签:角色 程"), ["程", "小程"]);
    assert_eq!(related_choices(&data, "a", "标签:角色 程", None, false)[0].title, "程");
}

#[test]
fn entity_folder_counts_include_empty_and_nested_directories() {
    let data = json!({"assetTree":[{"id":"folder:a","parent":"entity:","name":"人物"},
        {"id":"folder:b","parent":"folder:a","name":"配角"},
        {"id":"group:entity:hero","parent":"folder:a"}]});
    for (root, count) in [("entity:", 2), ("folder:a", 0)] {
        let items = scoped(&data, "", false, true, Some(root), false);
        assert_eq!(items[0].detail, crate::tr_format!("{} 项", "{} items", count));
    }
}

#[test]
fn mention_search_recurses_before_flattening_and_keeps_the_media_filter() {
    let data = json!({"assetTree":[{"id":"entity:","parent":""},{"id":"folder:cast","parent":"entity:","name":"人物"},
        {"id":"folder:lead","parent":"folder:cast","name":"主角"}],
        "project":{"id":"p","revision":1,"entities":[
            {"id":"actor","name":"小程","folderId":"folder:lead","variants":[{"id":"v","name":"冬装"}],"tags":["演员"]},
            {"id":"other","name":"程外","folderId":"folder:other"}],
            "assets":[{"id":"a","name":"程.png","kind":"image","folderId":"folder:lead","links":["folder:cast"]},
                {"id":"b","name":"程.wav","kind":"audio","folderId":"folder:cast"}]}});
    for flat in [false, true] {
        let found = scoped(&data, "程", true, true, Some("entity:"), flat);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].entity.as_deref(), Some("actor"));
        assert_eq!(found[1].cover, Some(0));
        for query in ["演员", "冬装", "小程·冬装"] {
            assert_eq!(scoped(&data, query, true, true, Some("entity:"), flat)[0].title, "小程");
        }
    }
    assert_eq!(scoped(&data, "", true, true, Some("entity:"), false)[0].title, "人物");
    assert_eq!(scoped(&data, "程", true, true, None, false).len(), 3);
}

#[test]
fn module_shortcuts_include_their_children_and_ignore_folder_links() {
    let data = json!({"assetTree":[{"id":"entity:","group":true},{"id":"folder:s","parent":"entity:"},
        {"id":"alias","parent":"entity:","shortcut":true}],"assetDirectories":{"entity:":"assets/实体","folder:s":"assets/实体/春"},
        "project":{"entities":[{"id":"sky","name":"云","folderId":"folder:s"}]}});
    assert_eq!(folders(&data).len(),3);
    assert_eq!(assets::trail(&data, "folder:s").iter().map(|v|v.0).collect::<Vec<_>>(), ["","folder:","entity:","folder:s"]);
    assert_eq!(scoped(&data, "", false, true, Some("entity:"), false)[0].directory.as_deref(), Some("folder:s"));
    assert_eq!(scoped(&data, "", false, true, Some("entity:"), true)[0].title, "云");
    assert_eq!(scoped(&data, "", false, true, Some("folder:s"), false)[0].title, "云");
}

#[test]
fn references_search_all_folders_and_leave_caret_context_intact() {
    let p = json!({"assets":[{"id":"12345678-a","name":"风","kind":"audio","folder":"视频/雨"},
        {"id":"12345678-b","name":"风","kind":"image","folder":"画布/林","tags":["晴"]}],
        "entities":[{"id":"actor","name":"小满","variants":[{"id":"night","name":"夜"}]}]});
    let all = choices(&p, "", false, true, None);
    assert_eq!(all.len(), 3);
    assert_eq!(variant_token(&p["entities"][0], 1).unwrap(), "@小满·夜");
    let e = json!({"name":"小满","variantMode":"only","variants":[{"id":"rain","name":"雨"}]});
    assert_eq!(variant_token(&e, 0).as_deref(), Some("@小满·雨"));
    assert_eq!(variant_token(&e, 1), None);
    let looks = json!({"name":"程","variantMode":"only","variants":[{"name":"黑色常服"},{"name":"常服"}]});
    assert_eq!(matching_variant(&looks, "常服"), 1);
    assert_eq!(matching_variant(&looks, "程·常服"), 1);
    assert_eq!(matching_variant(&looks, "黑色"), 0);
    assert_eq!(matching_variant(&looks, "程 常服"), 1);
    assert_eq!(matching_variant(&looks, "类型:实体 常服"), 1);
    let mut linked = p.clone();
    linked["entities"][0]["links"] = json!(["video:a", "image"]);
    assert_eq!(choices(&linked, "", true, true, Some("image"))[0].title, "小满");
    assert_eq!(choices(&linked, "", false, true, Some("video:a"))[0].title, "小满");
    linked["assets"][0]["folderId"] = json!("video:a");
    linked["assets"][1]["links"] = json!(["video:a"]);
    assert_eq!(choices(&linked, "", false, true, Some("video:a")).len(), 3);
    assert_eq!(choices(&linked, "风", true, true, Some("video:a"))[0].token, all[1].token);
    assert!(choices(&linked, "", false, true, Some("canvas:b")).is_empty());
    assert_eq!(choices(&linked, "", false, true, None).len(), 3);
    linked["entities"][0]["tags"] = json!(["演员"]);
    assert_eq!(choices(&linked, "演员", true, true, Some("video:a"))[0].title, "小满");
    assert_eq!(choices(&linked, "夜", true, true, Some("video:a"))[0].title, "小满");
    assert!(choices(&linked, "夜", true, true, Some("canvas:b")).is_empty());
    let photos = choices(&p, "晴", true, true, None);
    assert_eq!(photos.len(), 1);
    assert!(referenced(&photos[0].token, &p["assets"][1]["id"]));
    assert!(!referenced(&photos[0].token, &p["assets"][0]["id"]));
    let trigger = |text: &str, range| trigger(&Rope::from(text), range);
    assert_eq!(trigger("🌊@风后", 8..8), Some((4..8, "风".into())));
    assert_eq!(trigger("前，@", 7..7), Some((6..7, String::new())));
    assert!(trigger("@风，雨", 10..10).is_none());
    assert!(trigger("@@风", 5..5).is_none());
    assert!(trigger("x@y", 3..3).is_none());
    assert_eq!(trigger("01@Alex", 7..7), Some((2..7, "Alex".into())));
    assert_eq!(trigger("01@程", 6..6), Some((2..6, "程".into())));
    assert!(trigger("@风", 1..4).is_none());
    assert!(trigger("@【风#abc】 ", 16..16).is_none());
}

impl CreationPanel {
    pub(crate) fn edit_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled || !self.has_project() || self.settings_composing(window, cx) { return; }
        if self.mention.as_ref().and_then(|m| m.search.as_ref()).is_some_and(|s|
            s.update(cx, |i,cx| i.marked_text_range(window,cx).is_some())) { return; }
        if let Some(field) = self.fields.get("creation-transfer") {
            field.update(cx, |s,cx| { s.focus(window,cx); s.select_all(window,cx); });
            return;
        }
        let folder = if let Some(m) = &mut self.mention {
            m.path_return.get_or_insert_with(|| {
                m.search.as_ref().map(|s| s.focus_handle(cx)).filter(|f| f.is_focused(window))
                    .unwrap_or_else(|| m.input.focus_handle(cx))
            });
            m.folder.clone()
        } else {
            if !self.fields.contains_key(PATH) { self.path_return = window.focused(cx); }
            if self.page == CreationPage::Text {
                Some(self.text.folder.clone())
            } else {
                self.form["browserFolder"].as_str().or(self.form["assetGroup"].as_str())
                    .map(str::to_owned).or_else(|| self.asset_folder())
            }
        };
        let current = folder.and_then(|id| self.data["assetDirectories"][id].as_str().map(str::to_owned))
            .unwrap_or_else(|| "assets".into());
        self.keys.path = None;
        self.keys.paths.set_offset(Default::default());
        let input = self.search_input(PATH, "assets/", window, cx);
        input.update(cx, |s,cx| {
            s.set_value(current,window,cx);
            s.focus(window,cx);
            s.select_all(window,cx);
        });
        cx.notify();
    }

    fn close_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fields.remove(PATH);
        if let Some(focus) = self.path_return.take() { focus.focus(window,cx); }
        cx.notify();
    }

    fn go_path(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.mention.is_some() {
            self.visit_mention_folder(Some(id.into()), window, cx);
            return;
        }
        self.close_path(window,cx);
        match self.page {
            CreationPage::Entities if self.editing_entity() => {
                self.form["browserFolder"] = json!(id);
                if !self.form["media"].is_string() { self.form["media"] = json!("ref:image"); }
                self.fields.remove("entity-media-search");
            }
            CreationPage::Nodes => self.form["browserFolder"] = json!(id),
            CreationPage::Images => {
                self.form["moduleFolders"] = Value::Null;
                self.visit_asset_folder(id);
            }
            CreationPage::Video => self.visit_asset_folder(id),
            CreationPage::Text => {
                if id == "group:text" || self.text_folder_in(id) { self.text_visit_folder(id); }
            }
            _ => {
                if self.route() != CreationPage::Assets { self.switch_page(CreationPage::Assets, "", None); }
                self.visit_asset_folder(id);
            }
        }
    }

    fn path_options(&self, path: &str) -> Vec<(String, String)> {
        let query = path.to_lowercase();
        let branch = (self.page == CreationPage::Text && self.mention.is_none()).then(|| assets::folder_branch(&self.data, "group:text"));
        folders(&self.data).into_iter().filter(|(id, title)| {
            branch.as_ref().is_none_or(|b| id != "group:text" && (id == "text" || b.contains(id.as_str())))
                && title.to_lowercase().contains(&query)
        }).collect()
    }

    // GPUI resolves the input's Tab action before raw key capture.
    fn path_tab(&mut self, _: &gpui_base::input::IndentInline, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_composing(window, cx) { self.complete_path(window, cx); }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn complete_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.fields[PATH].clone();
        let raw = field.read(cx).value().to_string();
        let path = normalized(&raw);
        let options = self.path_options(&path);
        let selected = options.iter().find(|(id, _)| Some(id) == self.keys.path.as_ref());
        let prefix = path.to_lowercase();
        let mut matches = options.iter().filter(|(_, title)| {
            let title = title.to_lowercase();
            title.starts_with(&prefix) && (title != prefix || !raw.ends_with(['/', '\\']))
        });
        let Some((_, title)) = selected.or_else(|| matches.next()).or_else(|| options.first()) else { return };
        let mut completion = format!("{title}/");
        if selected.is_none() {
            let mut common = completion.as_str();
            for (_, other) in matches {
                let len = common.chars().zip(other.chars()).take_while(|(a,b)| a == b)
                    .map(|(c,_)| c.len_utf8()).sum::<usize>();
                common = &common[..len];
            }
            if common.len() > raw.len() { completion.truncate(common.len()); }
        }
        self.keys.path = None;
        self.keys.paths.set_offset(Default::default());
        field.update(cx, |s, cx| s.set_value(completion, window, cx));
        cx.notify();
    }

    fn path_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if key.modifiers.modified() || !matches!(key.key.as_str(), "up" | "down" | "enter" | "tab" | "pageup" | "pagedown") { return false; }
        if key.key == "tab" { self.complete_path(window, cx); return true; }
        let field = self.fields[PATH].clone();
        let path = normalized(&field.read(cx).value());
        let options = self.path_options(&path);
        let active = options.iter().position(|(id, _)| Some(id) == self.keys.path.as_ref())
            .or_else(|| options.iter().position(|(_, title)| title == &path));
        match key.key.as_str() {
            "enter" => if let Some((id, _)) = options.get(active.unwrap_or(0)) { self.go_path(id, window, cx); },
            other if !options.is_empty() => {
                let page = ((self.keys.paths.bounds().size.height / px(40.)).floor() as usize).max(1);
                let i = active.and_then(|i| keyboard::destination(other, i, options.len(), 1, page))
                    .unwrap_or(if matches!(other, "up" | "pageup") { options.len()-1 } else { 0 });
                self.keys.path = Some(options[i].0.clone());
                self.keys.paths.scroll_to_item(i);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn path_popup(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.mention.is_some() || !self.enabled { return None; }
        let input = self.fields.get(PATH)?;
        if !input.focus_handle(cx).is_focused(window) { return None; }
        let area = window.viewport_size();
        let w = (area.width - px(32.)).min(px(820.)).max(px(1.));
        let h = (area.height * 0.42).min(px(360.));
        let (shell, layer) = studio::floating("creation-path", self.palette, window, cx);
        let path = normalized(&input.read(cx).value());
        let mut list = div().id("creation-path-list").w_full().max_h(h).flex().flex_col().gap_1().smooth_y(window,cx,Some(&self.keys.paths));
        for (key,title) in self.path_options(&path) {
            let active = self.keys.path.as_ref().map_or(title == path, |id| id == &key);
            let button = self.floating_action(format!("path:{key}"), title, true, &layer, window,cx);
            list = list.child(style::Projected(button.0.focusable(false)).flex_none().w_full().truncate().when(active, |b| b.underline().text_color(rgb(self.palette.selection_ink())))
                .on_click(cx.listener(move |this,_,window,cx| this.go_path(&key,window,cx))));
        }
        let panel = shell.w(w).child(style::input(input, self.palette,cx).capture_action(cx.listener(Self::path_tab))).child(list)
            .capture_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                if this.settings_composing(window,cx) { return; }
                match event.keystroke.key.as_str() {
                    "escape" => this.close_path(window,cx),
                    _ if this.path_key(&event.keystroke, window, cx) => (),
                    _ => return,
                }
                window.prevent_default(); cx.stop_propagation();
            }))
            .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, window,cx| this.close_path(window,cx)));
        Some(motion::popup(panel, point((area.width-w)/2.,area.height*0.15),self.palette,window,cx))
    }

    fn mention_owner(&self, key: &str) -> Option<gpui::EntityId> {
        match key {
            "text.editor" => self.text.editor.as_ref().map(Entity::entity_id),
            "text.rich" => self.active_rich_editor().map(|(_, editor)| editor.entity_id()),
            "text.side" => self.text.side.as_ref().map(Entity::entity_id),
            _ => self.bodies.get(key).map(Entity::entity_id),
        }
    }

    pub(super) fn mention_drop<M: InputModeKind>(&self, body: Div, key: &str, input: Entity<InputBaseState<M>>, cx: &Context<Self>) -> Div {
        if key == RELATION || mention_field(key).is_none() { return body; }
        let key = key.to_owned();
        self.receive_assets(body, cx, move |this, ids, _, window, cx| {
            if this.mention_owner(&key) != Some(input.entity_id()) { return; }
            let project = &this.data["project"];
            let tokens = drop_tokens(project, ids, images_only(project, &key));
            if tokens.is_empty() { return; }
            this.mention = None;
            if input.marked(window, cx) { return; }
            let editor = input.read(cx);
            let selection = editor.selected_range();
            let range = trigger(editor.text(), selection.clone()).map_or(selection, |(range, _)| range);
            replace_trigger(&input, range, &tokens, window, cx);
        })
    }

    pub(super) fn watch_mentions<M: InputModeKind>(key: &str, input: &Entity<InputBaseState<M>>, window: &Window, cx: &mut Context<Self>) {
        let Some(cast) = mention_field(key) else { return };
        let host = window.window_handle();
        let key = key.to_owned();
        cx.subscribe_in(input, window, move |this, input, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) || this.mention_owner(&key) != Some(input.entity_id()) { return; }
            let editor = input.read(cx);
            let current = trigger(editor.text(), editor.selected_range());
            let previous = this.mention.take();
            if let Some((range, query)) = current {
                let project = &this.data["project"];
                let images_only = images_only(project, &key);
                // A pasted full project ID is an explicit reference, even outside the picker directory.
                let same = previous.as_ref().filter(|m| m.input.id() == input.entity_id() && m.range.start == range.start);
                if key != RELATION && same.is_some_and(|m| m.query.is_empty())
                    && !query.is_empty() && input.focus_handle(cx).is_focused(window)
                    && let Some(token) = pasted_asset(project, &query, images_only)
                    && !input.marked(window, cx) {
                    replace_trigger(input, range, &token, window, cx);
                    cx.notify();
                    return;
                }
                let folder = same
                    .map_or_else(|| if key == RELATION || !cast { None } else if this.page == CreationPage::Video { Some(this.video.asset_folder()) }
                        else if this.page == CreationPage::Text { None } else { this.asset_folder() }, |m| m.folder.clone());
                let flat = same.is_some_and(|m| m.flat);
                let relation_owner = (key == RELATION).then(|| id(&this.form["entity"]).to_owned());
                let owner = cx.weak_entity();
                let keys = cx.intercept_keystrokes(move |event, window, cx| {
                    if window.window_handle() == host {
                        let _ = owner.update(cx, |view, cx| view.mention_key(&event.keystroke, window, cx));
                    }
                });
                this.mention = Some(Picker { _keys: keys, key: key.clone(), input: Box::new(input.clone()), range, filter: query.clone(), search: None, query, folder, flat, revision: project["revision"].clone(), path_return: None, cell: 0,
                    relation_owner, images_only, cast, choices: Rc::default(), columns: 1, active: 0, scroll: Default::default() });
                this.mention.as_mut().unwrap().refresh(&this.data);
            }
            if previous.is_some() || this.mention.is_some() { cx.notify(); }
        }).detach();
    }

    #[cfg(test)]
    pub(super) fn focus_mention_search(&self, window: &mut Window, cx: &mut App) -> gpui::FocusHandle {
        let focus = self.mention.as_ref().unwrap().search.as_ref().unwrap().focus_handle(cx);
        focus.focus(window, cx);
        focus
    }

    fn close_mention_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fields.remove(PATH);
        if let Some(focus) = self.mention.as_mut().and_then(|m| m.path_return.take()) {
            focus.focus(window, cx);
            cx.notify();
        }
    }

    fn visit_mention_folder(&mut self, folder: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_mention_path(window, cx);
        let Some(m) = self.mention.as_mut() else { return };
        m.folder = folder;
        m.flat = false;
        m.refresh(&self.data);
        cx.notify();
    }

    pub(super) fn insert_variant(&mut self, id: &Value, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entity) = studio::find(&self.data["project"]["entities"], label(id))
            && let Some(token) = variant_token(entity, index) { self.insert_token(token, window, cx); }
    }

    fn insert_mention(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.mention.as_mut() else { return };
        let Some(item) = m.choices.get(index).cloned() else { return };
        if let Some(folder) = item.directory {
            self.visit_mention_folder(Some(folder), window, cx);
            return;
        }
        if let Some(id) = &item.entity {
            let Some(entity) = studio::find(&self.data["project"]["entities"], id) else { return };
            if m.key == RELATION {
                self.insert_token(id.clone(), window, cx);
                return;
            }
            if entities::looks(entity).next().is_none() {
                self.insert_token(format!("@{}", label(&entity["name"])), window, cx);
                return;
            }
            if let Some(start) = item.start {
                let cell = m.cell;
                self.insert_variant(&json!(id), start + cell, window, cx);
                return;
            }
            let open = m.choices.iter().any(|c| c.start.is_some() && c.entity == item.entity);
            let list = Rc::make_mut(&mut m.choices);
            list.retain(|c| c.start.is_none());
            let at = list.iter().position(|c| c.entity == item.entity).unwrap();
            m.active = at;
            m.cell = 0;
            if !open {
                let count = entities::looks(entity).count();
                list.splice(at+1..at+1, (0..count).step_by(4).map(|start| Choice { start: Some(start), ..item.clone() }));
                let selected = matching_variant(entity, &m.filter);
                m.active += 1 + selected / 4;
                m.cell = selected % 4;
                m.reveal_active(window);
            }
            cx.notify();
            return;
        }
        self.insert_token(item.token, window, cx);
    }

    fn insert_token(&mut self, token: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.mention.take() else { return };
        self.fields.remove(PATH);
        cx.notify();
        if self.mention_owner(&picker.key) != Some(picker.input.id()) { return; }
        if picker.input.insert(&picker, &token, window, cx) && picker.key == RELATION {
            self.add_relation(&token, window, cx);
        }
    }

    pub(super) fn open_relation_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.bodies.get(RELATION) else { return };
        let len = input.read(cx).text().len();
        replace_trigger(input, 0..len, "@", window, cx);
    }

    fn mention_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.mention.as_mut() else { return };
        if m.path_return.is_some() && let Some(input) = self.fields.get(PATH) && input.focus_handle(cx).is_focused(window) {
            if input.update(cx, |i,cx| i.marked_text_range(window,cx).is_some()) { return; }
            match key.key.as_str() {
                "escape" => self.close_mention_path(window, cx),
                _ if self.path_key(key, window, cx) => (),
                _ => return,
            }
            window.prevent_default(); cx.stop_propagation(); cx.notify(); return;
        }
        if key.modifiers.modified() || key.modifiers.shift { return; }
        if let Some(search) = m.search.as_ref().filter(|s| s.focus_handle(cx).is_focused(window)) {
            if search.update(cx, |i,cx| i.marked_text_range(window,cx).is_some()) { return; }
            match key.key.as_str() {
                "escape" => m.input.focus_handle(cx).focus(window, cx),
                "enter" | "tab" | "up" | "down" => (),
                _ => return,
            }
        } else if !m.input.focus_handle(cx).is_focused(window) || m.input.marked(window, cx) { return; }
        if m.input.selection(cx) != (m.range.end..m.range.end) {
            self.mention = None;
            cx.notify();
            return;
        }
        let key = key.key.as_str();
        let stride = m.columns as isize;
        match key {
            "escape" if m.path_return.is_some() => self.close_mention_path(window, cx),
            "escape" => self.mention = None,
            "enter" | "tab" if !m.choices.is_empty() => { let index = m.active; self.insert_mention(index, window, cx); }
            "left" | "right" | "up" | "down" if !m.choices.is_empty() => {
                let step = match key { "left" => -1, "right" => 1, "up" => -stride, _ => stride };
                let item = &m.choices[m.active];
                let next = match key { "left" if m.cell % 2 == 1 => Some(m.cell-1), "right" if m.cell % 2 == 0 => Some(m.cell+1),
                    "up" if m.cell > 1 => Some(m.cell-2), "down" if m.cell < 2 => Some(m.cell+2), _ => None };
                if let (Some(start), Some(cell), Some(id)) = (item.start, next, &item.entity)
                    && studio::find(&self.data["project"]["entities"], id).is_some_and(|e| entities::looks(e).count() > start + cell) {
                    m.cell = cell;
                } else {
                    let last = m.choices.len() - 1;
                    let next = match key {
                        "up" if m.active < m.columns => m.active,
                        "down" if m.active / m.columns == last / m.columns => m.active,
                        _ => m.active.saturating_add_signed(step).min(last),
                    };
                    if next != m.active {
                        m.active = next;
                        m.cell = 0;
                    }
                }
                m.reveal_active(window);
            }
            _ => return,
        }
        window.prevent_default(); cx.stop_propagation(); cx.notify();
    }

    pub(super) fn mention_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.mention.as_ref()?;
        if !self.enabled || self.mention_owner(&m.key) != Some(m.input.id()) || !(m.input.focus_handle(cx).is_focused(window)
            || m.search.as_ref().is_some_and(|i| i.focus_handle(cx).is_focused(window))
            || m.path_return.is_some() && self.fields.get(PATH).is_some_and(|i| i.focus_handle(cx).is_focused(window))) {
            self.mention = None;
            return None;
        }
        let m = self.mention.as_mut()?;
        if m.revision != self.data["project"]["revision"] { m.refresh(&self.data); }
        let flat = m.flat;
        let search = m.search.get_or_insert_with(|| {
            let field = cx.new(|cx| InputState::new(window, cx).default_value(m.query.clone())
                .placeholder(crate::i18n::tr("搜索素材、实体、变体和标签")));
            cx.subscribe(&field, |this, field, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) { return; }
                let Some(m) = this.mention.as_mut().filter(|m| m.search.as_ref() == Some(&field)) else { return };
                m.filter = field.read(cx).value().trim().to_owned();
                m.refresh(&this.data);
                cx.notify();
            }).detach();
            field
        }).clone();
        let viewport = window.viewport_size();
        let width = (viewport.width.as_f32() - 32.).clamp(1., 960.);
        let cols = (((width - 32. + GAP) / 222.) as usize).clamp(1, 4);
        m.columns = cols;
        let active = m.active;
        let cell = m.cell;
        let items = m.choices.clone();
        let expanded = items.iter().find(|c| c.start.is_some()).and_then(|c| c.entity.as_deref());
        let fold = motion::Variants::sample("mention-variants", expanded, self.palette, window, cx);
        // Retain only the closing slots. Keyboard selection and clicks use the live list.
        let closing = fold.id.as_deref().filter(|_| !fold.open).and_then(|id| {
            let at = items.iter().position(|c| c.entity.as_deref() == Some(id))? + 1;
            let entity = studio::find(&self.data["project"]["entities"], id)?;
            Some(at..at + entities::looks(entity).count().div_ceil(4))
        }).unwrap_or(0..0);
        let count = items.len() + closing.len();
        let folder = m.folder.clone();
        let paths_open = m.path_return.is_some();
        let paths_height = if paths_open { (viewport.height.as_f32() * 0.25).clamp(44., 152.) } else { 0. };
        let extra = 66. + if paths_open { paths_height + 64. } else { 0. };
        let height = (viewport.height.as_f32() - 166. - extra).clamp(1., (HEIGHT + GAP) * count.div_ceil(cols).clamp(1, 3) as f32 - GAP);
        let p = self.palette;
        let (shell, layer) = studio::floating("creation-mentions", p, window, cx);
        let heading = if m.key == RELATION { crate::i18n::tr("关联实体") } else if m.cast {
            crate::i18n::tr("引用实体或素材")
        } else { crate::i18n::tr("引用素材") };
        let title = format!("{heading} · {count}");
        let header = div().w_full().flex().items_center().gap_2()
            .child(studio::heading(&title).min_w_0().truncate())
            .child(style::input(&search, p, cx).min_w_0().flex_1()
                .on_mouse_down(gpui::MouseButton::Left, |_,_,cx| cx.stop_propagation()));
        let mut grid = div().id("mention-grid").w_full().h(px(height)).flex().flex_col().smooth_y(window, cx, Some(&m.scroll));
        if items.is_empty() { grid = grid.child(studio::caption(crate::i18n::tr("没有匹配项"), p)); }
        else {
            let owner = cx.weak_entity();
            let layer = layer.clone();
            grid = grid.child(RowBand::new(count.div_ceil(cols), HEIGHT, GAP, move |range, grid, window, cx| {
                owner.update(cx, |view, cx| {
                    let width = (grid.bounds(0).size.width.as_f32() - GAP * (cols - 1) as f32) / cols as f32;
                    range.map(|row| {
                        let mut line = div().size_full().flex().gap(px(GAP));
                        for i in row * cols..((row + 1) * cols).min(count) {
                            if closing.contains(&i) {
                                let id = fold.id.as_deref().unwrap();
                                if let Some(e) = studio::find(&view.data["project"]["entities"], id) {
                                    line = line.child(view.variant_tile(e, (i - closing.start) * 4, width, HEIGHT,
                                        Some((&layer, usize::MAX)), None, &fold, window, cx));
                                }
                                continue;
                            }
                            let i = if i >= closing.end { i - closing.len() } else { i };
                            let item = &items[i];
                            if let (Some(start), Some(id)) = (item.start, &item.entity)
                                && let Some(e) = studio::find(&view.data["project"]["entities"], id) {
                                let selected = if active == i { start + cell } else { usize::MAX };
                                line = line.child(view.variant_tile(e, start, width, HEIGHT, Some((&layer, selected)), None, &fold, window, cx));
                                continue;
                            }
                            let asset = item.cover.and_then(|n| rows(&view.data["project"]["assets"]).get(n));
                            let mut media = studio::media_well().h(px(122.));
                            if let Some(key) = &item.directory {
                                media = media.bg(gpui::transparent_black())
                                    .child(view.library_folder_icon(key, (width - 22.).clamp(1., 112.), window, cx));
                            } else if let Some(a) = asset {
                                media = if !label(&a["thumbnail"]).is_empty() { media.child(view.thumb(label(&a["thumbnail"]), (width - 22.).max(1.), 120.)) }
                                    else if !rows(&a["waveform"]).is_empty() { media.child(assets::waveform(rows(&a["waveform"]), p.colors().text, 66.)) }
                                    else { media.child(images::media_title(kind(a)).to_owned()) };
                            } else { media = media.child("@"); }
                            let key = ElementId::from(format!("mention-{i}"));
                            let button = style::selection_card(Button::new(key.clone()).focusable(false).cursor_pointer()
                                .accessibility_label(item.title.clone()), active == i, p).w(px(width)).h_full().p_2().text_left();
                            let (button, lift) = style::feedback(button, key, view.wire.scope().epoch, true, p, window, cx);
                            let source = items.clone();
                            let button = if let Some(entity) = &item.entity {
                                let directory = format!("group:entity:{entity}");
                                button.on_mouse_down(gpui::MouseButton::Middle, cx.listener(move |this, _, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.visit_mention_folder(Some(directory.clone()), window, cx);
                                }))
                            } else { button };
                            let button = style::Projected(button.relative().children(layer.as_ref().map(|g| g(15., lift))))
                                .child(media).child(div().w_full().truncate().text_size(type_px(18.)).when(i == active, |d| d.underline())
                                    .text_color(style::hover_ink(p, if i == active { p.selection_ink() } else { p.colors().text }, lift)).child(item.title.clone()))
                                .child(studio::caption(&item.detail, p).w_full().truncate())
                                .on_click(cx.listener(move |this, event, window, cx| {
                                    if primary_activation(event) && this.mention.as_ref().is_some_and(|m| Rc::ptr_eq(&m.choices, &source)) {
                                        this.insert_mention(i, window, cx);
                                    }
                                }));
                            line = line.child(button.with_images());
                        }
                        line.into_any_element()
                    }).collect()
                }).unwrap_or_default()
            }));
        }
        let search = paths_open.then(|| self.search_input(PATH, "assets/", window, cx));
        let query = search.as_ref().map(|i| normalized(&i.read(cx).value()).to_lowercase()).unwrap_or_default();
        let path_button = |key: ElementId, title: String, window: &mut Window, cx: &mut App| {
            let button = self.floating_action(key, title, true, &layer, window, cx);
            style::Projected(button.0.focusable(false)).min_w_0().max_w_full().truncate()
        };
        let mut crumbs = div().id("mention-crumbs").min_w_0().flex_1().flex().items_center().gap_1();
        for (index, (id, title)) in assets::trail(&self.data, folder.as_deref().unwrap_or("")).into_iter().enumerate() {
            if index > 0 { crumbs = crumbs.child("›"); }
            let target = (!id.is_empty()).then(|| id.to_owned());
            crumbs = crumbs.child(path_button(format!("mention-crumb:{id}").into(), title.into(), window, cx)
                .flex_none().max_w(px(260.)).selected(folder == target)
                .on_click(cx.listener(move |this, _, window, cx| this.visit_mention_folder(target.clone(), window, cx))));
        }
        let edit = path_button("mention-folder".into(), crate::i18n::tr("编辑路径").into(), window, cx)
            .flex_none().aria_expanded(paths_open)
            .on_click(cx.listener(|this, _, window, cx| {
                if this.mention.as_ref().is_some_and(|m| m.path_return.is_some()) {
                    this.close_mention_path(window, cx);
                } else { this.edit_path(window, cx); }
            }));
        let toggle = path_button("mention-flat".into(), crate::i18n::tr("全部").into(), window, cx)
            .flex_none().selected(flat).on_click(cx.listener(|this, _, _, cx| {
                if let Some(m) = this.mention.as_mut() {
                    m.flat = !m.flat;
                    m.refresh(&this.data);
                    cx.notify();
                }
            }));
        let path = div().w_full().flex().items_center().gap_2().child(crumbs.smooth_x(window,cx,None))
            .when(folder.is_some(), |d| d.child(toggle)).child(edit);
        let mut panel = shell.w(px(width)).child(header).child(path);
        let mut shortcuts = div().id("mention-shortcuts").min_w_0().flex_1().flex().gap_2();
        let mut seen = std::collections::BTreeSet::new();
        for key in rows(&self.data["folderFavorites"]).iter().map(label).chain(assets::MODULE_ROOTS) {
            if !seen.insert(key) { continue; }
            let Some(node) = studio::find(&self.data["assetTree"], key) else { continue };
            let target = key.to_owned();
            let name = label(&node["name"]);
            let name = if assets::MODULE_ROOTS.contains(&key) { name.to_owned() } else { format!("★ {name}") };
            shortcuts = shortcuts.child(path_button(format!("mention-shortcut:{key}").into(), name, window, cx).flex_none()
                .on_click(cx.listener(move |this, _, window, cx| this.visit_mention_folder(Some(target.clone()), window, cx))));
        }
        panel = panel.child(div().w_full().flex().items_center().gap_3()
            .child(studio::caption(crate::i18n::tr("收藏"),p).flex_none()).child(shortcuts.smooth_x(window,cx,None)));
        if let Some(search) = search {
            panel = panel.child(style::input(&search, p, cx).capture_action(cx.listener(Self::path_tab)).on_mouse_down(gpui::MouseButton::Left, |_,_,cx| cx.stop_propagation()));
            let mut options = div().id("mention-folders").w_full().h(px(paths_height)).flex().flex_col().gap_1()
                .smooth_y(window, cx, Some(&self.keys.paths));
            for (id, title) in self.path_options(&query) {
                let highlight = self.keys.path.as_ref() == Some(&id);
                let target = id.clone();
                let active = folder.as_deref() == Some(id.as_str());
                let title = if active { format!("✓ {title}") } else { title };
                options = options.child(path_button(format!("mention-path:{id}").into(), title, window, cx)
                    .flex_none().when(highlight, |b| b.underline().text_color(rgb(p.selection_ink())))
                    .on_click(cx.listener(move |this, _, window, cx| this.visit_mention_folder(Some(target.clone()), window, cx))));
            }
            panel = panel.child(options);
        }
        let grid = self.folder_motion("mention-navigation", folder.as_deref().unwrap_or(""), format!("{flat}:{paths_open}"), grid, window, cx);
        let panel = panel.child(grid)
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.prevent_default())
            .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| { this.mention = None; cx.notify(); }));
        Some(motion::popup(panel, point((viewport.width - px(width)) / 2., ((viewport.height - px(height + 122. + extra)) / 2.).max(px(0.))), p, window, cx))
    }
}
