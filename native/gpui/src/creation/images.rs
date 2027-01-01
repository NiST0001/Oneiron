//! Image editing, references, gallery and result selection.
use oneiron_native_dev::scroll::SmoothViewport;
use super::*;
use crate::controls::StatusHint;
use oneiron_native_dev::row_band::RowBand;

mod canvas;
mod parameters;
use super::jobs::{confirmation, focused_job, is_job_result, job_page, redraft, requested};

pub(super) fn toggle(list: &mut Value, item: &Value) {
    if let Some(items) = list.as_array_mut() {
        if items.contains(item) { items.retain(|v| v != item); }
        else { items.push(item.clone()); }
    } else { *list = json!([item]); }
}

enum LookTarget {
    Image,
    Director { scope: String, single: bool },
    Cover(Value),
}

pub(super) struct Look<'a> {
    pub(super) title: String,
    pub(super) reference: Value,
    pub(super) entity: &'a Value,
    pub(super) variant: Option<&'a Value>,
}

pub(super) fn looks(project: &Value) -> Vec<Look<'_>> {
    let mut choices = Vec::new();
    for entity in rows(&project["entities"]) {
        let name = label(&entity["name"]);
        if entity["variantMode"] != "only" {
            choices.push(Look { title: format!("@{name}·{}", entities::look_name(entity, entity)), reference: json!({"entityId":entity["id"]}),
                entity, variant: None });
        }
        for variant in rows(&entity["variants"]) {
            choices.push(Look { title: format!("@{name}·{}", label(&variant["name"])),
                reference: json!({"entityId":entity["id"],"variantId":variant["id"]}), entity, variant: Some(variant) });
        }
    }
    choices
}

pub(super) fn image_index(project: &Value, history: &[usize], selected: &str) -> Option<usize> {
    let assets = &project["assets"];
    if let Some(job) = focused_job(project, selected) {
        if job["status"] != "done" || job["input"]["kind"] != "image" { return None; }
        return history.iter().copied().find(|&i| is_job_result(job, &assets[i]));
    }
    history.iter().copied().find(|&i| assets[i]["id"] == selected).or_else(|| history.first().copied())
}

enum ImageGrid {
    Gallery(String),
    References(std::collections::BTreeSet<String>),
}

// A prompt reference is a binding, not a manual selection in the picker.
fn reference_tile(image: &Value, marked: &std::collections::BTreeSet<String>, id: &Value, title: String) -> (String, bool) {
    if let Some(n) = rows(&image["assetIds"]).iter().position(|key| key == id) {
        (format!("{} · {title}", n + 1), image["pickImages"] == true)
    } else if marked.contains(label(id)) {
        (format!("@ · {title}"), false)
    } else { (title, false) }
}

pub(super) fn media_title(kind: &str) -> &str {
    match kind { "image" => crate::i18n::tr("图像"), "video" => crate::i18n::tr("视频"), "audio" => crate::i18n::tr("音频"), "text" => crate::i18n::tr("文本"), other => other }
}

impl CreationPanel {
    // Card numbers are project asset indices. Metadata edits change updatedAt,
    // while batch imports can share a timestamp.
    pub(super) fn gallery_images(&self) -> impl Iterator<Item = (usize, &Value)> {
        self.page_assets().rev().filter(|(_, asset)| asset["kind"] == "image")
    }

