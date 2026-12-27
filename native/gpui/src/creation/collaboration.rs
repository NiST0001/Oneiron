//! Window-only collaboration. Report identities and offsets, never editor contents.
use super::*;
use studio::{find, id};

mod controls;
#[cfg(test)]
mod control_tests;

fn page_name(page: CreationPage) -> &'static str {
    use CreationPage::*;
    match page {
        Assets => "assets", Entities => "entities", Images => "images", Nodes => "nodes",
        Text => "text", Video => "video", Home => "home", Permissions => "permissions", Settings => "settings",
    }
}

fn ids(value: &Value) -> Result<Vec<String>, String> {
    let list = value.as_array().ok_or("请提供 ID 列表")?;
    list.iter().map(|key| key.as_str().map(str::to_owned).ok_or_else(|| "无效的 ID".into())).collect()
}

enum Location<'a> {
    Item { key: &'a str, entity: bool },
    Folder(&'a str),
    Nodes,
    Video,
}

fn location(request: &Value) -> Option<Location<'_>> {
    let entity = request["entityId"].as_str();
    if let Some(key) = entity.or(request["assetId"].as_str()) {
        Some(Location::Item { key, entity: entity.is_some() })
    } else if let Some(folder) = request["folderId"].as_str() {
        Some(Location::Folder(folder))
    } else if request["canvasId"].is_string() || request["nodeIds"].is_array() || request["nodeId"].is_string() {
        Some(Location::Nodes)
    } else if request["sequenceId"].is_string() || request["clipId"].is_string() || request.get("frame").is_some() {
        Some(Location::Video)
    } else { None }
}

impl CreationPanel {
    pub(crate) fn collaboration_project(&self, id: &str, revision: u64) -> bool {
        let project = &self.data["project"];
        self.available() && project["id"] == id && project["revision"] == revision
    }

