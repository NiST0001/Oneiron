use gpui::{AnyElement, Bounds, Context, Div, FocusHandle, KeyDownEvent, MouseDownEvent, Pixels, Point, Role, Stateful, Window, div, point, prelude::*, px, rgb, rgba};
use gpui_base::Button;
use oneiron_native_dev::scroll::SmoothViewport;
use oneiron_native_dev::conversation_state::ConversationTarget;
use oneiron_ui::animation::ScalarTransition;

use crate::{chat_view::{OverlayGlass, overlay_glass_layer}, controls::primary_activation,
    glass_window::{RootView, RowTaskHistory}};
use super::{SidebarView, organizer::{FolderAction, FolderIntent, FolderTarget, RowOrganizerAction, SessionMenuIntent, SessionMenuOperation}, tree::{NodeKey, Row}};

const CORNER: f32 = 8.;
const ITEM_HEIGHT: f32 = 32.;
const HEADER_HEIGHT: f32 = 26.;
const PADDING: f32 = 5.;
const EDGE: f32 = 4.;

pub(super) fn menu_key(event: &KeyDownEvent) -> bool {
    let stroke = &event.keystroke;
    !event.is_held && !event.prefer_character_input && !stroke.modifiers.modified()
        && !stroke.modifiers.function && ((stroke.modifiers.shift && stroke.key == "f10")
            || (!stroke.modifiers.shift && matches!(stroke.key.as_str(), "menu" | "contextmenu")))
}

fn popup_axis(anchor: Pixels, extent: Pixels, viewport: Pixels) -> Pixels {
    let min = px(EDGE);
    let max = (viewport - extent - min).max(min);
    let origin = if anchor > max { anchor - extent } else { anchor };
    origin.clamp(min, max)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action { Destination(usize), ConfigureBot, DeleteBot, ConfirmDelete, Cancel, Open, History, Sort(bool), Project(super::ProjectAction), Folder(FolderAction), Session(SessionMenuOperation) }

const MOVE: Action = Action::Session(SessionMenuOperation::Organize(RowOrganizerAction::Move));

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Destination(_) => unreachable!(),
            Self::ConfigureBot => crate::i18n::tr("配置"),
            Self::DeleteBot => crate::i18n::tr("删除智能体…"),
            Self::ConfirmDelete => crate::i18n::tr("确认删除"),
            Self::Cancel => crate::i18n::tr("取消"),
            Self::Open => crate::i18n::tr("打开会话"),
            Self::Project(action) => action.title(),
            Self::Folder(FolderAction::Create) => crate::i18n::tr("新建子文件夹…"),
            Self::Folder(FolderAction::Rename) => crate::i18n::tr("重命名文件夹…"),
            Self::Folder(FolderAction::Move) => crate::i18n::tr("移动文件夹…"),
            Self::Folder(FolderAction::Delete) => crate::i18n::tr("删除文件夹…"),
            Self::Sort(true) => crate::i18n::tr("开启排序模式"),
            Self::Sort(false) => crate::i18n::tr("退出排序模式"),
            Self::Session(SessionMenuOperation::Favorite(false)) => crate::i18n::tr("取消收藏"),
            Self::Session(SessionMenuOperation::Favorite(true)) => crate::i18n::tr("收藏会话"),
            Self::History => crate::i18n::tr("历史任务"),
            Self::Session(SessionMenuOperation::DiscardLocalDraft) => crate::i18n::tr("删除草稿"),
            Self::Session(SessionMenuOperation::Archive) => crate::i18n::tr("归档会话"),
            Self::Session(SessionMenuOperation::Organize(action)) => match action {
                RowOrganizerAction::Move => crate::i18n::tr("移到文件夹"),
                RowOrganizerAction::Rename => crate::i18n::tr("重命名会话…"),
                RowOrganizerAction::Copy => crate::i18n::tr("从会话复制…"),
                RowOrganizerAction::Fork => crate::i18n::tr("从消息分叉…"),
                RowOrganizerAction::Rewind => crate::i18n::tr("查看撤销状态"),
                RowOrganizerAction::Delete => crate::i18n::tr("删除会话…"),
            },
        }
    }
}

