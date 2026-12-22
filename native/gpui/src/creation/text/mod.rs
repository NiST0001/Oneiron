//! Text workbench: project text assets share the asset folders, tags, links and history.
mod editor;
mod library;

use super::*;
use gpui_base::input::TextareaState;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode { #[default] Edit, Split, Preview }

#[derive(Clone)]
pub(super) struct Document {
    pub(super) format: String,
    pub(super) content: String,
    pub(super) hash: String,
    pub(super) line_ending: String,
    pub(super) updated_at: u64,
}

pub(in crate::creation) struct Desk {
    pub(super) project: String,
    pub(super) folder: String,
    pub(super) selected: String,
    pub(super) loaded: String,
    pub(super) docs: BTreeMap<String, Document>,
    pub(super) drafts: BTreeMap<String, String>,
    pub(super) dirty: bool,
    pub(super) mode: Mode,
    pub(super) editor: Option<Entity<TextareaState>>,
    pub(super) style_palette: Option<NativePalette>,
    pub(super) editor_pending: Option<(String, String)>,
    pub(super) need_read: bool,
    pub(super) pending_read: Option<String>,
    pub(super) pending_save: Option<(String, String)>,
    pub(super) docs_scroll: ScrollHandle,
    pub(super) preview_scroll: ScrollHandle,
}

impl Default for Desk {
    fn default() -> Self {
        Self { project: String::new(), folder: "text".into(), selected: String::new(), loaded: String::new(),
            docs: BTreeMap::new(), drafts: BTreeMap::new(), dirty: false, mode: Mode::Edit,
            editor: None, style_palette: None, editor_pending: None, need_read: false,
            pending_read: None, pending_save: None, docs_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new() }
    }
}

impl CreationPanel {
    pub(super) fn text_reset(&mut self) {
        self.text = Desk::default();
    }

    pub(super) fn text_folder_in(&self, id: &str) -> bool {
        if id == "text" { return true; }
        if !id.starts_with("folder:") { return false; }
        let mut key = id.to_owned();
        for _ in 0..64 {
            let Some(item) = studio::find(&self.data["assetTree"], &key) else { return false; };
            let parent = label(&item["parent"]).to_owned();
            if parent == "text" { return true; }
            if parent.is_empty() || parent == "group:text" { return false; }
            key = parent;
        }
        false
    }

    pub(super) fn text_visit_folder(&mut self, id: &str) {
        let target = if id.is_empty() || id == "group:text" { "text" } else { id };
        if !self.text_folder_in(target) { return; }
        self.text.folder = target.to_owned();
        self.form["pickedFolder"] = Value::Null;
        self.form["createdFolder"] = Value::Null;
        self.text.docs_scroll.set_offset(Default::default());
    }

    pub(super) fn text_sync_project(&mut self) {
        let project_id = label(&self.data["project"]["id"]).to_owned();
        if project_id.is_empty() { return; }
        if self.text.project != project_id {
            let selected = std::mem::take(&mut self.text.selected);
            self.text = Desk::default();
            self.text.project = project_id;
            self.text.selected = selected;
            self.text.need_read = !self.text.selected.is_empty();
        }
        if self.text.docs.is_empty() && self.text.selected.is_empty() && self.text.loaded.is_empty() && self.text.pending_read.is_none() {
            return;
        }
        let assets = rows(&self.data["project"]["assets"]);
        let ids: BTreeSet<_> = assets.iter().filter(|a| a["kind"] == "text")
            .map(|a| label(&a["id"]).to_owned()).collect();
        let missing: Vec<_> = self.text.docs.keys().filter(|id| !ids.contains(*id)).cloned().collect();
        for id in missing {
            self.text.docs.remove(&id);
            self.text.drafts.remove(&id);
            if self.text.loaded == id {
                self.text.loaded.clear();
                self.text.dirty = false;
                self.text.editor_pending = None;
            }
            if self.text.selected == id { self.text.need_read = true; }
        }
        let mut stale = Vec::new();
        for asset in assets.iter().filter(|a| a["kind"] == "text") {
            let id = label(&asset["id"]).to_owned();
            let updated = asset["updatedAt"].as_u64().unwrap_or(0);
            let changed = if let Some(doc) = self.text.docs.get_mut(&id) {
                let format = label(&asset["textFormat"]).to_owned();
                if !format.is_empty() { doc.format = format; }
                updated != 0 && doc.updated_at != updated
            } else { false };
            if changed {
                let dirty = id == self.text.loaded && self.text.dirty;
                if !dirty && !self.text.drafts.contains_key(&id) { stale.push(id); }
            }
        }
        for id in stale {
            self.text.docs.remove(&id);
            if self.text.loaded == id {
                self.text.loaded.clear();
                self.text.dirty = false;
                self.text.editor_pending = None;
            }
            if self.text.selected == id { self.text.need_read = true; }
        }
        if !self.text.selected.is_empty() && !ids.contains(&self.text.selected) {
            self.text.selected.clear();
            self.text.need_read = false;
        }
        if self.text.selected.is_empty() && !self.text.loaded.is_empty() && !ids.contains(&self.text.loaded) {
            self.text.loaded.clear();
            self.text.dirty = false;
            self.text.editor_pending = None;
        }
        if self.text.selected == self.text.loaded && self.text.dirty && !self.text.docs.contains_key(&self.text.loaded) {
            self.text.drafts.remove(&self.text.loaded);
            self.text.loaded.clear();
            self.text.dirty = false;
            self.text.editor_pending = None;
        }
        if !self.text.selected.is_empty() && !self.text.docs.contains_key(&self.text.selected)
            && self.text.pending_read.is_none() && self.text.pending_save.is_none() {
            self.text.need_read = true;
        }
        if !self.text.folder.is_empty() && self.text.folder != "text" && !self.text_folder_in(&self.text.folder) {
            self.text.folder = "text".into();
        }
    }

    fn text_load_cached(&mut self, id: &str) {
        let Some(doc) = self.text.docs.get(id).cloned() else { return; };
        let (value, dirty) = match self.text.drafts.get(id) {
            Some(draft) => (draft.clone(), true),
            None => (doc.content.clone(), false),
        };
        self.text.loaded = id.to_owned();
        self.text.dirty = dirty;
        self.text.need_read = false;
        self.text.editor_pending = Some((id.to_owned(), value));
    }

    pub(super) fn text_store_current(&mut self, cx: &mut Context<Self>) {
        if self.text.loaded.is_empty() { return; }
        let content = match self.text.docs.get(&self.text.loaded) { Some(doc) => doc.content.clone(), None => return };
        let Some(editor) = self.text.editor.clone() else { return; };
        let value = editor.read(cx).value().to_string();
        if value == content {
            self.text.drafts.remove(&self.text.loaded);
            self.text.dirty = false;
        } else {
            self.text.drafts.insert(self.text.loaded.clone(), value);
            self.text.dirty = true;
        }
    }

    pub(super) fn text_select(&mut self, id: &str, cx: &mut Context<Self>) {
        let is_text = studio::find(&self.data["project"]["assets"], id).is_some_and(|asset| asset["kind"] == "text");
        if !is_text { return; }
        self.selected = id.to_owned();
        if self.text.selected != id {
            self.text_store_current(cx);
            self.text.selected = id.to_owned();
        }
        if self.text.docs.contains_key(id) {
            if self.text.loaded != id || self.text.editor_pending.is_none() {
                self.text_load_cached(id);
            }
        } else {
            self.text.loaded.clear();
            self.text.dirty = false;
            self.text.editor_pending = None;
            self.text.need_read = true;
            self.text_request_read(cx);
        }
        cx.notify();
    }

    pub(super) fn text_request_read(&mut self, cx: &mut Context<Self>) {
        if !self.ready() || self.page != CreationPage::Text || !self.text.need_read
            || self.text.selected.is_empty() || self.text.pending_read.is_some() { return; }
        let id = self.text.selected.clone();
        if !self.text.docs.contains_key(&id) {
            self.text.loaded.clear();
            self.text.dirty = false;
            self.text.editor_pending = None;
        }
        self.text.need_read = false;
        self.text.pending_read = Some(id.clone());
        self.send("text.read", json!({"assetId": id}), cx);
    }

    pub(super) fn text_resume(&mut self, cx: &mut Context<Self>) {
        if self.page == CreationPage::Text && self.ready() {
            self.text_request_read(cx);
        }
    }

    pub(super) fn text_save(&mut self, cx: &mut Context<Self>) {
        if !self.ready() || self.page != CreationPage::Text || !self.text.dirty { return; }
        let id = self.text.loaded.clone();
        if id.is_empty() || id != self.text.selected { return; }
        let Some(doc) = self.text.docs.get(&id).cloned() else { return; };
        let Some(editor) = self.text.editor.clone() else { return; };
        let content = editor.read(cx).value().to_string();
        self.text.pending_save = Some((id.clone(), content.clone()));
        self.send("text.save", json!({"assetId": id, "content": content, "base": doc.hash}), cx);
    }

    pub(super) fn text_create(&mut self, name: String, format: String, cx: &mut Context<Self>) {
        if !self.ready() || name.trim().is_empty() { return; }
        let folder = if self.text.folder.is_empty() { "text".to_owned() } else { self.text.folder.clone() };
        self.send("text.create", json!({"name": name.trim(), "format": format, "folderId": folder}), cx);
    }

    pub(super) fn text_reload_selected(&mut self, cx: &mut Context<Self>) {
        if !self.ready() || self.text.selected.is_empty() { return; }
        let id = self.text.selected.clone();
        self.text.drafts.remove(&id);
        self.text.docs.remove(&id);
        if self.text.loaded == id {
            self.text.loaded.clear();
            self.text.dirty = false;
            self.text.editor_pending = None;
        }
        self.text.need_read = true;
        self.text_request_read(cx);
        cx.notify();
    }

    pub(super) fn open_text_asset(&mut self, id: &str, cx: &mut Context<Self>) {
        let folder = studio::find(&self.data["project"]["assets"], id)
            .and_then(|asset| asset["folderId"].as_str()).filter(|folder| self.text_folder_in(folder)).map(str::to_owned);
        if self.page != CreationPage::Text {
            self.switch_page(CreationPage::Text, id, None);
        }
        if self.text.project.is_empty() && let Some(project) = self.data["project"]["id"].as_str() {
            self.text.project = project.to_owned();
        }
        if let Some(folder) = folder { self.text.folder = folder; }
        self.form["assetIds"] = json!({(id):true});
        self.text.selected = id.to_owned();
        self.text.need_read = true;
        self.text_select(id, cx);
        cx.notify();
    }

    pub(super) fn text_after_reply(&mut self, op: &str, cx: &mut Context<Self>) {
        self.text_sync_project();
        match op {
            "text.read" => {
                self.text.pending_read = None;
                let value = std::mem::take(&mut self.data["text"]);
                if !value.is_object() { return; }
                let id = label(&value["assetId"]).to_owned();
                if id.is_empty() { return; }
                let updated_at = rows(&self.data["project"]["assets"]).iter()
                    .find(|a| label(&a["id"]) == id.as_str()).and_then(|a| a["updatedAt"].as_u64()).unwrap_or(0);
                let doc = Document {
                    format: label(&value["format"]).to_owned(), content: label(&value["content"]).to_owned(),
                    hash: label(&value["hash"]).to_owned(), line_ending: label(&value["lineEnding"]).to_owned(),
                    updated_at,
                };
                self.text.docs.insert(id.clone(), doc);
                if self.text.selected == id { self.text_load_cached(&id); }
            }
            "text.save" => {
                let pending = self.text.pending_save.take();
                let value = std::mem::take(&mut self.data["text"]);
                let Some((id, sent)) = pending else { return; };
                let asset = rows(&self.data["project"]["assets"]).iter()
                    .find(|a| label(&a["id"]) == id.as_str()).cloned();
                if value.is_object() {
                    if let Some(doc) = self.text.docs.get_mut(&id) {
                        doc.content = sent.clone();
                        let hash = label(&value["hash"]).to_owned();
                        if !hash.is_empty() { doc.hash = hash; }
                        let ending = label(&value["lineEnding"]).to_owned();
                        if !ending.is_empty() { doc.line_ending = ending; }
                        if let Some(asset) = &asset {
                            doc.updated_at = asset["updatedAt"].as_u64().unwrap_or(doc.updated_at);
                            let format = label(&asset["textFormat"]).to_owned();
                            if !format.is_empty() { doc.format = format; }
                        }
                    }
                }
                if self.text.loaded == id {
                    let current = self.text.editor.as_ref().map(|e| e.read(cx).value().to_string());
                    if current.as_deref() == Some(sent.as_str()) {
                        self.text.dirty = false;
                        self.text.drafts.remove(&id);
                    } else if let Some(current) = current {
                        self.text.dirty = true;
                        self.text.drafts.insert(id, current);
                    }
                }
            }
            "text.create" => {
                let value = std::mem::take(&mut self.data["text"]);
                let id = label(&value["assetId"]).to_owned();
                if id.is_empty() { return; }
                self.form["textNew"] = Value::Null;
                self.form["assetIds"] = json!({(id.clone()):true});
                self.text_store_current(cx);
                self.text.selected = id;
                self.text.need_read = true;
            }
            _ => {}
        }
    }

    pub(super) fn text_failed(&mut self, op: &str) {
        match op {
            "text.read" => {
                self.text.pending_read = None;
                self.text.need_read = false;
            }
            "text.save" => { self.text.pending_save = None; }
            _ => {}
        }
    }

    pub(super) fn text_editor_events(&mut self, editor: &Entity<TextareaState>, cx: &mut Context<Self>) {
        if self.text.editor.as_ref() != Some(editor) { return; }
        if self.text.loaded.is_empty() || self.text.loaded != self.text.selected { return; }
        self.text.dirty = true;
        cx.notify();
    }
}

pub(super) fn format_label(format: &str) -> &str {
    match format {
        "markdown" => "Markdown", "plain" => "TXT", "rst" => "reStructuredText", "org" => "Org",
        "asciidoc" => "AsciiDoc", "latex" => "LaTeX", "csv" => "CSV", "tsv" => "TSV",
        "json" => "JSON", "yaml" => "YAML", "toml" => "TOML", "xml" => "XML",
        "html" => "HTML", "srt" => "SRT", "vtt" => "VTT", "code" => crate::i18n::tr("代码"),
        _ => crate::i18n::tr("文本"),
    }
}

pub(super) fn short_badge(path: &str, format: &str) -> String {
    if let Some(ext) = std::path::Path::new(path).extension().and_then(|e| e.to_str()) {
        let upper = ext.to_uppercase();
        if !upper.is_empty() { return upper; }
    }
    match format {
        "markdown" => "MD".into(), "plain" => "TXT".into(), "code" => "TXT".into(),
        "rst" => "RST".into(), "org" => "ORG".into(), "asciidoc" => "ADOC".into(),
        "latex" => "TEX".into(), "html" => "HTML".into(), other => other.to_uppercase(),
    }
}

pub(super) fn is_code_format(format: &str) -> bool {
    matches!(format, "csv" | "tsv" | "json" | "yaml" | "toml" | "xml" | "html" | "srt" | "vtt" | "code")
}
