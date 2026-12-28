//! Keyboard navigation uses the same slots and scroll handles as the virtual grids.
use super::*;
use crate::controls::RowGrid;
use gpui::{AnyElement, FocusHandle, Focusable, KeyDownEvent, Modifiers, point};

#[derive(Default)]
pub(super) struct Keys {
    pub pending: Option<(&'static str, usize, Modifiers)>,
    pub frame: Option<(&'static str, usize, Modifiers)>,
    pub path: Option<String>,
    pub paths: ScrollHandle,
}

pub(super) fn destination(key: &str, at: usize, count: usize, columns: usize, page: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match key {
        "left" => at.saturating_sub(1), "right" => at + 1,
        "up" => at.saturating_sub(columns), "down" => at + columns,
        "pageup" => at.saturating_sub(page), "pagedown" => at + page,
        "home" => 0, "end" => last, _ => return None,
    }.min(last))
}

pub(super) struct Grid {
    name: &'static str,
    count: usize,
    layout: RowGrid,
    scroll: ScrollHandle,
    pub arrival: Option<(usize, Modifiers)>,
}

impl Grid {
    pub fn new(name: &'static str, count: usize, layout: RowGrid, scroll: &ScrollHandle, keys: &mut Keys) -> Self {
        let arrival = keys.frame.take_if(|p| p.0 == name).map(|(_, i, mods)| (i, mods));
        Self { name, count, layout, scroll: scroll.clone(), arrival }
    }

    pub fn cell(&self, i: usize, window: &mut Window, cx: &mut Context<CreationPanel>,
        build: impl FnOnce(&FocusHandle, Option<Modifiers>, &mut Window, &mut Context<CreationPanel>) -> AnyElement) -> AnyElement {
        let Self { name, count, layout, .. } = *self;
        let focus = window.use_keyed_state((name, i), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let arrival = self.arrival.filter(|(at, _)| *at == i).map(|(_, mods)| mods);
        if arrival.is_some() {
            window.focus(&focus, cx);
            cx.notify();
        }
        let child = build(&focus, arrival, window, cx);
        let scroll = self.scroll.clone();
        div().size_full().child(child).on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
            let mods = e.keystroke.modifiers;
            if !this.ready() || this.asset_menu.is_some() || e.prefer_character_input { return; }
            if mods == Modifiers::alt() && e.keystroke.key == "up" && !e.is_held {
                let parent = match name {
                    "text-keys" => this.text.folder.clone(),
                    "video-keys" => this.asset_folder().unwrap_or_else(|| this.video.asset_folder()),
                    _ => return,
                };
                let Some(item) = studio::find(&this.data["assetTree"], &parent) else { return };
                let next = label(&item["parent"]);
                if next.is_empty() || next == "video:" || parent == "text" { return; }
                let next = if name == "text-keys" && next == "group:text" { "text".to_owned() } else { next.to_owned() };
                this.visit_asset_folder(&next);
                this.keys.pending = Some((name, 0, Default::default()));
                window.prevent_default(); cx.stop_propagation(); cx.notify();
                return;
            }
            if mods.control || mods.alt || mods.platform || mods.function { return; }
            let viewport = scroll.bounds();
            let pitch = layout.bounds(layout.columns).top() - layout.bounds(0).top();
            let page = ((viewport.size.height / pitch).floor() as usize).max(1) * layout.columns;
            let Some(next) = destination(&e.keystroke.key, i, count, layout.columns, page) else { return };
            let slot = layout.bounds(next);
            let dy = if slot.top() < viewport.top() { viewport.top() - slot.top() }
                else { (viewport.bottom() - slot.bottom()).min(px(0.)) };
            if dy != px(0.) { scroll.set_offset(scroll.offset() + point(px(0.), dy)); }
            // The target can be outside the materialized range until the next layout.
            this.keys.pending = Some((name, next, mods));
            window.prevent_default(); cx.stop_propagation(); cx.notify();
        })).into_any_element()
    }
}

impl CreationPanel {
    pub(super) fn desk_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.text_find_key(e, window, cx) { return; }
        let mods = e.keystroke.modifiers;
        if !self.ready() || self.mention.is_some() || self.managing_projects() || self.asset_menu.is_some()
            || self.video.browsing() || e.prefer_character_input || mods.function || mods.alt { return; }
        let key = e.keystroke.key.as_str();
        let cmd = mods.control ^ mods.platform;
        let library = matches!(self.page, CreationPage::Assets | CreationPage::Entities) && !self.editing_entity();
        let search = if self.fields.contains_key("job-history-search") && self.jobs_visible() { "job-history-search" }
            else if library { "asset-search" } else if self.page == CreationPage::Text && !self.text.focus_mode { "text-search" }
            else if self.editing_entity() && self.form["media"].is_string() { "entity-media-search" } else { "" };
        if search.is_empty() { return; }
        let input = self.fields.get(search).cloned();
        let in_search = input.as_ref().is_some_and(|f| f.focus_handle(cx).is_focused(window));
        if cmd && key == "f" && !mods.shift && !e.is_held && let Some(field) = input && !self.settings_composing(window, cx) {
            field.update(cx, |s, cx| { s.focus(window, cx); s.select_all(window, cx); });
        } else if !mods.modified() && key == "down" && in_search && !self.settings_composing(window, cx) {
            let (name, scroll) = match search {
                "asset-search" => ("library-keys", &self.scroll), "text-search" => ("text-keys", &self.text.docs_scroll),
                "entity-media-search" => ("media-keys", &self.scroll), "job-history-search" => ("job-keys", &self.scroll), _ => return,
            };
            scroll.set_offset(Default::default());
            self.keys.pending = Some((name, 0, mods));
        } else { return; }
        window.prevent_default(); cx.stop_propagation(); cx.notify();
    }
}

pub(super) fn menu_step(scope: &FocusHandle, e: &KeyDownEvent, window: &mut Window, cx: &mut App) -> bool {
    if e.keystroke.modifiers.modified() || !matches!(e.keystroke.key.as_str(), "up" | "down") { return false; }
    let previous = window.focused(cx);
    if e.keystroke.key == "up" { window.focus_prev(cx); } else { window.focus_next(cx); }
    if !scope.contains_focused(window, cx) && let Some(handle) = previous { window.focus(&handle, cx); }
    window.prevent_default(); cx.stop_propagation();
    true
}

#[test]
fn movement_uses_current_columns_and_clamps_partial_rows() {
    assert_eq!(destination("down", 3, 6, 4, 8), Some(5));
    assert_eq!(destination("up", 5, 6, 4, 8), Some(1));
    assert_eq!(destination("pagedown", 2, 20, 4, 8), Some(10));
    assert_eq!(destination("end", 0, 0, 4, 8), None);
}