    // Direct replies and background deliveries both publish the completed job and its originals.
    pub(super) fn select_delivered_image(&mut self, payload: &Value) {
        let active = self.page == CreationPage::Images;
        if active && self.jobs_visible() || !active && self.image_editor.is_none() { return; }
        let before = &self.data["project"];
        let project = &payload["project"];
        let mut output = payload["imageOutputId"].as_str();
        if project.is_object() {
            if project["id"] != before["id"] { return; }
            let done: std::collections::BTreeSet<_> = rows(&before["jobs"]).iter()
                .filter(|j| j["status"] == "done").map(studio::id).collect();
            let fresh: Vec<_> = rows(&project["jobs"]).iter().filter(|j| j["status"] == "done"
                && job_page(j) == CreationPage::Images && !done.contains(studio::id(j))).collect();
            if fresh.is_empty() && output.is_none() { return; }
            output = rows(&project["assets"]).iter().rev().find(|a| a["kind"] == "image"
                && assets::in_folder(a, "output:image") && fresh.iter().any(|j| is_job_result(j, a)))
                .map(studio::id).or(output);
        }
        let Some(id) = output else { return };
        if active {
            self.form["assetFolder"] = Value::Null;
            self.form["browserFolder"] = Value::Null;
            self.form["moduleFolders"] = Value::Null;
            self.form["attachImage"] = Value::Null;
            self.form["frameDestinations"] = Value::Null;
            self.selected = id.to_owned();
        } else if let Some(editor) = &mut self.image_editor {
            editor.selected = id.to_owned();
        }
        self.asset_grid.gallery.scroll.set_offset(Default::default());
    }

    // Keep the current inputs while visiting the project's references or entities.
    pub(super) fn park_image_editor(&mut self) {
        let mut values = json!({});
        for key in ["image", "provider", "compareImage"] {
            values[key] = self.form[key].take();
        }
        let mut fields = std::mem::take(&mut self.fields);
        fields.retain(|key, _| key.starts_with("image."));
        self.image_editor = Some(ImageEditor {
            values, fields, prompt: self.bodies.remove("image.prompt"), selected: std::mem::take(&mut self.selected),
        });
    }

    fn reset_image_editor(&mut self) {
        for key in ["image", "provider"] { self.form[key] = Value::Null; }
        self.fields.retain(|key, _| !key.starts_with("image."));
        self.bodies.remove("image.prompt");
    }

    fn image_references(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let image = &self.form["image"];
        let project = &self.data["project"];
        let prompt = self.value("image.prompt", cx);
        let mut references = Vec::new();
        for id in rows(&image["assetIds"]) {
            if !references.contains(id) { references.push(id.clone()); }
        }
        let marked = links::referenced_images(project, &prompt);
        for key in &marked {
            if !references.iter().any(|id| id == key) { references.push(json!(key)); }
        }
        let ids = references.as_slice();
        let entities = rows(&image["entities"]);
        let mut controls = style::actions();
        for (key, title, count) in [("pickImages", crate::i18n::tr("参考图"), ids.len()), ("pickLooks", crate::i18n::tr("引用实体"), entities.len())] {
            let open = image[key] == true;
            let mut text = format!("{} {title}", if open { "▾" } else { "＋" });
            if count > 0 { text.push_str(&format!(" · {count}")); }
            let toggle = self.action(format!("image-{key}"), &text, window, cx,
                move |this, _| this.form["image"][key] = json!(!open));
            controls = controls.child(studio::active(toggle, open, self.palette, window, cx));
        }
        let toolbar = self.asset_receiver(style::actions().justify_between().child(controls), cx, |this, ids, _, _, cx| {
            let assets = &this.data["project"]["assets"];
            let refs = &mut this.form["image"]["assetIds"];
            for id in ids {
                if let Some(a) = studio::find(assets, id) && a["kind"] == "image" && !rows(refs).contains(&a["id"]) {
                    toggle(refs, &a["id"]);
                }
            }
            cx.notify();
        });
        let mut body = div().min_w_0().flex().flex_col().gap_2().child(toolbar);
        if image["pickImages"] == true || !ids.is_empty() {
            let items = rows(&project["assets"]).iter().enumerate().filter_map(|(i, a)|
                (a["kind"] == "image" && (ids.contains(&a["id"])
                    || image["pickImages"] == true && (assets::in_folder(a, assets::IMAGE_FOLDER) || assets::in_folder(a, "output:image")))).then_some(i)).collect();
            body = body.child(div().id("image-references").w_full().max_h(px(258.)).smooth_y(window, cx, Some(&self.asset_grid.references.scroll))
                .flex().flex_col().child(self.image_grid(items, ImageGrid::References(marked), window, cx)));
            for id in ids.iter().filter(|id| !rows(&project["assets"]).iter().any(|a| a["id"] == **id && a["kind"] == "image")) {
                let id = id.clone();
                body = body.child(self.action(format!("image-missing-{id}"), &crate::tr_format!("移除缺失的参考图 · {}", "Remove missing reference · {}", label(&id)),
                    window, cx, move |this, _| toggle(&mut this.form["image"]["assetIds"], &id)));
            }
            body = body.child(style::actions()
                .child(self.action("image-assets", crate::i18n::tr("打开素材库"), window, cx, |this, cx| this.show(CreationPage::Assets, cx)))
                .child(studio::caption(if prompt.contains("@【") { crate::i18n::tr("删除描述里的 @ 素材标记可取消对应引用。") } else { crate::i18n::tr("手选图片与实体图片一起提交。") }, self.palette)));
        }
        if image["pickLooks"] == true || !entities.is_empty() {
            body = body.child(div().id("image-looks").max_h(px(258.)).smooth_y(window, cx, None).flex().flex_col()
                .child(self.look_picker(None, false, image["pickLooks"] == true, "", window, cx).flex_none()))
                .child(self.action("image-entities", crate::i18n::tr("管理实体"), window, cx, |this, cx| this.show(CreationPage::Entities, cx)));
        }
        body
    }

