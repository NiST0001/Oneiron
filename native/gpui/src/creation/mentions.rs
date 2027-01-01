//! Inline project references. The original editor keeps focus and owns undo and IME.
use super::*;
use crate::controls::{RowBand, primary_activation};
use gpui::{AnyElement, Focusable, Keystroke, point};
use gpui_base::input::{InputBaseState, InputEvent, InputModeKind, Rope};
use std::ops::Range;
use oneiron_native_dev::scroll::SmoothViewport;
use studio::{id, kind};

const HEIGHT: f32 = 196.;
const GAP: f32 = 12.;
pub(super) const RELATION: &str = "entity.relation";
pub(super) const PATH: &str = "mention-directory";

mod candidates;
mod path;
#[cfg(test)]
mod tests;

use candidates::{related_choices, scoped, drop_tokens, pasted_asset};
use path::normalized;

#[derive(Clone, Default)]
struct Choice {
    directory: Option<String>,
    entity: Option<String>,
    start: Option<usize>,
    title: String,
    detail: String,
    token: String,
    cover: Option<usize>,
}

// Only the open picker needs to retain inputs of different modes.
trait MentionInput: Focusable {
    fn id(&self) -> gpui::EntityId;
    fn selection(&self, cx: &App) -> Range<usize>;
    fn marked(&self, window: &mut Window, cx: &mut App) -> bool;
    fn insert(&self, picker: &Picker, token: &str, window: &mut Window, cx: &mut App) -> bool;
}

impl<M: InputModeKind> MentionInput for Entity<InputBaseState<M>> {
    fn id(&self) -> gpui::EntityId { self.entity_id() }
    fn selection(&self, cx: &App) -> Range<usize> { self.read(cx).selected_range() }
    fn marked(&self, window: &mut Window, cx: &mut App) -> bool {
        self.update(cx, |e,cx| e.marked_text_range(window,cx).is_some())
    }
    fn insert(&self, picker: &Picker, token: &str, window: &mut Window, cx: &mut App) -> bool {
        let text = self.read(cx).text();
        let len = text.len();
        let Some((range, query)) = trigger(text, self.selection(cx)) else { return false };
        if range != picker.range || query != picker.query || self.marked(window, cx) { return false; }
        if picker.key == RELATION { replace_trigger(self, 0..len, "", window, cx); }
        else { replace_trigger(self, range, &format!("{token} "), window, cx); }
        true
    }
}

pub(super) struct Picker {
    _keys: gpui::Subscription,
    key: String,
    input: Box<dyn MentionInput>,
    range: Range<usize>,
    query: String,
    filter: String,
    search: Option<Entity<InputState>>,
    folder: Option<String>,
    flat: bool,
    revision: Value,
    path_return: Option<gpui::FocusHandle>,
    cell: usize,
    relation_owner: Option<String>,
    images_only: bool,
    cast: bool,
    choices: Rc<Vec<Choice>>,
    columns: usize,
    active: usize,
    scroll: ScrollHandle,
}

impl Picker {
    fn reveal_active(&self, window: &Window) {
        let top = (window.pixel_snap(px(HEIGHT)) + window.pixel_snap(px(GAP))) * (self.active / self.columns) as f32;
        let height = self.scroll.bounds().size.height;
        let y = (-self.scroll.offset().y).min(top).max(top + px(HEIGHT).min(height) - height);
        self.scroll.set_offset(point(px(0.), -y));
    }

    fn refresh(&mut self, data: &Value) {
        self.revision = data["project"]["revision"].clone();
        self.choices = Rc::new(if let Some(owner) = &self.relation_owner {
            related_choices(data, owner, &self.filter, self.folder.as_deref(), self.flat)
        } else { scoped(data, &self.filter, self.images_only, self.cast, self.folder.as_deref(), self.flat) });
        self.active = 0;
        self.cell = 0;
        self.scroll.set_offset(Default::default());
    }
}