    fn preview_target(&self, request: &Value) -> Result<(CreationPage, &Value), &'static str> {
        let key = request["assetId"].as_str().ok_or("缺少素材 ID")?;
        let asset = find(&self.data["project"]["assets"], key).ok_or("素材不存在")?;
        let page = if asset["kind"] == "text" { CreationPage::Text } else { CreationPage::Assets };
        Ok((page, asset))
    }

    pub(crate) fn collaboration_target(&self, request: &Value) -> Option<CreationPage> {
        use CreationPage::*;
        match label(&request["op"]) {
            "ui.filter" | "ui.search" | "ui.graph" => return Some(Assets),
            "ui.play" | "ui.pause" | "ui.seek" => return Some(Video),
            "ui.focus" => return Some(Nodes),
            _ => {}
        }
        if request["op"] == "ui.navigate" {
            return match request["page"].as_str()? {
                "home" => Some(Home), "assets" | "entities" => Some(Assets), "images" => Some(Images),
                "nodes" => Some(Nodes), "video" => Some(Video), "text" => Some(Text), _ => None,
            };
        }
        if request["op"] == "ui.preview" && let Ok((page, _)) = self.preview_target(request) { return Some(page); }
        if request["assetIds"].is_array() { return Some(Assets); }
        Some(match location(request)? {
            Location::Item { .. } | Location::Folder(_) => Assets,
            Location::Nodes => Nodes,
            Location::Video => Video,
        })
    }

    fn collaboration_selection(&self, cx: &App) -> Value {
        use CreationPage::*;
        let project = &self.data["project"];
        let mut report = match self.page {
            Assets | Entities => {
                let picked = self.selected_assets();
                let mut data = if self.entity_target() {
                    json!({"entityIds":picked, "entityId":picked.first(), "expandedEntityId":self.form["expandedEntity"]})
                } else { json!({"assetIds":picked, "comparing":self.form["comparingImages"] == true}) };
                if self.editing_entity() {
                    data["entityId"] = self.form["entity"]["id"].clone();
                    if let Some(index) = self.form["variant"].as_u64() {
                        data["variantId"] = self.form["entity"]["variants"][index as usize]["id"].clone();
                    }
                }
                data["folderId"] = self.form["assetGroup"].as_str().map(|s| json!(s)).unwrap_or_else(|| json!(self.asset_folder()));
                data["selectedFolderId"] = self.form["pickedFolder"].clone();
                data["kinds"] = json!(rows(&self.form["assetKind"]));
                data["tags"] = json!(rows(&self.form["assetTag"]));
                data["flat"] = json!(self.flat_library());
                data["graphOpen"] = json!(self.graph_open());
                data
            }
            Nodes => self.node_selection(),
            Video => {
                let mut data = self.timeline_selection();
                data["playing"] = json!(self.program_running());
                data
            },
            Images => {
                let history: Vec<_> = self.gallery_images().map(|(i, _)| i).collect();
                let current = images::image_index(project, &history, &self.selected).map(|i| id(&project["assets"][i]));
                json!({"assetId":current, "compareAssetId":self.form["compareImage"], "folderId":self.asset_folder()})
            }
            Text => {
                let mut data = json!({"assetId":self.text.selected, "folderId":self.asset_folder(), "dirty":self.text.dirty});
                if !self.text.loaded.is_empty() && self.text.selected == self.text.loaded && self.text.editor_pending.is_none() {
                    // Rendered selections are local to a paragraph, not offsets into raw Markdown.
                    if self.text.mode == text::Mode::Render && let Some((block, editor)) = self.active_rich_editor() {
                        let range = editor.read(cx).selected_range();
                        data["selection"] = json!({"blockIndex":block, "startByte":range.start, "endByte":range.end});
                    } else if let Some(editor) = &self.text.editor {
                        let range = editor.read(cx).selected_range();
                        data["selection"] = json!({"startByte":range.start, "endByte":range.end});
                    }
                }
                data
            }
            _ => json!({}),
        };
        report["page"] = json!(page_name(self.page));
        if self.jobs_visible() {
            let key = self.form["nodeJob"].as_str().unwrap_or(&self.selected);
            report["jobsOpen"] = json!(true);
            report["jobId"] = json!(self.module_jobs().find(|job| id(job) == key).map(id));
        }
        report
    }

    pub(super) fn collaboration_show(&mut self, page: CreationPage, cx: &mut Context<Self>) {
        if self.page != page { self.mount_page(page, false, cx); }
        if self.jobs_visible() { self.show_jobs(false); }
        if self.form["comparingImages"] == true { self.end_comparison(); }
        if page == CreationPage::Nodes { self.board.attach(&self.data["project"]); }
    }

    fn collaboration_assets(&self, keys: &[String], compare: bool) -> Result<(), String> {
        let requested: std::collections::BTreeSet<_> = keys.iter().map(String::as_str).collect();
        if compare && requested.len() < 2 { return Err("请选择至少两张不同的图片".into()); }
        let matched = rows(&self.data["project"]["assets"]).iter().filter(|a| requested.contains(id(a))
            && (!compare || a["kind"] == "image")).count();
        if matched != requested.len() { return Err("素材不存在或类型不匹配".into()); }
        Ok(())
    }

    pub(crate) fn apply_collaboration(&mut self, request: &Value, window: &mut Window, cx: &mut Context<Self>) -> Result<Value, String> {
        use CreationPage::*;
        let op = label(&request["op"]);
        if op == "ui.selection" { return Ok(self.collaboration_selection(cx)); }
        if self.wire.busy() && !(self.page == Video && matches!(op, "ui.play" | "ui.pause" | "ui.seek") && self.transport_ready()) {
            return Err("目标窗格正在处理其他操作，请稍后重试".into());
        }
        if op == "ui.preview" {
            let (page, asset) = self.preview_target(request)?;
            if page == Assets {
                if self.original_path(asset).is_none() { return Err("素材缺失".into()); }
                let key = label(&request["assetId"]);
                self.view_original(key, window, cx);
                return Ok(json!({"assetId":key, "previewRequested":true}));
            }
        }
        if self.editing_entity() || self.properties_pending() || self.form["assetPanel"] == "edit" || self.asset_menu.is_some()
            || self.settings_composing(window, cx) || self.active_rich_editor().is_some_and(|(_, editor)|
                editor.update(cx, |state, cx| state.marked_text_range(window, cx).is_some())) {
            return Err("请先完成当前编辑再切换".into());
        }
        match op {
            "ui.search" | "ui.filter" => self.library_query(request, window, cx)?,
            "ui.graph" => self.library_graph(request, cx)?,
            "ui.play" | "ui.pause" | "ui.seek" => self.program_control(request, cx)?,
            "ui.focus" => self.board_target(request, cx)?,
            "ui.navigate" => {
                let page = self.collaboration_target(request).ok_or("未知创作页面")?;
                self.collaboration_show(page, cx);
                match page {
                    Assets if request["page"] == "entities" => self.visit_asset_folder("entity:"),
                    Assets if self.page == Entities => self.visit_asset_folder("folder:"),
                    Text => self.text_resume(cx),
                    Video => self.sync_video_position(),
                    _ => {}
                }
            }
            "ui.preview" => {
                let key = label(&request["assetId"]);
                self.collaboration_show(Text, cx);
                if self.text.selected != key {
                    self.text_store_current(cx);
                    self.view_original(key, window, cx);
                } else { self.text_resume(cx); }
            }
            "ui.compare" | "ui.select" if request["assetIds"].is_array() => {
                let keys = ids(&request["assetIds"])?;
                self.collaboration_assets(&keys, op == "ui.compare")?;
                self.collaboration_show(Assets, cx);
                self.select_set(&keys);
                if op == "ui.compare" { self.begin_comparison(); }
            }
            "ui.locate" | "ui.select" => match location(request).ok_or("缺少选择或定位目标")? {
                Location::Item { key, entity } => {
                    self.library_item(key, entity, cx)?;
                }
                Location::Folder(folder) => {
                    self.library_folder(folder, cx)?;
                }
                Location::Nodes => {
                    self.board_target(request, cx)?;
                }
                Location::Video => {
                    self.program_control(request, cx)?;
                }
            },
            _ => return Err("未知创作窗口操作".into()),
        }
        cx.notify();
        let mut report = self.collaboration_selection(cx);
        if matches!(op, "ui.search" | "ui.filter") && request["query"].is_string() {
            report["query"] = json!(self.value("asset-search", cx));
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_reports_the_playhead_and_preserves_explicit_empty_selection() {
        let mut panel = CreationPanel::new(Default::default());
        panel.page = CreationPage::Video;
        panel.data = json!({"project":{"id":"p","revision":1,"sequences":[{"id":"s","fps":24,"tracks":[
            {"id":"lane","kind":"audio","clips":[{"id":"sound","start":0,"duration":12}]}]}]}});
        panel.sync_video_position();
        let report = panel.timeline_selection();
        assert_eq!(report["sequenceId"], "s");
        assert_eq!(report["frame"], 0);
        assert_eq!(report["clipIds"], json!(["sound"]));
        panel.form["videoClips"]["ids"] = json!([]);
        assert_eq!(panel.timeline_selection()["clipIds"], json!([]));
    }

    #[test]
    fn comparisons_need_two_distinct_project_images() {
        let mut panel = CreationPanel::new(Default::default());
        panel.data = json!({"project":{"assets":[{"id":"a","kind":"image"},{"id":"b","kind":"image"},{"id":"c","kind":"audio"}]}});
        for keys in [json!(["a","a"]), json!(["a","c"]), json!(["a","missing"])] {
            assert!(panel.collaboration_assets(&ids(&keys).unwrap(), true).is_err());
        }
        let keys = ids(&json!(["b","a"])).unwrap();
        panel.collaboration_assets(&keys, true).unwrap();
        panel.page = CreationPage::Assets;
        panel.select_set(&keys);
        panel.begin_comparison();
        assert_eq!(panel.selected_assets(), ["a", "b"]);
        assert_eq!(panel.form["comparingImages"], true);
    }
}
