//! Search in the draft itself. Tab accepts a handle; Enter keeps its send action.
use super::*;
use gpui::{ScrollStrategy, UniformListScrollHandle, uniform_list};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Menu {
    dismissed: bool,
    active: usize,
    scroll: UniformListScrollHandle,
}

impl Menu {
    pub(super) fn reset(&mut self) {
        self.dismissed = false;
        self.active = 0;
        self.scroll.0.borrow().base_handle.set_offset(Default::default());
    }
}

pub(super) fn trigger(text: &str, selection: Range<usize>) -> Option<Range<usize>> {
    if !selection.is_empty() { return None; }
    let prefix = text.get(..selection.start)?;
    let at = prefix.rfind(['@','＠'])?;
    let before = &prefix[..at];
    // ASCII words before @ are usually email addresses. An already directed
    // token may be followed immediately by the next handle, e.g. @AI@导演.
    if before.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && !before.split_whitespace().next_back()?.contains(['@','＠']) { return None; }
    if prefix[at..].contains(|c: char| c.is_whitespace() || matches!(c, '"' | '，' | '。' | ',' | '!' | '?' | '！' | '？')) { return None; }
    Some(at..selection.start)
}

fn matching(members: &[Value], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let mut result = members.iter().enumerate().filter_map(|(i,m)| {
        (query.is_empty() || label(&m["name"]).to_lowercase().contains(&query)
            || label(&m["duty"]).to_lowercase().contains(&query)).then_some(i)
    }).collect::<Vec<_>>();
    if !members.is_empty() && ("everyone".contains(&query) || "全体".contains(&query)) { result.push(members.len()); }
    result
}

impl BotPanel {
    fn matching_members(&self, editor: &Entity<TextareaState>, cx: &gpui::App) -> Option<Vec<usize>> {
        if self.rooms.extras.mentions.dismissed { return None; }
        let state = editor.read(cx);
        let text = state.value();
        let at = trigger(&text,state.selected_range())?;
        let query = text[at].trim_start_matches(['@','＠']);
        let members = rows(&self.rooms.current["members"]);
        (!members.is_empty()).then(|| matching(members,query))
    }

