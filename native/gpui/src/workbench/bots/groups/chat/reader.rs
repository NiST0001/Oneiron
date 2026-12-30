//! Variable-height transcript, history anchoring and wheel motion.
use super::*;
use crate::chat_view::group_reading::Document;
use gpui::{FollowMode, ListAlignment, ListOffset, ListState, ScrollEvent, list};
use gpui_base::Scrollbar;
use oneiron_native_dev::scroll::precise_scroll;
use oneiron_ui::scroll::SmoothScroll;

pub(in crate::bots::groups) struct Reader {
    group: String,
    clip: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    list: ListState,
    wheel: SmoothScroll,
    tick: Option<Instant>,
    first: Option<u64>,
    stored: usize,
    read: Option<Instant>,
    pub(super) document: Document,
}

impl Default for Reader {
    fn default() -> Self {
        Self { group: String::new(), clip: Default::default(), list: ListState::new(0, ListAlignment::Top, px(640.)),
            wheel: SmoothScroll::default(), tick: None, first: None, stored: 0, read: None, document: Document::default() }
    }
}

impl Reader {
    pub(in crate::bots::groups) fn at_tail(&self, id: &str) -> bool { self.group == id && self.list.is_following_tail() }

    fn sync(&mut self, group: &str, messages: &[Message], speakers: usize, read: Option<Instant>, sent: bool) {
        let first = messages.first().and_then(|row| row.seq);
        let end = 1 + messages.len(); // Slot zero holds the announcement and older-page action.
        if self.group != group {
            *self = Self { group: group.to_owned(), ..Default::default() };
        }
        let prepend = self.first.filter(|old| first.is_some_and(|new| new < *old))
            .and_then(|old| messages.binary_search_by_key(&Some(old), |row| row.seq).ok()).unwrap_or_default();
        if self.list.item_count() == 0 || messages.len() < self.stored + prepend
            || (self.first.is_some() && first != self.first && prepend == 0) {
            self.wheel.cancel();
            self.list.reset(end + speakers);
            self.list.set_follow_mode(FollowMode::Tail);
        } else {
            if prepend > 0 {
                self.wheel.cancel();
                self.list.pause_following_tail();
                self.list.splice(1..1, prepend);
                self.list.remeasure_items(0..1);
                // The older-page button was at the top. Show the seam, not the new page's start.
                if self.list.logical_scroll_top().item_ix == 0 {
                    self.list.scroll_to(ListOffset { item_ix: prepend, offset_in_item: px(0.) });
                }
            }
            let tail = 1 + self.stored + prepend;
            if tail != end || self.list.item_count() != end + speakers {
                self.list.splice(tail..self.list.item_count(), end + speakers - tail);
            } else if speakers > 0 && self.read != read {
                self.list.remeasure_items(end..end + speakers);
            }
            if sent { self.follow(); }
        }
        self.stored = messages.len();
        self.first = first;
        self.read = read;
    }

    fn follow(&mut self) {
        self.wheel.cancel();
        self.list.set_follow_mode(FollowMode::Tail);
    }

    // Measuring the previous screen changes the list's pixel origin. Preserve the
    // outstanding wheel distance and velocity, then apply just this frame's motion.
    fn rebase(&mut self) {
        let position = self.list.scroll_px_offset_for_scrollbar().y.as_f32();
        let extent = self.list.max_offset_for_scrollbar().y.as_f32();
        self.wheel.rebase(position.into(), (-extent).into(), 0.);
    }

    fn advance(&mut self, window: &mut Window) {
        let Some(last) = self.tick.take() else { return; };
        if !window.is_window_active() || !window.is_visible() { self.wheel.cancel(); return; }
        self.rebase();
        let now = Instant::now();
        let old = self.wheel.position();
        if self.wheel.advance(now.duration_since(last).as_secs_f64(), true) {
            self.list.scroll_by(px((old - self.wheel.position()) as f32));
        }
        if self.wheel.is_animating() {
            self.tick = Some(now);
            window.request_animation_frame();
        }
    }
}

impl BotPanel {
    pub(crate) fn reset_group_clip(&self) {
        self.rooms.reader.clip.set(None);
    }

    pub(crate) fn group_bottom_offer(&self) -> Option<(&str, gpui::Bounds<gpui::Pixels>)> {
        let reader = &self.rooms.reader;
        if !self.enabled || self.page != Page::Group || self.rooms.current["id"] != reader.group
            || reader.list.is_following_tail() { return None; }
        Some((&reader.group, reader.clip.get()?))
    }

    pub(crate) fn return_to_group_bottom(&mut self, room: &str, cx: &mut Context<Self>) {
        if self.group_bottom_offer().is_some_and(|(id, _)| id == room) {
            self.rooms.reader.follow();
            cx.notify();
        }
    }

    pub(super) fn group_history(&mut self, sent: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let rooms = &mut self.rooms;
        let id = label(&rooms.current["id"]);
        let reader = &mut rooms.reader;
        reader.sync(id, &rooms.messages, rooms.speakers.len(), rooms.sync.updated, sent);
        reader.advance(window);
        let editor = rooms.drafts.get(id).and_then(|draft| draft.editor.as_ref());
        reader.document.begin(editor, self.enabled, self.palette == NativePalette::Contrast, window, cx);
        let owner = cx.weak_entity();
        let state = reader.list.clone();
        let log = list(state.clone(), move |i, window, cx| {
            owner.update(cx, |panel, cx| panel.group_row(i, window, cx))
                .unwrap_or_else(|_| div().into_any_element())
        }).size_full();
        let wheel = div().absolute().inset_0().on_scroll(cx.listener(Self::group_wheel));
        let clip = reader.clip.clone();
        reader.document.viewport(log).image_cache(gpui::retain_all(format!("group-pictures-{id}")))
            .capture_any_mouse_down(cx.listener(|p, _, _, _| { p.rooms.reader.wheel.cancel(); }))
            .child(wheel).child(Scrollbar::vertical(&state).viewport_from_layout())
            .child(gpui::canvas(move |bounds, window, _| {
                clip.set(Some(bounds.intersect(&window.content_mask().bounds)));
            }, |_, _, _, _| ()).absolute().inset_0().size_full())
    }

    fn group_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let reader = &mut self.rooms.reader;
        if precise_scroll(event) || cx.reduce_motion() || self.palette == NativePalette::Contrast {
            reader.wheel.cancel();
            return; // Let the list handle precise input directly.
        }
        let dy = event.delta.pixel_delta(window.line_height()).y.as_f32();
        if dy == 0. { return; }
        reader.rebase();
        reader.wheel.scroll_by(dy.into(), false);
        reader.tick.get_or_insert_with(Instant::now);
        cx.stop_propagation();
        cx.notify();
    }
}
