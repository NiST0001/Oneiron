use super::*;

impl CreationPanel {
    pub(super) fn library_folder(&mut self, folder: &str, cx: &mut Context<Self>) -> Result<(), String> {
        if !matches!(folder, "" | "folder:" | "entity:") && find(&self.data["assetTree"], folder).is_none() {
            return Err("目录不存在".into());
        }
        self.collaboration_show(CreationPage::Assets, cx);
        self.visit_asset_folder(folder);
        Ok(())
    }

    pub(super) fn library_item(&mut self, key: &str, entity: bool, cx: &mut Context<Self>) -> Result<(), String> {
        find(&self.data["project"][if entity { "entities" } else { "assets" }], key).ok_or("未找到对应的素材或实体")?;
        self.collaboration_show(CreationPage::Assets, cx);
        self.locate_library_item(key, entity);
        Ok(())
    }

    pub(super) fn library_query(&mut self, request: &Value, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let query = request["query"].as_str();
        if request["op"] == "ui.search" && query.is_none() { return Err("缺少搜索词".into()); }
        let kinds = request.get("kinds").map(ids).transpose()?;
        let tags = request.get("tags").map(ids).transpose()?;
        if let Some(folder) = request["folderId"].as_str() { self.library_folder(folder, cx)?; }
        else { self.collaboration_show(CreationPage::Assets, cx); }
        // Restore the pane's parked visit before applying the new search and refinements.
        self.restore_navigation(window, cx);
        if let Some(kinds) = kinds { self.form["assetKind"] = json!(kinds); }
        if let Some(tags) = tags { self.form["assetTag"] = json!(tags); }
        if let Some(flat) = request["flat"].as_bool() && flat != self.flat_library() { self.toggle_flat(); }
        if let Some(query) = query {
            self.fields["asset-search"].update(cx, |input, cx| input.set_value(query.to_owned(), window, cx));
            self.form["searchingLibrary"] = json!(!query.trim().is_empty());
        }
        self.reset_filter_selection();
        Ok(())
    }

    pub(super) fn library_graph(&mut self, request: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(Location::Item { key, entity }) = location(request) { self.library_item(key, entity, cx)?; }
        else { self.collaboration_show(CreationPage::Assets, cx); }
        self.show_graph(request["open"].as_bool().unwrap_or(true));
        Ok(())
    }

    pub(super) fn board_target(&mut self, request: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        let keys = if let Some(key) = request["nodeId"].as_str() { Some(vec![key.to_owned()]) }
            else { request.get("nodeIds").map(ids).transpose()? };
        self.select_board_target(request["canvasId"].as_str(), keys.as_deref(), request["op"] == "ui.focus", cx)
    }

    pub(super) fn program_control(&mut self, request: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        let op = label(&request["op"]);
        let frame = request.get("frame").map(|v| v.as_i64().filter(|n| *n >= 0).ok_or("帧号应为非负整数")).transpose()?;
        if op == "ui.seek" && frame.is_none() { return Err("缺少帧号".into()); }
        self.select_timeline_target(request["sequenceId"].as_str(), request["clipId"].as_str(), frame, cx)?;
        match op {
            "ui.play" if !self.program_running() => {
                if !self.start_monitor(cx)? { return Err("循环区间只有一帧，请调整入点或出点。".into()); }
            }
            "ui.pause" if self.program_running() => self.toggle_program(cx),
            _ => {}
        }
        Ok(())
    }
}
