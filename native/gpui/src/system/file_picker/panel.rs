use super::{Mode, Picker, browser::{Action, Browser, GAP, HEIGHT}, views::View};
use crate::{controls::{RowBand, StatusHint, content_glass::{self, SurfaceLevel}, primary_activation},
    sidebar::{PlaceMark, place_icon},
    p4_models::panel_style as style, theme::NativePalette};
use gpui::{AnyElement, App, Context, Div, ElementId, Entity, Focusable, FontWeight, Render, Role, SharedString, Window, div, prelude::*, px, rgb};
use gpui_base::{Button, Dialog, DialogBackdrop, DialogPopup, input::InputState};
use std::path::Path;

pub(crate) fn overlay(picker: Picker, project: Option<&str>, popup: DialogPopup, palette: NativePalette,
    window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let (id, mode) = picker.borrow().pending()?;
    let view = window.use_keyed_state(("local-file-picker", id), cx, |window, cx|
        Browser::new(picker, id, mode, project, window, cx));
    view.update(cx, |this, _| this.palette = palette);
    let trap = view.read(cx).trap.clone();
    let popup = popup.h(window.viewport_size().height).child(view)
        .when(!window.is_maximized() && !window.is_fullscreen(), |p| p.children(super::chooser::handles()));
    let scrim = div().id("file-picker-scrim").size_full().occlude()
        .on_scroll(|_, window, cx| { window.prevent_default(); cx.stop_propagation(); });
    Some(Dialog::new(cx).focus_handle(trap).layer(2, true).close_on_escape(false)
        .close_on_backdrop_press(false).on_ok(|_, _, _| false)
        .backdrop(DialogBackdrop::new().size_full().child(scrim)).popup(popup).into_any_element())
}

// The shared popup puts its label before a workspace underlay. In the file
// window the glass is a painted sibling, so append the label after the face.
pub(super) fn popup_button(id: impl Into<ElementId>, label: impl Into<SharedString>, enabled: bool,
    palette: NativePalette, window: &mut Window, cx: &mut App) -> style::Projected<Button> {
    let label = label.into();
    crate::glass_window::project_picker::popup_button(id, "", enabled, palette, window, cx)
        .when(!label.is_empty(), |button| button.accessibility_label(label.clone())
            .child(crate::workbench_controls::button_label(label)))
}

pub(super) fn hover_layer(layer: &dyn Fn(f32, f32) -> AnyElement, lift: f32) -> AnyElement {
    div().absolute().inset_0().opacity(lift).child(layer(10., lift)).into_any_element()
}

pub(super) fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().replace(char::is_control, " ")
}

pub(super) fn input(field: &Entity<InputState>, palette: NativePalette) -> Div {
    style::input_with(field, palette, Some(|radius, _| crate::controls::content_glass::surface(SurfaceLevel::PopupRaised, radius).into_any_element()))
}

