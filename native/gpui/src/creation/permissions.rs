use super::*;
use crate::controls::{RowBand, StatusHint};
use std::collections::HashSet;

fn identity(actor: &Value) -> (&str, &str) {
    (label(&actor["kind"]), label(&actor["id"]))
}

fn updated_grants<'a>(grants: &'a [Value], actor: &'a Value, revoke: bool) -> Vec<&'a Value> {
    let mut next: Vec<_> = grants.iter().filter(|g| identity(g) != identity(actor)).collect();
    if !revoke { next.push(actor); }
    next
}

impl CreationPanel {
    pub(super) fn permissions_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let (search, query) = self.directory_search("people-search", crate::i18n::tr("搜索会话或智能体的名称、ID"), window, cx);
        let filters = self.directory_kinds("peopleKind", &[("", crate::i18n::tr("全部")), ("session", crate::i18n::tr("普通会话")), ("bot", crate::i18n::tr("智能体"))], window, cx)
            .child(self.action("people-refresh", crate::i18n::tr("刷新名单"), window, cx, |this, cx| this.send("people", json!({}), cx)));
        let grants = rows(&self.data["grants"]);
        let granted: HashSet<_> = grants.iter().map(identity).collect();
        let summary = style::settings_card(&crate::tr_format!("工程授权 · {}", "Project access · {}", label(&self.data["project"]["name"])),
            crate::i18n::tr("默认仅可编辑工程和创建草案。开启「允许直接生成」后，助手可直接上传提示词和参考素材并提交图片、视频，可能立即扣费。"), p, cx).child(search).child(filters);
        let mut page = div().w_full().min_w_0().flex().flex_col().gap_3().child(summary);
        let kind = label(&self.form["peopleKind"]);
        // Revocation stays available even if the original actor has left the directory.
        for (revoke, title, actors) in [(true, crate::i18n::tr("已授权"), grants), (false, crate::i18n::tr("可授权"), self.people.as_slice())] {
            let indices: Vec<_> = actors.iter().enumerate().filter_map(|(i, actor)| {
                let key = identity(actor);
                ((kind.is_empty() || key.0 == kind) && (revoke || !granted.contains(&key))
                    && (query.is_empty() || label(&actor["name"]).to_lowercase().contains(&query)
                        || key.1.to_lowercase().contains(&query))).then_some(i)
            }).collect();
            let heading = format!("{title} · {}", indices.len());
            if indices.is_empty() {
                page = page.child(studio::caption(&heading, p));
                continue;
            }
            let mut card = style::settings_surface(p, cx);
            {
                let owner = cx.weak_entity();
                card = card.child(RowBand::new(indices.len(), 60., 8., move |visible, _, window, cx| {
                    owner.update(cx, |view, cx| {
                        let actors = if revoke { rows(&view.data["grants"]) } else { view.people.as_slice() };
                        indices[visible].iter().map(|&i| view.person_row(&actors[i], i, revoke, window, cx).into_any_element()).collect()
                    }).unwrap_or_default()
                }));
            }
            page = page.child(self.section(if revoke { "granted-people" } else { "available-people" },
                &heading, true, card, window, cx));
        }
        page
    }

    fn person_row(&self, actor: &Value, index: usize, revoke: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (kind, id) = identity(actor);
        let role = if kind == "bot" { crate::i18n::tr("智能体") } else { crate::i18n::tr("普通会话") };
        let title = format!("{role} #{} · {}", index + 1, label(&actor["name"]));
        let verb = if revoke { crate::i18n::tr("已授权") } else { crate::i18n::tr("授权") };
        let intent = if revoke { crate::i18n::tr("点击撤回授权") } else { crate::i18n::tr("点击授权") };
        let hint = gpui::SharedString::from(format!("{title}\n{id}\n{intent}"));
        let forced = self.palette == NativePalette::Contrast;
        let person = actor.clone();
        let action = self.action(format!("grant-{kind}-{id}"), verb, window, cx, move |this, cx| {
            let next = updated_grants(rows(&this.data["grants"]), &person, revoke);
            this.send("grants.set", json!({"grants":next}), cx);
        }).accessibility_label(format!("{verb} {hint}"))
            .tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into());
        div().size_full().min_w_0().flex().items_center().gap_3()
            .child(div().flex_1().min_w_0().flex().flex_col()
                .child(div().w_full().truncate().text_size(type_px(19.)).line_height(px(27.)).child(title))
                .child(div().w_full().truncate().text_color(rgb(self.palette.colors().muted))
                    .text_size(type_px(15.)).line_height(px(21.)).child(id.to_owned())))
            .when(revoke, |row| {
                let enabled = actor["directGeneration"] == true;
                let title = if enabled { crate::i18n::tr("允许直接生成 · 开") } else { crate::i18n::tr("允许直接生成 · 关") };
                let person = actor.clone();
                let toggle = self.action(format!("direct-{kind}-{id}"), title, window, cx, move |this, cx| {
                    let mut grants = rows(&this.data["grants"]).to_vec();
                    if let Some(grant) = grants.iter_mut().find(|g| identity(g) == identity(&person)) {
                        grant["directGeneration"] = json!(!enabled);
                        this.send("grants.set", json!({"grants": grants}), cx);
                    }
                }).accessibility_label(format!("{title} · {}", label(&actor["name"])));
                row.child(studio::active(toggle, enabled, self.palette, window, cx))
            })
            .child(studio::active(action, revoke, self.palette, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_edits_distinguish_actor_kind_and_preserve_unlisted_grants() {
        let bot = json!({"kind":"bot", "id":"shared", "name":"甲"});
        let session = json!({"kind":"session", "id":"shared", "name":"甲"});
        let old = json!({"kind":"session", "id":"unlisted", "name":"甲"});
        let grants = [old.clone(), bot.clone()];
        assert_eq!(updated_grants(&grants, &session, false), vec![&old, &bot, &session]);
        assert_eq!(updated_grants(&grants, &bot, true), vec![&old]);
    }
}
