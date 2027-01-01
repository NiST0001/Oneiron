//! Custom properties and the media editors shared with the main reference slots.
use super::*;

impl CreationPanel {
    pub(super) fn restore_local_field(&mut self, name: &Value) {
        let look = current_look(&mut self.form);
        if let Some(fields) = look["excludedFields"].as_array_mut() {
            fields.retain(|field| field != name);
            if fields.is_empty() { remove_key(look, "excludedFields"); }
        }
    }

    pub(super) fn remove_local_field(&mut self, name: &str) {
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

    pub(super) fn local_field_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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

    pub(super) fn entity_property(&mut self, look: &Value, field: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
    pub(super) fn entity_media(&mut self, look: &Value, name: &str, kind: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
}