impl Browser {
    pub(super) fn tool(&self, action: Action, window: &mut Window, cx: &mut Context<Self>) -> style::Projected<Button> {
        use Action::*;
        let d = &self.dir;
        let (title, hint, enabled) = match action {
            Home => (crate::i18n::tr("主目录"), crate::i18n::tr("主目录"), true),
            Root => (crate::i18n::tr("根目录"), crate::i18n::tr("根目录"), true),
            Back => ("‹", crate::i18n::tr("后退 · Alt+←"), !d.back.is_empty()),
            Forward => ("›", crate::i18n::tr("前进 · Alt+→"), !d.forward.is_empty()),
            Up => ("↑", crate::i18n::tr("上一级 · Alt+↑"), d.path.parent().is_some()),
            Refresh => ("↻", crate::i18n::tr("刷新 · F5"), !d.path.as_os_str().is_empty()),
            Hidden => (crate::i18n::tr("隐藏项"), crate::i18n::tr("显示隐藏项 · Ctrl+H"), true),
            ListView => (crate::i18n::tr("列表"), crate::i18n::tr("列表 · Ctrl+1"), true),
            GridView => (crate::i18n::tr("网格"), crate::i18n::tr("网格 · Ctrl+2"), true),
            ColumnView => (crate::i18n::tr("分栏"), crate::i18n::tr("分栏 · Ctrl+3"), true),
            Details => (crate::i18n::tr("详情"), crate::i18n::tr("详细信息 · Ctrl+4"), true),
            Filters => (if self.recursive { crate::i18n::tr("含子目录") } else { crate::i18n::tr("筛选") }, crate::i18n::tr("搜索范围、排序、分组和筛选 · Ctrl+Shift+F"), !self.reading),
            Manage => (crate::i18n::tr("管理"), crate::i18n::tr("文件操作 · Shift+F10"), !self.reading && !d.path.as_os_str().is_empty()),
            Smaller => ("−", crate::i18n::tr("缩小 · Ctrl+−"), self.views.scale > -2),
            Larger => ("＋", crate::i18n::tr("放大 · Ctrl+＋"), self.views.scale < 6),
            Zoom => (if self.views.enlarged { crate::i18n::tr("返回") } else { crate::i18n::tr("预览") }, crate::i18n::tr("切换图片预览 · F3"), !self.reading && !self.edited(cx)),
            Go => ("→", crate::i18n::tr("前往路径 · 回车"), !self.address.read(cx).value().is_empty()),
            Cancel => (crate::i18n::tr("取消"), crate::i18n::tr("取消"), true),
            Confirm => {
                let folder = self.open_folder().is_some();
                let label = if d.mode == Mode::Directory { crate::i18n::tr("选择目录") } else if folder { crate::i18n::tr("进入目录") } else { crate::i18n::tr("打开") };
                (label, label, !self.reading && !self.edited(cx) && (folder || d.choice().is_some()))
            }
        };
        let forced = self.palette == NativePalette::Contrast;
        let selected = match action {
            Home | Root => self.place_path(action) == Some(d.path.as_path()),
            Hidden => d.hidden, Confirm => enabled,
            ListView => self.views.mode == View::List, GridView => self.views.mode == View::Grid,
            Filters => self.recursive || self.dir.query != Default::default(), Details => self.views.mode == View::Details,
            ColumnView => self.views.mode == View::Columns, Zoom => self.views.enlarged, _ => false,
        };
        let id = ("file-tool", action as usize);
        let tab = matches!(action, ListView | GridView | ColumnView | Details);
        let button = if tab {
            let gain = style::selection_gain(id.into(), selected, self.palette, window, cx);
            let base = crate::workbench_controls::button(id, title, self.palette)
                .relative().cursor_pointer().h(px(38.)).text_size(px(16.));
            let (button, hover) = style::feedback(base, id.into(), 0, true, self.palette, window, cx);
            let ink = rgb(self.palette.colors().muted).blend(rgb(self.palette.colors().text).opacity(gain.max(hover)));
            style::Projected(button.text_color(ink).when(!forced, |b| b.child(
                div().absolute().bottom(px(3.)).left(px(12.)).right(px(12.)).h(px(2.5)).rounded_full()
                    .bg(rgb(self.palette.selection_ink()).opacity(gain))
            )))
        } else if let Some(mark) = self.place_mark(action) {
            self.place_button(id.into(), title, hint.into(), mark, selected, enabled, window, cx)
        } else if matches!(action, Refresh | Filters | Manage) {
            let mark = match action { Refresh => PlaceMark::Refresh, Filters => PlaceMark::Filter, _ => PlaceMark::Tools };
            let ink = if selected { self.palette.selection_ink() } else { self.palette.colors().text };
            popup_button(id, "", enabled, self.palette, window, cx)
                .gap_1().px_2().child(place_icon(mark, ink).size(px(18.)))
                .when(!matches!(action, Refresh), |b| b.child(title))
        } else { popup_button(id, title, enabled, self.palette, window, cx) };
        button.accessibility_label(hint).flex_none()
            .when(matches!(action, Back | Forward | Up | Refresh | Go | Smaller | Larger), |b| b.px_0().w(px(36.)).text_size(px(23.))
                .tooltip(move |_, cx| cx.new(|_| StatusHint(hint.into(), forced)).into()))
            .when(matches!(action, ListView | GridView | ColumnView | Details | Zoom), |b| b.px_1().w(px(56.))
                .aria_selected(selected).tooltip(move |_, cx| cx.new(|_| StatusHint(hint.into(), forced)).into()))
            .when(matches!(action, Confirm), |b| b.w(px(118.)).px_2().font_weight(FontWeight::SEMIBOLD)
                .text_color(style::selection_text(id, enabled, self.palette, window, cx)))
            .when(matches!(action, Cancel), |b| b.w(px(78.)).px_1())
            .when(!enabled, |b| b.opacity(0.48))
            .when(selected && !tab && !matches!(action, Confirm), |b| b.text_color(rgb(self.palette.selection_ink())))
            .when(selected && forced, |b| b.underline())
            .on_click(cx.listener(move |this, event, window, cx| {
                cx.stop_propagation();
                if primary_activation(event) { this.action(action, window, cx); }
            }))
    }

