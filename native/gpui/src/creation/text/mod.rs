//! Text workbench: project text assets share the asset folders, tags, links and history.
mod editor;
mod library;
mod outline;
mod rich;

use outline::*;

use super::*;
use gpui::Focusable;
use gpui_base::input::TextareaState;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode { #[default] Code, Render }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum TextSize { Small, #[default] Medium, Large }

impl TextSize {
    pub(super) fn px(self) -> f32 {
        match self { Self::Small => 18., Self::Medium => 20., Self::Large => 23. }
    }
    pub(super) fn line_height(self) -> f32 { (self.px() * 1.65).round() }
    pub(super) fn smaller(self) -> Option<Self> {
        match self { Self::Small => None, Self::Medium => Some(Self::Small), Self::Large => Some(Self::Medium) }
    }
    pub(super) fn larger(self) -> Option<Self> {
        match self { Self::Small => Some(Self::Medium), Self::Medium => Some(Self::Large), Self::Large => None }
    }
}

const OUTLINE_TEMPLATE: &str = r#"# 故事名

## 一句话梗概
用一两句话概括主角、目标与阻力。

## 主要角色
- **主角**：想要什么？为什么现在必须行动？
- **对手**：阻止主角的理由是什么？

## 故事脉络
1. **开端**：日常被打破
2. **发展**：承诺与考验
3. **转折**：中点与失去
4. **高潮**：抉择与代价
5. **结局**：新的平衡

## 章节大纲
### 第一章
- 场景：
- 事件：
- 变化：
"#;

const SCRIPT_TEMPLATE: &str = r#"# 片名

**类型**：

**一句话梗概**：

## 人物
- 角色名：外貌、欲望、秘密

## 第一场
**内景 · 地点 · 日**

（场景与动作描写）

**角色名**

（情绪或动作）

台词。

## 第二场
**外景 · 地点 · 夜**

（场景与动作描写）
"#;

const OUTLINE_TEMPLATE_EN: &str = r#"# Story title

## One-line premise
Summarize the protagonist, goal and opposition in one or two sentences.

## Main characters
- **Protagonist**: What do they want? Why must they act now?
- **Opposition**: Why do they stand in the way?

## Story arc
1. **Beginning**: The ordinary world is disrupted
2. **Development**: Commitments and trials
3. **Turning point**: Midpoint and loss
4. **Climax**: Choice and cost
5. **Ending**: A new balance

## Chapter outline
### Chapter 1
- Scene:
- Events:
- Change:
"#;

const SCRIPT_TEMPLATE_EN: &str = r#"# Title

**Genre**:

**Logline**:

## Characters
- Name: looks, wants, secret

## Scene 1
**INT · LOCATION · DAY**

(Action and setting.)

**CHARACTER**

(parenthetical)

Dialogue.

## Scene 2
**EXT · LOCATION · NIGHT**

(Action and setting.)
"#;

pub(super) fn text_template(key: &str) -> Option<&'static str> {
    let english = crate::i18n::current() == crate::i18n::Language::English;
    match key {
        "outline" => Some(if english { OUTLINE_TEMPLATE_EN } else { OUTLINE_TEMPLATE }),
        "script" => Some(if english { SCRIPT_TEMPLATE_EN } else { SCRIPT_TEMPLATE }),
        _ => None,
    }
}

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
    pub(super) expanded: BTreeSet<String>,
    pub(super) search_query: String,
    pub(super) search_root: String,
    pub(super) selected: String,
    pub(super) loaded: String,
    pub(super) docs: BTreeMap<String, Document>,
    pub(super) drafts: BTreeMap<String, String>,
    pub(super) dirty: bool,
    pub(super) mode: Mode,
    pub(super) editor: Option<Entity<TextareaState>>,
    pub(super) rich: Option<Box<rich::RichDoc>>,
    pub(super) style_palette: Option<NativePalette>,
    pub(super) editor_pending: Option<(String, String)>,
    pub(super) need_read: bool,
    pub(super) pending_read: Option<String>,
    pub(super) pending_save: Option<(String, String)>,
    pub(super) docs_scroll: ScrollHandle,
    pub(super) preview_scroll: ScrollHandle,
    pub(super) font_size: TextSize,
    pub(super) focus_mode: bool,
    stats: WritingStats,
    outline: Vec<OutlineItem>,
    pub(super) outline_open: bool,
    pub(super) outline_active: Option<usize>,
    pub(super) outline_scroll: ScrollHandle,
}

