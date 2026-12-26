use super::*;
use gpui::ExternalPaths;
use std::path::Path;

pub(super) const START: &[(&str, &str)] = &[("create", "新建工程"), ("import", "导入工程"), ("unpack", "解包工程")];
const MANAGE: &[(&str, &str)] = &[("rename", "重命名"), ("copy", "复制工程"), ("relocate", "重定位"), ("pack", "打包工程"), ("deleteProject", "删除工程…")];

// Rendering and submission use exactly the same fields, independent of earlier actions.
type Field = (&'static str, &'static str, &'static str);
const NAME: Field = ("homeName", "name", "工程名称");
const DIRECTORY: Field = ("homeDir", "directory", "目标父目录（绝对路径）");
fn inputs(op: &str) -> &'static [Field] {
    match op {
        "create" | "copy" => &[NAME, DIRECTORY],
        "rename" => &[NAME],
        "import" => &[("homeFile", "file", "工程文件绝对路径（.oneironproj）")],
        "relocate" => &[("homeFile", "file", "新位置的工程文件绝对路径（.oneironproj）")],
        "pack" => &[("homeFile", "file", "新工程包保存路径（绝对路径，.oneironpack）")],
        "unpack" => &[("homeFile", "file", "工程包绝对路径（.oneironpack）"), DIRECTORY],
        _ => &[],
    }
}

impl CreationPanel {
    pub(in crate::creation) fn edit_project(&mut self, project: Option<&str>, op: Option<&str>) {
        for key in ["homeName", "homeDir", "homeFile"] { self.fields.remove(key); }
        self.form["homeProject"] = json!(project);
        self.form["homeAction"] = json!(op);
        self.error = None;
    }

    pub(super) fn cancel_project_edit(&mut self) {
        let back = self.form["homeProject"].as_str().filter(|&id| self.form["homeAction"].is_string()
            && rows(&self.data["entries"]).iter().any(|e| e["id"] == id)).map(str::to_owned);
        self.edit_project(back.as_deref(), None);
    }

    fn project_actions(entry: &Value) -> impl Iterator<Item = (&'static str, &'static str)> {
        std::iter::once(("directory", "打开工程目录")).chain(MANAGE.iter().copied())
            .chain((opened_at(entry) > 0).then_some(("forget", "从最近移除")))
    }

    fn run_project_action(&mut self, project: &str, op: &str, cx: &mut Context<Self>) {
        match op {
            "directory" => {
                if let Some(entry) = studio::find(&self.data["entries"], project) {
                    cx.reveal_path(Path::new(label(&entry["file"])));
                }
            }
            "forget" => {
                self.edit_project(None, None);
                self.send("forgetRecent", json!({"projectId":project}), cx);
            }
            _ => {
                self.edit_project(Some(project), Some(op));
                if op == "deleteProject" {
                    self.data["deletion"] = Value::Null;
                    self.send("deletePreview", json!({"projectId":project}), cx);
                } else if op != "relocate" { self.open_project(project, CreationPage::Home, "", cx); }
            }
        }
    }

    fn manage_project(&self, entry: &Value, option: &Option<studio::Surface>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = studio::id(entry);
        style::actions().children(Self::project_actions(entry).map(|(op, title)| {
            let project = id.to_owned();
            self.project_button(format!("home-{op}-{id}"), crate::i18n::tr(title), option, window, cx,
                move |this, _, cx| this.run_project_action(&project, op, cx))
        }))
    }

