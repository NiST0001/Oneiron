use super::*;

impl BotPanel {
    pub(in crate::bots) fn group_rows(&self, mut body: Div, query: &str, window: &mut Window, cx: &mut Context<Self>) -> (Div, bool) {
        if !self.template.is_object() { return (body, false); }
        body = body.child(style::actions().justify_between().child(tr("群聊"))
            .child(self.action("new-group", tr("＋ 新建群聊"), window, cx, |p,cx| {
                p.edit_group(json!({"name":"", "announcement":"", "mode":"free", "host":"", "members":[]}), cx);
            })));
        let mut found = false;
        for group in &self.rooms.list {
            let name = label(&group["name"]);
            let members = rows(&group["members"]);
            if !name.to_lowercase().contains(query) && !members.iter().any(|m| label(&m["name"]).to_lowercase().contains(query)) { continue; }
            found = true;
            let id = label(&group["id"]).to_owned();
            let selected = match self.page {
                Page::Group => self.rooms.current["id"] == id,
                Page::GroupEdit => self.form["id"] == id,
                _ => false,
            };
            let detail = crate::tr_format!("{} 位成员 · {}", "{} members · {}", members.len(), mode(label(&group["mode"])));
            let card = bot_card(format!("room-{id}").into(), name, &detail, None, selected, self.ready(), self.wire.scope().epoch,
                self.palette, window, cx).on_click(cx.listener(move |p, _, _, cx| {
                    if p.ready() { p.send("group.read", json!({"groupId":id}), cx); cx.stop_propagation(); }
                }));
            body = body.child(div().w_full().flex_none().h(px(68.)).child(card));
        }
        if found { body = body.child(div().pt_2().child(tr("智能体"))); }
        (body, found)
    }

    pub(in crate::bots) fn group_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        style::notifications::sync("bot-notice",self.error.as_deref(),window,cx);
        let group = &self.rooms.current;
        let members = rows(&group["members"]);
        let name = |id: &str| members.iter().find(|m| m["botId"] == id).map_or("", |m| label(&m["name"]));
        let mut actions = self.modes(false,window,cx);
        if let Some(speaker) = &self.rooms.speaker && !name(speaker).is_empty() {
            actions = actions.child(style::settings_hint(&crate::tr_format!("本轮：{} · {}", "This turn: {} · {}",mode(&self.rooms.running_mode),name(speaker)),p));
        } else if group["mode"] == "host" && !members.is_empty() {
            actions = actions.child(style::settings_hint(name(label(&group["host"])),p));
        }
        let header = style::settings_row(label(&group["name"]),"",p).child(actions)
            .child(self.action("group-edit",tr("群设置"),window,cx, |p,cx| p.edit_group(p.rooms.current.clone(),cx)))
            .child(self.action("group-refresh",tr("刷新"),window,cx, |p,cx| p.group_request("group.read",cx)));
        let mut log = style::settings_page(p).pt_2().pb_2().gap_3();
        if let Some(notice) = group["announcement"].as_str().filter(|s| !s.is_empty()) {
            log = log.child(style::settings_card(tr("群公告"),notice,p,cx));
        }
        if self.rooms.earlier {
            log = log.child(self.action("group-earlier",tr("查看更早的消息"),window,cx,|p,cx| {
                p.send("group.read",json!({"groupId":p.rooms.current["id"],"before":p.rooms.messages[0]["seq"]}),cx);
            }));
        }
        for msg in &self.rooms.messages {
            let author = label(&msg["name"]);
            let mut row = style::actions();
            if let Some(pic) = self.avatars.get(label(&msg["botId"])) { row = row.child(avatar::view(pic,32.)); }
            let title = if msg["botId"].is_null() { tr("我") } else { author };
            row = row.child(div().text_color(rgb(p.selection_ink())).child(title.to_owned()));
            if msg["notice"] == 1 { row = row.child(tr("提示")); }
            let text = label(&msg["text"]);
            let text = if msg["notice"] == 1 { crate::i18n::message(text) } else { text.to_owned() };
            log = log.child(style::settings_surface(p,cx).flex_none().p_3().gap_1().child(row).child(text));
        }
        let scroll = div().id("group-history").flex_1().min_h_0().w_full().flex().flex_col()
            .smooth_y(window,cx,Some(&self.scroll)).child(style::scroll_body(px(0.),log));
        div().size_full().flex().flex_col().items_center().gap_2().px_3().py_2().text_color(rgb(p.colors().text))
            .child(header.flex_none().max_w(px(1040.))).child(scroll).child(self.group_input(window,cx).max_w(px(1040.)))
    }
}