    pub(super) fn look_picker(&self, owner: Option<&str>, single: bool, open: bool, query: &str,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let draft = owner.map_or(&self.form["image"], |key| &self.form[key]["draft"]);
        let selected = if single { draft.get("entity").filter(|v| v.is_object()).map(std::slice::from_ref).unwrap_or_default() }
            else { rows(&draft["entities"]) };
        let mut body = div().flex().flex_col().gap_1().min_w_0();
        if !open && selected.is_empty() { return body; }
        let all = looks(&self.data["project"]);
        let mut buttons = style::actions().gap_1();
        for (i, item) in selected.iter().enumerate() {
            if let Some(look) = all.iter().find(|look| &look.reference == item) {
                body = body.child(self.look_summary(look.entity, look.variant, &format!("{}. {}", i + 1, look.title), cx));
            } else {
                let item = item.clone();
                let key = owner.map(str::to_owned);
                buttons = buttons.child(self.action(format!("{owner:?}missing-{item}"), crate::i18n::tr("移除失效引用"), window, cx, move |this, cx| {
                    let draft = match &key { Some(key) => &mut this.form[key]["draft"], None => &mut this.form["image"] };
                    if single { draft["entity"] = Value::Null; } else { toggle(&mut draft["entities"], &item); }
                    if key.is_some() { this.property_changed(cx); }
                }));
            }
        }
        let mut found = false;
        for mut look in all {
            let checked = selected.contains(&look.reference);
            if !checked && !open { continue; }
            let voice = entities::effective_text(look.entity, look.variant, "voice");
            if !voice.is_empty() { look.title.push_str(&format!(" · {voice}")); }
            if !checked && !look.title.to_lowercase().contains(query) { continue; }
            found = true;
            let target = owner.map_or(LookTarget::Image, |scope| LookTarget::Director { scope: scope.to_owned(), single });
            buttons = buttons.child(self.look_action(look, target, checked, window, cx));
        }
        if !found && open { body = body.child(creation_hint(crate::i18n::tr("暂无匹配实体。"), self.palette)); }
        body.child(buttons)
    }