    fn row(&self, parent: Option<usize>, row: usize, layer: &dyn Fn(f32, f32, Option<f32>) -> AnyElement,
        window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let entry = parent.map_or_else(|| self.rows(), |i| &self.views.parents[i].rows).entry(row);
        let preview = self.preview.is_some();
        let grid = !preview && self.views.mode == View::Grid;
        let columns = !preview && self.views.mode == View::Columns;
        let selected = !preview && parent.map_or_else(|| self.dir.selected(row), |i| entry.path == self.column_path(i + 1));
        let cursor = parent.is_none() && self.preview.as_ref().map_or(self.dir.cursor, |p| p.highlighted()) == Some(row);
        let p = self.palette;
        let forced = p == NativePalette::Contrast;
        let zoom = if preview { 1. } else { self.views.factor() };
        let details = !preview && self.views.mode == View::Details;
        let mut label = name(&entry.path);
        if !preview && self.recursive && parent.is_none() && let Ok(rel) = entry.path.strip_prefix(&self.dir.path) {
            label = rel.to_string_lossy().into_owned();
        }
        if entry.link { label.insert_str(0, "↗ "); }
        let hint: SharedString = entry.path.to_string_lossy().into_owned().into();
        let key = ElementId::from((if preview { "path-candidate" } else { "file-row" }, row));
        let path = entry.path.clone();
        let id = self.generation;
        let title = if entry.folder { crate::tr_format!("文件夹 · {label}", "Folder · {label}") } else { label.clone() };
        let button = style::selection_card(Button::new(key.clone()).focusable(false).role(Role::ListBoxOption)
            .aria_selected(selected || preview && cursor).accessibility_label(title)
            .tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into()), selected, p)
            .rounded(px(10.)).p_2().items_center().justify_start().gap_2()
            .when(!grid, |b| b.py_0().flex_row())
            .when(!self.reading || columns, |b| b.cursor_pointer());
        let marked = selected || preview && cursor;
        let corners = crate::controls::selection_corners_on(key.clone(), marked, p, SurfaceLevel::PopupRaised);
        let gain = style::selection_gain(key.clone(), marked, p, window, cx);
        let ink = rgb(p.colors().text).blend(rgb(p.selection_ink()).opacity(gain));
        let persistent = selected || cursor || (grid || gain > 0.) && !forced;
        let button = style::glass_feedback(button, key, id, !self.reading || columns, persistent, p,
            |lift| if persistent { layer(10., lift, Some(gain)) } else { hover_layer(&|r, h| layer(r, h, Some(0.)), lift) }, window, cx);
        let button = button.relative().when(forced, |b| b.child(corners));
        let art = self.entry_art(entry, grid, window, cx);
        let text = div().min_w_0().flex_1().truncate().text_size(px((if grid || columns { 15. } else { 17. }) * zoom.sqrt()))
            .line_height(px(22. * zoom.sqrt())).when(cursor && (forced || window.last_input_was_keyboard()), |d| d.underline()).child(label.clone());
        let caption = div().min_w_0().flex().items_center().gap_1().child(text)
            .when(forced && selected && parent.is_none(), |d| d.child("✓"));
        let button = if grid {
            button.child(div().flex_1().min_h_0().w_full().flex().items_center().justify_center().child(art))
                .child(caption.w_full().flex_none().text_center())
        } else {
            button.child(div().size(px(36. * zoom)).flex_none().flex().items_center().justify_center().child(art))
                .child(caption.flex_1())
                .when(details, |mut b| {
                    use super::directory::Sort;
                    let modified = entry.modified.map(|t| chrono::DateTime::<chrono::Local>::from(t)
                        .format(if window.viewport_size().width < px(640.) { "%Y-%m-%d" } else { "%Y-%m-%d %H:%M" }).to_string()).unwrap_or_default();
                    for (sort, value) in [(Sort::Kind, crate::i18n::tr(&entry.kind).to_uppercase()),
                        (Sort::Size, if entry.folder { "—".into() } else { super::management::bytes(entry.bytes) }), (Sort::Modified, modified)] {
                        b = b.child(div().w(px(super::query::column_width(sort, window))).flex_none().truncate()
                            .text_size(px(14.)).text_center().text_color(rgb(p.colors().muted)).child(value));
                    }
                    b
                })
                .when(entry.folder && !details, |b| b.child("›"))
                .when(!entry.folder && !columns && !details, |b| b.child(div().max_w(px(86.)).truncate().text_size(px(14.))
                    .text_color(rgb(p.colors().muted)).child(label.rsplit_once('.').filter(|(stem, _)| !stem.is_empty())
                        .map_or_else(String::new, |(_, ext)| ext.to_uppercase()))))
        };
        let button = button.when(!preview, |b| {
            let target = path.clone();
            self.drag_item(b, entry, parent, row, cx).on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, _, window, cx| {
                let targets = if parent.is_none() && this.dir.selected(row) { this.dir.marks() }
                    else { vec![target.clone()] };
                this.menu(targets, window, cx);
            }))
        });
        style::Projected(button).text_color(ink).on_click(cx.listener(move |this, event, window, cx| {
            let rows = match parent {
                Some(i) => this.views.parents.get(i).map(|col| &col.rows),
                None => Some(this.rows()),
            };
            if preview == this.preview.is_some() && rows.is_some_and(|r| row < r.len() && r.entry(row).path == path) {
                this.click(parent, row, event, window, cx);
            }
        })).with_images().into_any_element()
    }

    pub(super) fn listing(&self, parent: Option<usize>, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, scroll, count, label, empty, reading) = if let Some(i) = parent {
            let col = &self.views.parents[i];
            ("file-ancestor", &col.scroll, col.rows.len(), crate::i18n::tr("上级目录"), crate::i18n::tr("此目录为空"), false)
        } else if let Some(p) = &self.preview {
            ("file-path-preview", &self.preview_scroll, p.rows.len(), crate::i18n::tr("路径候选"), crate::i18n::tr("没有匹配的路径"), p.loading)
        } else {
            ("file-browser-list", &self.scroll, self.dir.len(), crate::i18n::tr("目录内容"),
                if self.search.read(cx).value().is_empty() { crate::i18n::tr("此目录为空") } else { crate::i18n::tr("没有匹配的项目") }, self.reading)
        };
        let owner = cx.weak_entity();
        let layer = content_glass::picker_face(window);
        let squares = self.preview.is_none() && self.views.mode == View::Grid;
        let active = self.preview.is_none() && parent.is_none();
        let zoom = if self.preview.is_some() { 1. } else { self.views.factor() };
        let band = |first: usize, len| {
            let owner = owner.clone();
            let layer = layer.clone();
            let build = move |rows: std::ops::Range<usize>, grid, window: &mut Window, cx: &mut App| {
                owner.update(cx, |this, cx| {
                    if active {
                        if squares { this.measure_grid(grid, window); }
                        this.measure_band(first, len, grid, window);
                    }
                    rows.map(|row| this.row(parent, first + row, &*layer, window, cx)).collect()
                }).unwrap_or_default()
            };
            if squares { RowBand::squares(len, self.picker.borrow().appearance().grid as f32 * zoom, 10., build) } else { RowBand::new(len, HEIGHT * zoom, GAP, build) }
        };
        let grouped = active && !self.dir.rows.sections.is_empty();
        let focus = parent.is_none() && self.list.is_focused(window) && window.last_input_was_keyboard();
        let viewport = style::scroll_viewport(id, scroll, self.palette, cx)
            .flex_1().min_w_0().min_h_0().role(Role::ListBox).aria_label(label)
            .when(parent.is_none() && self.preview.is_none(), |d| d
                .when(self.manager.sheet.is_none() && self.manager.running.is_none(), |d| d.track_focus(&self.list).tab_stop(true))
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, _, window, cx| this.menu(vec![], window, cx))))
            .when(focus && self.dir.cursor.is_none(), |d| d.border_1().border_color(rgb(self.palette.selection_ink())))
            .when(count > 0 && !grouped, |d| d.child(band(0, count)))
            .when(grouped, |d| d.children(self.dir.rows.sections.iter().map(|section| {
                div().flex_none().w_full().flex().flex_col().child(div().text_color(rgb(self.palette.selection_ink()))
                    .text_size(px(15.)).h(px(30.)).truncate().child(format!("{}　{}", crate::i18n::tr(&section.label), section.len)))
                    .child(band(section.first, section.len))
            })))
            .when(count == 0 && !reading && self.issue.is_none(), |d| d.flex().justify_center().items_center()
                .text_color(rgb(self.palette.colors().muted)).child(empty));
        if active { self.viewport_gestures(viewport, cx) } else { viewport }
    }

    fn summary(&self) -> String {
        if let Some(p) = &self.preview {
            return match p.suggestion() {
                Some(path) if path == p.address => crate::tr_format!("回车定位 · {path}", "Enter to locate · {path}"),
                Some(path) => crate::tr_format!("Tab 补全 · {path}", "Tab to complete · {path}"),
                None => String::new(),
            };
        }
        if self.dir.count() > 1 { return crate::tr_format!("已选 {} 项 · 共 {} 项", "{} selected · {} total", self.dir.count(), self.dir.len()); }
        match self.dir.choice() {
            Some(path) if self.dir.count() == 0 => crate::tr_format!("当前目录 · {}", "Current folder · {}", name(path)),
            Some(path) => name(path),
            None => crate::tr_format!("{} 项", "{} items", self.dir.len()),
        }
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use Action::*;
        if let Some(quick) = &self.quick { return self.quick_view(quick, window, cx); }
        self.gestures.begin_frame();
        let p = self.palette;
        let viewport = window.viewport_size();
        let wide = viewport.width >= px(680.) && viewport.height >= px(420.);
        let title = match self.dir.mode {
            Mode::Files if wide => crate::i18n::tr("选择文件 · 可多选"), Mode::Directory => crate::i18n::tr("选择目录"), _ => crate::i18n::tr("选择文件"),
        };
        let line = || div().flex().flex_none().items_center().gap_2().w_full();
        let views = |window: &mut Window, cx: &mut Context<Self>| div().relative().flex().flex_none().gap_1().px_1()
            .when(p != NativePalette::Contrast, |d| d.child(content_glass::surface(SurfaceLevel::PopupRaised, 19.)))
            .children([ListView, GridView, ColumnView, Details].map(|a| self.tool(a, window, cx)));
        let header = line().child(place_icon(PlaceMark::Folder, p.selection_ink()).size(px(if wide { 26. } else { 21. })))
            .child(div().flex_none().mr_2().font_weight(FontWeight::SEMIBOLD)
            .text_size(px(if wide { 22. } else { 18. })).child(title))
            .when(wide, |d| d.child(views(window, cx)))
            .child(div().min_w_0().flex_1().flex().justify_end()
                .child(div().w_full().max_w(px(330.)).child(input(&self.search, p))))
            .child(popup_button("files-settings", crate::i18n::tr("设置"), true, p, window, cx)
                .flex_none().aria_selected(self.settings_open())
                .text_color(style::selection_text("files-settings", self.settings_open(), p, window, cx))
                .on_click(cx.listener(|this, e, window, cx| {
                    if !primary_activation(e) || this.composing(window, cx) { return; }
                    if this.settings_open() { this.dismiss(window, cx); }
                    else { this.command(super::management::Cmd::Settings, window, cx); }
                })));
        let editing = self.address.focus_handle(cx).is_focused(window);
        let path = if editing {
            div().min_w_0().flex_1().child(input(&self.address, p).capture_action(cx.listener(Self::address_tab))).into_any_element()
        } else { self.crumbs(window, cx).into_any_element() };
        let nav = line().gap_1().when(wide, |d| d.child(self.tool(Back, window, cx)).child(self.tool(Forward, window, cx)))
            .child(self.tool(Up, window, cx))
            .child(path).child(self.tool(if editing { Go } else { Refresh }, window, cx));
        let tools = div().flex().flex_none().items_center().gap_1()
            .child(self.tool(Filters, window, cx)).child(self.tool(Manage, window, cx))
            .when(viewport.width >= px(420.), |d| d.child(self.tool(Smaller, window, cx))
                .child(div().flex_none().w(px(48.)).text_center().text_size(px(15.)).text_color(rgb(p.colors().muted))
                    .child(format!("{:.0}%", self.views.factor() * 100.)))
                .child(self.tool(Larger, window, cx)));
        let mut content = div().flex().flex_1().min_h_0().min_w_0().when(!wide, |d| d.flex_col().gap_2());
        let sheet = self.manager.sheet.as_ref();
        let menu = sheet.and_then(|s| s.menu_at.map(|at| self.file_menu(s, at, window, cx)));
        let page = sheet.filter(|s| s.rows.is_some());
        let dialog = if let Some((control, started)) = &self.manager.running {
            Some((540., 240., self.transfer_view(control, *started, window, cx)))
        } else if let Some(editor) = &self.editor {
            Some((548., 562., self.favorite_form(editor, window, cx)))
        } else if let Some(s) = sheet.filter(|s| s.rows.is_none() && s.menu_at.is_none()) {
            let (w, h) = if s.query.is_some() { (660., 540.) }
                else if s.submit.is_none() { (520., 370.) } else { (496., 244.) };
            Some((w, h, self.sheet_view(s, window, cx)))
        } else { None };
        let modal = dialog.map(|(w, h, body)| {
            div().absolute().inset_0().occlude().flex().justify_center().items_center()
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(div().w(px(w)).h(px(h)).max_w(viewport.width - px(32.)).max_h(viewport.height - px(32.))
                    .rounded(px(16.)).p_3().overflow_hidden()
                    .when(p == NativePalette::Contrast, |d| d.bg(rgb(0)).border_1().border_color(rgb(0xffffff)))
                    .when(p != NativePalette::Contrast, |d| d.bg(content_glass::picker_material(window, 0., true)))
                    .child(body))
        });
        if page.is_none() && self.views.enlarged && let Some(path) = self.image_path() {
            content = content.track_focus(&self.list).child(self.picture(path, true, window, cx));
        } else {
            content = content.child(self.places_bar(wide, (!wide).then(|| views(window, cx)), window, cx));
            if wide {
                content = if self.picker.borrow().places.display == super::places::Display::Icons {
                    content.gap_3()
                } else {
                    content.child(self.divider(None, self.sidebar_width(window), window, cx))
                };
            }
            content = if let Some(sheet) = page {
                content.child(div().flex_1().min_w_0().min_h_0().overflow_hidden()
                    .child(self.sheet_view(sheet, window, cx)))
            } else if self.preview.is_none() && self.views.mode == View::Columns {
                content.child(self.columns(window, cx))
            } else {
                content.child(div().flex_1().min_w_0().min_h_0().flex().flex_col().gap_1()
                    .when(self.preview.is_none() && self.views.mode == View::Details, |d| d.child(self.detail_head(window, cx)))
                    .child(self.listing(None, window, cx)))
            };
        }
        if let Some(message) = self.manager.message.take() { style::notifications::show(&message, window, cx); }
        style::notifications::sync("file-issue", self.issue.as_deref().map(crate::i18n::tr), window, cx);
        let summary = self.summary();
        let hint: SharedString = summary.clone().into();
        let footer = line()
            .child(place_icon(if self.dir.count() > 1 { PlaceMark::Project } else { PlaceMark::Folder },
                if self.dir.count() > 0 { p.selection_ink() } else { p.colors().muted }).size(px(18.)))
            .child(div().id("file-summary").min_w_0().flex_1().truncate()
            .tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), p == NativePalette::Contrast)).into())
            .text_size(px(16.)).text_color(rgb(if self.dir.count() > 0 { p.colors().text } else { p.colors().muted }))
            .child(summary))
            .when(self.preview.is_none() && self.image_path().is_some(), |d| d.child(self.tool(Zoom, window, cx)))
            .child(self.tool(Cancel, window, cx)).child(self.tool(Confirm, window, cx));
        div().id("file-picker-content").relative().flex().flex_col().size_full().min_h_0()
            .p(px(if wide { 20. } else { 12. })).gap(px(if wide { 10. } else { 6. }))
            .capture_key_down(cx.listener(Self::key))
            .child(self.capture_adjustments(cx))
            .child(header).child(if wide { nav.child(tools) } else {
                div().flex().flex_col().flex_none().gap_1().child(nav).when(viewport.height >= px(355.), |d| d.child(tools))
            }).child(content).child(footer.when(page.is_some(), |d| d.invisible()))
            .when(sheet.is_none() && modal.is_none(), |d| d.children(self.marquee(cx)))
            .children(modal)
            .children(menu)
    }
}