    pub(in crate::bots::groups) fn mention_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let room = label(&self.rooms.current["id"]);
        let Some(input) = self.rooms.drafts.get(room).and_then(|draft| draft.editor.as_ref()) else { return; };
        if !self.enabled || !input.focus_handle(cx).is_focused(window)
            || input.update(cx, |e,cx| e.marked_text_range(window,cx).is_some()) { return; }
        let indices = self.matching_members(input,cx);
        if key == "tab" && indices.as_ref().is_none_or(Vec::is_empty) {
            let draft = &self.rooms.drafts[room];
            if draft.attachments.is_empty() && input.read(cx).value().trim().is_empty() { return; }
            window.prevent_default();
            cx.stop_propagation();
            self.submit_group(true, window, cx);
            return;
        }
        let Some(indices) = indices else { return; };
        let menu = &mut self.rooms.extras.mentions;
        let count = indices.len();
        match key {
            "escape" => menu.dismissed = true,
            "up" | "down" if count != 0 => {
                menu.active = (menu.active + if key == "down" { 1 } else { count-1 }) % count;
                menu.scroll.scroll_to_item(menu.active,ScrollStrategy::Nearest);
            }
            "tab" if count != 0 => {
                let i = indices[menu.active.min(count-1)];
                let member = rows(&self.rooms.current["members"]).get(i);
                let name = member.map_or("everyone", |m| label(&m["name"]));
                insert_token(input, &format!("@{name}"), true, window, cx);
                menu.dismissed = true;
            }
            _ => return,
        }
        window.prevent_default(); cx.stop_propagation(); cx.notify();
    }

    pub(super) fn mention_panel(&self, input: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let indices = self.matching_members(input,cx)?;
        let count = indices.len();
        let active = self.rooms.extras.mentions.active.min(count.saturating_sub(1));
        let p = self.palette;
        let forced = p == NativePalette::Contrast;
        let glass = cx.try_global::<style::PanelGlass>().filter(|_| !forced).and_then(|f| (f.picker)(window,cx,16.));
        let layer = glass.as_ref().map(|g| g.option.clone());
        let viewport = window.fully_visible_bounds();
        let width = (viewport.size.width - px(24.)).clamp(px(1.),px(440.));
        let height = (px(60.) * count.clamp(1,5)).min(viewport.size.height * 0.4);
        let mut menu = div().id("room-mention-menu").role(gpui::Role::ListBox).relative().w(width).h(height+px(16.)).p_2()
            .rounded(px(16.)).when(glass.is_none(), |d| d.bg(rgb(p.colors().panel)))
            .when(forced, |d| d.border_1().border_color(rgb(p.colors().border)))
            .children(glass.map(|g| g.plate)).on_scroll(|_,_,cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_,window,_| window.prevent_default())
            .on_mouse_down_out(cx.listener(|panel,_,_,cx| { panel.rooms.extras.mentions.dismissed = true; cx.notify(); }));
        if count == 0 {
            return Some(menu.child(style::settings_hint(tr("没有匹配的智能体"),p)).into_any_element());
        }
        let scroll = &self.rooms.extras.mentions.scroll;
        let wheel = controls::SmoothScrollHandle::retained("room-member-scroll",Some(&scroll.0.borrow().base_handle),false,window,cx);
        let owner = cx.entity();
        let target = input.clone();
        let list = uniform_list("room-members",count,move |range,window,cx| {
            range.map(|index| {
                let panel = owner.read(cx);
                let members = rows(&panel.rooms.current["members"]);
                let item = members.get(indices[index]);
                let name = item.map_or("everyone", |m| label(&m["name"])).to_owned();
                let avatar = item.and_then(|m| panel.avatars.get(label(&m["botId"]))).cloned();
                let duty = item.map_or_else(|| crate::tr_format!("{} 位成员", "{} members", members.len()), |m| label(&m["duty"]).to_owned());
                let epoch = panel.wire.scope().epoch;
                let selected = index == active;
                let id = ElementId::from(format!("room-choice-{name}"));
                let row = div().id(id.clone()).relative().size_full().px_3().flex().gap_2().items_center().cursor_pointer()
                    .role(gpui::Role::ListBoxOption).aria_selected(selected).aria_label(format!("@{name} · {duty}"))
                    .when(selected, |d| d.underline());
                let (row, lift) = style::feedback(row,id,epoch,true,p,window,cx);
                let editor = target.clone();
                let row = style::Projected(row.children(layer.as_ref().map(|g| g(12.,lift))))
                    .when_some(avatar, |row,image| row.child(avatar::view(&image,36.)))
                    .text_color(style::hover_ink(p, if selected { p.selection_ink() } else { p.colors().text },lift))
                    .child(div().flex_1().min_w_0().flex().flex_col()
                        .child(div().truncate().text_size(px(18.)).child(format!("@{name}")))
                        .when(!duty.is_empty(), |col| col.child(div().truncate().text_size(px(15.)).text_color(rgb(p.colors().muted)).child(duty))))
                    .child(if selected { "Tab" } else { "" })
                    .on_click(move |_,window,cx| { insert_token(&editor,&format!("@{name}"),true,window,cx); cx.stop_propagation(); });
                div().w_full().h(px(60.)).py(px(2.)).child(row.with_images())
            }).collect()
        }).track_scroll(scroll).w_full().h(height);
        menu = menu.child(list).child(wheel.wheel_listener(false, |_| None));
        Some(menu.into_any_element())
    }
}

#[test]
fn mention_at_caret_accepts_adjacent_handles_and_matches_duties() {
    let text = "🙂 @AI@审 保留";
    let caret = text.find(" 保留").unwrap();
    assert_eq!(&text[trigger(text,caret..caret).unwrap()],"@审");
    assert!(trigger("mail@work",9..9).is_none());
    assert!(trigger("@AI ",4..4).is_none());
    assert!(trigger("@AI",1..3).is_none());
    let members = json!([{"name":"AI"},{"name":"乙#2","duty":"审核"}]);
    assert_eq!(matching(rows(&members),"审"),[1]);
    assert_eq!(matching(rows(&members),"ai"),[0]);
    assert_eq!(matching(rows(&members),"全体"),[2]);
}