    pub(super) fn project_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let menu = &self.form["projectMenu"];
        let id = menu["id"].as_str()?;
        let entry = studio::find(&self.data["entries"], id)?;
        let at = gpui::point(px(menu["x"].as_f64()? as f32), px(menu["y"].as_f64()? as f32));
        let focus = window.use_keyed_state("project-menu-focus", cx, |window, cx| {
            let handle = cx.focus_handle();
            window.focus(&handle, cx);
            handle
        }).read(cx).clone();
        let viewport = window.viewport_size();
        let body = style::context_menu("project-menu", &focus, self.palette, window, cx)
            .w((viewport.width - px(16.)).clamp(px(1.), px(234.)))
            .child(div().id("project-commands").flex().flex_col().gap_1()
                .max_h((viewport.height - px(32.)).max(px(36.))).smooth_y(window, cx, None)
                .children(Self::project_actions(entry).map(|(op, title)| {
                    let project = id.to_owned();
                    self.menu_item(format!("project-menu-{op}"), crate::i18n::tr(title).to_owned(), window, cx)
                        .on_click(cx.listener(move |this, event, _, cx| {
                            if !primary_activation(event) || !this.ready() || this.form["projectMenu"]["id"] != project { return; }
                            this.form["projectMenu"] = Value::Null;
                            this.run_project_action(&project, op, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }))
                })))
            .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
                this.form["projectMenu"] = Value::Null;
                cx.notify();
            }))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.form["projectMenu"] = Value::Null;
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        Some(motion::popup(body, at, self.palette, window, cx))
    }

    pub(super) fn project_edit_title(&self) -> &'static str {
        let op = label(&self.form["homeAction"]);
        START.iter().chain(MANAGE).find(|(key, _)| *key == op).map_or(crate::i18n::tr("工程管理"), |(_, title)| crate::i18n::tr(title))
    }

    pub(super) fn project_editor(&mut self, option: &Option<studio::Surface>, previous: Option<gpui::FocusHandle>,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let id = label(&self.form["homeProject"]).to_owned();
        let op = label(&self.form["homeAction"]).to_owned();
        let entry = rows(&self.data["entries"]).iter().find(|e| e["id"] == id);
        let name = entry.map_or("", |e| label(&e["name"])).to_owned();
        let title = self.project_edit_title();
        let back = if op.is_empty() { crate::i18n::tr("返回") } else { crate::i18n::tr("取消") };
        let mut footer = style::actions().justify_end().child(self.project_button("home-back", back, option, window, cx,
            move |this, window, cx| this.back_from_project(&previous, window, cx)));
        let mut body = div().w_full().min_w_0().flex().flex_col().gap_4();
        if let Some(entry) = entry {
            body = body.child(studio::heading(&name).w_full().truncate())
                .child(studio::caption(label(&entry["file"]), p).w_full().whitespace_normal());
            if op.is_empty() { return body.child(self.manage_project(entry, option, window, cx)).child(footer); }
            if op == "deleteProject" {
                let plan = &self.data["deletion"];
                if plan["projectId"] != id || plan["file"] != entry["file"] { return body.child(footer); }
                let args = plan.clone();
                let confirm = self.project_button("home-delete-confirm", crate::i18n::tr("永久删除工程"), option, window, cx,
                    move |this, _, cx| this.send("deleteProject", args.clone(), cx));
                return body.child(div().w_full().whitespace_normal().child(crate::tr_format!(
                    "永久删除工程文件、{} 个视频项目、{} 项库内素材、任务引用的工程原件及编辑历史？",
                    "Permanently delete project files, {} videos, {} library assets, project originals referenced by tasks and edit history?",
                    plan["videos"], plan["assets"])))
                    .child(studio::caption(crate::i18n::tr("外部源文件保留。此操作无法撤销，也不会取消服务商已受理的任务。"), p))
                    .child(footer.child(studio::accent(confirm, p, window, cx)));
            }
            // A failed initial read leaves no form; a failed save keeps the current inputs.
            let read_failed = self.error.is_some() && inputs(&op).iter().all(|&(key, _, _)| !self.fields.contains_key(key));
            if op != "relocate" && (self.opening.is_some() || self.data["project"]["id"] != id || read_failed) {
                return body.child(footer);
            }
        } else if !id.is_empty() {
            return body.child(creation_hint(crate::i18n::tr("此工程已从列表移除。"), p)).child(footer);
        }
        let initial = if op == "copy" { format!("{name} 副本") } else { name };
        for &(key, arg, label) in inputs(&op) {
            let label = crate::i18n::tr(label);
            let input = self.line_state(key, if arg == "name" { &initial } else { "" }, window, cx);
            let field = div().min_w_0().flex().flex_col().gap_1().child(label)
                .child(crate::glass_window::session_dialog::name_field(input, p).text_size(type_px(18.)));
            body = if arg == "name" || op == "pack" { body.child(field) }
                else { body.child(self.project_path(field, key, arg == "directory", option, window, cx)) };
        }
        let submit = match op.as_str() {
            "rename" => crate::i18n::tr("保存名称"), "relocate" => crate::i18n::tr("更新位置"), "copy" => crate::i18n::tr("创建副本"), "pack" => crate::i18n::tr("导出工程包"), _ => title,
        };
        footer = footer.child(self.project_button(format!("home-submit-{op}-{id}"), submit, option, window, cx, move |this, _, cx| {
            let mut args = json!({});
            if !id.is_empty() { args["projectId"] = json!(id); }
            for &(key, arg, _) in inputs(&op) { args[arg] = json!(this.value(key, cx)); }
            this.send(&op, args, cx);
        }).text_color(rgb(p.selection_ink())));
        body.child(footer)
    }

    fn project_path(&self, field: Div, key: &'static str, directory: bool, option: &Option<studio::Surface>,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let editor = self.fields[key].entity_id();
        let row = style::actions().items_end().child(field.w(px(260.)).flex_grow(1.))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                if this.ready() && this.fields.get(key).is_some_and(|f| f.entity_id() == editor) {
                    this.fill_path(key, paths.paths(), window, cx);
                    cx.notify();
                }
            }));
        let choice = if directory { Choose::Directory(key) } else { Choose::File(key) };
        row.child(self.picker_button(choice, option, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_visible_fields_belong_to_each_request() {
        let fields = |op| inputs(op).iter().map(|f| f.1).collect::<Vec<_>>();
        assert_eq!(fields("create"), ["name", "directory"]);
        assert_eq!(fields("copy"), ["name", "directory"]);
        assert_eq!(fields("rename"), ["name"]);
        assert_eq!(fields("unpack"), ["file", "directory"]);
        for op in ["import", "relocate", "pack"] { assert_eq!(fields(op), ["file"]); }
    }

    #[test]
    fn cancelling_discards_only_the_active_action_and_keeps_the_picker_view() {
        let mut pane = CreationPanel::new(Default::default());
        pane.data = json!({"entries":[{"id":"one"}]});
        pane.form = json!({"projectsOpen":true, "homeAll":true});
        pane.edit_project(Some("one"), Some("copy"));
        pane.cancel_project_edit();
        assert_eq!(pane.form["homeProject"], "one");
        assert!(pane.form["homeAction"].is_null());
        pane.cancel_project_edit();
        assert!(pane.form["homeProject"].is_null());
        pane.edit_project(None, Some("import"));
        pane.cancel_project_edit();
        assert!(pane.form["homeProject"].is_null() && pane.form["homeAction"].is_null());
        assert!(pane.form["projectsOpen"] == true && pane.form["homeAll"] == true);
    }
}
