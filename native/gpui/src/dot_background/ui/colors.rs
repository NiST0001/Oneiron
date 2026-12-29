//! One shared HEX draft for the selected appearance role. Only Apply/Reset emit edits.
mod spectrum;
use super::*;
use crate::{i18n::tr, theme::{LABEL_COLORS, Role, UiColors, label_rgb}};

pub(super) struct ColorEditor {
    pub section: Section,
    pub input: Entity<InputState>,
    role: Role,
    spectrum: spectrum::Spectrum,
}

impl ColorEditor {
    pub(super) fn stop_drag(&mut self) { self.spectrum.stop(); }

    pub(super) fn new(window: &mut Window, cx: &mut Context<WallpaperEditor>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("#RRGGBB"));
        input.update(cx, |s, cx| s.set_value(format!("#{:06X}", Role::Accent.rgb()), window, cx));
        cx.subscribe_in(&input, window, |view, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if let Some(value) = label_rgb(&view.colors.input.read(cx).value()) { view.colors.spectrum.load(value); }
                cx.notify();
            }
            InputEvent::PressEnter { shift: false, secondary: false } => view.apply_color(window, cx),
            _ => {}
        }).detach();
        let mut spectrum = spectrum::Spectrum::new(cx);
        spectrum.load(Role::Accent.rgb());
        Self { input, role: Role::Accent, section: Section::new(false), spectrum }
    }
}

impl EventEmitter<UiColors> for WallpaperEditor {}

impl WallpaperEditor {
    pub(crate) fn sync_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rgb = self.colors.role.rgb();
        self.colors.spectrum.load(rgb);
        self.colors.input.update(cx, |s, cx| s.set_value(format!("#{rgb:06X}"), window, cx));
        cx.notify();
    }

    fn apply_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.colors.section.open() || !self.editing(window, cx) { return; }
        let Some(value) = label_rgb(&self.colors.input.read(cx).value()) else {
            self.set_status(Some(tr("请输入六位颜色值，例如 #FF681F").into()), cx);
            return;
        };
        let mut colors = UiColors::current();
        colors.set(self.colors.role, Some(value));
        cx.emit(colors);
    }

    pub(super) fn color_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let enabled = self.active && self.colors.section.open();
        let active = self.colors.role;
        let draft = label_rgb(&self.colors.input.read(cx).value());
        let mut body = panel_style::settings_surface(p, cx);
        let mut group = panel_style::actions();
        for &role in Role::ALL {
            let heading = match role {
                Role::Accent => Some("文字与图标"),
                Role::Light => Some("控件与状态灯"),
                Role::Assistant => Some("消息与附件灯"),
                _ => None,
            };
            if let Some(title) = heading {
                if role != Role::Accent { body = body.child(group); group = panel_style::actions(); }
                body = body.child(panel_style::settings_row(tr(title), "", p));
            }
            let selected = active == role;
            let button = panel_style::action(("color-role", role as usize), tr(role.title()), enabled, 0, p, window, cx)
                .selected(selected).gap_2().child(panel_style::locate::marker(tr(role.title()), p))
                .when(selected, |b| b.underline().text_color(rgb(p.selection_ink())))
                .when(p != NativePalette::Contrast, |b| b.child(swatch(role.rgb())))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if view.colors.section.open() && view.editing(window, cx) && view.colors.role != role {
                        view.colors.role = role;
                        view.sync_color(window, cx);
                    }
                }));
            group = group.child(button);
        }
        let mut presets = panel_style::actions();
        for (i, (name, color)) in LABEL_COLORS.into_iter().enumerate() {
            presets = presets.child(panel_style::action(("color-sample", i), if p == NativePalette::Contrast { tr(name) } else { "" }, enabled, 0, p, window, cx)
                .accessibility_label(format!("{} #{color:06X}", tr(name))).size(px(40.)).px_0().relative()
                .when(p != NativePalette::Contrast, |b| b.child(swatch(color).absolute()))
                .on_click(cx.listener(move |view, _, window, cx| {
                    if view.colors.section.open() && view.editing(window, cx) {
                        view.colors.spectrum.load(color);
                        view.colors.input.update(cx, |s, cx| s.set_value(format!("#{color:06X}"), window, cx));
                        cx.notify();
                    }
                })));
        }
        let mut buttons = panel_style::actions().child(panel_style::action("color-apply", tr("应用"), enabled, 0, p, window, cx)
            .on_click(cx.listener(|view, _, window, cx| view.apply_color(window, cx))));
        for (id, label, all) in [("color-default", "恢复默认", false), ("colors-default", "重置全部配色", true)] {
            buttons = buttons.child(panel_style::action(id, tr(label), enabled, 0, p, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| {
                    if view.colors.section.open() && view.editing(window, cx) {
                        let mut colors = UiColors::current();
                        colors.set(view.colors.role, None);
                        cx.emit(if all { UiColors::default() } else { colors });
                    }
                })));
        }
        let state = if UiColors::current().custom(active).is_some() { "自定义" }
            else if active.follows_accent() { "跟随主强调色" } else { "默认" };
        body.child(group)
            .child(panel_style::settings_row(&format!("{} · {}", tr("色盘"), tr(active.title())), tr(state), p)
                .when_some(draft.filter(|_| p != NativePalette::Contrast), |row, color| row.child(
                    div().flex().items_center().gap_2().text_color(rgb(p.colors().muted))
                        .child(swatch(active.rgb())).child("→").child(swatch(color)).child(format!("#{color:06X}")))))
            .when(p != NativePalette::Contrast, |d| d.child(self.spectrum(cx)))
            .child(presets).child(panel_style::input(&self.colors.input, p, cx)).child(buttons)
    }
}

fn swatch(color: u32) -> Div {
    div().flex_none().size(px(20.)).rounded_full().bg(rgb(color))
}
