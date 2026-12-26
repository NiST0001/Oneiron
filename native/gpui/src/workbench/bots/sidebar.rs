//! Directory actions use Bot IDs. Only a confirmed SDK selection lights a card.
use super::*;
use crate::{controls::StatusHint, sidebar::{BotList, BotRow}};
use gpui::{App, FontWeight, rgb};

pub(super) fn mode_label(bot: &Value) -> String {
    let mode = match label(&bot["mode"]) { "cognition" => crate::i18n::tr("心智"), "direct" => crate::i18n::tr("普通"), _ => "" };
    if bot["status"] == "archived" { crate::tr_format!("{mode} · 已归档", "{mode} · Archived") } else { mode.into() }
}

pub(crate) fn bot_card(id: ElementId, name: &str, mode: &str, avatar: Option<Div>, selected: bool, pulse: Option<f32>, enabled: bool, epoch: u64,
    p: NativePalette, window: &mut Window, cx: &mut App) -> style::Projected<Button> {
    let hint: gpui::SharedString = format!("{name} · {mode}").into();
    let card = style::selection_card(Button::new(id.clone()).disabled(!enabled)
        .accessibility_label(hint.clone()).when(enabled, |b| b.cursor_pointer())
        .tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), p == NativePalette::Contrast)).into())
        .focus_visible(|s| s.underline()), selected, p)
        .overflow_hidden().py_2().px_2().flex_row().items_center().gap_2()
        .children(avatar)
        .child(div().flex_1().min_w_0().flex().flex_col()
            .child(div().w_full().text_left().truncate().text_size(px(19.)).line_height(px(26.))
                .font_weight(FontWeight::SEMIBOLD).text_color(rgb(p.colors().text)).child(name.to_owned()))
            .child(div().w_full().text_left().truncate().text_size(px(15.)).line_height(px(20.))
                .text_color(rgb(p.colors().muted)).child(mode.to_owned())));
    style::selection_feedback(card, id.clone(), epoch, enabled, 15., p, window, cx)
        .relative().child(crate::controls::selection_corners_gain(id, selected, p, crate::controls::content_glass::SurfaceLevel::Raised, pulse))
}

impl BotPanel {
    pub(crate) fn sidebar(&self, list: &mut BotList<'_>, active: Option<&str>, width: f32, search: &Entity<InputState>,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let compact = width < 224.;
        let query = search.read(cx).value().trim().to_lowercase();
        let mut header = style::actions().justify_between()
            .child(div().text_size(px(18.)).child(crate::i18n::tr("智能体")))
            .child(self.action("bots-refresh", crate::i18n::tr("刷新"), window, cx, |p,cx| p.send("list", json!({}), cx)).px_2());
        if self.template.is_object() {
            header = header.child(self.action("bots-create", if compact { crate::i18n::tr("新建") } else { crate::i18n::tr("＋ 新建智能体") }, window, cx,
                |p,cx| p.edit_profile(p.template.clone(), cx)).px_2());
        }
        let mut body = div().w_full().min_w_0().flex().flex_col().gap_2().text_color(rgb(p.colors().text))
            .child(header).child(style::input(search, p, cx));
        style::notifications::sync("bot-list-notice", self.error.as_deref().filter(|_| self.page == Page::List), window, cx);

        let (with_groups, mut found) = self.group_rows(list, body, &query, window, cx);
        body = with_groups;
        let active = active.filter(|_| !matches!(self.page, Page::Group | Page::GroupEdit));
        for archived in [false, true] {
            let indices: Vec<_> = self.bots.iter().enumerate().filter_map(|(i, bot)| {
                ((bot["status"] == "archived") == archived && (query.is_empty()
                    || label(&bot["name"]).to_lowercase().contains(&query) || mode_label(bot).to_lowercase().contains(&query))).then(|| (i, label(&bot["botId"]).to_owned()))
            }).collect();
            if indices.is_empty() { continue; }
            found = true;
            if archived {
                body = body.child(div().pt_3().text_size(px(16.)).text_color(rgb(p.colors().muted))
                    .child(crate::tr_format!("已归档 · {}", "Archived · {}", indices.len())));
            }
            let active = active.map(str::to_owned);
            body = body.child(list.band(if archived { "archived" } else { "agents" }, indices,
                query.is_empty() && self.ready(), cx.entity(), move |panel, i, row, window, cx| {
                    let bot = &panel.bots[i];
                    let current = !archived && bot["botId"].as_str() == active.as_deref();
                    panel.bot_row(bot, row, current, compact, window, cx).into_any_element()
                }));
        }
        if !found && self.template.is_object() {
            body = body.child(style::settings_hint(if query.is_empty() { crate::i18n::tr("暂无智能体") } else { crate::i18n::tr("没有匹配的智能体") }, p));
        }
        body
    }

    pub(crate) fn menu_identity(&self, id: &str) -> Option<(&str, u64)> {
        if !self.ready() { return None; }
        let bot = self.bots.iter().find(|b| b["botId"] == id)?;
        Some((label(&bot["name"]), self.wire.scope().epoch))
    }

    pub(crate) fn delete_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        self.send("delete", json!({"botId":id}), cx);
    }

    pub(super) fn open_member(&mut self, bot: Value, cx: &mut Context<Self>) {
        self.selected = bot;
        self.send("open", json!({"botId":self.selected["botId"]}), cx);
    }

    fn bot_row(&self, bot: &Value, row: BotRow, current: bool, compact: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = label(&bot["botId"]);
        let name = label(&bot["name"]);
        let archived = bot["status"] == "archived";
        let selected = bot.clone();
        let key = ElementId::from(format!("bot-select-{id}"));
        let running = !archived && (self.rooms.speaking(id)
            || self.bot_paths.get(id).is_some_and(|path| row.running(path, cx)));
        let avatar = Some(self.badge(name, self.avatars.get(id), if compact { 30. } else { 44. }, running));
        let pulse = row.pulse;
        let card = row.bind_bot(cx.entity(), bot_card(key, name, &mode_label(bot), avatar, current, pulse, self.ready(), self.wire.scope().epoch,
            self.palette, window, cx), cx.listener(move |panel, _, _, cx| {
                if !panel.ready() { return; }
                panel.picker.retire();
                if archived {
                    panel.configure(label(&selected["botId"]), cx);
                } else if current {
                    panel.show(Page::List, Value::Null);
                    cx.emit(ShowBotPage);
                } else {
                    panel.open_member(selected.clone(), cx);
                }
                cx.stop_propagation();
                cx.notify();
            }));
        let row = div().size_full().flex().items_center().gap_1()
            .child(div().flex_1().min_w_0().h_full().child(card));
        if !archived { return row; }
        let target = id.to_owned();
        let title = crate::i18n::tr("恢复");
        row.child(self.action(format!("bot-restore-{id}"), title, window, cx, move |panel,cx| {
            panel.send("archive", json!({"botId":target,"archived":false}), cx);
        }).px_2().flex_none().when(compact, |b| b.px_1().text_size(px(14.)))
            .accessibility_label(format!("{title} · {name}")))
    }
}