fn actions(favorite: Option<SessionMenuOperation>, history: bool) -> Vec<Action> {
    use RowOrganizerAction::*;
    let mut actions = vec![Action::Open];
    actions.extend(favorite.map(Action::Session));
    actions.extend(history.then_some(Action::History));
    actions.push(Action::Session(SessionMenuOperation::Archive));
    actions.extend([Move, Rename, Copy, Fork, Rewind, Delete].map(|action| Action::Session(SessionMenuOperation::Organize(action))));
    actions
}

const DRAFT_ACTIONS: [Action; 2] = [Action::Open, Action::Session(SessionMenuOperation::DiscardLocalDraft)];

#[derive(Clone, PartialEq, Eq)]
struct Source {
    epoch: u64,
    workspace: String,
    route: String,
    target: ConversationTarget,
}

struct Item { action: Action, focus: FocusHandle, hover: ScalarTransition }

enum Target {
    Tree(TreeTarget),
    Bot { panel: gpui::Entity<crate::bots::BotPanel>, id: String, name: gpui::SharedString, epoch: u64 },
}

struct TreeTarget {
    row: Row,
    from_favorites: bool,
    source: Option<Source>,
    project: Option<super::ProjectTarget>,
    history: Option<RowTaskHistory>,
    selection: Option<(u64, ConversationTarget)>,
}

pub(super) struct RowMenu {
    target: Target,
    anchor: Point<Pixels>,
    restore: Option<FocusHandle>,
    preserve_focus: bool,
    items: Vec<Item>,
    main_count: usize,
    folders: Option<Vec<FolderTarget>>,
    scroll: gpui::ScrollHandle,
}

impl RowMenu {
    fn open_folders(&mut self, tree: &super::tree::Tree, cx: &mut Context<SidebarView>) {
        if self.folders.is_some() { return; }
        let Target::Tree(TreeTarget { source: Some(source), .. }) = &self.target else { return; };
        let Some(path) = source.target.session_path.as_deref() else { return; };
        let folders = tree.session_destinations(&source.target.cwd, path);
        self.items.extend((0..folders.len()).map(|index| Item {
            action: Action::Destination(index), focus: cx.focus_handle(), hover: ScalarTransition::new(0.),
        }));
        self.scroll = gpui::ScrollHandle::new();
        self.folders = Some(folders);
    }

    fn close_folders(&mut self, window: &mut Window, cx: &mut Context<SidebarView>) {
        if self.items[self.main_count..].iter().any(|item| item.focus.is_focused(window)) {
            if let Some(item) = self.items.iter().find(|item| item.action == MOVE) {
                window.focus(&item.focus, cx);
            }
        }
        self.items.truncate(self.main_count);
        self.folders = None;
    }
}

fn folder_bounds(parent: Bounds<Pixels>, viewport: gpui::Size<Pixels>, y: Pixels, count: usize) -> Bounds<Pixels> {
    let left = parent.left() - px(EDGE);
    let right = viewport.width - parent.right() - px(EDGE);
    let width = left.max(right).min(px(300.));
    let height = px(ITEM_HEIGHT * count.max(1) as f32 + 2. * PADDING).min(viewport.height - px(2. * EDGE));
    let x = if right >= left { parent.right() } else { parent.left() - width };
    let top = y.clamp(px(EDGE), viewport.height - height - px(EDGE));
    Bounds::new(point(x, top), gpui::size(width, height))
}

impl SidebarView {
    fn row_menu_allowed(&self, mode: super::SidebarMode, window: &Window, cx: &gpui::App) -> bool {
        self.mounted && !self.panel_open
            && (self.motion.mode() == mode || self.motion.destination() == mode) && !self.project_dialog_open()
            && self.row_window_presented(window) && !cx.has_active_drag()
    }

    pub(super) fn row_menu_candidate(&self, row: &Row) -> bool {
        self.row_menu_identity(row).is_some() || self.can_sort(row) || self.folder_menu_target(row)
            || matches!(row, Row::Group { key: NodeKey::BackendProject(_) | NodeKey::BackendBranch(_), .. })
    }

    fn folder_menu_target(&self, row: &Row) -> bool {
        matches!(row, Row::Group { key: NodeKey::BackendFolder { .. }, .. })
            && self.tree.draggable(row) && self.tree.target_contains(row, &self.project.query)
    }

