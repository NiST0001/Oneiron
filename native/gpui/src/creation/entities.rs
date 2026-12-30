use super::*;
mod relations;
pub(super) use relations::connections;
use gpui_base::input::InputEvent;
#[derive(Clone)]
struct EntityDrag { project: Value, revision: Value, id: Value, name: String }
impl Render for EntityDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().text_color(rgb(0xffffff)).text_size(type_px(17.)).child(self.name.clone())
    }
}
use crate::controls::primary_activation;
use oneiron_native_dev::{draft_persistence::new_local_id, row_band::RowBand};

const FIELD_KINDS: [(&str, &str); 8] = [
    ("text", "文字"), ("longText", "长文本"), ("number", "数字"), ("choice", "枚举"),
    ("color", "颜色"), ("image", "图片"), ("video", "视频"), ("audio", "音频"),
];

fn kind_name(kind: &str) -> &str {
    FIELD_KINDS.iter().find(|(key, _)| *key == kind).map_or(kind, |(_, title)| crate::i18n::tr(title))
}

fn entity_type<'a>(project: &'a Value, id: &Value) -> Option<&'a Value> {
    rows(&project["types"]).iter().find(|t| &t["id"] == id)
}

fn legacy_media(base: &Value, look: &Value, kind: &str) -> Option<String> {
    let name = match kind { "image" => "三视图", "audio" => "声音样本", _ => return None };
    if rows(&look["excludedFields"]).iter().any(|v| v == name) { return None; }
    if base["typeId"] != "character" && !rows(&base["customFields"]).iter()
        .any(|f| f["name"] == name && f["kind"] == kind) { return None; }
    let values = if base["variantMode"].is_string() { &look["values"] } else { &base["values"] };
    look["values"].get(name).unwrap_or(&values[name]).as_str()
        .filter(|s| !s.is_empty()).map(str::to_owned)
}

pub(super) fn matches_look(look: &Value, query: &str) -> bool {
    ["name", "description", "voice"].iter().any(|key| label(&look[*key]).to_lowercase().contains(query))
        || look["values"].as_object().is_some_and(|values| values.values().any(|v| {
            if v.is_number() { v.to_string().contains(query) } else { label(v).to_lowercase().contains(query) }
        }))
}

pub(super) fn effective_text<'a>(entity: &'a Value, variant: Option<&'a Value>, key: &str) -> &'a str {
    if entity["variantMode"].is_string() { return label(&variant.unwrap_or(entity)[key]); }
    variant.and_then(|v| v[key].as_str()).unwrap_or_else(|| label(&entity[key]))
}

pub(super) fn display_look(entity: &Value) -> &Value {
    rows(&entity["variants"]).iter().find(|v| v["id"] == entity["displayVariantId"]).or_else(|| looks(entity).next()).unwrap_or(entity)
}

pub(super) fn featured_image<'a>(assets: &'a Value, base: &Value, look: &Value) -> Option<&'a Value> {
    let entity = base;
    let base = if base["variantMode"].is_string() { look } else { base };
    let cover = look.get("coverId").unwrap_or(&base["coverId"]);
    let refs = rows(look.get("assetIds").unwrap_or(&base["assetIds"]));
    let preferred = (look.get("coverId").is_none() && look.get("assetIds").is_some())
        .then(|| refs.iter().find_map(|id| studio::find(assets, id.as_str()?).filter(|a| a["kind"] == "image"))).flatten();
    preferred.or_else(|| std::iter::once(cover).chain(refs).find_map(|id| {
        studio::find(assets, id.as_str()?).filter(|a| a["kind"] == "image")
    })).or_else(|| studio::find(assets, &legacy_media(entity, look, "image")?))
}

pub(super) fn looks(entity: &Value) -> impl Iterator<Item=&Value> {
    (entity["variantMode"] != "only").then_some(entity).into_iter().chain(rows(&entity["variants"]))
}

pub(super) fn look_name<'a>(entity: &Value, look: &'a Value) -> &'a str {
    if !std::ptr::eq(entity, look) { return label(&look["name"]); }
    if rows(&entity["variants"]).is_empty() { return label(&look["name"]); }
    look["baseName"].as_str().unwrap_or("变体 1")
}

// Freeze the effective legacy values before either sibling can be changed.
fn independent(entity: &mut Value) {
    if entity["variantMode"].is_string() { return; }
    let original = entity.clone();
    entity["variantMode"] = json!("independent");
    if entity["baseName"].is_null() { entity["baseName"] = json!("变体 1"); }
    if let Some(variants) = entity["variants"].as_array_mut() {
        for v in variants {
            for key in ["assetIds", "description", "voice", "coverId"] {
                if v[key].is_null() && !original[key].is_null() {
                    if key == "coverId" && !rows(&v["assetIds"]).contains(&original[key]) { continue; }
                    v[key] = original[key].clone();
                }
            }
            if let Some(values) = original["values"].as_object() {
                for (key, value) in values {
                    if v["values"][key].is_null() && !rows(&v["excludedFields"]).iter().any(|f| f.as_str() == Some(key.as_str())) {
                        v["values"][key] = value.clone();
                    }
                }
            }
        }
    }
}

fn current_look(form: &mut Value) -> &mut Value {
    let index = form["variant"].as_u64().map(|v| v as usize)
        .filter(|&index| form["entity"]["variants"].get(index).is_some());
    match index {
        Some(index) => &mut form["entity"]["variants"][index],
        None => &mut form["entity"],
    }
}

fn remove_key(object: &mut Value, key: &str) {
    if let Some(map) = object.as_object_mut() { map.remove(key); }
}

// Variants inherit references and cover independently. Fork the list only on the first edit.
fn edit_reference(form: &mut Value, id: &Value, add: bool) {
    let variant = form["variant"].is_number();
    let inherited = current_look(form)["assetIds"].is_null().then(|| form["entity"]["assetIds"].clone());
    let base_cover = form["entity"]["coverId"] == *id;
    let look = current_look(form);
    if let Some(ids) = inherited { look["assetIds"] = ids; }
    let refs = look["assetIds"].as_array_mut().unwrap();
    if add {
        if !refs.contains(id) { refs.push(id.clone()); }
        return;
    }
    refs.retain(|v| v != id);
    if look["coverId"] == *id || (base_cover && look["coverId"].is_null()) {
        if variant { look["coverId"] = json!(""); } else { remove_key(look, "coverId"); }
    }
}