fn trigger(text: &Rope, selection: Range<usize>) -> Option<(Range<usize>, String)> {
    if !selection.is_empty() || selection.start > text.len() { return None; }
    let before = text.try_slice(..selection.start).ok()?;
    let mut chars = before.char_indices_at(before.len()).reversed();
    while let Some((at, c)) = chars.next() {
        if c == '@' {
            let query = before.slice(at + 1..).to_string();
            return links::mention_boundary(chars.next().map(|(_, c)| c), &query)
                .then_some((at..selection.start, query));
        }
        if c.is_whitespace() || "【】〔〕，。！？,!?".contains(c) { break; }
    }
    None
}

fn matching_variant(entity: &Value, filter: &str) -> usize {
    let query = filter.trim().to_lowercase();
    if query.is_empty() { return 0; }
    let name = label(&entity["name"]).to_lowercase();
    let terms: Vec<_> = assets::variant_terms(&query).filter(|term| *term != name).collect();
    let mut best = (0, 0, 0);
    let mut selected = 0;
    for (i, look) in entities::looks(entity).enumerate() {
        let variant = entities::look_name(entity, look).to_lowercase();
        let full = format!("{name}·{variant}");
        if variant == query || full == query { return i; }
        let score = (
            terms.iter().any(|&term| term == variant || term == full) as usize,
            terms.iter().filter(|&&term| variant.contains(term)).count(),
            terms.iter().filter(|&&term| full.contains(term)).count(),
        );
        if score > best { best = score; selected = i; }
    }
    selected
}

fn variant_token(entity: &Value, index: usize) -> Option<String> {
    let look = entities::looks(entity).nth(index)?;
    Some(format!("@{}·{}", label(&entity["name"]), entities::look_name(entity, look)))
}

fn replace_trigger<M: InputModeKind>(input: &Entity<InputBaseState<M>>, range: Range<usize>, token: &str, window: &mut Window, cx: &mut App) {
    input.update(cx, |editor, cx| {
        let Some(utf16) = crate::controls::to_utf16(editor.text(), range) else { return; };
        window.focus(&editor.focus_handle(cx), cx);
        crate::controls::replace_explicit_text(editor, Some(utf16), token, window, cx);
    });
}

fn mention_field(key: &str) -> Option<bool> {
    let cast = key == RELATION || key == "image.prompt" || matches!(key, "text.editor" | "text.rich" | "text.side") || key.starts_with("node:") || key.starts_with("video:[");
    (cast || key.ends_with(":description") || key.contains(":value:")).then_some(cast)
}

fn images_only(project: &Value, key: &str) -> bool {
    key == "image.prompt" || key.strip_prefix("node:").is_some_and(|node|
        studio::find(&project["nodes"], node).is_some_and(|n| kind(n) == "image"))
}

impl CreationPanel {
    fn mention_owner(&self, key: &str) -> Option<gpui::EntityId> {
        match key {
            "text.editor" => self.text.editor.as_ref().map(Entity::entity_id),
            "text.rich" => self.active_rich_editor().map(|(_, editor)| editor.entity_id()),
            "text.side" => self.text.side.as_ref().map(Entity::entity_id),
            _ => self.bodies.get(key).map(Entity::entity_id),
        }
    }

    pub(super) fn mention_drop<M: InputModeKind>(&self, body: Div, key: &str, input: Entity<InputBaseState<M>>, cx: &Context<Self>) -> Div {
        if key == RELATION || mention_field(key).is_none() { return body; }
        let key = key.to_owned();
        self.receive_assets(body, cx, move |this, ids, _, window, cx| {
            if this.mention_owner(&key) != Some(input.entity_id()) { return; }
            let project = &this.data["project"];
            let tokens = drop_tokens(project, ids, images_only(project, &key));
            if tokens.is_empty() { return; }
            this.mention = None;
            if input.marked(window, cx) { return; }
            let editor = input.read(cx);
            let selection = editor.selected_range();
            let range = trigger(editor.text(), selection.clone()).map_or(selection, |(range, _)| range);
            replace_trigger(&input, range, &tokens, window, cx);
        })
    }