    fn row_menu_identity<'a>(&'a self, row: &'a Row) -> Option<(&'a str, &'a str, Option<&'a ConversationTarget>)> {
        let Row::Session { key, .. } = row else { return None; };
        if self.tree.is_archived(key) { return None; }
        let (_, cwd) = self.project.row_owner.as_ref()?;
        let (project, route) = self.tree.session_row_identity(key)?;
        let target = self.tree.catalog_target(key);
        (target.is_some() || route.starts_with(super::tree::DRAFT_PREFIX) && project == cwd.as_str())
            .then_some((project, route, target))
    }

    fn row_menu_source(&self, row: &Row, from_favorites: bool) -> Option<Source> {
        if from_favorites {
            let Row::Session { key, .. } = row else { return None; };
            if !self.favorite_visible(key) { return None; }
        } else if !self.tree.target_contains(row, &self.project.query) { return None; }
        let (project, route, target) = self.row_menu_identity(row)?;
        let (epoch, cwd) = self.project.row_owner.as_ref()?;
        Some(Source { epoch: *epoch, workspace: cwd.clone(), route: route.to_owned(),
            target: target.cloned().unwrap_or_else(|| ConversationTarget::new_session(project.to_owned())) })
    }

    pub(super) fn move_dropped_session(&self, row: &Row, folder: FolderTarget, cx: &mut Context<Self>) {
        let Row::Session { name, .. } = row else { return; };
        let Some(source) = self.row_menu_source(row, false) else { return; };
        cx.emit(SessionMenuIntent { epoch: source.epoch, cwd: source.workspace,
            selection: self.project.row_selected_owner.clone(), route: source.route, target: source.target,
            label: name.to_string(), operation: SessionMenuOperation::Organize(RowOrganizerAction::Move),
            drop_target: Some(folder) });
    }

    pub(super) fn open_row_menu(&mut self, row: &Row, anchor: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.open_menu_at(row, false, anchor, window, cx)
    }

    pub(super) fn open_favorite_menu(&mut self, row: &Row, anchor: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_menu_at(row, true, anchor, window, cx);
    }

    fn open_menu_at(&mut self, row: &Row, from_favorites: bool, anchor: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.project.retire_press();
        if !self.row_menu_allowed(super::SidebarMode::Sessions, window, cx) { return false; }
        let source = self.row_menu_source(row, from_favorites);
        let mut history = None;
        let mut available = Vec::new();
        let mut background_draft = false;
        if let (Some(source), Row::Session { key, .. }) = (&source, row) {
            if source.target.session_path.is_none() {
                background_draft = self.tree.selected() != Some(key);
                available.extend(DRAFT_ACTIONS);
            } else {
                history = self.project.task_history_available.then(||
                    RootView::row_task_history(&cx.entity(), window, cx, &source.target.cwd, &source.route)).flatten()
                    .filter(|history| history.target == source.target);
                let favorite = source.target.session_path.as_deref().filter(|path| crate::backend_favorites::valid_path(path))
                    .map(|_| SessionMenuOperation::Favorite(!self.is_project_favorite(key)));
                available = actions(favorite, history.is_some());
            }
        }
        let project = self.tree.project_target(row).filter(|_| !from_favorites && self.row_is_action_target(row));
        if let Some(target) = &project { available.extend(target.actions().iter().copied().map(Action::Project)); }
        if !from_favorites && self.folder_menu_target(row) {
            use FolderAction::*;
            available.extend([Create, Rename, Move, Delete].map(Action::Folder));
        }
        if !from_favorites && self.can_sort(row) && self.row_is_action_target(row) {
            available.insert(usize::from(!available.is_empty()), Action::Sort(!self.sorting.enabled));
        }
        if available.is_empty() { return false; }
        let preserve_focus = self.chat_pointer_blocked(window, cx, !background_draft);
        let selection = self.project.row_selected_owner.clone();
        self.session_scroll.cancel();
        let target = Target::Tree(TreeTarget { row: row.clone(), from_favorites, source, project, history, selection });
        self.show_row_menu(target, anchor, preserve_focus, available, window, cx);
        true
    }

    pub(super) fn open_bot_menu(&mut self, panel: gpui::Entity<crate::bots::BotPanel>, id: &str, anchor: Point<Pixels>,
        window: &mut Window, cx: &mut Context<Self>) {
        if !self.row_menu_allowed(super::SidebarMode::Bots, window, cx) || self.session_marks_blocked { return; }
        let Some((name, epoch)) = panel.read(cx).menu_identity(id) else { return; };
        let target = Target::Bot { name: name.to_owned().into(), id: id.to_owned(), epoch, panel };
        self.bots.drag = None;
        self.bots.scroll.cancel();
        self.show_row_menu(target, anchor, false, [Action::ConfigureBot, Action::DeleteBot], window, cx);
    }

    fn show_row_menu(&mut self, target: Target, anchor: Point<Pixels>, preserve_focus: bool,
        available: impl IntoIterator<Item = Action>, window: &mut Window, cx: &mut Context<Self>) {
        let restore = self.row_menu.take().map_or_else(|| window.focused(cx), |menu| menu.restore);
        let items: Vec<_> = available.into_iter()
            .map(|action| Item { action, focus: cx.focus_handle(), hover: ScalarTransition::new(0.) }).collect();
        if !preserve_focus { window.focus(&items[0].focus, cx); }
        self.row_menu = Some(RowMenu { target, anchor, restore, preserve_focus, main_count: items.len(), items, folders: None, scroll: gpui::ScrollHandle::new() });
        cx.notify();
        window.refresh();
    }

    fn dismiss_row_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Target> {
        let menu = self.row_menu.take()?;
        if menu.items.iter().any(|item| item.focus.is_focused(window)) {
            if let Some(restore) = menu.restore { window.focus(&restore, cx); }
            else { window.blur(cx); }
        }
        cx.notify();
        window.refresh();
        Some(menu.target)
    }

    /// Some means the menu owns this key; false lets its focused Button process it.
    pub(crate) fn row_menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> Option<bool> {
        let menu = self.row_menu.as_ref()?;
        let index = menu.items.iter().position(|item| item.focus.is_focused(window))?;
        let stroke = &event.keystroke;
        if stroke.modifiers.modified() || stroke.modifiers.function || event.prefer_character_input { return Some(true); }
        let sub = index >= menu.main_count;
        let (first, end) = if sub { (menu.main_count, menu.items.len()) } else { (0, menu.main_count) };
        let next = match stroke.key.as_str() {
            "left" | "escape" if menu.folders.is_some() => {
                self.row_menu.as_mut()?.close_folders(window, cx);
                cx.notify(); window.refresh();
                return Some(true);
            }
            "right" if menu.items[index].action == MOVE => {
                self.activate_row_menu(index, window, cx);
                return Some(true);
            }
            "escape" | "tab" => { self.dismiss_row_menu(window, cx); return Some(true); }
            "up" => if index == first { end - 1 } else { index - 1 },
            "down" => if index + 1 == end { first } else { index + 1 },
            "home" => first,
            "end" => end - 1,
            "enter" | "space" => return Some(false),
            _ => return Some(true),
        };
        if sub { menu.scroll.scroll_to_item(next - first); }
        window.focus(&menu.items[next].focus, cx);
        if !sub && menu.folders.is_some() { self.row_menu.as_mut()?.close_folders(window, cx); }
        cx.notify(); window.refresh();
        Some(true)
    }

    fn activate_row_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.row_menu.as_ref() else { return; };
        let current = self.menu_source_current(&menu.target, window, cx);
        let action = menu.items[index].action;
        if current && action == MOVE {
            let menu = self.row_menu.as_mut().unwrap();
            menu.open_folders(&self.tree, cx);
            if !menu.preserve_focus && let Some(item) = menu.items.get(menu.main_count) {
                window.focus(&item.focus, cx);
                menu.scroll.scroll_to_item(0);
            }
            cx.notify(); window.refresh();
            return;
        }
        let folder = match action {
            Action::Destination(i) => menu.folders.as_ref().and_then(|rows| rows.get(i)).cloned(),
            _ => None,
        };
        let anchor = menu.anchor;
        let target = self.dismiss_row_menu(window, cx);
        if !current { return; }
        let Some(target) = target else { return; };
        let tree = match target {
            Target::Bot { panel, id, name, epoch } => {
                match action {
                    Action::ConfigureBot => panel.update(cx, |p, cx| p.configure(&id, cx)),
                    Action::DeleteBot => self.show_row_menu(Target::Bot { panel, id, name, epoch }, anchor, false,
                        [Action::Cancel, Action::ConfirmDelete], window, cx),
                    Action::ConfirmDelete => panel.update(cx, |p, cx| p.delete_bot(&id, cx)),
                    Action::Cancel => {}
                    _ => unreachable!(),
                }
                return;
            }
            Target::Tree(tree) => tree,
        };
        let TreeTarget { row, source, history, selection, .. } = tree;
        if let Action::Sort(enabled) = action {
            if self.can_sort(&row) { self.set_sorting(enabled, cx); }
            return;
        }
        if let Action::Project(action) = action {
            if let Some(target) = self.tree.project_target(&row) { cx.emit(super::ProjectIntent { action, target }); }
            return;
        }
        if let (Action::Folder(action), Row::Group { key: NodeKey::BackendFolder { cwd, id }, .. }) = (action, &row) {
            cx.emit(FolderIntent { cwd: cwd.to_string(), id: id.to_string(), action });
            return;
        }
        let (Row::Session { key, name, .. }, Some(source)) = (row, source) else { return; };
        match action {
            Action::Sort(_) | Action::Folder(_) | Action::Project(_) | Action::ConfigureBot
                | Action::DeleteBot | Action::Cancel | Action::ConfirmDelete => unreachable!(),
            Action::Open => {
                if self.request_session_chat(&key) { cx.notify(); window.refresh(); }
            }
            Action::History => {
                if history.is_some() && RootView::row_task_history(&cx.entity(), window, cx, &source.target.cwd, &source.route) == history {
                    self.project.task_history = history;
                }
            }
            Action::Destination(_) | Action::Session(_) => {
                let operation = match action {
                    Action::Session(op) => op,
                    _ => SessionMenuOperation::Organize(RowOrganizerAction::Move),
                };
                cx.emit(SessionMenuIntent { epoch: source.epoch, cwd: source.workspace, selection, route: source.route,
                    target: source.target, label: name.to_string(), operation, drop_target: folder });
            }
        }
    }

    fn menu_source_current(&self, target: &Target, window: &Window, cx: &gpui::App) -> bool {
        let menu = match target {
            Target::Bot { panel, id, name, epoch } => return self.row_menu_allowed(super::SidebarMode::Bots, window, cx)
                && !self.session_marks_blocked && panel.read(cx).menu_identity(id) == Some((name.as_ref(), *epoch)),
            Target::Tree(menu) => menu,
        };
        if !self.row_menu_allowed(super::SidebarMode::Sessions, window, cx) { return false; }
        match &menu.source {
            Some(expected) => self.row_menu_source(&menu.row, menu.from_favorites).as_ref() == Some(expected),
            None if menu.project.is_some() => self.row_is_action_target(&menu.row) && self.tree.project_target(&menu.row) == menu.project,
            None => self.folder_menu_target(&menu.row) || self.can_sort(&menu.row) && self.row_is_action_target(&menu.row),
        }
    }

    pub(crate) fn row_menu_open(&self) -> bool { self.row_menu.is_some() }

    pub(crate) fn row_menu_frame(name: &str, bounds: Bounds<Pixels>, forced: bool, glass: &OverlayGlass) -> Stateful<Div> {
        let frame = Self::menu_plate("session-row-menu", name, bounds, forced);
        if forced { frame } else { frame.child(overlay_glass_layer(glass, CORNER)) }
    }

    fn menu_plate(id: &'static str, name: &str, bounds: Bounds<Pixels>, forced: bool) -> Stateful<Div> {
        let frame = div().id(id).role(Role::Menu).aria_label(crate::tr_format!("{name}，会话操作", "{name}, chat actions"))
            .absolute().left(bounds.left()).top(bounds.top()).w(bounds.size.width).h(bounds.size.height)
            .rounded(px(CORNER)).overflow_hidden()
            // Exclude the underlying editor from the scroll hit test, even
            // during Capture. Consume in Bubble after offering menu items.
            .occlude().on_scroll(|_, _, cx| cx.stop_propagation());
        if forced { frame.bg(rgb(0)).border_1().border_color(rgb(0xffffff)) }
        else { frame }
    }

    pub(crate) fn row_menu_overlay(&mut self, glass: &OverlayGlass, stack: &crate::glass_window::DeferredGlass, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        glass.set(None);
        let menu = self.row_menu.as_ref()?;
        let confirming = menu.items[0].action == Action::Cancel;
        let header = HEADER_HEIGHT + if confirming { 76. } else { 0. };
        let size = window.viewport_size();
        let width = px(if confirming { 320. } else { 200. }).min(size.width - px(2. * EDGE));
        let has_move = menu.items.iter().any(|item| item.action == MOVE);
        let width = if has_move { width.min((size.width - px(2. * EDGE)) * 0.5) } else { width };
        let count = menu.main_count as f32;
        let item_height = ((size.height - px(header + 2. * (EDGE + PADDING))) / count).min(px(ITEM_HEIGHT));
        let height = px(header + 2. * PADDING) + item_height * count;
        if width < px(84.) || item_height < px(18.)
            || (if menu.preserve_focus { window.focused(cx) != menu.restore }
                else { !menu.items.iter().any(|item| item.focus.is_focused(window)) })
            || !self.menu_source_current(&menu.target, window, cx) {
            self.dismiss_row_menu(window, cx);
            return None;
        }
        let menu = self.row_menu.as_mut()?;
        let name = match &menu.target {
            Target::Bot { name, .. } => name.clone(),
            Target::Tree(tree) => match &tree.row {
                Row::Session { name, .. } => name.clone(),
                Row::Child { .. } => return None,
                Row::Group { name, .. } => gpui::SharedString::from(name.to_string()),
            },
        };
        let mut left = popup_axis(menu.anchor.x, width, size.width);
        if has_move && left < width + px(EDGE) && size.width - left < width * 2. + px(EDGE) {
            left = if left + width * 0.5 < size.width * 0.5 { size.width - width * 2. - px(EDGE) } else { width + px(EDGE) };
        }
        let top = popup_axis(menu.anchor.y, height, size.height);
        let forced = self.forced_colors;
        let ink = rgb(if forced { 0xffffff } else { 0xe8ded4 });
        let identity = menu.items[0].focus.clone();
        let outside_owner = identity.clone();
        let bounds = Bounds::new(point(left, top), gpui::size(width, height));
        let sub = menu.folders.as_ref().and_then(|rows| {
            let index = menu.items.iter().position(|item| item.action == MOVE)?;
            Some(folder_bounds(bounds, size, top + px(header) + item_height * index as f32, rows.len()))
        });
        // Both plates paint inline. Close the shared replay at Root before either
        // overflow mask clips the union to just one of the two menus.
        let popup = if sub.is_some() {
            Self::menu_plate("session-row-menu", &name, bounds, forced)
                .when(!forced, |d| d.child(stack.inline_menu(CORNER, None)))
        } else { Self::row_menu_frame(&name, bounds, forced, glass) };
        let popup = popup.text_color(ink)
            .on_mouse_down_out(cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                if sub.is_some_and(|bounds| bounds.contains(&event.position)) { return; }
                if this.row_menu.as_ref().is_some_and(|menu| menu.items[0].focus == outside_owner) {
                    this.dismiss_row_menu(window, cx);
                }
            }));
        let mut contents = div().relative().flex().flex_col().p(px(PADDING)).child(
            div().h(px(HEADER_HEIGHT)).flex_none().px(px(7.)).text_size(px(12.)).truncate().child(name.clone()));
        if confirming {
            contents = contents.child(div().h(px(header - HEADER_HEIGHT)).flex_none().px(px(7.)).text_size(px(14.))
                .line_height(px(18.)).whitespace_normal().child(crate::i18n::tr("将永久删除此智能体及其会话、文件、记忆和配置，无法撤销。")));
        }
        let preserve_focus = menu.preserve_focus;
        let mut folders = div().id("session-folder-targets").size_full().flex().flex_col()
            .smooth_y(window, cx, Some(&menu.scroll));
        for (index, item) in menu.items.iter_mut().enumerate() {
            let gain = item.hover.sample(self.now);
            if item.hover.active(self.now) { window.request_animation_frame(); }
            let hover_owner = identity.clone();
            let click_owner = item.focus.clone();
            let child = index >= menu.main_count;
            let label = match item.action {
                Action::Destination(i) => gpui::SharedString::from(menu.folders.as_ref()?[i].label.clone()),
                action => action.label().into(),
            };
            let token = item.focus.clone();
            let button = Button::new(("session-row-menu-item", index))
                .when(!preserve_focus, |button| button.track_focus(&item.focus))
                .when(preserve_focus, |button| button.capture_any_mouse_down(|_, window, _| window.prevent_default()))
                .tab_stop(false).role(Role::MenuItem).accessibility_label(label.clone())
                .h(if child { px(ITEM_HEIGHT) } else { item_height }).flex_none().w_full().px(px(7.)).rounded(px(5.)).border_0()
                .justify_start().text_size(px(14.)).text_color(ink).cursor_pointer()
                .when(forced, |b| b.bg(rgba(0xffffff00 | (gain * 84.).round() as u32)))
                .when(!forced && self.reduced && gain > 0., |b| b.underline())
                .when(!forced && !self.reduced && gain > 0., |b| b.relative()
                    .child(crate::controls::content_glass::menu_item(5., gain)))
                .focus_visible(|style| style.underline())
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when(item.action == MOVE, |b| b.child("›")).map(crate::p4_models::panel_style::Projected)
                .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                    let Some(menu) = this.row_menu.as_mut().filter(|menu| menu.items[0].focus == hover_owner) else { return; };
                    this.now = this.clock.advance(this.started.elapsed(), this.running);
                    let duration = if this.reduced || this.forced_colors { 0. } else if *over { 0.16 } else { 0.085 };
                    let Some(item) = menu.items.get_mut(index).filter(|item| item.focus == token) else { return; };
                    item.hover.retarget(this.now, if *over { 1. } else { 0. }, duration);
                    if *over && !child {
                        if item.action == MOVE { menu.open_folders(&this.tree, cx); }
                        else { menu.close_folders(window, cx); }
                    }
                    cx.notify(); window.refresh();
                }))
                .on_click(cx.listener(move |this, event, window, cx| {
                    if primary_activation(event) && this.row_menu.as_ref().is_some_and(|menu| menu.items.get(index).is_some_and(|item| item.focus == click_owner)) {
                        this.activate_row_menu(index, window, cx);
                    }
                }));
            if child { folders = folders.child(button); } else { contents = contents.child(button); }
        }
        let popup = popup.child(contents);
        let Some(bounds) = sub else { return Some(popup.into_any_element()); };
        if menu.items.len() == menu.main_count {
            folders = folders.child(div().px(px(7.)).text_size(px(14.)).truncate().child(crate::i18n::tr("暂无其他可移入的文件夹")));
        }
        let child = Self::menu_plate("session-folder-menu", MOVE.label(), bounds, forced).text_color(ink)
            .when(!forced, |d| d.child(stack.inline_menu(CORNER, Some(glass.clone()))))
            .child(div().relative().size_full().p(px(PADDING)).child(folders));
        Some(div().absolute().inset_0().child(popup).child(child).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_browsing_keeps_exact_row_across_registration_refresh() {
        let source = Source { epoch: 7, workspace: "/work".into(), route: "row".into(),
            target: ConversationTarget { cwd: "/work".into(), session_path: Some("/sdk/a.jsonl".into()), session_id: Some("a".into()) } };
        let mut refreshed = source.clone();
        assert!(source == refreshed);
        refreshed.target.session_id = Some("replacement".into());
        assert!(source != refreshed);
        refreshed = source.clone();
        refreshed.epoch += 1;
        assert!(source != refreshed);
    }

    #[test]
    fn context_menu_flips_and_stays_within_small_viewports() {
        assert_eq!(popup_axis(px(60.), px(200.), px(400.)), px(60.));
        assert_eq!(popup_axis(px(390.), px(200.), px(400.)), px(190.));
        assert_eq!(popup_axis(px(-5.), px(200.), px(400.)), px(EDGE));
        assert_eq!(popup_axis(px(100.), px(92.), px(100.)), px(EDGE));
    }

    #[test]
    fn local_draft_menu_only_opens_or_discards() {
        assert_eq!(DRAFT_ACTIONS, [Action::Open, Action::Session(SessionMenuOperation::DiscardLocalDraft)]);
    }

    #[test]
    fn catalog_row_offers_organizer_and_favorite_without_task_history_or_selection() {
        use SessionMenuOperation::*;
        let available = actions(Some(Favorite(true)), false);
        assert!(available.contains(&Action::Session(Favorite(true))));
        assert!(available.contains(&Action::Session(Archive)));
        use RowOrganizerAction::*;
        for action in [Move, Rename, Fork, Copy, Rewind, Delete] {
            assert!(available.contains(&Action::Session(Organize(action))));
        }
        assert!(!available.contains(&Action::History));
    }
}