impl Default for Desk {
    fn default() -> Self {
        Self { project: String::new(), folder: "text".into(), expanded: BTreeSet::new(),
            search_query: String::new(), search_root: String::new(), selected: String::new(), loaded: String::new(),
            docs: BTreeMap::new(), drafts: BTreeMap::new(), dirty: false, mode: Mode::Code,
            editor: None, rich: None, style_palette: None, editor_pending: None, need_read: false,
            pending_read: None, pending_save: None, docs_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(), font_size: TextSize::default(), focus_mode: false,
            stats: WritingStats::default(), outline: Vec::new(), outline_open: false, outline_active: None,
            outline_scroll: ScrollHandle::new() }
    }
}

impl CreationPanel {
    pub(super) fn text_reset(&mut self) {
        self.text = Desk::default();
        self.mention = None;
        self.bodies.remove("text.editor");
    }

    pub(super) fn text_step_font(&mut self, size: Option<TextSize>, cx: &mut Context<Self>) {
        let Some(size) = size else { return; };
        if self.text.font_size == size { return; }
        self.text.font_size = size;
        cx.notify();
    }

    pub(super) fn text_set_focus_mode(&mut self, focus: bool, cx: &mut Context<Self>) {
        if self.text.focus_mode == focus { return; }
        self.text.focus_mode = focus;
        self.mention = None;
        cx.notify();
    }

    fn text_analyze(&mut self, content: &str) {
        (self.text.stats, self.text.outline) = summarize(lines(content));
        if self.text.outline_active.is_some_and(|index| index >= self.text.outline.len()) {
            self.text.outline_active = None;
        }
    }

    pub(super) fn text_toggle_outline(&mut self, cx: &mut Context<Self>) {
        if self.text.outline.is_empty() { return; }
        self.text.outline_open = !self.text.outline_open;
        cx.notify();
    }

