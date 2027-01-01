//! Project-relative navigation and completion for Ctrl+L and the mention picker.
use super::*;

pub(super) fn normalized(value: &str) -> String {
    value.trim().replace('\\', "/").trim_start_matches("./").trim_end_matches('/').to_owned()
}

pub(super) fn folders(data: &Value) -> Vec<(String, String)> {
    std::iter::once(("folder:".to_owned(), "assets".to_owned()))
        .chain(rows(&data["assetTree"]).iter().filter(|f| f["shortcut"] != true && id(f) != "folder:").filter_map(|f| {
            let key = id(f);
            Some((key.to_owned(), data["assetDirectories"][key].as_str()?.to_owned()))
        })).collect()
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

    pub(super) fn path_options(&self, path: &str) -> Vec<(String, String)> {
        let query = path.to_lowercase();
        let branch = (self.page == CreationPage::Text && self.mention.is_none()).then(|| assets::folder_branch(&self.data, "group:text"));
        folders(&self.data).into_iter().filter(|(id, title)| {
            branch.as_ref().is_none_or(|b| id != "group:text" && (id == "text" || b.contains(id.as_str())))
                && title.to_lowercase().contains(&query)
        }).collect()
    }

    // GPUI resolves the input's Tab action before raw key capture.
    pub(super) fn path_tab(&mut self, _: &gpui_base::input::IndentInline, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn path_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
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

    pub(in crate::creation) fn path_popup(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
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
}
