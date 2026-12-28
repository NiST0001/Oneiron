use super::*;
use crate::i18n::tr;
use gpui::Focusable;

#[cfg(all(test, target_os = "linux"))]
#[test]
fn picker_binds_an_entity_and_keeps_the_label_on_save() {
    use gpui::{KeyDownEvent, Keystroke, PlatformInput};
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let mut view = None;
        let win = cx.open_window_sync(Default::default(), |window, cx| {
            let panel = cx.new(|_| {
                let mut p = CreationPanel::new(Default::default());
                p.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
                p.enabled = true;
                p.settings = json!({"installed":true,"enabled":true});
                p.data = json!({"project":{"id":"p","revision":1,"name":"山海","entities":[
                    {"id":"a","name":"山","variants":[]}, {"id":"b","name":"海","variants":[{"id":"v","name":"夜"}]}]}});
                p.page = CreationPage::Entities;
                p.browse_entity("a");
                p
            });
            view = Some(panel.clone());
            cx.new(|cx| gpui_base::Root::new(panel, window, cx))
        }).unwrap();
        let win = gpui::AnyWindowHandle::from(win);
        let panel = view.unwrap();
        win.update(cx, |_, window, cx| {
            window.refresh(); window.draw(cx).clear(cx);
            panel.update(cx, |p, cx| p.open_relation_picker(window, cx));
        }).unwrap();
        win.update(cx, |_, window, cx| {
            window.refresh(); window.draw(cx).clear(cx);
            assert!(panel.read(cx).mention.is_some());
            window.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke::parse("enter").unwrap(), is_held: false, prefer_character_input: false,
            }), cx);
        }).unwrap();
        win.update(cx, |_, window, cx| {
            window.refresh(); window.draw(cx).clear(cx);
            let field = panel.read(cx).fields["relation:0:label"].clone();
            field.update(cx, |s, cx| s.set_value("守护", window, cx));
            let payload = panel.read(cx).entity_payload(cx).unwrap();
            assert_eq!(payload["relations"][0]["entityId"], "b");
            assert_eq!(payload["relations"][0]["label"], "守护");
        }).unwrap();
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}

// The source owns the record. Reverse links always reflect the current project.
pub(in crate::creation) fn connections<'a>(project: &'a Value, entity: &'a Value)
    -> impl Iterator<Item = (&'a Value, &'a Value, bool)> {
    let all = &project["entities"];
    let outgoing = rows(&entity["relations"]).iter().filter_map(move |r| {
        Some((studio::find(all, r["entityId"].as_str()?)?, r, false))
    });
    outgoing.chain(rows(all).iter().flat_map(move |other| {
        rows(&other["relations"]).iter().filter(move |r| r["entityId"] == entity["id"])
            .map(move |r| (other, r, true))
    }))
}

impl CreationPanel {
    pub(in crate::creation) fn add_relation(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let list = &mut self.form["entity"]["relations"];
        if !list.is_array() { *list = json!([]); }
        let list = list.as_array_mut().unwrap();
        let index = list.len();
        list.push(json!({"entityId":id}));
        self.line_state(&format!("relation:{index}:label"), "", window, cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn read_relations(&self, entity: &mut Value, cx: &App) -> Result<(), String> {
        let Some(list) = entity["relations"].as_array_mut() else { return Ok(()) };
        for (i, edge) in list.iter_mut().enumerate() {
            if edge.is_null() { continue; }
            for key in ["label", "note"] {
                let field = format!("relation:{i}:{key}");
                if self.fields.contains_key(&field) { edge[key] = json!(self.value(&field, cx).trim()); }
            }
            if label(&edge["label"]).is_empty() { return Err(tr("请填写关系名称").into()); }
        }
        list.retain(|r| !r.is_null());
        Ok(())
    }

    pub(super) fn relation_editor(&mut self, entity: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let search = self.body_input(mentions::RELATION, "", window, cx);
        let add = style::action("relation-add", tr("@ 关联实体"), self.ready(), self.wire.scope().epoch, p, window, cx)
            .on_click(cx.listener(|this, _, window, cx| this.open_relation_picker(window, cx)));
        let mut panel = style::settings_surface(p, cx).gap_3().child(div().w_full().flex().items_center().gap_3()
            .child(studio::heading(tr("关系"))).child(div().flex_1().min_w_0().child(search)).child(add));
        for (i, edge) in rows(&entity["relations"]).iter().enumerate() {
            if edge.is_null() { continue; }
            let Some(other) = studio::find(&self.data["project"]["entities"], label(&edge["entityId"])) else { continue };
            let name = label(&other["name"]).to_owned();
            let cover = featured_image(&self.data["project"]["assets"], other, display_look(other));
            let mut target = div().flex().items_center().gap_2().min_w_0().flex_basis(px(176.)).text_color(rgb(p.selection_ink())).child("→");
            if let Some(path) = cover.and_then(|a| a["thumbnail"].as_str()).filter(|s| !s.is_empty()) {
                target = target.child(div().size(px(42.)).rounded_full().overflow_hidden().flex_none().child(self.thumb(path, 42., 42.)));
            }
            let remove = self.action(("relation-remove", i), tr("移除"), window, cx, move |this, _| {
                // Keep the other editors and their selections bound to the same slots.
                this.form["entity"]["relations"][i] = Value::Null;
                for key in ["label", "note"] { this.fields.remove(&format!("relation:{i}:{key}")); }
            });
            panel = panel.child(div().w_full().flex().flex_wrap().gap_3().items_center()
                .child(target.child(div().truncate().child(format!("@{name}"))))
                .child(self.field(&format!("relation:{i}:label"), tr("关系名称"), label(&edge["label"]), window, cx).flex_basis(px(156.)).flex_grow(1.))
                .child(self.field(&format!("relation:{i}:note"), tr("备注（可选）"), label(&edge["note"]), window, cx).flex_basis(px(220.)).flex_grow(2.))
                .child(remove));
        }
        for (source, edge, _) in connections(&self.data["project"], entity).filter(|r| r.2) {
            let text = format!("←  @{}  ·  {}", label(&source["name"]), label(&edge["label"]));
            let note = label(&edge["note"]);
            panel = panel.child(div().w_full().flex().flex_wrap().gap_2().child(text)
                .when(!note.is_empty(), |d| d.child(studio::caption(note, p))));
        }
        panel
    }
}