impl CreationPanel {
    pub(super) fn look_summary(&self, entity: &Value, variant: Option<&Value>, title: &str, cx: &Context<Self>) -> Div {
        let text = |key| effective_text(entity, variant, key);
        let mut info = div().flex_1().min_w(px(160.)).flex().flex_col().gap_1().child(title.to_owned());
        let description = text("description");
        info = info.child(crate::tr_format!("描述：{}", "Description: {}", if description.is_empty() { crate::i18n::tr("未设置") } else { description }));
        let assets = &self.data["project"]["assets"];
        let refs = if entity["variantMode"].is_string() { &variant.unwrap_or(entity)["assetIds"] }
            else { variant.and_then(|v| v.get("assetIds")).unwrap_or(&entity["assetIds"]) };
        for id in rows(refs) {
            if let Some(audio) = studio::find(assets, label(id)).filter(|a| a["kind"] == "audio") {
                info = info.child(crate::tr_format!("参考音频：{}", "Reference audio: {}", label(&audio["name"])));
            }
        }
        if !text("voice").is_empty() { info = info.child(crate::tr_format!("原配音设置：{}", "Original voice settings: {}", text("voice"))); }
        let mut row = style::actions();
        let cover = text("coverId");
        let image = if cover.is_empty() { crate::i18n::tr("未设置").to_owned() }
        else if let Some(asset) = rows(&self.data["project"]["assets"]).iter().find(|a| a["id"] == cover) {
            row = row.child(self.thumb(label(&asset["thumbnail"]), 108., 92.));
            format!("{} · {}", label(&asset["name"]), label(&asset["path"]))
        } else { crate::tr_format!("素材缺失 · {cover}", "Missing asset · {cover}") };
        let link = links::look_link(&self.data["project"], entity, variant);
        div().child(self.linked(row.id(format!("summary-{title}")).child(info.child(creation_hint(&crate::tr_format!("主参考图：{image}", "Primary reference: {image}"), self.palette))), link, cx))
    }

    // A refresh may discover files while the native name/description editors
    // are active. Merge only additions, keeping the user's unsaved removals.
    pub(super) fn merge_entity_copies(&mut self, project: &Value) {
        let draft = &mut self.form["entity"];
        let Some(id) = draft["id"].as_str() else { return };
        let Some(old) = studio::find(&self.data["project"]["entities"], id) else { return };
        let Some(new) = studio::find(&project["entities"], id) else { return };
        let merge = |look: &mut Value, before: &Value, after: &Value| {
            let added = rows(&after["assetIds"]).iter().filter(|id| !rows(&before["assetIds"]).contains(id));
            if !look["assetIds"].is_array() {
                if after["assetIds"].is_array() { look["assetIds"] = after["assetIds"].clone(); }
            } else {
                for id in added { if !rows(&look["assetIds"]).contains(id) { images::toggle(&mut look["assetIds"], id); } }
            }
        };
        merge(draft, old, new);
        if let Some(variants) = draft["variants"].as_array_mut() {
            for variant in variants {
                let key = studio::id(variant);
                if let (Some(a), Some(b)) = (studio::find(&old["variants"], key), studio::find(&new["variants"], key)) {
                    merge(variant, a, b);
                }
            }
        }
    }

    pub(super) fn new_entity(&mut self) {
        self.browse_entity("");
        let tags = rows(&self.form["assetTag"]);
        self.form["entity"] = json!({"folderId":self.form["assetFolder"],"tags":tags,
            "variantMode":"only","description":"","values":{},"assetIds":[],"variants":[]});
    }

    pub(super) fn entities_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.entity_directory(label(&self.form["assetFolder"])) {
            self.form["assetFolder"] = json!("entity:");
        }
        if self.form["entity"].is_null() && !self.selected.is_empty()
            && let Some(entity) = rows(&self.data["project"]["entities"]).iter().find(|e| label(&e["id"]) == self.selected)
        {
            self.form["assetFolder"] = json!(entity["folderId"].as_str().unwrap_or("entity:"));
            self.form["entity"] = entity.clone();
            independent(&mut self.form["entity"]);
            self.form["variant"] = if entity["variantMode"] == "only" && !rows(&entity["variants"]).is_empty() { json!(0) } else { Value::Null };
        }
        if self.form["entity"].is_object() { return self.entity_editor(window, cx); }