    pub(super) fn watch_mentions<M: InputModeKind>(key: &str, input: &Entity<InputBaseState<M>>, window: &Window, cx: &mut Context<Self>) {
        let Some(cast) = mention_field(key) else { return };
        let host = window.window_handle();
        let key = key.to_owned();
        cx.subscribe_in(input, window, move |this, input, event: &InputEvent, window, cx| {
            if !matches!(event, InputEvent::Change) || this.mention_owner(&key) != Some(input.entity_id()) { return; }
            let editor = input.read(cx);
            let current = trigger(editor.text(), editor.selected_range());
            let previous = this.mention.take();
            if let Some((range, query)) = current {
                let project = &this.data["project"];
                let images_only = images_only(project, &key);
                // A pasted full project ID is an explicit reference, even outside the picker directory.
                let same = previous.as_ref().filter(|m| m.input.id() == input.entity_id() && m.range.start == range.start);
                if key != RELATION && same.is_some_and(|m| m.query.is_empty())
                    && !query.is_empty() && input.focus_handle(cx).is_focused(window)
                    && let Some(token) = pasted_asset(project, &query, images_only)
                    && !input.marked(window, cx) {
                    replace_trigger(input, range, &token, window, cx);
                    cx.notify();
                    return;
                }
                let folder = same
                    .map_or_else(|| if key == RELATION || !cast { None } else if this.page == CreationPage::Video { Some(this.video.asset_folder()) }
                        else if this.page == CreationPage::Text { None } else { this.asset_folder() }, |m| m.folder.clone());
                let flat = same.is_some_and(|m| m.flat);
                let relation_owner = (key == RELATION).then(|| id(&this.form["entity"]).to_owned());
                let owner = cx.weak_entity();
                let keys = cx.intercept_keystrokes(move |event, window, cx| {
                    if window.window_handle() == host {
                        let _ = owner.update(cx, |view, cx| view.mention_key(&event.keystroke, window, cx));
                    }
                });
                this.mention = Some(Picker { _keys: keys, key: key.clone(), input: Box::new(input.clone()), range, filter: query.clone(), search: None, query, folder, flat, revision: project["revision"].clone(), path_return: None, cell: 0,
                    relation_owner, images_only, cast, choices: Rc::default(), columns: 1, active: 0, scroll: Default::default() });
                this.mention.as_mut().unwrap().refresh(&this.data);
            }
            if previous.is_some() || this.mention.is_some() { cx.notify(); }
        }).detach();
    }

    #[cfg(test)]
    pub(super) fn focus_mention_search(&self, window: &mut Window, cx: &mut App) -> gpui::FocusHandle {
        let focus = self.mention.as_ref().unwrap().search.as_ref().unwrap().focus_handle(cx);
        focus.focus(window, cx);
        focus
    }