    pub(super) fn text_goto(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.text.outline_active = active_outline(&self.text.outline, offset);
        if self.text.mode == Mode::Render && self.text_rich_goto(offset, window, cx) {
            cx.notify();
            return;
        }
        let Some(editor) = self.text.editor.clone() else { return; };
        editor.update(cx, |state, cx| state.set_selected_range(offset..offset, cx));
        let focus = editor.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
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

    pub(super) fn text_toggle_folder(&mut self, id: &str) {
        if !id.starts_with("folder:") || !self.text_folder_in(id) { return; }
        if !self.text.expanded.remove(id) { self.text.expanded.insert(id.to_owned()); }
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
        if !self.text.expanded.is_empty() {
            let stale: Vec<_> = self.text.expanded.iter().filter(|id| !self.text_folder_in(id)).cloned().collect();
            for id in stale { self.text.expanded.remove(&id); }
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
        self.text_analyze(&value);
        self.text.outline_active = None;
        self.text.outline_scroll.set_offset(Default::default());
        self.text.preview_scroll.set_offset(Default::default());
        self.text.editor_pending = Some((id.to_owned(), value));
        self.text.rich = None;
    }

    // Before the next render the shared editor still belongs to the preceding document.
    fn text_current_value(&self, cx: &App) -> Option<String> {
        if let Some((_, value)) = &self.text.editor_pending { return Some(value.clone()); }
        self.text.editor.as_ref().map(|editor| editor.read(cx).value().to_string())
    }

    pub(super) fn text_store_current(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.text.docs.get(&self.text.loaded) else { return; };
        let Some(value) = self.text_current_value(cx) else { return; };
        if value == doc.content {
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
        self.mention = None;
        if self.text.selected != id {
            self.text_store_current(cx);
            self.text.selected = id.to_owned();
            self.text.rich = None;
        }
        if self.text.docs.contains_key(id) {
            if self.text.loaded != id {
                self.text_load_cached(id);
            }
        } else {
            self.text.loaded.clear();
            self.text.dirty = false;
            self.text.editor_pending = None;
            self.text.stats = WritingStats::default();
            self.text.outline.clear();
            self.text.outline_active = None;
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
        let Some(doc) = self.text.docs.get(&id) else { return; };
        let Some(content) = self.text_current_value(cx) else { return; };
        self.text.pending_save = Some((id.clone(), content.clone()));
        self.send("text.save", json!({"assetId": id, "content": content, "base": doc.hash}), cx);
    }

    pub(super) fn text_create(&mut self, name: String, format: String, content: Option<String>, cx: &mut Context<Self>) {
        if !self.ready() || name.trim().is_empty() { return; }
        let folder = if self.text.folder.is_empty() { "text".to_owned() } else { self.text.folder.clone() };
        let mut args = json!({"name": name.trim(), "format": format, "folderId": folder});
        if let Some(content) = content.filter(|content| !content.is_empty()) { args["content"] = json!(content); }
        self.send("text.create", args, cx);
    }

    pub(super) fn text_reload_selected(&mut self, cx: &mut Context<Self>) {
        if !self.ready() || self.text.selected.is_empty() { return; }
        self.mention = None;
        let id = self.text.selected.clone();
        self.text.drafts.remove(&id);
        self.text.docs.remove(&id);
        self.text.rich = None;
        if self.text.loaded == id {
            self.text.loaded.clear();
            self.text.dirty = false;
            self.text.editor_pending = None;
        }
        self.text.stats = WritingStats::default();
        self.text.outline.clear();
        self.text.outline_active = None;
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
                    let current = self.text_current_value(cx);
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
        let (value, cursor) = {
            let state = editor.read(cx);
            (state.value().to_string(), state.selected_range().start)
        };
        self.text_analyze(&value);
        self.text.outline_active = active_outline(&self.text.outline, cursor);
        self.text.dirty = self.text.docs.get(&self.text.loaded).is_some_and(|doc| doc.content != value);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writing_stats_count_chars_lines_paragraphs_and_reading_time() {
        let (stats, _) = summarize(lines("第一章 起\n\n风来了。\n雨落了。\n"));
        assert_eq!(stats.chars, "第一章起风来了。雨落了。".chars().count());
        assert_eq!(stats.lines, 4);
        assert_eq!(stats.paragraphs, 3);
        assert_eq!(stats.minutes, 1);
        assert_eq!(summarize(lines("   \n")).0, WritingStats { chars: 0, lines: 1, paragraphs: 0, minutes: 0 });
    }

    #[test]
    fn outline_combines_markdown_headings_and_chapter_lines() {
        let text = "# 书名\n\n序章 雨\n开场白。\n\n## 第一节\n正文内容\n\n```md\n# 代码里的井号\n```\n\n第十章 归来\n归来的正文。\n\n终章\n";
        let (_, outline) = summarize(lines(text));
        let titles: Vec<_> = outline.iter().map(|item| (item.level, item.title.as_str())).collect();
        assert_eq!(titles, [
            (1, "书名"), (1, "序章 雨"), (2, "第一节"), (2, "第十章 归来"), (1, "终章"),
        ]);
        assert!(text[outline[3].offset..].starts_with("第十章 归来"));
        assert_eq!(outline[3].words, "归来的正文。".chars().count());
        assert_eq!(active_outline(&outline, outline[3].offset + 1), Some(3));
    }

    #[test]
    fn cached_blocks_match_source_counts_and_nested_section_offsets() {
        let blocks = ["# 章", "正文", "## 子节", "~~~\n# 内容\n~~~", "# 末章", ""];
        let text = blocks.join("\n");
        let (stats, outline) = summarize(blocks.iter().flat_map(|s| lines(s)));
        assert_eq!(summarize(lines(&text)), (stats.clone(), outline.clone()));
        assert_eq!(stats.lines, text.lines().count());
        assert_eq!(outline.len(), 3);
        assert_eq!(outline[0].words, 2 + 4 + 9);
        assert_eq!(outline[1].words, 9);
        assert_eq!(outline[2].offset, text.find("# 末章").unwrap());
    }

    #[test]
    fn chapter_lines_need_a_short_heading_shape() {
        assert_eq!(chapter_heading("第一章 初遇").unwrap().0, 2);
        assert_eq!(chapter_heading("第二卷 风起").unwrap().0, 1);
        assert_eq!(chapter_heading("番外 雪夜").unwrap().0, 1);
        assert_eq!(chapter_heading("Chapter 1: Meeting").unwrap().0, 2);
        assert!(chapter_heading("第一章讲的是一个很长的故事，一直讲到天亮。").is_none());
        assert!(chapter_heading("第一章的起点").is_none());
    }

    #[test]
    fn story_templates_are_markdown_documents_with_headings() {
        for key in ["outline", "script"] {
            let content = text_template(key).unwrap();
            assert!(content.starts_with("# "));
            assert!(summarize(lines(content)).1.len() >= 2);
        }
        assert_eq!(text_template("blank"), None);
    }
}