        self.assets_page(window, cx)
    }

    pub(super) fn entity_directory(&self, id: &str) -> bool {
        assets::entity_directory(&self.data["assetTree"], id)
    }

    pub(super) fn entity_drop<E: InteractiveElement>(&self, element: E, parent: String, cx: &Context<Self>) -> E {
        element.on_drop(cx.listener(move |this, drag: &EntityDrag, _, cx| {
            let project = &this.data["project"];
            if this.ready() && project["id"] == drag.project && project["revision"] == drag.revision
                && this.form["assetFolder"] != parent {
                this.send("folders.edit", json!({"action":"entityMove","id":drag.id,"parent":parent}), cx);
            }
            cx.stop_propagation();
        })).drag_over::<EntityDrag>(|s, _, _, _| s.underline())
    }

    pub(super) fn browse_entity(&mut self, id: &str) {
        let flat_search = self.fields.remove("asset-search");
        let folder = self.form["assetFolder"].take();
        let tag = self.form["assetTag"].take();
        let back = if self.recursive_results() {
            json!({"folder":folder,"group":self.form["assetGroup"],"kind":self.form["assetKind"],
                "flat":self.flat_library(),"search":self.form["searchingLibrary"],"tag":tag})
        } else { self.form["flatReturn"].take() };
        self.select(id);
        if let Some(search) = flat_search { self.fields.insert("asset-search".into(), search); }
        if back.is_object() && id.is_empty() {
            self.page = if back["flat"] != true && self.entity_directory(label(&back["folder"])) {
                CreationPage::Entities
            } else { CreationPage::Assets };
            self.form["flat"] = back["flat"].clone();
            self.form["searchingLibrary"] = back["search"].clone();
            self.form["assetTag"] = back["tag"].clone();
            self.form["flatEntity"] = json!(true);
            self.form["assetFolder"] = back["folder"].clone();
            self.form["assetGroup"] = back["group"].clone();
            self.form["assetKind"] = back["kind"].clone();
            self.error = None;
            self.scroll.set_offset(Default::default());
            return;
        }
        self.form["flatReturn"] = back;
        self.form["assetFolder"] = folder;
        self.form["assetTag"] = tag;
        self.error = None;
        self.scroll.set_offset(Default::default());
    }

    pub(super) fn entity_tiles(&self, indices: Vec<usize>, expanded: Option<&str>) -> Vec<(usize, Option<usize>)> {
        let mut tiles = Vec::new();
        for i in indices {
            let e = &self.data["project"]["entities"][i];
            tiles.push((i, None));
            if expanded == e["id"].as_str() && e["id"].is_string() {
                tiles.extend((0..looks(e).count()).step_by(4).map(|start| (i, Some(start))));
            }
        }
        tiles
    }

    pub(super) fn variant_tile(&self, entity: &Value, start: usize, width: f32, height: f32,
        popup: Option<(&Option<studio::Surface>, usize)>, handle: Option<&gpui::FocusHandle>, fold: &motion::Variants, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let w = ((width - 6.) / 2.).max(1.);
        let h = ((height - 6.) / 2.).max(1.);
        let p = self.palette;
        let mut group = div().w(px(width)).h(px(height)).flex_none().flex().flex_col().gap(px(6.));
        let mut variants = looks(entity).skip(start);
        for y in 0..2 {
            let mut line = div().w_full().flex().gap(px(6.));
            for x in 0..2 {
                let Some(look) = variants.next() else {
                    line = line.child(div().w(px(w)).h(px(h)));
                    continue;
                };
                let index = start + y * 2 + x;
                let name = look_name(entity, look).to_owned();
                let id = entity["id"].clone();
                let variant = if std::ptr::eq(entity, look) { Value::Null } else { look["id"].clone() };
                let selected = popup.map_or_else(|| std::ptr::eq(display_look(entity), look), |(_, active)| active == index);
                let key = ElementId::from(format!("variant-cell-{}-{id}-{index}", popup.is_some()));
                let path = featured_image(&self.data["project"]["assets"], entity, look)
                    .map_or("", |a| label(&a["thumbnail"]));
                let card = style::selection_card(Button::new(key.clone()).when_some(handle.filter(|_| index == start), |b, h| b.track_focus(h)).disabled(!fold.open).focusable(fold.open && popup.is_none()).cursor_pointer()
                    .accessibility_label(format!("{}·{name}", label(&entity["name"]))), selected, p)
                    .w(px(w)).h(px(h)).p(px(2.)).gap_0().overflow_hidden()
                    .when(!path.is_empty(), |b| b.child(self.thumb(path, (w-4.).max(1.), (h-27.).max(1.))))
                    .child(div().w_full().truncate().text_size(type_px(14.)).when(selected, |d| d.underline().text_color(rgb(p.selection_ink()))).child(name));
                let card = if let Some((layer, _)) = popup {
                    let (card, lift) = style::feedback(card, key, self.wire.scope().epoch, true, p, window, cx);
                    style::Projected(card.relative().children(layer.as_ref().map(|g| g(10., lift))))
                } else { style::selection_feedback(card, key, self.wire.scope().epoch, true, 10., p, window, cx) };
                let mention = popup.is_some();
                line = line.child(card.on_click(cx.listener(move |this, event, window, cx| {
                    if !crate::controls::primary_activation(event) { return; }
                    if mention { this.insert_variant(&id, index, window, cx); }
                    else if this.ready() && !selected { this.send("entities.display", json!({"id":id,"variantId":variant}), cx); }
                    cx.stop_propagation();
                })).with_images());
            }
            group = group.child(line);
        }
        if fold.amount >= 1. { return group.into_any_element(); }
        let dy = px(height * 0.12 * (1. - fold.amount));
        div().w(px(width)).h(px(height)).flex_none().overflow_hidden()
            .child(div().w(px(width * fold.amount)).h_full().overflow_hidden()
                .child(group.relative().top(-dy).opacity(fold.amount))).into_any_element()
    }

    pub(super) fn entity_card(&self, index: usize, start: Option<usize>, order: Rc<Vec<(usize, Option<usize>)>>, fold: &motion::Variants, property: Option<String>, side: f32, handle: &gpui::FocusHandle,
        window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let project = &self.data["project"];
        let enabled = self.ready();
        let p = self.palette;
        if let Some(start) = start { return self.variant_tile(&project["entities"][index], start, side, side, None, Some(handle), fold, window, cx); }
        let (item, path, detail) = if property.is_some() {
            let asset = &project["assets"][index];
            let detail = format!("{} · {}", kind_name(label(&asset["kind"])), label(&asset["path"]));
            (asset, label(&asset["thumbnail"]), detail)
        } else {
            let entity = &project["entities"][index];
            let count = looks(entity).count();
            let ty = rows(&entity["tags"]).iter().map(label).collect::<Vec<_>>().join(" · ");
            let mut detail = if count == 0 { ty.to_owned() } else { crate::tr_format!("{ty} · {count} 个变体", "{ty} · {count} variants") };
            let links = rows(&entity["links"]).len();
            if links > 0 { detail.push_str(&crate::tr_format!(" · ↗ {links} 个目录", " · ↗ {links} folders")); }
            let path = featured_image(&project["assets"], entity, display_look(entity))
                .map_or("", |a| label(&a["thumbnail"]));
            (entity, path, detail)
        };
        let id = item["id"].clone();
        let name = label(&item["name"]);
        let title = if property.is_none() { format!("{name}·{}", look_name(item, display_look(item))) }
            else { format!("#{} · {name}", index + 1) };
        let field = property;
        let key = ElementId::from(format!("entity-tile-{field:?}-{id}"));
        let w = (side - 20.).max(1.);
        let compact = w < 110.;
        let h = (w - if compact { 30. } else { 56. }).max(1.);
        let audio = field.is_some() && item["kind"] == "audio";
        let cover = if audio {
            let peaks = rows(&item["waveform"]);
            div().w(px(w)).h(px(h)).flex().flex_col().items_center().justify_center().pb_8()
                .when(peaks.is_empty(), |d| d.child("♫"))
                .when(!peaks.is_empty(), |d| d.child(assets::waveform(peaks, p.selection_ink(), (h - 36.).max(1.))))
        } else if path.is_empty() {
            div().w(px(w)).h(px(h)).flex().items_center().justify_center().text_size(px(32.))
                .text_color(rgb(p.selection_ink())).child(name.chars().take(1).collect::<String>())
        } else { self.thumb(path, w, h) };
        let card = style::selection_card(Button::new(key.clone()).track_focus(handle).disabled(!enabled).accessibility_label(format!("{title}，{detail}，{id}"))
            .when(enabled, |b| b.cursor_pointer()).focus_visible(|s| s.underline()),
            field.is_none() && self.entity_target() && self.form["assetIds"][label(&id)] == true, p)
            .p(px(10.)).text_left().child(cover)
            .child(div().w_full().truncate().text_size(type_px(18.)).text_color(rgb(p.colors().text)).child(title))
            .when(!compact, |card| card.child(div().w_full().truncate().text_size(type_px(15.)).text_color(rgb(p.colors().muted)).flex().items_center().gap_1()
                .when(field.is_none(), |d| d.children(rows(&item["tags"]).iter().map(|t| self.item_tag_dot(label(t), true))))
                .child(div().truncate().child(detail))));
        let card = if field.is_some() { self.asset_source(card, item, cx) } else {
            let target = id.clone();
            let directory = format!("group:entity:{}", label(&id));
            let drag = EntityDrag { project: project["id"].clone(), revision: project["revision"].clone(), id: id.clone(), name: name.to_owned() };
            card.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_mouse_down(gpui::MouseButton::Middle, cx.listener(move |this, _, window, cx| {
                    if !this.ready() { return; }
                    window.prevent_default();
                    cx.stop_propagation();
                    this.visit_asset_folder(&directory);
                    cx.notify();
                }))
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    let focus = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
                    this.select_kind(true);
                    this.open_asset_menu(target.as_str(), &focus, event.position, false, window, cx);
                }))
        };
        let card = style::selection_feedback(card, key, self.wire.scope().epoch, enabled, 15., p, window, cx)
            .on_click(cx.listener(move |this, event, _, cx| {
                if !this.ready() || !primary_activation(event) { return; }
                match field.as_deref() {
                    None if event.click_count() == 2 || matches!(event, gpui::ClickEvent::Keyboard(_)) => {
                        this.page = CreationPage::Entities;
                        this.browse_entity(label(&id));
                    }
                    None => {
                        this.select_kind(true);
                        let mods = event.modifiers();
                        if !mods.control && !mods.platform && !mods.shift {
                            this.form["expandedEntity"] = if this.form["expandedEntity"] == id { Value::Null } else { id.clone() };
                        }
                        this.pick_library_item(label(&id), mods, order.iter().filter_map(|&(i, start)| start.is_none().then_some(i)));
                    }
                    Some("") => edit_reference(&mut this.form, &id, true),
                    Some(name) => {
                        current_look(&mut this.form)["values"][name] = id.clone();
                        this.form["media"] = Value::Null;
                    }
                }
                cx.stop_propagation();
                cx.notify();
            })).with_images();
        if !audio { return card.into_any_element(); }
        div().relative().size_full().child(card)
            .child(div().absolute().bottom(px(if compact { 40. } else { 66. })).right_3().occlude()
                .child(self.audition_button(item, "candidate", window, cx))).into_any_element()
    }

    // The library and the media chooser share the parent viewport and visible card layout.
    pub(super) fn entity_grid(&self, indices: Vec<usize>, property: Option<String>,
        directories: Option<(Vec<usize>, BTreeMap<String, usize>, gpui::FocusHandle)>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let owner = cx.weak_entity();
        let (surface, zoom) = if property.is_some() { (assets::Surface::EntityMedia, &self.asset_grid.entity_media) }
            else { (assets::Surface::Entities, &self.asset_grid.entities) };
        let scroll = self.scroll.clone();
        let prefix = directories.as_ref().map_or(0, |d| d.0.len());
        let fold = if property.is_some() { motion::Variants::default() } else {
            motion::Variants::sample("entity-variants", self.form["expandedEntity"].as_str(), self.palette, window, cx)
        };
        let indices = if property.is_some() { indices.into_iter().map(|i| (i,None)).collect() } else { self.entity_tiles(indices, fold.id.as_deref()) };
        let indices = Rc::new(indices);
        let count = indices.len() + prefix;
        let locate = self.form["locateItem"].as_str().and_then(|id|
            indices.iter().position(|&(i,_)| self.data["project"]["entities"][i]["id"] == id))
            .map(|i| prefix + i);
        let side = zoom.sample(surface, &scroll, count, self.palette, window, cx);
        let band = RowBand::squares(count, side, surface.gap(), move |visible, grid, window, cx| {
            owner.update(cx, |view, cx| {
                surface.measure(view, grid, count, &scroll);
                view.locate_row(grid, locate, cx);
                let nav = keyboard::Grid::new(if property.is_some() { "media-keys" } else { "library-keys" }, count, grid, &scroll, &mut view.keys);
                visible.map(|i| nav.cell(i, window, cx, |handle, moved, window, cx| {
                    if let Some((folders, counts, focus)) = &directories && i < prefix {
                        if moved.is_some() { view.pick_directory(folders[i]); }
                        return view.folder_card(&view.data["assetTree"][folders[i]], false, grid.bounds(i).size.width.as_f32(), grid.bounds(i).size.height.as_f32(),
                            &Default::default(), counts, focus, Some(handle), window, cx);
                    }
                    let (index, start) = indices[i - prefix];
                    if property.is_none() && let Some(mods) = moved { view.pick_entity_key(index, mods, &indices); }
                    view.entity_card(index, start, indices.clone(), &fold, property.clone(), grid.bounds(i).size.width.as_f32(), handle, window, cx)
                })).collect()
            }).unwrap_or_default()
        });
        if matches!(surface, assets::Surface::EntityMedia) {
            surface.content(band, &self.scroll, cx)
        } else { div().w_full().child(band) }
    }

    fn entity_live_input(&mut self, key: &str, title: &str, initial: &str, multiline: bool,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let fresh = !self.fields.contains_key(key);
        let input = if multiline { self.body_field(key, title, initial, window, cx) }
            else { self.field(key, title, initial, window, cx) };
        if fresh && let Some(input) = self.fields.get(key) {
            cx.subscribe(input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) { cx.notify(); }
            }).detach();
        }
        input
    }

    fn entity_back(&self, window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        self.action("entity-back", crate::i18n::tr("返回列表"), window, cx, |this, _| this.browse_entity(""))
    }

    fn entity_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.form["variant"].as_u64().is_some_and(|index| self.form["entity"]["variants"].get(index as usize).is_none()) {
            self.switch_look(Value::Null);
        }
        let entity = self.form["entity"].clone();
        let p = self.palette;
        let page = div().w_full().max_w(px(1100.)).min_w_0().self_center().flex().flex_col().gap_4();
        let back = self.entity_back(window, cx);
        let mut fields = entity_type(&self.data["project"], &entity["typeId"]).map_or_else(Vec::new, |ty| rows(&ty["fields"]).to_vec());
        let title = if entity["id"].is_string() { crate::i18n::tr("编辑实体") } else { crate::i18n::tr("新建实体") };
        let save = self.action("entity-save", crate::i18n::tr("保存实体"), window, cx, |this, cx| {
            match this.entity_payload(cx) {
                Ok(entity) => this.send("entities.save", json!({"entity":entity,"imports":this.form["entityImports"]}), cx),
                Err(error) => this.error = Some(error),
            }
        });
        let header = style::settings_header(&title, "", p)
            .child(style::actions().child(back).child(studio::primary(save, p)));
        let variant = self.form["variant"].as_u64().map(|v| v as usize);
        let initial = look_name(&entity, &entity);
        let base_name = if self.fields.contains_key("entity-base-name") { self.value("entity-base-name", cx) } else { initial.to_owned() };
        let only = entity["variantMode"] == "only";
        let mut tabs = style::actions();
        if !only || rows(&entity["variants"]).is_empty() {
            let base = self.action("entity-base", &base_name, window, cx, |this, _| this.switch_look(Value::Null)).max_w(px(220.)).truncate();
            tabs = tabs.child(studio::active(base, variant.is_none(), p, window, cx));
        }
        for (i, v) in rows(&entity["variants"]).iter().enumerate() {
            let id = label(&v["id"]);
            let key = format!("{id}:name");
            let name = self.fields.get(&key).map(|_| self.value(&key, cx)).unwrap_or_else(|| label(&v["name"]).to_owned());
            let title = name;
            let tab = self.action(format!("variant-{id}"), &title, window, cx,
                move |this, _| this.switch_look(json!(i))).max_w(px(220.)).truncate();
            tabs = tabs.child(studio::active(tab, variant == Some(i), p, window, cx));
        }
        tabs = tabs.child(self.action("variant-new", crate::i18n::tr("＋ 添加变体"), window, cx, move |this, _| {
            let Some(id) = new_local_id() else { this.error = Some(crate::i18n::tr("生成变体编号失败").into()); return; };
            let variants = this.form["entity"]["variants"].as_array_mut().unwrap();
            let i = variants.len();
            variants.push(json!({"id":id,"name":format!("变体 {}", i + if only { 1 } else { 2 }),"values":{},"assetIds":[],"coverId":""}));
            this.switch_look(json!(i));
        }));
        if variant.is_some() || looks(&entity).count() > 1 {
            tabs = tabs.child(self.action("variant-remove", crate::i18n::tr("移除当前变体"), window, cx, move |this, _| {
                let e = &mut this.form["entity"];
                if let Some(i) = variant { e["variants"].as_array_mut().unwrap().remove(i); }
                else {
                    e["variantMode"] = json!("only");
                    for k in ["baseName","coverId","voice","excludedFields"] { remove_key(e, k); }
                    e["values"] = json!({}); e["assetIds"] = json!([]); e["description"] = json!("");
                }
                let next = if e["variantMode"] == "only" && !rows(&e["variants"]).is_empty() { json!(0) } else { Value::Null };
                this.switch_look(next);
            }));
        }
        let look = variant.map_or(&entity, |i| &entity["variants"][i]);
        let key = label(&look["id"]);
        let global = format!("{}:name", label(&entity["id"]));
        let variant_key = if variant.is_some() { format!("{key}:name") } else { "entity-base-name".into() };
        let preview = match featured_image(&self.data["project"]["assets"], &entity, look) {
            Some(asset) => {
                let role = if look.get("coverId").unwrap_or(&entity["coverId"]) == &asset["id"] {
                    crate::i18n::tr("主参考图")
                } else { crate::i18n::tr("参考图预览") };
                div().child(self.linked(self.asset_source(self.image_preview(asset, self.original_path(asset).as_deref(), role, Some(292.), true).id("entity-cover-preview"), asset, cx), links::asset_link(asset), cx))
            }
            None => div().w_full().h(px(232.)).flex().flex_col().items_center().justify_center().gap_3()
                .child(studio::pixel_mark(false, p, 4))
                .child(studio::heading(crate::i18n::tr("主参考图")))
                .child(studio::caption(crate::i18n::tr("拖入图片，或在下方添加参考素材"), p)),
        };
        let preview = self.asset_receiver(preview, cx, |this, ids, _, _, cx| {
            for id in ids {
                if studio::find(&this.data["project"]["assets"], id).is_some_and(|a| a["kind"] == "image") {
                    edit_reference(&mut this.form, &json!(id), true);
                }
            }
            cx.notify();
        });
        let mut details = style::settings_surface(p, cx).gap_4().flex_basis(px(350.)).flex_grow(3.)
            .child(self.entity_live_input(&global, crate::i18n::tr("实体名称"), label(&entity["name"]), false, window, cx));
        if !only || !rows(&entity["variants"]).is_empty() {
            details = details.child(self.entity_live_input(&variant_key, crate::i18n::tr("变体名称"), look_name(&entity, look), false, window, cx));
        }
        details = details.child(self.entity_live_input(&format!("{key}:description"), crate::i18n::tr("描述"), label(&look["description"]), true, window, cx));
        let summary = div().w_full().flex().flex_wrap().gap_4()
            .child(style::settings_surface(p, cx).p_3().justify_center().flex_basis(px(320.)).flex_grow(2.).child(preview))
            .child(details);
        let mut page = page.child(header)
            .child(tabs).child(summary)
            .child(self.relation_editor(&entity, window, cx))
            .child(style::settings_surface(p, cx).child(self.entity_media(look, "", "image", window, cx)))
            .child(style::settings_surface(p, cx).child(self.entity_media(look, "", "audio", window, cx)))
            .child(style::settings_surface(p, cx).child(self.entity_media(look, "", "video", window, cx)));
        {
            let shared = fields.len();
            fields.extend_from_slice(rows(&entity["customFields"]));
            let excluded = rows(&look["excludedFields"]);
            let mut restore = style::actions();
            let mut count = 0;
            let mut traits = div().w_full().flex().flex_wrap().gap_4();
            for (i, field) in fields.iter().enumerate() {
                if matches!((label(&field["name"]), label(&field["kind"])), ("三视图", "image") | ("声音样本", "audio")) { continue; }
                if i >= shared && excluded.contains(&field["name"]) {
                    let name = field["name"].clone();
                    restore = restore.child(self.action(("restore-entity-field", i), label(&field["name"]), window, cx,
                        move |this, _| this.restore_local_field(&name)));
                    continue;
                }
                count += 1;
                let wide = matches!(label(&field["kind"]), "longText" | "image" | "audio" | "video");
                let mut property = self.entity_property(look, field, window, cx);
                if i >= shared {
                    let name = label(&field["name"]).to_owned();
                    let id = ElementId::from(format!("remove-local-field:{name}"));
                    let enabled = self.ready();
                    let forced = p == NativePalette::Contrast;
                    let tip: gpui::SharedString = format!("{} · {name}", crate::i18n::tr("移除所有变体的字段")).into();
                    let close = Button::new(id.clone()).disabled(!enabled).absolute().right_0().top_0()
                        .size(px(26.)).flex().items_center().justify_center().text_size(px(19.))
                        .when(enabled, |b| b.cursor_pointer()).focus_visible(|s| s.underline())
                        .accessibility_label(tip.clone()).tooltip(move |_, cx|
                            cx.new(|_| crate::controls::StatusHint(tip.clone(), forced)).into());
                    let (close, lift) = style::feedback(close, id, self.wire.scope().epoch, enabled, p, window, cx);
                    let red = rgb(crate::theme::Role::Alert.rgb());
                    let close = close.text_color(if forced { rgb(p.colors().text) } else { rgb(p.colors().muted).blend(red.opacity(lift)) })
                        .when(enabled && !forced && cx.reduce_motion(), |b| b.hover(|s| s.text_color(red)))
                        .child("×").on_click(cx.listener(move |this, event, _, cx| {
                            if !this.ready() || !primary_activation(event) { return; }
                            this.remove_local_field(&name);
                            cx.stop_propagation();
                            cx.notify();
                        }));
                    property = div().relative().pr(px(28.)).child(property).child(close);
                }
                traits = traits.child(property.min_w_0()
                    .when(wide, |d| d.w_full())
                    .when(!wide, |d| d.flex_basis(px(270.)).flex_grow(1.)));
            }
            let title = crate::tr_format!("自定义属性 · {}", "Custom attributes · {}", count);
            let body = div().flex().flex_col().gap_3().child(traits).child(self.local_field_editor(window, cx))
                .when(!excluded.is_empty(), |d| d.child(self.section("restore-entity-fields",
                    crate::i18n::tr("恢复当前变体的字段"), false, restore, window, cx)));
            page = page.child(style::settings_surface(p, cx)
                .child(self.section("entity-fields", &title, true, body, window, cx)));
        }
        if let Some(id) = entity["id"].as_str() {
            let manage = div().flex().flex_col().gap_2().child(self.transfer_row(json!({"entityIds":[id]}), window, cx))
                .child(style::actions().child(self.action("entity-remove", crate::i18n::tr("删除实体"), window, cx, |this, cx| {
                    this.send("entities.remove", json!({"id":this.selected}), cx);
                })));
            page = page.child(self.section("entity-manage", crate::i18n::tr("发送与删除"), false, manage, window, cx));
        }
        page
    }

    pub(super) fn accept_entity_import(&mut self, project: &Value) {
        // A single-file import appends its original to the project asset list.
        let target = self.form["entityImport"].take();
        if self.form["entity"].is_object() && let Some(name) = target["name"].as_str()
            && let Some(asset) = rows(&project["assets"]).last()
        {
            let mut imports = rows(&self.form["entityImports"]).to_vec();
            imports.push(asset["id"].clone());
            self.form["entityImports"] = json!(imports);
            if name.is_empty() { edit_reference(&mut self.form, &asset["id"], true); }
            else { current_look(&mut self.form)["values"][name] = asset["id"].clone(); }
            self.form["media"] = Value::Null;
        }
    }

    fn switch_look(&mut self, variant: Value) {
        self.audition.stop();
        self.form["variant"] = variant;
        self.form["media"] = Value::Null;
    }

    fn restore_local_field(&mut self, name: &Value) {
        let look = current_look(&mut self.form);
        if let Some(fields) = look["excludedFields"].as_array_mut() {
            fields.retain(|field| field != name);
            if fields.is_empty() { remove_key(look, "excludedFields"); }
        }
    }

    fn remove_local_field(&mut self, name: &str) {
        let entity = &mut self.form["entity"];
        if let Some(fields) = entity["customFields"].as_array_mut() { fields.retain(|f| f["name"] != name); }
        let mut remove = |look: &mut Value| {
            remove_key(&mut look["values"], name);
            if let Some(fields) = look["excludedFields"].as_array_mut() { fields.retain(|field| field != name); }
            let key = format!("{}:value:{name}", studio::id(look));
            self.fields.remove(&key);
            self.bodies.remove(&key);
        };
        remove(entity);
        if let Some(variants) = entity["variants"].as_array_mut() {
            for variant in variants { remove(variant); }
        }
        self.form["media"] = Value::Null;
    }

    fn local_field_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(kind) = self.form["newField"].as_str().map(str::to_owned) else {
            return style::actions().child(self.action("entity-add-field", crate::i18n::tr("添加自定义属性"), window, cx, |this, _| {
                this.form["newField"] = json!("text");
                this.fields.remove("local-field-name");
                this.bodies.remove("local-field-options");
            }));
        };
        let mut kinds = style::actions();
        for (key, title) in FIELD_KINDS {
            kinds = kinds.child(self.action(format!("local-field-{key}"), crate::i18n::tr(title), window, cx,
                move |this, _| this.form["newField"] = json!(key)).selected(kind == key));
        }
        let mut body = div().w_full().flex().flex_col().gap_2().child(kinds)
            .child(self.field("local-field-name", crate::i18n::tr("字段名"), "", window, cx));
        if kind == "choice" {
            body = body.child(self.body_field("local-field-options", crate::i18n::tr("枚举选项（每行一项）"), "", window, cx));
        }
        body.child(style::actions().child(self.action("local-field-create", crate::i18n::tr("添加字段"), window, cx, |this, cx| {
            let name = this.value("local-field-name", cx).trim().to_owned();
            let entity = &this.form["entity"];
            let shared = entity_type(&this.data["project"], &entity["typeId"]).map_or(&[][..], |ty| rows(&ty["fields"]));
            if name.is_empty() || shared.iter().chain(rows(&entity["customFields"])).any(|f| f["name"] == name) {
                this.error = Some(crate::i18n::tr(if name.is_empty() { "请填写名称" } else { "字段重名" }).into());
                return;
            }
            let mut field = json!({"name":name,"kind":this.form["newField"]});
            if field["kind"] == "choice" {
                let options = this.value("local-field-options", cx);
                field["options"] = json!(options.lines().map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>());
                if rows(&field["options"]).is_empty() {
                    this.error = Some(crate::i18n::tr("枚举选项（每行一项）").into());
                    return;
                }
            }
            let mut fields = rows(&entity["customFields"]).to_vec();
            fields.push(field);
            this.form["entity"]["customFields"] = json!(fields);
            this.form["newField"] = Value::Null;
            this.error = None;
        })).child(self.action("local-field-cancel", crate::i18n::tr("取消"), window, cx,
            |this, _| this.form["newField"] = Value::Null)))
    }

    fn entity_property(&mut self, look: &Value, field: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let name = label(&field["name"]);
        let kind = label(&field["kind"]);
        let value = &look["values"][name];
        let key = format!("{}:value:{name}", label(&look["id"]));
        match kind {
            "choice" => {
                let mut choices = style::actions().child(name.to_owned());
                for (i, option) in rows(&field["options"]).iter().enumerate() {
                    let selected = value == option;
                    let (name, choice) = (name.to_owned(), option.clone());
                    choices = choices.child(self.action(format!("{key}-{i}"), label(option), window, cx, move |this, _| {
                        let values = &mut current_look(&mut this.form)["values"];
                        if values[&name] == choice { remove_key(values, &name); } else { values[&name] = choice.clone(); }
                    }).selected(selected).when(selected, |b| b.underline()));
                }
                choices
            }
            "image" | "video" | "audio" => self.entity_media(look, name, kind, window, cx),
            "longText" => self.body_field(&key, name, label(value), window, cx),
            "number" => {
                let initial = if value.is_number() { value.to_string() } else { label(value).to_owned() };
                self.field(&key, &crate::tr_format!("{name} · 数字", "{name} · Number"), &initial, window, cx)
            }
            "color" => {
                let input = self.entity_live_input(&key, &format!("{name} · #RRGGBB"), label(value), false, window, cx);
                let color = self.value(&key, cx);
                let swatch = color.trim().strip_prefix('#').filter(|s| s.len() == 6).and_then(|s| u32::from_str_radix(s, 16).ok());
                style::actions().child(input.flex_1()).when_some(swatch, |row, c| row.child(div().size(px(32.)).rounded(px(6.)).bg(rgb(c))))
            }
            _ => self.field(&key, name, label(value), window, cx),
        }
    }

    // A media property picks one asset of its declared kind. Reference media are ordered and multi-select.
    fn entity_media(&mut self, look: &Value, name: &str, kind: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let multi = name.is_empty();
        let slot = if multi { format!("ref:{kind}") } else { format!("field:{name}") };
        let open = self.form["media"] == slot;
        let target = slot.clone();
        let library = self.action(format!("media-select-{slot}"), if open { crate::i18n::tr("收起素材库") } else { crate::i18n::tr("从素材库选择") },
            window, cx, move |this, _| {
                this.audition.stop();
                this.form["media"] = if open { Value::Null } else { json!(target) };
                this.fields.remove("entity-media-search");
            }).h(px(34.)).px(px(11.)).text_size(type_px(16.));
        let sources = style::actions()
            .child(studio::active(library, open, self.palette, window, cx))
            .child(self.path_button(Choose::EntityMedia(name.into(), kind.into()), window, cx));
        let base = &self.form["entity"];
        let legacy = legacy_media(base, look, kind);
        let refs = rows(look.get("assetIds").unwrap_or(&base["assetIds"]));
        let cover = &look["coverId"];
        let selected = |id: &Value| refs.contains(id) || cover == id || legacy.as_deref() == id.as_str();
        let title = if multi {
            let count = rows(&self.data["project"]["assets"]).iter().filter(|a| a["kind"] == kind && selected(&a["id"])).count();
            let label = if kind == "audio" { crate::i18n::tr("声音") } else { kind_name(kind) };
            format!("{label} · {count}")
        } else { format!("{name} · {}", kind_name(kind)) };
        let mut body = div().w_full().min_w_0().flex().flex_col().gap_3()
            .child(style::actions().justify_between().child(studio::heading(&title)).child(sources));
        let query = if open {
            let (search, query) = self.directory_search("entity-media-search", crate::i18n::tr("搜索素材"), window, cx);
            body = body.child(search);
            query
        } else { String::new() };
        let base = &self.form["entity"];
        let refs = rows(look.get("assetIds").unwrap_or(&base["assetIds"]));
        let cover = &look["coverId"];
        let folder = self.form["browserFolder"].as_str();
        let branch = folder.filter(|key| studio::find(&self.data["assetTree"],key).is_some_and(|f| f["group"] == true))
            .map(|key| assets::folder_branch(&self.data,key));
        let mut choices = Vec::new();
        for (i, asset) in rows(&self.data["project"]["assets"]).iter().enumerate() {
            if asset["kind"] != kind { continue; }
            let id = &asset["id"];
            let selected = if multi { refs.contains(id) || cover == id || legacy.as_deref() == id.as_str() } else { &look["values"][name] == id };
            let asset_name = assets::file_name(asset);
            if !selected {
                if open && asset_name.to_lowercase().contains(&query)
                    && folder.is_none_or(|key| assets::in_folder(asset,key) || branch.as_ref().is_some_and(|b| assets::in_branch(asset,b))) { choices.push(i); }
                continue;
            }
            let peaks = rows(&asset["waveform"]);
            let thumb = if asset["kind"] == "audio" {
                div().w(px(76.)).h(px(40.)).flex_none().flex().items_center().justify_center()
                    .when(peaks.is_empty(), |d| d.child("♫"))
                    .when(!peaks.is_empty(), |d| d.child(assets::waveform(peaks, self.palette.selection_ink(), 32.)))
            } else { self.thumb(label(&asset["thumbnail"]), 76., 60.) };
            let thumb = thumb.id(format!("entity-ref-{name}-{id}"));
            let meta = format!("{} · #{}", kind_name(label(&asset["kind"])), i + 1);
            let mut row = style::actions().w_full().gap_3().child(self.linked(self.asset_source(thumb, asset, cx), links::asset_link(asset), cx))
                .child(div().min_w_0().flex_basis(px(160.)).flex_grow(1.).flex().flex_col().gap_1()
                    .child(self.linked(div().id(format!("entity-name-{name}-{id}")).truncate().underline().child(asset_name.to_owned()), links::asset_link(asset), cx))
                    .child(studio::caption(&meta, self.palette)));
            if asset["kind"] == "audio" {
                row = row.child(self.audition_button(asset, &slot, window, cx));
            }
            if multi && asset["kind"] == "image" {
                let primary = cover == id;
                let image = id.clone();
                let set_cover = self.action(format!("cover-{id}"), if primary { crate::i18n::tr("✓ 主参考图") } else { crate::i18n::tr("设为主参考图") }, window, cx,
                    move |this, _| {
                        let variant = this.form["variant"].is_number();
                        let look = current_look(&mut this.form);
                        if !primary { look["coverId"] = image.clone(); }
                        else if variant { look["coverId"] = json!(""); }
                        else { remove_key(look, "coverId"); }
                    });
                row = row.child(studio::active(set_cover, primary, self.palette, window, cx));
            }
            let legacy_field = (multi && legacy.as_deref() == id.as_str()).then_some(if kind == "image" { "三视图" } else { "声音样本" });
            let (property, id) = (name.to_owned(), id.clone());
            body = body.child(row.child(self.action(format!("media-{name}-{id}"), crate::i18n::tr("移除"), window, cx, move |this, _| {
                if id.as_str() == this.audition.id.as_deref() { this.audition.stop(); }
                if multi {
                    if let Some(key) = legacy_field { current_look(&mut this.form)["values"][key] = json!(""); }
                    edit_reference(&mut this.form, &id, false);
                }
                else { remove_key(&mut current_look(&mut this.form)["values"], &property); }
            })));
        }
        let field = name.to_owned();
        let media_kind = kind.to_owned();
        let body = self.asset_receiver(body, cx, move |this, ids, _, _, cx| {
            if multi {
                for key in ids {
                    if studio::find(&this.data["project"]["assets"], key).is_some_and(|a| a["kind"] == media_kind) {
                        edit_reference(&mut this.form, &json!(key), true);
                    }
                }
            } else if let [key] = ids && studio::find(&this.data["project"]["assets"], key).is_some_and(|a| a["kind"] == media_kind) {
                current_look(&mut this.form)["values"][&field] = json!(key);
            }
            cx.notify();
        });
        if !open { return body; }
        if choices.is_empty() { return body.child(creation_hint(crate::i18n::tr("暂无其他匹配素材。"), self.palette)); }
        body.child(self.entity_grid(choices, Some(name.to_owned()), None, window, cx))
    }

    fn read_look_text(&self, look: &mut Value, base: bool, cx: &App) -> Option<String> {
        let id = label(&look["id"]).to_owned();
        self.fields.get(&format!("{id}:name"))?;
        look["name"] = json!(self.value(&format!("{id}:name"), cx).trim());
        if !self.bodies.contains_key(&format!("{id}:description")) { return Some(id); }
        let input = self.value(&format!("{id}:description"), cx);
        if input != label(&look["description"]) {
            if base || !input.is_empty() { look["description"] = json!(input); }
            else { remove_key(look, "description"); }
        }
        Some(id)
    }

    fn entity_payload(&self, cx: &App) -> Result<Value, String> {
        let mut entity = self.form["entity"].clone();
        let fields = entity_type(&self.data["project"], &entity["typeId"]).map_or(&[][..], |ty| rows(&ty["fields"]));
        let fields: Vec<_> = fields.iter().chain(rows(&entity["customFields"])).cloned().collect();
        // Switches keep native editors alive by look ID; untouched partial variants stay sparse.
        let read = |look: &mut Value, base: bool| -> Result<(), String> {
            let Some(id) = self.read_look_text(look, base, cx) else { return Ok(()); };
            for field in &fields {
                let name = label(&field["name"]);
                let kind = label(&field["kind"]);
                if matches!(kind, "choice" | "image" | "video" | "audio") { continue; }
                let key = format!("{id}:value:{name}");
                if !self.fields.contains_key(&key) && !self.bodies.contains_key(&key) { continue; }
                let input = self.value(&key, cx);
                if look["values"][name] == input { continue; }
                if input.trim().is_empty() { remove_key(&mut look["values"], name); }
                else if kind == "number" {
                    let number = input.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64)
                        .ok_or_else(|| crate::tr_format!("「{}」的「{name}」请填写数字", "Enter a number for “{name}” in “{}”", label(&look["name"])))?;
                    look["values"][name] = Value::Number(number);
                } else { look["values"][name] = json!(input); }
            }
            if !base && look["values"].as_object().is_none_or(|map| map.is_empty()) { remove_key(look, "values"); }
            Ok(())
        };
        if entity["variantMode"] == "only" && !rows(&entity["variants"]).is_empty() {
            let key = format!("{}:name", label(&entity["id"]));
            entity["name"] = json!(self.value(&key, cx).trim());
        } else { read(&mut entity, true)?; }
        if entity["variantMode"] != "only" && self.fields.contains_key("entity-base-name") {
            let name = self.value("entity-base-name", cx);
            let name = name.trim();
            entity["baseName"] = json!(name);
        }
        for variant in entity["variants"].as_array_mut().into_iter().flatten() { read(variant, false)?; }
        self.read_relations(&mut entity, cx)?;
        Ok(entity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_variants_fall_back_to_the_base_look() {
        let mut form = json!({"variant":0, "entity":{"id":"style","name":"风格","variants":[]}});
        assert_eq!(current_look(&mut form)["id"], "style");
        form["entity"]["variants"] = json!([{"id":"night"}]);
        assert_eq!(current_look(&mut form)["id"], "night");
        let entity = json!({"id":"style","name":"风格","variants":[]});
        assert_eq!(look_name(&entity, &entity), "风格");
    }

    #[test]
    fn legacy_looks_are_independent_before_editing() {
        let mut e = json!({"name":"山","baseName":"春","description":"青","assetIds":["a"],"values":{"季节":1},
            "variants":[{"name":"夏","id":"summer"},{"name":"秋","assetIds":["b"],"values":{"季节":3}}]});
        independent(&mut e);
        e["values"]["季节"] = json!(0);
        assert_eq!(looks(&e).map(|v| look_name(&e,v)).collect::<Vec<_>>(), ["春","夏","秋"]);
        assert_eq!(e["variants"][0]["values"]["季节"], 1);
        assert_eq!(e["variants"][0]["assetIds"], json!(["a"]));
        assert_eq!(e["variants"][1]["assetIds"], json!(["b"]));
        assert_eq!(e["variants"][1]["values"]["季节"], 3);
    }

    #[test]
    fn excluded_attributes_stay_absent_until_restored_on_the_selected_look() {
        let mut panel = CreationPanel::new(Default::default());
        panel.form = json!({"variant":0,"entity":{"values":{"职业":"店员"},
            "variants":[{"excludedFields":["职业"]},{}]}});
        independent(&mut panel.form["entity"]);
        assert!(panel.form["entity"]["variants"][0]["values"]["职业"].is_null());
        assert_eq!(panel.form["entity"]["variants"][1]["values"]["职业"], "店员");
        panel.restore_local_field(&json!("职业"));
        assert!(panel.form["entity"]["variants"][0]["excludedFields"].is_null());
    }

    #[test]
    fn legacy_character_media_and_local_fields_keep_distinct_owners() {
        let mut panel = CreationPanel::new(Default::default());
        panel.form = json!({"entity":{"id":"hero","typeId":"character","assetIds":[],
            "customFields":[{"name":"阵营","kind":"text"}],
            "values":{"三视图":"a","声音样本":"b","阵营":"北"},"variants":[{"id":"night","values":{"阵营":"南","声音样本":"c"}}]}});
        let base = &panel.form["entity"];
        let night = &base["variants"][0];
        assert_eq!(legacy_media(base, night, "audio").as_deref(), Some("c"));
        assert_eq!(legacy_media(base, night, "image").as_deref(), Some("a"));
        assert!(legacy_media(base, night, "video").is_none());
        panel.remove_local_field("阵营");
        let base = &panel.form["entity"];
        assert_eq!(base["customFields"], json!([]));
        assert_eq!(base["values"], json!({"三视图":"a","声音样本":"b"}));
        assert_eq!(base["variants"][0]["values"], json!({"声音样本":"c"}));
    }

    #[test]
    fn preview_prefers_the_cover_then_the_first_image_in_reference_order() {
        let assets = json!([{"id":"a","kind":"image"},{"id":"b","kind":"image"},{"id":"c","kind":"audio"}]);
        let base = json!({"coverId":"a","assetIds":["c","b","a"]});
        assert_eq!(featured_image(&assets, &base, &json!({})).unwrap()["id"], "a");
        assert_eq!(featured_image(&assets, &base, &json!({"coverId":""})).unwrap()["id"], "b");
    }

    #[test]
    fn audio_import_attaches_to_the_edited_variant_and_preserves_legacy_voice() {
        let mut panel = CreationPanel::new(Default::default());
        panel.form = json!({"variant":0, "entityImport":{"name":"","kind":"audio"}, "entity":{
            "assetIds":["portrait"], "voice":"legacy", "variants":[{"id":"night"}]
        }});
        panel.accept_entity_import(&json!({"assets":[{"id":"portrait"},{"id":"sample","kind":"audio"}]}));
        let entity = &panel.form["entity"];
        assert_eq!(entity["variants"][0]["assetIds"], json!(["portrait","sample"]));
        assert_eq!(panel.form["entityImports"], json!(["sample"]));
        assert_eq!(entity["assetIds"], json!(["portrait"]));
        assert_eq!(entity["voice"], "legacy");
    }

    #[test]
    fn file_choice_fills_only_its_media_property() {
        let mut panel = CreationPanel::new(Default::default());
        panel.form = json!({"variant":0, "entityImport":{"name":"运镜参考","kind":"video"},
            "entity":{"assetIds":["portrait"],"variants":[{"id":"night"}]}});
        panel.accept_entity_import(&json!({"assets":[{"id":"take","kind":"video"}]}));
        assert_eq!(panel.form["entity"]["variants"][0]["values"]["运镜参考"], "take");
        assert_eq!(panel.form["entity"]["assetIds"], json!(["portrait"]));
        assert!(panel.form["entityImport"].is_null());
    }

    #[test]
    fn variant_summary_inherits_each_setting_and_respects_a_cleared_cover() {
        let base = json!({"description":"基础", "voice":"A", "coverId":"portrait"});
        let variant = json!({"description":"夜景", "coverId":""});
        assert_eq!(effective_text(&base, Some(&variant), "description"), "夜景");
        assert_eq!(effective_text(&base, Some(&variant), "voice"), "A");
        assert_eq!(effective_text(&base, Some(&variant), "coverId"), "");
    }

    #[test]
    fn variant_reference_edits_keep_the_base_and_other_variants_intact() {
        let mut form = json!({"variant":0, "entity":{
            "assetIds":["portrait","voice"], "coverId":"portrait", "variants":[{"id":"night"},{"id":"summer"}]
        }});
        edit_reference(&mut form, &json!("coat"), true);
        edit_reference(&mut form, &json!("portrait"), false);
        assert_eq!(form["entity"]["variants"][0], json!({"id":"night","assetIds":["voice","coat"],"coverId":""}));
        assert_eq!(form["entity"]["variants"][1], json!({"id":"summer"}));
        assert_eq!(form["entity"]["assetIds"], json!(["portrait","voice"]));
        assert_eq!(form["entity"]["coverId"], "portrait");
    }
}