    fn look_action(&self, look: Look<'_>, target: LookTarget, selected: bool,
        window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let reference = look.reference;
        let title = if selected { format!("✓ {}", look.title) } else { look.title };
        let mut hint = crate::tr_format!("{title}\n实体：{}", "{title}\nEntity: {}", label(&reference["entityId"]));
        if let Some(id) = reference["variantId"].as_str() { hint.push_str(&crate::tr_format!("\n变体：{id}", "\nVariant: {id}")); }
        let hint = gpui::SharedString::from(hint);
        let tip = links::look_link(&self.data["project"], look.entity, look.variant);
        let key = match &target {
            LookTarget::Image => "image",
            LookTarget::Director { scope, .. } => scope,
            LookTarget::Cover(_) => "cover",
        };
        self.action(format!("{key}look-{reference}"), &title, window, cx, move |this, cx| match &target {
            LookTarget::Cover(output) => this.attach_image(&reference, output, cx),
            LookTarget::Image => toggle(&mut this.form["image"]["entities"], &reference),
            LookTarget::Director { scope, single } => {
                let draft = &mut this.form[scope]["draft"];
                if *single { draft["entity"] = if selected { Value::Null } else { reference.clone() }; }
                else { toggle(&mut draft["entities"], &reference); }
                this.property_changed(cx);
            }
        }).selected(selected).when(selected, |b| b.underline()).accessibility_label(hint.to_string())
            .tooltip(move |_, cx| cx.new(|_| tip.clone()).into()).into_any_element()
    }

    fn image_grid(&self, items: Vec<usize>, source: ImageGrid, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let owner = cx.weak_entity();
        let (surface, zoom, keys) = match &source {
            ImageGrid::Gallery(_) => (assets::Surface::Gallery, &self.asset_grid.gallery, "gallery-keys"),
            ImageGrid::References(_) => (assets::Surface::References, &self.asset_grid.references, "ref-keys"),
        };
        let scroll = zoom.scroll.clone();
        let side = zoom.sample(surface, &scroll, items.len(), self.palette, window, cx);
        let band = RowBand::squares(items.len(), side, surface.gap(), move |visible, grid, window, cx| {
            owner.update(cx, |view, cx| {
                surface.measure(view, grid, items.len(), &scroll);
                let current = match &source { ImageGrid::Gallery(id) => Some(id.as_str()), _ => None };
                let nav = keyboard::Grid::new(keys, items.len(), grid, &scroll, &mut view.keys);
                visible.map(|i| nav.cell(i, window, cx, |handle, moved, window, cx| {
                    let asset = &view.data["project"]["assets"][items[i]];
                    if moved.is_some() && current.is_some() {
                        view.select_gallery_asset(studio::id(asset).to_owned(), current);
                    }
                    let asset = &view.data["project"]["assets"][items[i]];
                    let mut title = format!("#{} · {}", items[i] + 1, label(&asset["name"]));
                    let (title, selected) = match &source {
                        ImageGrid::Gallery(id) => {
                            let pinned = asset["id"] == view.form["compareImage"];
                            if pinned { title = crate::tr_format!("对照 {title}", "Compare {title}"); }
                            (title, pinned || label(&asset["id"]) == id)
                        }
                        ImageGrid::References(marked) => reference_tile(&view.form["image"], marked, &asset["id"], title),
                    };
                    view.image_tile(asset, current, &title, selected, grid.bounds(i).size.width.as_f32(), handle, window, cx)
                })).collect()
            }).unwrap_or_default()
        });
        surface.content(band, &zoom.scroll, cx)
    }

    fn select_gallery_asset(&mut self, id: String, current: Option<&str>) {
        if let Some(swap) = current.filter(|s| !s.is_empty() && self.form["compareImage"] == id) { self.form["compareImage"] = json!(swap); }
        self.form["attachImage"] = Value::Null;
        self.form["frameDestinations"] = Value::Null;
        self.selected = id;
    }

