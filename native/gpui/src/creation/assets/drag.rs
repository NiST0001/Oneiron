//! Internal drags carry project identities only. The destination owns the edit.
use super::*;
use std::cell::OnceCell;

pub(super) struct Drag {
    from: Value,
    ids: OnceCell<Vec<String>>,
    token: Rc<Source>,
}

pub(super) struct Source {
    project: String,
    revision: Value,
}

impl Source {
    fn matches(&self, view: &CreationPanel) -> bool {
        let project = &view.data["project"];
        view.ready() && project["id"] == self.project && project["revision"] == self.revision
    }
}

struct Active(gpui::WindowId, std::rc::Weak<Source>);
impl gpui::Global for Active {}

pub(crate) fn dragging_asset(window: &Window, cx: &App) -> bool {
    cx.has_active_drag() && cx.try_global::<Active>().is_some_and(|a| a.0 == window.window_handle().window_id() && a.1.strong_count() > 0)
}

pub(super) fn source(view: &CreationPanel, window: &Window, cx: &App) -> Option<std::rc::Weak<Source>> {
    if !dragging_asset(window, cx) { return None; }
    let token = &cx.global::<Active>().1;
    token.upgrade()?.matches(view).then(|| token.clone())
}

struct Preview(String);
impl Render for Preview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let action = match operation(window.modifiers()) {
            "assets.copy" => crate::i18n::tr("复制"), "assets.move" => crate::i18n::tr("移动"), _ => crate::i18n::tr("链接"),
        };
        div().flex().flex_col().text_color(rgb(0xffffff)).text_size(type_px(16.))
            .child(div().max_w(px(300.)).truncate().child(format!("{action} · {}", self.0)))
            .child(crate::i18n::tr("输入框 @ 引用 · Ctrl 复制 · Shift 链接"))
    }
}

fn operation(mods: gpui::Modifiers) -> &'static str {
    if mods.control || mods.platform { "assets.copy" } else if mods.shift { "assets.update" } else { "assets.move" }
}

impl CreationPanel {
    pub(in crate::creation) fn asset_source<E: StatefulInteractiveElement>(&self, element: E, asset: &Value, cx: &Context<Self>) -> E {
        if !self.ready() { return element; }
        let project = &self.data["project"];
        let token = Rc::new(Source { project: studio::id(project).to_owned(), revision: project["revision"].clone() });
        let drag = Drag { from: self.move_source(self.entry_folder(asset)), ids: OnceCell::new(), token };
        let owner = cx.entity();
        let id = studio::id(asset).to_owned();
        let name = file_name(asset).to_owned();
        element.on_drag(drag, move |drag, _, window, cx| {
            cx.set_global(Active(window.window_handle().window_id(), Rc::downgrade(&drag.token)));
            let view = owner.read(cx);
            let ids = drag.ids.get_or_init(|| {
                if matches!(view.page, CreationPage::Assets | CreationPage::Entities) && !view.entity_target() && view.form["assetIds"][&id] == true { view.selected_assets() }
                else { vec![id.clone()] }
            });
            let title = if ids.len() == 1 { name.clone() } else { crate::tr_format!("{} 项素材", "{} assets", ids.len()) };
            cx.new(|_| Preview(title))
        })
    }

    pub(in crate::creation) fn asset_receiver<E: InteractiveElement>(&self, element: E, cx: &Context<Self>,
        receive: impl Fn(&mut Self, &[String], &Value, gpui::Modifiers, &mut Context<Self>) + 'static) -> E {
        self.receive_assets(element, cx, move |this, ids, from, window, cx| receive(this, ids, from, window.modifiers(), cx))
    }

    pub(in crate::creation) fn receive_assets<E: InteractiveElement>(&self, element: E, cx: &Context<Self>,
        receive: impl Fn(&mut Self, &[String], &Value, &mut Window, &mut Context<Self>) + 'static) -> E {
        element.on_drop(cx.listener(move |this, drag: &Drag, window, cx| {
            cx.stop_propagation();
            if !drag.token.matches(this) { return; }
            if let Some(ids) = drag.ids.get() { receive(this, ids, &drag.from, window, cx); }
        }))
    }

    pub(in crate::creation) fn asset_destination<E: InteractiveElement>(&self, element: E, folder: String, cx: &Context<Self>) -> E {
        self.asset_receiver(element, cx, move |this, ids, from, mods, cx| {
            let op = operation(mods);
            let Some(args) = drop_args(&this.data["project"], ids, from, &folder, op) else { return };
            this.send(op, args, cx);
        })
    }
}

pub(super) fn drop_args(project: &Value, ids: &[String], from: &Value, folder: &str, op: &str) -> Option<Value> {
    if op == "assets.copy" { return Some(json!({"ids":ids, "folderId":folder})); }
    let selected: BTreeSet<_> = ids.iter().map(String::as_str).collect();
    let ids: Vec<_> = rows(&project["assets"]).iter().filter(|a| selected.contains(studio::id(a)))
        .filter(|a| if op == "assets.move" { from.is_object() || from.as_str().map_or_else(|| primary_folder(a) != folder, |source| source != folder) }
            else { !in_folder(a, folder) }).map(studio::id).collect();
    if ids.is_empty() { return None; }
    Some(if op == "assets.move" { json!({"ids":ids, "from":from, "folderId":folder}) }
        else { json!({"ids":ids, "link":folder}) })
}

#[test]
fn drop_uses_the_source_entry_and_skips_existing_links() {
    let project = json!({"assets":[{"id":"a","folder":"","links":["image"]},{"id":"b","folder":""}]});
    let ids = ["a".to_owned(), "b".to_owned()];
    let link = operation(gpui::Modifiers { shift:true, ..Default::default() });
    assert_eq!(drop_args(&project, &ids, &Value::Null, "entity:hero/", link), Some(json!({"ids":["a","b"],"link":"entity:hero/"})));
    assert_eq!(drop_args(&project, &ids, &Value::Null, "image", link), Some(json!({"ids":["b"],"link":"image"})));
    let mov = operation(Default::default());
    assert_eq!(mov, "assets.move");
    assert!(drop_args(&project, &ids, &Value::Null, "folder:", mov).is_none());
    assert_eq!(drop_args(&project, &ids[..1], &json!("image"), "folder:", mov).unwrap()["from"], "image");
    assert_eq!(drop_args(&project, &ids, &Value::Null, "folder:", operation(gpui::Modifiers::control())), Some(json!({"ids":ids,"folderId":"folder:"})));
}
