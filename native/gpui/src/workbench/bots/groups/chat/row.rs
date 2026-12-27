//! Announcement, stored messages and live speakers in transcript order.
use super::*;
use crate::chat_view::group_reading;
use gpui::AnyElement;

impl BotPanel {
    pub(super) fn group_row(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let rooms = &self.rooms;
        let group = &rooms.current;
        let shell = div().w_full().min_w_0().px_4().flex().flex_col().gap_2();
        if index == 0 {
            let mut intro = shell;
            if let Some(notice) = group["announcement"].as_str().filter(|s| !s.is_empty()) {
                intro = intro.child(style::settings_card(tr("群公告"), notice, p, cx).mb_2());
            }
            if rooms.earlier {
                intro = intro.child(self.action("group-earlier", tr("查看更早的消息"), window, cx, |p, cx| {
                    p.send("group.read", json!({"groupId":p.rooms.current["id"],"before":p.rooms.messages[0].seq}), cx);
                }).mb_2());
            }
            return intro.into_any_element();
        }
        let stored = rooms.messages.get(index - 1);
        let msg = stored.unwrap_or_else(|| &rooms.speakers[index - 1 - rooms.messages.len()]);
        let live = stored.is_none();
        let bot = msg.bot_id.as_deref().unwrap_or_default();
        let notice = msg.notice == 1;
        let profile = crate::bots::PersonalProfile::current(cx);
        let author = if live {
            member_name(group, bot).unwrap_or(bot)
        } else if bot.is_empty() && !notice { profile.name() } else { msg.name.as_str() };
        let mine = bot.is_empty() && !notice;
        let mut heading = style::actions().when(mine, |bar| bar.justify_end());
        if !author.is_empty() { heading = heading.child(div().min_w_0().truncate().text_color(rgb(p.selection_ink())).child(author.to_owned())); }
        if notice { heading = heading.child(tr("提示")); }
        if let Some(n) = msg.round {
            heading = heading.child(style::settings_hint(&crate::tr_format!("第 {n} 轮", "Round {n}"), p));
        }
        let room = label(&group["id"]);
        let key = if let Some(seq) = msg.seq {
            let key = format!("group-row-{room}-{seq}");
            let id = room.to_owned();
            if msg.retry.is_some() {
                heading = heading.child(self.action(format!("retry-{key}"), tr("重试"), window, cx, move |p, cx| {
                    let mut args = p.group_args();
                    args["seq"] = json!(seq);
                    p.send("group.retry", args, cx);
                }).h(px(30.)).px_2());
            } else if !notice {
                heading = heading.child(self.action(format!("quote-{key}"), tr("引用"), window, cx, move |p, _| {
                    p.rooms.drafts.entry(id.clone()).or_default().quote = Some(seq);
                }).h(px(30.)).px_2());
            }
            key
        } else {
            let stage = match msg.stage.as_str() {
                "understanding" => tr("感知"), "decision" | "thinking" => tr("思考"), "action" => tr("行动"),
                "replying" => tr("正在写回复"), "memory" => tr("记忆"), "done" => tr("已完成"), _ => tr("运行中"),
            };
            heading = heading.child(style::settings_hint(stage, p));
            if !msg.tool.is_empty() {
                heading = heading.child(style::settings_hint(&msg.tool, p));
            }
            format!("group-speaker-{room}-{bot}")
        };
        let mut card = style::settings_surface(p, cx).w_auto().max_w_full().p_3().gap_1();
        if let Some(quote) = &msg.quote && let Some(seq) = quote.seq {
            let author = if quote.name.is_empty() { profile.name() } else { quote.name.as_str() };
            card = card.child(style::settings_hint(&format!("↪ #{seq} {author} · {}", quote.text), p).truncate());
        }
        if !msg.thinking.is_empty() {
            card = card.child(style::settings_hint(&msg.thinking, p).pl_3().whitespace_normal());
        }
        let text = msg.text.as_str();
        if notice { card = card.child(crate::i18n::message(text)); }
        else if !text.is_empty() {
            let root = (!bot.is_empty()).then_some(msg.cwd.as_str());
            card = card.child(rooms.reader.document.markdown(key.clone().into(), index, text, root, live, window));
        }
        for (slot, attachment) in msg.attachments.iter().enumerate() {
            let name = attachment.name.as_str();
            if attachment.kind == "image" {
                card = card.child(group_reading::attachment(attachment.path.clone(), name, slot));
            }
            card = card.child(style::settings_hint(name, p).truncate());
        }
        if notice {
            return shell.id(key).items_center().pb_3().child(heading).child(card).into_any_element();
        }
        let column = div().flex().flex_col().min_w_0().max_w(gpui::relative(0.82)).gap_1()
            .when(mine, |col| col.items_end()).when(!mine, |col| col.items_start())
            .child(heading).child(card);
        shell.id(key).flex_row().items_start().gap_3().pb_4()
            .when(mine, |row| row.flex_row_reverse())
            .child(self.badge(author, if mine { profile.image.as_ref() } else { self.avatars.get(bot) }, 40., live && msg.stage != "done"))
            .child(column).into_any_element()
    }
}