    fn image_tile(&self, asset: &Value, current: Option<&str>, title: &str, selected: bool, side: f32, handle: &gpui::FocusHandle,
        window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.palette;
        let history = current.is_some();
        let current = current.map(str::to_owned);
        let enabled = self.ready();
        let asset_id = label(&asset["id"]).to_owned();
        let id = ElementId::from(format!("image-tile-{history}-{asset_id}"));
        let hint = gpui::SharedString::from(format!("{title} · {}", label(&asset["path"])));
        let picking = !history && self.form["image"]["pickImages"] == true;
        let referenced = !history && (selected || !picking || title.starts_with("@ · "));
        let thumb = self.thumb(label(&asset["thumbnail"]), (side - 16.).max(1.), (side - 42.).max(1.));
        let thumb = if referenced && picking {
            self.linked(thumb.id(format!("reference-image-{asset_id}")), links::asset_link(asset), cx).into_any_element()
        } else { thumb.into_any_element() };
        let tip = links::asset_link(asset);
        let button = style::selection_card(Button::new(id.clone()).track_focus(handle).disabled(!enabled)
            .when(enabled, |b| b.cursor_pointer()).focus_visible(|s| s.underline())
            .accessibility_label(hint.clone()).tooltip(move |_, cx| if history {
                cx.new(|_| StatusHint(hint.clone(), p == NativePalette::Contrast)).into()
            } else { cx.new(|_| tip.clone()).into() }), selected, p)
            .overflow_hidden().p(px(8.)).gap_1()
            .child(thumb)
            .child(div().w_full().text_left().truncate().text_size(type_px(15.)).line_height(px(20.))
                .text_color(motion::asset_ink(&id, selected, p, window, cx)).child(title.to_owned()));
        let button = if history { self.module_asset_menu(button, Some(asset), cx) } else { self.reference_menu(button, asset, cx) };
        let button = self.asset_source(button, asset, cx);
        self.asset_feedback(button, id, selected, window, cx)
            .on_click(cx.listener(move |this, event, window, cx| {
                if !this.ready() || !crate::controls::primary_activation(event) { return; }
                if history {
                    this.select_gallery_asset(asset_id.clone(), current.as_deref());
                } else if picking { toggle(&mut this.form["image"]["assetIds"], &json!(asset_id)); }
                else { this.view_original(&asset_id, window, cx); }
                cx.stop_propagation();
                cx.notify();
            })).with_images().into_any_element()
    }

    pub(super) fn reuse_image(&self, job: &Value, source: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = label(&job["id"]).to_owned();
        let mut actions = style::actions();
        if !rows(&job["input"]["entities"]).is_empty() {
            let refs = job["input"]["entities"].clone();
            actions = actions.child(self.action(format!("reuse-looks-{source}-{id}"), crate::i18n::tr("加入这些实体"), window, cx, move |this, _| {
                let selected = &mut this.form["image"]["entities"];
                for reference in rows(&refs) {
                    if !rows(selected).contains(reference) { toggle(selected, reference); }
                }
                this.show_jobs(false);
            }));
        }
        actions.child(self.action(format!("reuse-image-{source}-{id}"), &crate::tr_format!("复用生成参数", "Reuse settings"), window, cx, move |this, _| {
            let Some(job) = focused_job(&this.data["project"], &id) else { return; };
            let input = redraft::redraft_input(job);
            this.show_jobs(false);
            this.reset_image_editor();
            let service = label(&input["provider"]);
            this.form["provider"] = if providers::visual(service).is_some() { input["provider"].clone() } else { Value::Null };
            for key in ["prompt", "assetIds", "entities"] { this.form["image"][key] = input[key].clone(); }
            if this.form["provider"].is_string() {
                for key in ["model", "ratio", "resolution", "effort", "size", "quality", "seed", "options"] {
                    this.form["image"][service][key] = input[key].clone();
                }
            }
        }))
    }

    fn attach_image(&mut self, look: &Value, output: &Value, cx: &mut Context<Self>) {
        let Some(mut entity) = rows(&self.data["project"]["entities"]).iter()
            .find(|e| e["id"] == look["entityId"]).cloned() else { return; };
        let mut ids = rows(&entity["assetIds"]).to_vec();
        let target = if let Some(id) = look["variantId"].as_str() {
            let Some(variant) = entity["variants"].as_array_mut().and_then(|variants|
                variants.iter_mut().find(|v| v["id"] == id)) else { return; };
            if variant["assetIds"].is_array() { ids = rows(&variant["assetIds"]).to_vec(); }
            variant
        } else { &mut entity };
        if !ids.contains(output) { ids.push(output.clone()); }
        target["assetIds"] = Value::Array(ids);
        self.send("entities.save", json!({"entity":entity}), cx);
    }
}

#[cfg(test)]
mod tests;
