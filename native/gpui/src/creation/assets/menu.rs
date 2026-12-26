//! A card targets the hit asset or its selection; blank space targets the library.
use oneiron_native_dev::scroll::SmoothViewport;
use super::*;
use gpui::{AnyElement, FocusHandle, Focusable, KeyDownEvent, MouseDownEvent, Pixels, Point, Stateful};
use std::path::Path;

#[cfg(all(test, target_os = "linux"))]
mod tests;

mod labels;
mod status;
pub(super) mod clipboard;

const COLOR: &str = "asset-tag-color";
const QUICK: &str = "asset-quick-edit";

pub(in crate::creation) struct Menu {
    target: Option<String>,
    reference: bool,
    folder: Option<(String, bool)>,
    anchor: Point<Pixels>,
    focus: FocusHandle,
    trigger: FocusHandle,
    editing: Option<Edit>,
    pending_rename: Option<String>,
    deleting: Option<Value>,
    tags: labels::TagMenu,
}

#[derive(Clone, Copy)]
enum Command { Clipboard(&'static str), NewText, NewEntity, CopyId, Locate, EntityFiles, MoveEntity, Favorite, RemoveReference, Tags, Edit(Edit), Import, FromLibrary, References, Reveal, Fullscreen, Previews, Transfer, Links, Unlink, MoveFolder, Delete, ConfirmDelete, Cancel }

impl CreationPanel {
    pub(super) fn close_asset_menu(&mut self) {
        self.asset_menu = None;
        self.fields.remove(QUICK);
        self.fields.remove(COLOR);
    }

    pub(in crate::creation) fn new_folder_button(&self, window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        let enabled = self.ready() && !self.form["assetGroup"].is_string();
        style::action("asset-new-folder", crate::i18n::tr("新建文件夹"), enabled, self.wire.scope().epoch, self.palette, window, cx)
            .on_click(cx.listener(|this, event, window, cx| {
                if primary_activation(event) { this.new_library_folder(window, cx); }
            }))
    }

    fn new_library_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() || self.form["assetGroup"].is_string() || self.settings_composing(window, cx) { return; }
        let focus = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
        self.open_asset_menu(None, &focus, window.mouse_position(), false, window, cx);
        self.asset_command(Command::Edit(Edit::NewFolder), window, cx);
    }

    pub(in crate::creation) fn module_asset_menu<E: InteractiveElement>(&self, element: E, asset: Option<&Value>, cx: &Context<Self>) -> E {
        let target = asset.map(|a| studio::id(a).to_owned());
        element.on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
            let trigger = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
            // The module menu belongs to one card, independent of the library batch.
            if target.is_some() { this.form["assetIds"] = Value::Null; }
            this.open_asset_menu(target.as_deref(), &trigger, event.position, false, window, cx);
        }))
    }

    pub(in crate::creation) fn reference_menu<E: InteractiveElement>(&self, element: E, asset: &Value, cx: &Context<Self>) -> E {
        let id = studio::id(asset).to_owned();
        element.on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
            let trigger = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
            this.open_asset_menu(None, &trigger, event.position, false, window, cx);
            if let Some(menu) = &mut this.asset_menu {
                menu.reference = true;
                menu.target = Some(id.clone());
            }
        }))
    }

    pub(in crate::creation) fn module_menu_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.asset_popup(1, window, cx).or_else(|| self.folder_picker(window, cx))
    }

    pub(in crate::creation) fn asset_grid_area(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let focus = window.use_keyed_state("asset-grid-focus", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        div().w_full().min_h(px(64.)).pb(px(52.)).flex().flex_col().flex_grow(1.).flex_shrink_0().track_focus(&focus)
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.open_asset_menu(None, &focus, event.position, false, window, cx);
            }))
    }

    pub(in crate::creation) fn open_asset_menu(&mut self, target: Option<&str>, trigger: &FocusHandle, anchor: Point<Pixels>,
        rename: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() || self.settings_composing(window, cx) { return; }
        if let Some(id) = target { self.target_asset(id); }
        self.close_transfer();
        self.close_asset_menu();
        window.prevent_default();
        let menu = Menu { folder: None, reference: false, target: target.map(str::to_owned), anchor, focus: cx.focus_handle(), trigger: trigger.clone(), editing: None, pending_rename: None, deleting: None, tags: Default::default() };
        if rename { self.quick_edit(menu, Edit::Name, window, cx); }
        else {
            window.focus(&menu.focus, cx);
            self.asset_menu = Some(menu);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(in crate::creation) fn open_folder_menu(&mut self, id: &str, shortcut: bool, trigger: &FocusHandle,
        anchor: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() || self.settings_composing(window, cx) { return; }
        self.open_asset_menu(None, trigger, anchor, false, window, cx);
        if let Some(menu) = &mut self.asset_menu { menu.folder = Some((id.to_owned(), shortcut)); }
    }

    fn selected_links(&self, reference: Option<&str>) -> (Vec<String>, BTreeSet<String>) {
        let folder = self.asset_folder();
        let outputs = self.module_outputs(folder.as_deref().unwrap_or_default());
        let branch = self.recursive_results().then(|| flat::scope(&self.data, &self.form));
        let mut paths = BTreeSet::new();
        let mut ids = Vec::new();
        for asset in rows(&self.data["project"]["assets"]) {
            let id = studio::id(asset);
            if !reference.map_or_else(|| self.form["assetIds"][id] == true, |target| id == target) { continue; }
            let mut linked = false;
            for path in rows(&asset["links"]).iter().map(label) {
                if reference.is_some() || branch.as_ref().map_or_else(
                    || folder.as_deref().is_none_or(|f| f == path) || outputs.contains(path),
                    |scope| scope.as_ref().is_none_or(|ids| ids.contains(path))) {
                    paths.insert(path.to_owned());
                    linked = true;
                }
            }
            if linked { ids.push(id.to_owned()); }
        }
        (ids, paths)
    }

    fn asset_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if let Command::Clipboard(key) = command {
            // Keep the active menu target: the library handler resolves folder vs. batch.
            let event = KeyDownEvent {
                keystroke: gpui::Keystroke::parse(key).unwrap(), is_held: false, prefer_character_input: false,
            };
            return self.library_key(&event, window, cx);
        }
        let Some(mut menu) = self.asset_menu.take() else { return };
        let project = &self.data["project"];
        if let Some((id, shortcut)) = &menu.folder {
            match command {
                Command::Favorite => {
                    let enabled = !rows(&self.data["folderFavorites"]).iter().any(|f| f == id);
                    self.send("folders.edit", json!({"id":id, "action":"favorite", "enabled":enabled}), cx);
                }
                Command::Edit(Edit::Name) => return self.quick_edit(menu, Edit::Name, window, cx),
                Command::MoveFolder | Command::Links => {
                    let action = if matches!(command, Command::MoveFolder) { "move" } else { "link" };
                    return self.open_destination(json!({"id":id,"action":action}), true, window, cx);
                }
                Command::Unlink if *shortcut => {
                    let parent = self.asset_folder().unwrap_or_else(|| "folder:".into());
                    self.send("folders.edit", json!({"action":"unlink","id":id,"parent":parent}), cx);
                }
                Command::Delete => {
                    menu.deleting = Some(json!({"id":id,"projectId":project["id"],"revision":project["revision"]}));
                    self.send("folders.deletePreview", json!({"id":id}), cx);
                    self.asset_menu = Some(menu);
                    return;
                }
                Command::ConfirmDelete => if let Some(args) = menu.deleting { self.send("folders.delete", args, cx); },
                _ => {}
            }
            window.focus(&menu.trigger, cx);
            return;
        }
        let fullscreen_text = menu.target.as_deref()
            .and_then(|id| studio::find(&self.data["project"]["assets"], id))
            .is_some_and(|asset| asset["kind"] == "text");
        match (command, menu.target.as_deref()) {
            (Command::NewText, _) => {
                window.focus(&menu.trigger, cx);
                self.open_text_new();
                cx.notify();
                return;
            }
            (Command::NewEntity, None) => self.new_entity(),
            (Command::CopyId, Some(id)) => cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.to_owned())),
            (Command::Locate, Some(id)) => self.locate_item(id),
            (Command::EntityFiles, Some(id)) => {
                self.visit_asset_folder(&format!("group:entity:{id}"));
            }
            (Command::MoveEntity, Some(id)) => {
                return self.open_destination(json!({"action":"entityMove","id":id}), true, window, cx);
            }
            (Command::Tags, Some(_)) => {
                menu.tags.since = None;
                menu.tags.open = true;
                menu.tags.manage = None;
                self.asset_menu = Some(menu);
                return;
            }
            (Command::FromLibrary, _) => {
                return self.open_destination(json!({"action":"collect","folderId":self.asset_folder()}), true, window, cx);
            }
            (Command::Edit(Edit::NewFolder), _) => {
                menu.target = None;
                return self.quick_edit(menu, Edit::NewFolder, window, cx);
            }
            (Command::Import, None) => {
                window.focus(&menu.trigger, cx);
                return self.pick_paths(crate::system::file_picker::Mode::Files, None, window, cx);
            }
            (Command::MoveFolder, Some(_)) => return self.open_move(window, cx),
            (Command::Links, Some(_)) => return self.open_links(window, cx),
            (Command::References, Some(id)) => {
                self.reset_asset_editor();
                self.form["assetPanel"] = json!("references");
                self.form["assetReference"] = json!(id);
                self.scroll.set_offset(Default::default());
            }
            (Command::Fullscreen, Some(id)) => {
                if fullscreen_text { self.open_text_asset(id, cx); } else { self.view_original(id, window, cx); }
            }
            (Command::Reveal, Some(id)) => {
                if let Some(path) = studio::find(&project["assets"], id).and_then(|asset| self.original_path(asset)) {
                    cx.reveal_path(&path);
                }
            }
            (Command::RemoveReference, Some(id)) if menu.reference => {
                if let Some(ids) = self.form["image"]["assetIds"].as_array_mut() {
                    ids.retain(|value| value != id);
                }
            }
            (Command::Unlink, Some(id)) => {
                let (ids, paths) = self.selected_links(menu.reference.then_some(id));
                if paths.len() == 1 && (menu.reference || self.asset_folder().is_some() && !self.recursive_results()) {
                    self.send("assets.update", json!({"ids":ids,"unlink":paths.first()}), cx);
                } else if !paths.is_empty() {
                    return self.open_destination(json!({"action":"unlink","assetIds":ids,"paths":paths}), true, window, cx);
                }
            }
            (Command::Delete, Some(_)) => {
                menu.tags = Default::default();
                menu.deleting = Some(json!({"projectId":project["id"],"revision":project["revision"],"ids":self.selected_assets()}));
                self.asset_menu = Some(menu);
                return;
            }
            (Command::ConfirmDelete, Some(_)) => {
                if let Some(args) = menu.deleting { self.send("assets.delete", args, cx); }
            }
            (Command::Cancel, _) => {}
            (Command::Previews, Some(_)) => self.send("previews.rebuild", json!({"ids":self.selected_assets()}), cx),
            (Command::Transfer, Some(_)) => return self.open_transfer(json!({"assetIds":self.selected_assets()}), window, cx),
            (Command::Edit(edit), _) => return self.quick_edit(menu, edit, window, cx),
            _ => return,
        }
        window.focus(&menu.trigger, cx);
    }

    pub(in crate::creation) fn folder_delete_preview(&mut self, extra: Value) {
        if !extra.is_array() { self.close_asset_menu(); return; }
        if let Some(args) = self.asset_menu.as_mut().and_then(|menu| menu.deleting.as_mut()) {
            args["extra"] = extra;
        }
    }

    fn asset_commands(&self, menu: &Menu, asset: Option<&Value>, count: usize, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let viewport = window.viewport_size();
        let library = matches!(self.page, CreationPage::Assets | CreationPage::Entities);
        let linked = if menu.target.is_some() && !menu.reference && !self.entity_target() && menu.deleting.is_none() {
            self.selected_links(None).0.len()
        } else { 0 };
        let paste = library && !self.form["assetGroup"].is_string() && self.asset_grid.clipboard.is_some();
        let width = if menu.folder.is_some() && menu.deleting.is_some() { 460. } else if library { 330. } else { 248. };
        let body = style::context_menu("asset-menu", &menu.focus, p, window, cx)
            .w((viewport.width - px(16.)).clamp(px(1.), px(width))).text_color(rgb(p.colors().text));
        let list = div().id("asset-commands").w_full().flex().flex_col().gap_1().smooth_y(window, cx, None)
            .max_h((viewport.height - px(32.)).max(px(36.)));
        let mut item = |id: &str, title: &str, command| {
            let focus = menu.focus.clone();
            let shortcut = match command {
                Command::Edit(Edit::Name) => Some("F2"),
                Command::Cancel => Some("Esc"),
                Command::Clipboard("ctrl-c") => Some("Ctrl+C"),
                Command::Clipboard("ctrl-x") => Some("Ctrl+X"),
                Command::Clipboard("ctrl-v") => Some("Ctrl+V"),
                Command::Edit(Edit::NewFolder) if library && !self.form["assetGroup"].is_string() => Some("Ctrl+Shift+N"),
                Command::Fullscreen if library => Some("F11"),
                Command::Delete if library && linked == 0 => Some("Delete"),
                Command::Unlink if library && linked > 0 => Some("Delete"),
                _ => None,
            };
            self.menu_item(format!("asset-menu-{id}"), title.to_owned(), window, cx)
                .when(matches!(command, Command::Tags), |b| b.relative().child("›").child(menu.tags.anchor()))
                .on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if let Some(m) = this.asset_menu.as_mut() {
                        m.tags.hover(matches!(command, Command::Tags), cx);
                    }
                }))
                .children(shortcut.map(|key| studio::caption(key, p).flex_none().text_right().whitespace_nowrap()))
                .on_click(cx.listener(move |this, event, window, cx| {
                    if !primary_activation(event) || !this.ready()
                        || this.asset_menu.as_ref().is_none_or(|m| m.focus != focus || m.editing.is_some()) { return; }
                    this.asset_command(command, window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }))
        };
        if let Some((id, shortcut)) = &menu.folder {
            let folder = studio::find(&self.data["assetTree"], id);
            let name = folder.map(|f| label(&f["name"])).unwrap_or_default();
            let list = list.child(studio::caption(name, p).truncate().px_3());
            if *shortcut {
                return body.child(list.child(item("unlink-folder", crate::i18n::tr("删除链接"), Command::Unlink)));
            }
            if let Some(args) = &menu.deleting {
                let branch = folder_branch(&self.data, id);
                let files = rows(&self.data["project"]["assets"]).iter().filter(|a| branch.contains(primary_folder(a).as_str()));
                let mut list = list.child(studio::heading(crate::i18n::tr("永久删除整个文件夹？")))
                    .child(studio::caption(&crate::tr_format!("含 {} 个子目录、{} 个工程原件。链接只移除入口。此操作无法撤销。", "Includes {} subfolders and {} project originals. Links only remove shortcuts. This cannot be undone.",
                        branch.len() - 1, files.clone().count()), p));
                let extra = rows(&args["extra"]);
                if !extra.is_empty() {
                    list = list.child(studio::heading(&crate::tr_format!("还将删除 {} 个未登记项", "Also deleting {} unregistered items", extra.len())));
                    for path in extra { list = list.child(studio::caption(label(path), p).flex_none()); }
                    list = list.child(studio::heading(crate::i18n::tr("工程原件")));
                }
                for asset in files { list = list.child(studio::caption(file_name(asset), p).truncate().flex_none()); }
                return body.child(list.child(item("cancel", crate::i18n::tr("取消"), Command::Cancel))
                    .child(item("remove-folder", crate::i18n::tr("确认永久删除"), Command::ConfirmDelete)));
            }
            let favorite = rows(&self.data["folderFavorites"]).iter().any(|f| f == id);
            let title = if favorite { crate::i18n::tr("取消收藏") } else { crate::i18n::tr("收藏文件夹") };
            let favorite = item("favorite", title, Command::Favorite);
            if !id.starts_with("folder:") { return body.child(list.child(favorite)); }
            return body.child(list.when(library && (!self.entity_target() || self.form["pickedFolder"] == id.as_str()), |list| list
                .child(item("copy", crate::i18n::tr("复制"), Command::Clipboard("ctrl-c")))
                .child(item("cut", crate::i18n::tr("剪切"), Command::Clipboard("ctrl-x"))))
                .child(item("rename-folder", crate::i18n::tr("重命名"), Command::Edit(Edit::Name)))
                .child(favorite)
                .child(item("move-folder", crate::i18n::tr("移动到目录…"), Command::MoveFolder))
                .child(item("link-folder", crate::i18n::tr("链接到目录…"), Command::Links))
                .child(item("delete-folder", crate::i18n::tr("删除文件夹…"), Command::Delete)));
        }
        if self.entity_target() {
            let Some(entity) = asset else {
                return body.child(list
                    .when(paste, |list| list.child(item("paste", crate::i18n::tr("粘贴"), Command::Clipboard("ctrl-v"))))
                    .when(self.page == CreationPage::Entities, |list| list.child(item("new-entity", crate::i18n::tr("新建实体"), Command::NewEntity)))
                    .child(item("new-folder", crate::i18n::tr("新建文件夹…"), Command::Edit(Edit::NewFolder))));
            };
            let mut list = list.child(item("tags", crate::i18n::tr("标签"), Command::Tags))
                .child(item("locate", crate::i18n::tr("打开所在目录"), Command::Locate))
                .child(item("entity-files", crate::i18n::tr("打开文件夹"), Command::EntityFiles))
                .child(item("entity-move", crate::i18n::tr("移到文件夹…"), Command::MoveEntity))
                .child(studio::caption(crate::i18n::tr("链接到目录…"), p).px_3());
            for (folder, name) in folder_titles(&self.data) {
                if folder != "image" && !folder.starts_with("video:") && !folder.starts_with("canvas:") { continue; }
                let linked = rows(&entity["links"]).iter().any(|v| v == folder);
                let title = if linked { format!("✓ {name}") } else { name };
                let id = entity["id"].clone();
                let target = folder.to_owned();
                list = list.child(self.menu_item(format!("entity-link-{folder}"), title, window, cx)
                    .on_click(cx.listener(move |this, event, _, cx| {
                        if !primary_activation(event) || !this.ready() { return; }
                        this.send("entities.link", json!({"id":id,"folderId":target,"enabled":!linked}), cx);
                        cx.stop_propagation();
                    })));
            }
            return body.child(list);
        }
        if menu.reference && let Some(asset) = asset {
            return body.child(list.child(studio::caption(file_name(asset), p).truncate().px_3())
                .child(item("fullscreen", crate::i18n::tr("全屏查看"), Command::Fullscreen))
                .child(item("copy-id", crate::i18n::tr("复制 ID"), Command::CopyId))
                .when(rows(&self.form["image"]["assetIds"]).contains(&asset["id"]), |list|
                    list.child(item("remove-reference", crate::i18n::tr("移除参考"), Command::RemoveReference)))
                .when(!rows(&asset["links"]).is_empty(), |list|
                    list.child(item("unlink", crate::i18n::tr("删除链接"), Command::Unlink))));
        }
        let module = matches!(self.page, CreationPage::Images | CreationPage::Video | CreationPage::Text);
        let list = list.when(self.page == CreationPage::Text && menu.deleting.is_none(), |list|
            list.child(item("new-text", crate::i18n::tr("新建文本…"), Command::NewText)));
        let list = list.when(module && menu.deleting.is_none(), |list| list
            .child(item("collect", crate::i18n::tr("从素材库链接…"), Command::FromLibrary))
            .child(item("new-folder", crate::i18n::tr("新建文件夹…"), Command::Edit(Edit::NewFolder))));
        let Some(asset) = asset else {
            return body.child(list
                .when(paste, |list| list.child(item("paste", crate::i18n::tr("粘贴"), Command::Clipboard("ctrl-v"))))
                .when(!module, |list| list.child(item("new-folder", crate::i18n::tr("新建文件夹…"), Command::Edit(Edit::NewFolder))))
                .child(item("import", crate::i18n::tr("导入素材…"), Command::Import)));
        };
        if let Some(args) = &menu.deleting {
            let names = rows(&args["ids"]).iter().filter_map(|id| studio::find(&self.data["project"]["assets"], label(id)))
                .map(|a| studio::caption(file_name(a), p).truncate().px_3().flex_none());
            return body.child(list.child(studio::heading(&crate::tr_format!("删除 {} 个工程文件？", "Delete {} project files?", rows(&args["ids"]).len())))
                .children(names)
                .child(studio::caption(crate::i18n::tr("删除工程原件及全部目录链接，可撤销。原件保存在本机工程历史中，外部源文件和已有引用保留。"), p))
                .child(item("cancel", crate::i18n::tr("取消"), Command::Cancel))
                .child(item("confirm-delete", crate::i18n::tr("确认删除"), Command::ConfirmDelete)));
        }
        let fullscreen = if asset["kind"] == "text" { crate::i18n::tr("打开文本") } else { crate::i18n::tr("全屏查看") };
        let mut list = list.child(studio::caption(file_name(asset), p).truncate().px_3().py_1().flex_none())
            .child(item("name", crate::i18n::tr("重命名"), Command::Edit(Edit::Name)))
            .child(item("copy-id", crate::i18n::tr("复制 ID"), Command::CopyId))
            .when(self.page == CreationPage::Assets, |list| list.child(item("references", crate::i18n::tr("查看引用"), Command::References)))
            .child(item("reveal", crate::i18n::tr("在文件夹中显示"), Command::Reveal))
            .child(item("relink", crate::i18n::tr("重新链接…"), Command::Edit(Edit::Relink)))
            .child(item("fullscreen", fullscreen, Command::Fullscreen))
            .when(matches!(self.page, CreationPage::Assets | CreationPage::Entities), |list| list.child(item("locate", crate::i18n::tr("打开所在目录"), Command::Locate)));
        if count > 1 {
            list = list.child(studio::caption(&crate::tr_format!("已选 {count} 项", "{count} selected"), p).px_3().py_1().flex_none());
        }
        body.child(list.when(library, |list| list
                .child(item("copy", crate::i18n::tr("复制"), Command::Clipboard("ctrl-c")))
                .child(item("cut", crate::i18n::tr("剪切"), Command::Clipboard("ctrl-x"))))
            .child(item("links", crate::i18n::tr("链接到目录…"), Command::Links))
            .child(item("folder", crate::i18n::tr("移动到目录…"), Command::MoveFolder))
            .child(item("tags", crate::i18n::tr("标签"), Command::Tags))
            .when(asset["kind"] != "text", |list| list.child(item("previews", crate::i18n::tr("补齐预览"), Command::Previews)))
            .when(self.page == CreationPage::Assets, |list| list.child(item("transfer", crate::i18n::tr("发送到其他工程…"), Command::Transfer)))
            .when(linked > 0, |list| {
                let title = if count > 1 { crate::tr_format!("删除链接（{linked} 项）", "Delete links ({linked})") } else { crate::i18n::tr("删除链接").into() };
                list.child(item("unlink", &title, Command::Unlink))
            })
            .child(item("delete", crate::i18n::tr("删除原件及全部链接…"), Command::Delete)))
    }

    fn refreshing_rename(&self) -> bool {
        self.enabled && self.opening.is_none() && self.wire.pending_args("open").is_some()
            && self.asset_menu.as_ref().is_some_and(|m| m.editing == Some(Edit::Name) && m.target.is_some())
    }

    pub(in crate::creation) fn resume_rename(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.asset_menu else { return };
        let Some(value) = menu.pending_rename.take() else { return };
        let Some(id) = menu.target.clone() else { return };
        if self.ready() && self.value(QUICK, cx) == value
            && studio::find(&self.data["project"]["assets"], &id).is_some() {
            let (op, args) = Edit::Name.request(&[id], &value);
            self.send(op, args, cx);
        }
    }

    pub(super) fn asset_popup(&mut self, count: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.ready() && !self.refreshing_rename() { return None; }
        self.asset_menu.as_mut()?.tags.tick(window, cx);
        let menu = self.asset_menu.as_ref()?;
        let asset = match &menu.target {
            Some(id) => Some(studio::find(&self.data["project"][self.tag_items()], id)?),
            None => None,
        };
        let body = match menu.editing {
            None => self.asset_commands(menu, asset, count, window, cx),
            Some(edit) => self.quick_editor(menu, edit, asset, count, window, cx),
        };
        let focus = menu.focus.clone();
        let body = body.on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            if this.asset_menu.as_ref().is_some_and(|m| m.focus == focus && !m.tags.contains(event.position)) {
                this.close_asset_menu();
                cx.notify();
            }
        })).capture_key_down(cx.listener(Self::asset_menu_key));
        let main = motion::popup(body, menu.anchor, self.palette, window, cx);
        if !menu.tags.open { return Some(main); }
        let sub = self.tag_popup(menu, window, cx);
        Some(div().absolute().child(main).child(sub).into_any_element())
    }

    fn quick_edit(&mut self, mut menu: Menu, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let asset = menu.target.as_deref().and_then(|id| studio::find(&self.data["project"][self.tag_items()], id));
        menu.tags.open = false;
        menu.tags.since = None;
        let value = if let Some((id, _)) = &menu.folder {
            studio::find(&self.data["assetTree"], id).map(|f| label(&f["name"]).to_owned()).unwrap_or_default()
        } else if edit == Edit::RenameTag { menu.tags.manage.clone().unwrap_or_default() }
            else { asset
            .map(|asset| edit.initial(asset)).unwrap_or_default() };
        // Keep the extension selected separately from the editable stem.
        let name = Path::new(&value);
        let end = if menu.folder.is_none() && edit == Edit::Name && name.extension().is_some() {
            value.rfind('.').unwrap_or(value.len())
        } else { value.len() };
        if matches!(edit, Edit::NewTag | Edit::RenameTag) {
            let color = format!("#{:06X}", self.tag_color(&value));
            self.search_input(COLOR, "#RRGGBB", window, cx).update(cx, |s, cx| s.set_value(color, window, cx));
        }
        let input = if edit == Edit::Name {
            // The editor paints its own text. Only a change in submit eligibility affects the panel.
            let input = cx.new(|cx| InputState::new(window,cx).placeholder(edit.labels().1));
            let mut valid = !value.trim().is_empty();
            cx.subscribe(&input, move |_, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let next = !field.read(cx).value().trim().is_empty();
                    if next != valid { valid = next; cx.notify(); }
                }
            }).detach();
            self.fields.insert(QUICK.into(), input.clone());
            input
        } else { self.search_input(QUICK, edit.labels().1, window, cx) };
        input.update(cx, |s, cx| {
            s.set_value(value, window, cx);
            s.set_selected_range(0..end, cx);
            s.focus(window, cx);
        });
        if edit == Edit::NewFolder { self.error = None; }
        menu.editing = Some(edit);
        self.asset_menu = Some(menu);
    }

    fn submit_quick_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let refreshing = self.refreshing_rename();
        if !self.ready() && !refreshing { return; }
        let Some(menu) = &self.asset_menu else { return };
        let Some(edit) = menu.editing else { return };
        let value = self.value(QUICK, cx);
        if value.trim().is_empty() { return; }
        if self.fields.contains_key(COLOR) && self.draft_tag_color(cx).is_none() { return; }
        window.focus(&menu.trigger, cx);
        if edit == Edit::NewFolder {
            self.close_asset_menu();
            self.send("assets.createFolder", json!({
                "parent":self.asset_folder().as_deref().unwrap_or("folder:"), "name":value.trim()
            }), cx);
            return;
        }
        if let Some((id, _)) = &menu.folder {
            return self.send("folders.edit", json!({"action":"rename","id":id,"name":value.trim()}), cx);
        }
        if edit == Edit::Name && let Some(id) = &menu.target
            && studio::find(&self.data["project"]["assets"], id).is_some_and(|asset| file_name(asset) == value.trim()) {
            self.close_asset_menu();
            return;
        }
        if edit == Edit::NewTag {
            return self.change_tag("add", value.trim(), None, cx);
        }
        if edit == Edit::RenameTag {
            let tag = menu.tags.manage.clone().unwrap();
            return self.change_tag("rename", &tag, Some(value.trim()), cx);
        }
        if refreshing {
            self.asset_menu.as_mut().unwrap().pending_rename = Some(value);
            return;
        }
        let ids: Vec<_> = menu.target.iter().cloned().collect();
        let (op, args) = edit.request(&ids, &value);
        self.send(op, args, cx);
    }

    pub(in crate::creation) fn asset_edit_saved(&mut self, created: Option<&str>, cx: &App) {
        if let Some(folder) = created {
            if matches!(self.page, CreationPage::Images | CreationPage::Video | CreationPage::Text) {
                self.visit_asset_folder(folder);
                return;
            }
            let parent = self.asset_folder().unwrap_or_else(|| "folder:".into());
            self.visit_asset_folder(&parent);
            self.form["pickedFolder"] = json!(folder);
            self.form["createdFolder"] = json!(folder);
            return;
        }
        if let Some(menu) = &self.asset_menu
            && let Some(tag) = menu.tags.manage.as_deref()
            && filter_has(&self.form, "assetTag", tag) && (menu.editing == Some(Edit::RenameTag) || menu.tags.deleting) {
            let next = (!menu.tags.deleting).then(|| self.value(QUICK, cx).trim().to_owned());
            images::toggle(&mut self.form["assetTag"], &json!(tag));
            if let Some(next) = next && !filter_has(&self.form, "assetTag", &next) {
                images::toggle(&mut self.form["assetTag"], &json!(next));
            }
        }
        if self.asset_menu.as_ref().is_some_and(|m| m.tags.deleting) { self.close_asset_menu(); }
        if let Some(edit) = self.asset_menu.as_ref().and_then(|m| m.editing) {
            self.fields.remove(edit.labels().0);
            self.close_asset_menu();
        }
    }

    fn quick_editor(&self, menu: &Menu, edit: Edit, asset: Option<&Value>, count: usize, window: &mut Window,
        cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let (panel, option) = studio::floating("asset-edit", p, window, cx);
        let input = &self.fields[QUICK];
        let (_, _, action) = edit.labels();
        let title = match edit {
            Edit::NewFolder => crate::i18n::tr("新建文件夹"),
            Edit::NewTag => crate::i18n::tr("新建标签"), _ => action,
        };
        let header = div().w_full().flex().items_center().gap_3().child(studio::heading(title).flex_none())
            .children(asset.map(|asset| {
                let scope = if edit == Edit::RenameTag { crate::i18n::tr("整个工程").to_owned() }
                    else if edit == Edit::NewTag && count > 1 { crate::tr_format!("已选 {count} 项", "{count} selected") } else { file_name(asset).to_owned() };
                studio::caption(&scope, p).truncate()
            }));
        let mut footer = style::actions().justify_end();
        if edit == Edit::Relink { footer = footer.child(self.path_button(Choose::File(QUICK), window, cx)); }
        let color = self.fields.get(COLOR);
        let valid = !input.read(cx).value().trim().is_empty()
            && (color.is_none() || self.draft_tag_color(cx).is_some());
        let button = |id, title, submit: bool, window: &mut Window, cx: &mut Context<Self>| {
            let focus = menu.focus.clone();
            self.floating_action(id, title, !submit || valid, &option, window, cx)
                .when(submit && valid, |b| b.text_color(rgb(p.selection_ink())))
                .on_click(cx.listener(move |this, event, window, cx| {
                    if !primary_activation(event) || this.settings_composing(window, cx) { return; }
                    let Some(menu) = this.asset_menu.as_ref().filter(|m| m.focus == focus) else { return };
                    if submit { this.submit_quick_edit(window, cx); }
                    else { window.focus(&menu.trigger, cx); this.close_asset_menu(); }
                    cx.stop_propagation();
                    cx.notify();
                }))
        };
        let footer = footer.child(button("asset-edit-cancel", crate::i18n::tr("取消"), false, window, cx))
            .child(button("asset-edit-submit", action, true, window, cx));
        panel.w((window.viewport_size().width - px(24.)).clamp(px(1.), px(420.))).track_focus(&menu.focus)
            .child(header)
            .child(style::input_with(input, p, None))
            .children(color.map(|field| self.tag_palette(field, &option, window, cx))).child(footer)
    }

    fn asset_menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = &self.asset_menu && menu.editing.is_none() && !menu.tags.open
            && keyboard::menu_step(&menu.focus, event, window, cx) { return; }
        let key = event.keystroke.key.as_str();
        if event.is_held || event.keystroke.modifiers != Default::default()
            || !matches!(key, "escape" | "f2" | "enter") || self.settings_composing(window, cx) { return; }
        let Some(menu) = &self.asset_menu else { return };
        match key {
            "escape" if menu.tags.open => {
                let tags = &mut self.asset_menu.as_mut().unwrap().tags;
                if tags.manage.take().is_none() { tags.open = false; }
            }
            "escape" => {
                window.focus(&menu.trigger, cx);
                self.close_asset_menu();
            }
            "f2" if !menu.reference && (menu.target.is_some() && !self.entity_target() || matches!(&menu.folder, Some((id, false)) if id.starts_with("folder:"))) && menu.deleting.is_none() && menu.editing.is_none() && self.ready() => self.asset_command(Command::Edit(Edit::Name), window, cx),
            "enter" if menu.editing.is_some() && [QUICK, COLOR].iter().any(|key|
                self.fields.get(*key).is_some_and(|field| field.read(cx).focus_handle(cx).is_focused(window))) => {
                self.submit_quick_edit(window, cx);
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
}
