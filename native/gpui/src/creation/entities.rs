use super::*;
mod fields;
mod grid;
mod relations;
pub(super) use relations::connections;
use gpui_base::input::InputEvent;
use crate::controls::primary_activation;
use oneiron_native_dev::draft_persistence::new_local_id;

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
    look["baseName"].as_str().unwrap_or_else(|| if rows(&look["variants"]).is_empty() { "" } else { "变体 1" })
}

pub(super) fn look_title(entity: &Value, look: &Value) -> String {
    let name = label(&entity["name"]);
    let suffix = look_name(entity, look);
    if suffix.is_empty() { name.to_owned() } else { format!("{name}·{suffix}") }
}

// Freeze the effective legacy values before either sibling can be changed.
fn independent(entity: &mut Value) {
    if entity["variantMode"].is_string() { return; }
    let original = entity.clone();
    entity["variantMode"] = json!("independent");
    if entity["baseName"].is_null() { entity["baseName"] = json!(look_name(&original, &original)); }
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
            let title = if base_name.trim().is_empty() { label(&entity["name"]) } else { &base_name };
            let base = self.action("entity-base", title, window, cx, |this, _| this.switch_look(Value::Null)).max_w(px(220.)).truncate();
            tabs = tabs.child(studio::active(base, variant.is_none(), p, window, cx));
        }
        for (i, v) in rows(&entity["variants"]).iter().enumerate() {
            let id = label(&v["id"]);
            let key = format!("{id}:name");
            let name = self.fields.get(&key).map(|_| self.value(&key, cx)).unwrap_or_else(|| label(&v["name"]).to_owned());
            let title = if name.trim().is_empty() { label(&entity["name"]) } else { &name };
            let tab = self.action(format!("variant-{id}"), title, window, cx,
                move |this, _| this.switch_look(json!(i))).max_w(px(220.)).truncate();
            tabs = tabs.child(studio::active(tab, variant == Some(i), p, window, cx));
        }
        tabs = tabs.child(self.action("variant-new", crate::i18n::tr("＋ 添加变体"), window, cx, move |this, _| {
            let Some(id) = new_local_id() else { this.error = Some(crate::i18n::tr("生成变体编号失败").into()); return; };
            let i = rows(&this.form["entity"]["variants"]).len();
            let mut next = json!({"id":id,"name":format!("变体 {}", i + if only { 1 } else { 2 }),"values":{},"assetIds":[],"coverId":""});
            if only && i == 0 {
                if !base_name.trim().is_empty() { next["name"] = json!(base_name.trim()); }
                this.take_first_look(Some(&mut next));
            }
            this.form["entity"]["variants"].as_array_mut().unwrap().push(next);
            this.switch_look(json!(i));
        }));
        if variant.is_some() || !only {
            tabs = tabs.child(self.action("variant-remove", crate::i18n::tr("移除当前变体"), window, cx, move |this, _| {
                if let Some(i) = variant { this.form["entity"]["variants"].as_array_mut().unwrap().remove(i); }
                else { this.take_first_look(None); }
                let e = &this.form["entity"];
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
        details = details.child(self.entity_live_input(&variant_key, crate::i18n::tr("变体名称"), look_name(&entity, look), false, window, cx));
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

    // The single editor used before the first variant owns live inputs as well as saved values.
    fn take_first_look(&mut self, mut target: Option<&mut Value>) {
        let e = &mut self.form["entity"];
        let id = label(&e["id"]).to_owned();
        self.fields.remove("entity-base-name");
        let keys = std::iter::once("description".to_owned()).chain(
            rows(&e["customFields"]).iter().map(|f| format!("value:{}", label(&f["name"]))));
        for key in keys {
            let old = format!("{id}:{key}");
            let field = self.fields.remove(&old);
            let body = self.bodies.remove(&old);
            if let Some(v) = target.as_ref() {
                let new = format!("{}:{key}", label(&v["id"]));
                if let Some(input) = field { self.fields.insert(new.clone(), input); }
                if let Some(input) = body { self.bodies.insert(new, input); }
            }
        }
        for key in ["description","coverId","voice","excludedFields","values","assetIds"] {
            if let Some(value) = e.as_object_mut().unwrap().remove(key)
                && let Some(v) = target.as_mut() { v[key] = value; }
        }
        for key in ["baseName","unnamedDirectory"] { remove_key(e, key); }
        e["variantMode"] = json!("only");
        e["values"] = json!({}); e["assetIds"] = json!([]); e["description"] = json!("");
    }

    fn switch_look(&mut self, variant: Value) {
        self.audition.stop();
        self.form["variant"] = variant;
        self.form["media"] = Value::Null;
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
        if self.fields.contains_key("entity-base-name") {
            let input = self.value("entity-base-name", cx);
            let name = input.trim();
            if entity["variantMode"] == "only" && rows(&entity["variants"]).is_empty() && !name.is_empty() {
                entity["variantMode"] = json!("independent");
            }
            if entity["variantMode"] != "only" { entity["baseName"] = json!(name); }
        }
        for variant in entity["variants"].as_array_mut().into_iter().flatten() { read(variant, false)?; }
        self.read_relations(&mut entity, cx)?;
        Ok(entity)
    }
}

#[cfg(test)]
mod tests;
