use super::*;

impl BotPanel {
    pub(super) fn edit_group(&mut self, mut group: Value, cx: &mut Context<Self>) {
        for key in ["parallel", "rounds"] {
            if group[key].is_null() { group[key] = json!(1); }
        }
        if group["budget"].is_null() { group["budget"] = json!("0"); }
        self.rooms.duties.clear();
        self.show(Page::GroupEdit, group);
        cx.emit(ShowBotPage);
    }

    fn discussion_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut limits = style::actions().w_full().items_start().gap_3();
        for (key, title) in [("parallel", tr("并行人数")), ("rounds", tr("讨论轮数上限（0 为不限）"))] {
            let mut options = style::actions().gap_1();
            for n in i32::from(key == "parallel")..=8 {
                options = options.child(self.choice(format!("room-{key}-{n}"), &n.to_string(), self.form[key] == n,
                    window, cx, move |p| p.form[key] = json!(n)).px_2().accessibility_label(format!("{title} {n}")));
            }
            limits = limits.child(div().min_w_0().flex().flex_col().gap_1().child(title).child(options));
        }
        limits.child(self.field("/budget", tr("群预算（美元，0 为不限）"), false, window, cx)
            .min_w_0().flex_basis(px(216.)).flex_grow(1.))
    }

    pub(in crate::bots) fn group_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let editing = self.form["id"].is_string();
        let title = if editing { tr("群设置") } else { tr("新建群聊") };
        let save_enabled = self.ready() && !self.avatar.loading;
        let controls = style::actions().child(self.action("room-cancel", tr("返回"), window, cx, move |p,cx| {
            if editing { p.send("group.read", json!({"groupId":p.form["id"]}), cx); }
            else { p.show(Page::List, Value::Null); }
        })).child(self.action("room-save", if editing { tr("保存") } else { tr("创建") }, window, cx, |p,cx| {
            if p.avatar.loading { return; }
            let mut group = p.form.clone();
            p.avatar.apply(&mut group);
            for (path, field) in &p.fields { group[&path[1..]] = json!(field.value(cx)); }
            for m in group["members"].as_array_mut().unwrap() {
                if let Some(input) = p.rooms.duties.get(label(&m["botId"])) { m["duty"] = json!(input.read(cx).value().to_string()); }
            }
            p.send("group.save", json!({"group":group}), cx);
        }).map(|mut save| { save.0 = save.0.disabled(!save_enabled); save }));
        let mut page = style::settings_page(p).child(style::settings_header(title, "", p).child(controls))
            .child(style::settings_surface(p, cx)
                .child(style::actions().child(self.avatar_view(cx)).child(self.avatar_actions(window, cx)))
                .child(self.field("/name", tr("群名"), false, window, cx))
                .child(self.field("/announcement", tr("群公告"), true, window, cx)).child(self.modes(true, window, cx))
                .child(self.discussion_limits(window, cx))
                .child(style::settings_hint(tr("自主讨论中，有成员请求继续才进入下一轮。0 表示不限轮数，可能持续产生费用。"), p)));
        let members = rows(&self.form["members"]);
        let title = crate::tr_format!("群成员与职责 · {} 人", "Members and roles · {}", members.len());
        let mut roster = style::settings_card(&title, tr("群成员可随时添加或移除。职责仅在本群生效。"), p, cx);
        let mut choices = style::actions();
        for bot in self.bots.iter().filter(|b| b["status"] == "active") {
            let id = label(&bot["botId"]).to_owned();
            let name = label(&bot["name"]).to_owned();
            let selected = members.iter().any(|m| m["botId"] == id);
            let display = name.clone();
            choices = choices.child(self.choice(format!("room-member-{id}"), &display, selected, window, cx, move |p| {
                if selected { p.remove_member(&id); } else {
                    if rows(&p.form["members"]).is_empty() { p.form["host"] = json!(id); }
                    p.form["members"].as_array_mut().unwrap().push(json!({"botId":id,"name":name,"duty":""}));
                }
            }));
        }
        roster = roster.child(choices);
        for m in members {
            let id = label(&m["botId"]).to_owned();
            let name = label(&m["name"]);
            let available = self.bots.iter().any(|b| b["botId"] == id && b["status"] == "active");
            let input = self.rooms.duties.entry(id.clone()).or_insert_with(|| cx.new(|cx| InputState::new(window,cx)
                .placeholder(crate::i18n::placeholder("本群职责", window, cx)).default_value(label(&m["duty"]).to_owned()))).clone();
            let target = id.clone();
            roster = roster.child(style::settings_row(name, if available { "" } else { tr("成员不可用") }, p)
                .child(self.choice(format!("room-host-{id}"), tr("主持人"), self.form["host"] == id, window, cx,
                    move |p| p.form["host"] = json!(target)))
                .child(self.action(format!("room-remove-{id}"), tr("移除"), window, cx, move |p,_| p.remove_member(&id))))
                .child(style::input(&input, p, cx));
        }
        page = page.child(roster);
        if editing {
            let confirming = self.delete_confirm.is_some();
            page = page.child(style::actions().child(self.action("delete-group", if confirming { tr("确认删除群聊和全部记录") } else { tr("删除群聊…") }, window, cx, move |p,cx| {
                if confirming { p.send("group.delete", json!({"groupId":p.form["id"]}), cx); }
                else { p.delete_confirm = Some(label(&p.form["id"]).to_owned()); }
            })).when(confirming, |row| row.child(self.action("cancel-delete-group", tr("取消"), window,cx, |p,_| p.delete_confirm = None))));
        }
        page
    }

    pub(super) fn remove_member(&mut self, id: &str) {
        self.form["members"].as_array_mut().unwrap().retain(|m| m["botId"] != id);
        if self.form["host"] == id {
            self.form["host"] = json!(label(&self.form["members"][0]["botId"]));
        }
    }
}