    fn close_mention_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fields.remove(PATH);
        if let Some(focus) = self.mention.as_mut().and_then(|m| m.path_return.take()) {
            focus.focus(window, cx);
            cx.notify();
        }
    }

    fn visit_mention_folder(&mut self, folder: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_mention_path(window, cx);
        let Some(m) = self.mention.as_mut() else { return };
        m.folder = folder;
        m.flat = false;
        m.refresh(&self.data);
        cx.notify();
    }

    pub(super) fn insert_variant(&mut self, id: &Value, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entity) = studio::find(&self.data["project"]["entities"], label(id))
            && let Some(token) = variant_token(entity, index) { self.insert_token(token, window, cx); }
    }

    fn insert_mention(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.mention.as_mut() else { return };
        let Some(item) = m.choices.get(index).cloned() else { return };
        if let Some(folder) = item.directory {
            self.visit_mention_folder(Some(folder), window, cx);
            return;
        }
        if let Some(id) = &item.entity {
            let Some(entity) = studio::find(&self.data["project"]["entities"], id) else { return };
            if m.key == RELATION {
                self.insert_token(id.clone(), window, cx);
                return;
            }
            if entities::looks(entity).next().is_none() {
                self.insert_token(format!("@{}", label(&entity["name"])), window, cx);
                return;
            }
            if let Some(start) = item.start {
                let cell = m.cell;
                self.insert_variant(&json!(id), start + cell, window, cx);
                return;
            }
            let open = m.choices.iter().any(|c| c.start.is_some() && c.entity == item.entity);
            let list = Rc::make_mut(&mut m.choices);
            list.retain(|c| c.start.is_none());
            let at = list.iter().position(|c| c.entity == item.entity).unwrap();
            m.active = at;
            m.cell = 0;
            if !open {
                let count = entities::looks(entity).count();
                list.splice(at+1..at+1, (0..count).step_by(4).map(|start| Choice { start: Some(start), ..item.clone() }));
                let selected = matching_variant(entity, &m.filter);
                m.active += 1 + selected / 4;
                m.cell = selected % 4;
                m.reveal_active(window);
            }
            cx.notify();
            return;
        }
        self.insert_token(item.token, window, cx);
    }

    fn insert_token(&mut self, token: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.mention.take() else { return };
        self.fields.remove(PATH);
        cx.notify();
        if self.mention_owner(&picker.key) != Some(picker.input.id()) { return; }
        if picker.input.insert(&picker, &token, window, cx) && picker.key == RELATION {
            self.add_relation(&token, window, cx);
        }
    }

    pub(super) fn open_relation_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.bodies.get(RELATION) else { return };
        let len = input.read(cx).text().len();
        replace_trigger(input, 0..len, "@", window, cx);
    }

    fn mention_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.mention.as_mut() else { return };
        if m.path_return.is_some() && let Some(input) = self.fields.get(PATH) && input.focus_handle(cx).is_focused(window) {
            if input.update(cx, |i,cx| i.marked_text_range(window,cx).is_some()) { return; }
            match key.key.as_str() {
                "escape" => self.close_mention_path(window, cx),
                _ if self.path_key(key, window, cx) => (),
                _ => return,
            }
            window.prevent_default(); cx.stop_propagation(); cx.notify(); return;
        }
        if key.modifiers.modified() || key.modifiers.shift { return; }
        if let Some(search) = m.search.as_ref().filter(|s| s.focus_handle(cx).is_focused(window)) {
            if search.update(cx, |i,cx| i.marked_text_range(window,cx).is_some()) { return; }
            match key.key.as_str() {
                "escape" => m.input.focus_handle(cx).focus(window, cx),
                "enter" | "tab" | "up" | "down" => (),
                _ => return,
            }
        } else if !m.input.focus_handle(cx).is_focused(window) || m.input.marked(window, cx) { return; }
        if m.input.selection(cx) != (m.range.end..m.range.end) {
            self.mention = None;
            cx.notify();
            return;
        }
        let key = key.key.as_str();
        let stride = m.columns as isize;
        match key {
            "escape" if m.path_return.is_some() => self.close_mention_path(window, cx),
            "escape" => self.mention = None,
            "enter" | "tab" if !m.choices.is_empty() => { let index = m.active; self.insert_mention(index, window, cx); }
            "left" | "right" | "up" | "down" if !m.choices.is_empty() => {
                let step = match key { "left" => -1, "right" => 1, "up" => -stride, _ => stride };
                let item = &m.choices[m.active];
                let next = match key { "left" if m.cell % 2 == 1 => Some(m.cell-1), "right" if m.cell % 2 == 0 => Some(m.cell+1),
                    "up" if m.cell > 1 => Some(m.cell-2), "down" if m.cell < 2 => Some(m.cell+2), _ => None };
                if let (Some(start), Some(cell), Some(id)) = (item.start, next, &item.entity)
                    && studio::find(&self.data["project"]["entities"], id).is_some_and(|e| entities::looks(e).count() > start + cell) {
                    m.cell = cell;
                } else {
                    let last = m.choices.len() - 1;
                    let next = match key {
                        "up" if m.active < m.columns => m.active,
                        "down" if m.active / m.columns == last / m.columns => m.active,
                        _ => m.active.saturating_add_signed(step).min(last),
                    };
                    if next != m.active {
                        m.active = next;
                        m.cell = 0;
                    }
                }
                m.reveal_active(window);
            }
            _ => return,
        }
        window.prevent_default(); cx.stop_propagation(); cx.notify();
    }

    pub(super) fn mention_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.mention.as_ref()?;
        if !self.enabled || self.mention_owner(&m.key) != Some(m.input.id()) || !(m.input.focus_handle(cx).is_focused(window)
            || m.search.as_ref().is_some_and(|i| i.focus_handle(cx).is_focused(window))
            || m.path_return.is_some() && self.fields.get(PATH).is_some_and(|i| i.focus_handle(cx).is_focused(window))) {
            self.mention = None;
            return None;
        }
        let m = self.mention.as_mut()?;
        if m.revision != self.data["project"]["revision"] { m.refresh(&self.data); }
        let flat = m.flat;
        let search = m.search.get_or_insert_with(|| {
            let field = cx.new(|cx| InputState::new(window, cx).default_value(m.query.clone())
                .placeholder(crate::i18n::tr("搜索素材、实体、变体和标签")));
            cx.subscribe(&field, |this, field, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Change) { return; }
                let Some(m) = this.mention.as_mut().filter(|m| m.search.as_ref() == Some(&field)) else { return };
                m.filter = field.read(cx).value().trim().to_owned();
                m.refresh(&this.data);
                cx.notify();
            }).detach();
            field
        }).clone();
        let viewport = window.viewport_size();
        let width = (viewport.width.as_f32() - 32.).clamp(1., 960.);
        let cols = (((width - 32. + GAP) / 222.) as usize).clamp(1, 4);
        m.columns = cols;
        let active = m.active;
        let cell = m.cell;
        let items = m.choices.clone();
        let expanded = items.iter().find(|c| c.start.is_some()).and_then(|c| c.entity.as_deref());
        let fold = motion::Variants::sample("mention-variants", expanded, self.palette, window, cx);
        // Retain only the closing slots. Keyboard selection and clicks use the live list.
        let closing = fold.id.as_deref().filter(|_| !fold.open).and_then(|id| {
            let at = items.iter().position(|c| c.entity.as_deref() == Some(id))? + 1;
            let entity = studio::find(&self.data["project"]["entities"], id)?;
            Some(at..at + entities::looks(entity).count().div_ceil(4))
        }).unwrap_or(0..0);
        let count = items.len() + closing.len();
        let folder = m.folder.clone();
        let paths_open = m.path_return.is_some();
        let paths_height = if paths_open { (viewport.height.as_f32() * 0.25).clamp(44., 152.) } else { 0. };
        let extra = 66. + if paths_open { paths_height + 64. } else { 0. };
        let height = (viewport.height.as_f32() - 166. - extra).clamp(1., (HEIGHT + GAP) * count.div_ceil(cols).clamp(1, 3) as f32 - GAP);
        let p = self.palette;
        let (shell, layer) = studio::floating("creation-mentions", p, window, cx);
        let heading = if m.key == RELATION { crate::i18n::tr("关联实体") } else if m.cast {
            crate::i18n::tr("引用实体或素材")
        } else { crate::i18n::tr("引用素材") };
        let title = format!("{heading} · {count}");
        let header = div().w_full().flex().items_center().gap_2()
            .child(studio::heading(&title).min_w_0().truncate())
            .child(style::input(&search, p, cx).min_w_0().flex_1()
                .on_mouse_down(gpui::MouseButton::Left, |_,_,cx| cx.stop_propagation()));
        let mut grid = div().id("mention-grid").w_full().h(px(height)).flex().flex_col().smooth_y(window, cx, Some(&m.scroll));
        if items.is_empty() { grid = grid.child(studio::caption(crate::i18n::tr("没有匹配项"), p)); }
        else {
            let owner = cx.weak_entity();
            let layer = layer.clone();
            grid = grid.child(RowBand::new(count.div_ceil(cols), HEIGHT, GAP, move |range, grid, window, cx| {
                owner.update(cx, |view, cx| {
                    let width = (grid.bounds(0).size.width.as_f32() - GAP * (cols - 1) as f32) / cols as f32;
                    range.map(|row| {
                        let mut line = div().size_full().flex().gap(px(GAP));
                        for i in row * cols..((row + 1) * cols).min(count) {
                            if closing.contains(&i) {
                                let id = fold.id.as_deref().unwrap();
                                if let Some(e) = studio::find(&view.data["project"]["entities"], id) {
                                    line = line.child(view.variant_tile(e, (i - closing.start) * 4, width, HEIGHT,
                                        Some((&layer, usize::MAX)), None, &fold, window, cx));
                                }
                                continue;
                            }
                            let i = if i >= closing.end { i - closing.len() } else { i };
                            let item = &items[i];
                            if let (Some(start), Some(id)) = (item.start, &item.entity)
                                && let Some(e) = studio::find(&view.data["project"]["entities"], id) {
                                let selected = if active == i { start + cell } else { usize::MAX };
                                line = line.child(view.variant_tile(e, start, width, HEIGHT, Some((&layer, selected)), None, &fold, window, cx));
                                continue;
                            }
                            let asset = item.cover.and_then(|n| rows(&view.data["project"]["assets"]).get(n));
                            let mut media = studio::media_well().h(px(122.));
                            if let Some(key) = &item.directory {
                                media = media.bg(gpui::transparent_black())
                                    .child(view.library_folder_icon(key, (width - 22.).clamp(1., 112.), window, cx));
                            } else if let Some(a) = asset {
                                media = if !label(&a["thumbnail"]).is_empty() { media.child(view.thumb(label(&a["thumbnail"]), (width - 22.).max(1.), 120.)) }
                                    else if !rows(&a["waveform"]).is_empty() { media.child(assets::waveform(rows(&a["waveform"]), p.colors().text, 66.)) }
                                    else { media.child(images::media_title(kind(a)).to_owned()) };
                            } else { media = media.child("@"); }
                            let key = ElementId::from(format!("mention-{i}"));
                            let button = style::selection_card(Button::new(key.clone()).focusable(false).cursor_pointer()
                                .accessibility_label(item.title.clone()), active == i, p).w(px(width)).h_full().p_2().text_left();
                            let (button, lift) = style::feedback(button, key, view.wire.scope().epoch, true, p, window, cx);
                            let source = items.clone();
                            let button = if let Some(entity) = &item.entity {
                                let directory = format!("group:entity:{entity}");
                                button.on_mouse_down(gpui::MouseButton::Middle, cx.listener(move |this, _, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.visit_mention_folder(Some(directory.clone()), window, cx);
                                }))
                            } else { button };
                            let button = style::Projected(button.relative().children(layer.as_ref().map(|g| g(15., lift))))
                                .child(media).child(div().w_full().truncate().text_size(type_px(18.)).when(i == active, |d| d.underline())
                                    .text_color(style::hover_ink(p, if i == active { p.selection_ink() } else { p.colors().text }, lift)).child(item.title.clone()))
                                .child(studio::caption(&item.detail, p).w_full().truncate())
                                .on_click(cx.listener(move |this, event, window, cx| {
                                    if primary_activation(event) && this.mention.as_ref().is_some_and(|m| Rc::ptr_eq(&m.choices, &source)) {
                                        this.insert_mention(i, window, cx);
                                    }
                                }));
                            line = line.child(button.with_images());
                        }
                        line.into_any_element()
                    }).collect()
                }).unwrap_or_default()
            }));
        }
        let search = paths_open.then(|| self.search_input(PATH, "assets/", window, cx));
        let query = search.as_ref().map(|i| normalized(&i.read(cx).value()).to_lowercase()).unwrap_or_default();
        let path_button = |key: ElementId, title: String, window: &mut Window, cx: &mut App| {
            let button = self.floating_action(key, title, true, &layer, window, cx);
            style::Projected(button.0.focusable(false)).min_w_0().max_w_full().truncate()
        };
        let mut crumbs = div().id("mention-crumbs").min_w_0().flex_1().flex().items_center().gap_1();
        for (index, (id, title)) in assets::trail(&self.data, folder.as_deref().unwrap_or("")).into_iter().enumerate() {
            if index > 0 { crumbs = crumbs.child("›"); }
            let target = (!id.is_empty()).then(|| id.to_owned());
            crumbs = crumbs.child(path_button(format!("mention-crumb:{id}").into(), title.into(), window, cx)
                .flex_none().max_w(px(260.)).selected(folder == target)
                .on_click(cx.listener(move |this, _, window, cx| this.visit_mention_folder(target.clone(), window, cx))));
        }
        let edit = path_button("mention-folder".into(), crate::i18n::tr("编辑路径").into(), window, cx)
            .flex_none().aria_expanded(paths_open)
            .on_click(cx.listener(|this, _, window, cx| {
                if this.mention.as_ref().is_some_and(|m| m.path_return.is_some()) {
                    this.close_mention_path(window, cx);
                } else { this.edit_path(window, cx); }
            }));
        let toggle = path_button("mention-flat".into(), crate::i18n::tr("全部").into(), window, cx)
            .flex_none().selected(flat).on_click(cx.listener(|this, _, _, cx| {
                if let Some(m) = this.mention.as_mut() {
                    m.flat = !m.flat;
                    m.refresh(&this.data);
                    cx.notify();
                }
            }));
        let path = div().w_full().flex().items_center().gap_2().child(crumbs.smooth_x(window,cx,None))
            .when(folder.is_some(), |d| d.child(toggle)).child(edit);
        let mut panel = shell.w(px(width)).child(header).child(path);
        let mut shortcuts = div().id("mention-shortcuts").min_w_0().flex_1().flex().gap_2();
        let mut seen = std::collections::BTreeSet::new();
        for key in rows(&self.data["folderFavorites"]).iter().map(label).chain(assets::MODULE_ROOTS) {
            if !seen.insert(key) { continue; }
            let Some(node) = studio::find(&self.data["assetTree"], key) else { continue };
            let target = key.to_owned();
            let name = label(&node["name"]);
            let name = if assets::MODULE_ROOTS.contains(&key) { name.to_owned() } else { format!("★ {name}") };
            shortcuts = shortcuts.child(path_button(format!("mention-shortcut:{key}").into(), name, window, cx).flex_none()
                .on_click(cx.listener(move |this, _, window, cx| this.visit_mention_folder(Some(target.clone()), window, cx))));
        }
        panel = panel.child(div().w_full().flex().items_center().gap_3()
            .child(studio::caption(crate::i18n::tr("收藏"),p).flex_none()).child(shortcuts.smooth_x(window,cx,None)));
        if let Some(search) = search {
            panel = panel.child(style::input(&search, p, cx).capture_action(cx.listener(Self::path_tab)).on_mouse_down(gpui::MouseButton::Left, |_,_,cx| cx.stop_propagation()));
            let mut options = div().id("mention-folders").w_full().h(px(paths_height)).flex().flex_col().gap_1()
                .smooth_y(window, cx, Some(&self.keys.paths));
            for (id, title) in self.path_options(&query) {
                let highlight = self.keys.path.as_ref() == Some(&id);
                let target = id.clone();
                let active = folder.as_deref() == Some(id.as_str());
                let title = if active { format!("✓ {title}") } else { title };
                options = options.child(path_button(format!("mention-path:{id}").into(), title, window, cx)
                    .flex_none().when(highlight, |b| b.underline().text_color(rgb(p.selection_ink())))
                    .on_click(cx.listener(move |this, _, window, cx| this.visit_mention_folder(Some(target.clone()), window, cx))));
            }
            panel = panel.child(options);
        }
        let grid = self.folder_motion("mention-navigation", folder.as_deref().unwrap_or(""), format!("{flat}:{paths_open}"), grid, window, cx);
        let panel = panel.child(grid)
            .on_mouse_down(gpui::MouseButton::Left, |_, window, _| window.prevent_default())
            .on_mouse_down_out(cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| { this.mention = None; cx.notify(); }));
        Some(motion::popup(panel, point((viewport.width - px(width)) / 2., ((viewport.height - px(height + 122. + extra)) / 2.).max(px(0.))), p, window, cx))
    }
}
