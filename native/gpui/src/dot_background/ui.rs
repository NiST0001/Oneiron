//! Appearance editor: drafts and explicit intents only; Root owns preparation and persistence.
mod colors;
use crate::controls::slider::{Edit, Rail};
use oneiron_raytrace_lab::panel::{Control, slider_range};
use std::{cell::OnceCell, rc::Rc, sync::Arc};
use panel_style::{PanelPicker, PickerChoice, PickerView};
use gpui::{App, Context, Div, ElementId, Entity, EntityInputHandler, EventEmitter, Focusable, FontWeight,
    Pixels, Render, RenderImage, Window, div, prelude::*, px, rgb};
use gpui_base::{Button, input::{InputEvent, InputState}};
use oneiron_native_dev::p4_models::panel_style;
use crate::{composer_view::RunStyle, controls::appearance::Section, theme::NativePalette};
use super::{Landscape, PRINTS, Print, WallpaperSettings, WallpaperSource};
use oneiron_raytrace_lab::dot_matrix::WallpaperGallery;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice { Dawn, Landscape(Landscape), Print(usize), Svg }

const CHOICES: [(Choice, &str); 1 + Landscape::ALL.len()] = [
    (Choice::Dawn, "黎明海面"),
    (Choice::Landscape(Landscape::Trail), "赛博废墟中的思考路径"),
    (Choice::Landscape(Landscape::Foundry), "橙光笼罩的巨型工业核心"),
    (Choice::Landscape(Landscape::Watch), "奥术环城与孤独守望者"),
    (Choice::Landscape(Landscape::Sanctum), "废墟圣环之心"),
];

pub(crate) fn landscape_names() -> impl Iterator<Item = &'static str> {
    CHOICES.into_iter().filter_map(|(choice, name)| matches!(choice, Choice::Landscape(_)).then_some(name))
        .chain(PRINTS.map(|(_, text)| Print::title(text).unwrap()))
}

fn cards(settings: &WallpaperSettings) -> impl Iterator<Item = (Choice, &str)> {
    let prints = settings.prints().enumerate().map(|(i, text)| {
        let name = Print::title(text).unwrap_or("?");
        (Choice::Print(i), if i < PRINTS.len() { crate::i18n::tr(name) } else { name })
    });
    let fixed = CHOICES.map(|(choice, label)| (choice, crate::i18n::tr(label)));
    fixed.into_iter().chain(prints).chain([(Choice::Svg, crate::i18n::tr("SVG 背景"))])
}

const DEFAULT_FONT: &str = "Fusion Pixel 10px Mono zh-Hans";
pub(crate) const DEFAULT_CODE_FONT: &str = "Maple Mono";
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FontTarget { Ui, Code, Emoji }

impl FontTarget {
    pub(crate) fn default_name(self) -> &'static str {
        match self {
            Self::Ui => DEFAULT_FONT,
            Self::Code => DEFAULT_CODE_FONT,
            Self::Emoji => gpui_wgpu::DEFAULT_EMOJI_FAMILY,
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self { Self::Ui => "ui_font", Self::Code => "code_font", Self::Emoji => "emoji_font" }
    }

    pub(crate) fn choice(self, value: &str) -> FontChoice {
        let value = value.trim();
        FontChoice(if value.is_empty() { self.default_name() } else { value }.to_owned(), self)
    }
}

pub(crate) struct FontChoice(pub String, pub FontTarget);

impl FontChoice {
    // GPUI's last-resort font stack has no per-window fallbacks. Resolve its
    // actual primary family first, then apply our emoji preference to that face.
    pub(crate) fn resolved_primary(family: gpui::SharedString, cx: &App) -> gpui::SharedString {
        let system = cx.text_system();
        let id = system.resolve_font(&gpui::font(family.clone()));
        system.get_font_for_id(id).map_or(family, |font| font.family)
    }

    fn fallback(&self) -> gpui::SharedString {
        if self.1 == FontTarget::Code { "monospace" } else { ".SystemUIFont" }.into()
    }

    pub(crate) fn primary_family(&self, cx: &App) -> gpui::SharedString {
        Self::resolved_primary(self.resolve(cx).unwrap_or_else(|_| self.fallback()), cx)
    }

    fn named_family(&self, names: Vec<String>) -> Result<gpui::SharedString, String> {
        if let Some(name) = names.into_iter().find(|name| name.eq_ignore_ascii_case(&self.0)) {
            return Ok(name.into());
        }
        if self.1 != FontTarget::Emoji && self.0 == self.1.default_name() {
            return Ok(self.fallback());
        }
        Err(crate::i18n::tr("找不到此系统字体").into())
    }

    pub fn resolve(&self, cx: &App) -> Result<gpui::SharedString, String> {
        let system = cx.text_system();
        if !std::path::Path::new(&self.0).is_absolute() {
            return self.named_family(system.all_font_names());
        }
        let bytes = std::fs::read(&self.0).map_err(|e| crate::tr_format!("无法读取字体：{e}", "Cannot read font: {e}"))?;
        let (bytes, family) = gpui_wgpu::font_file_family(bytes);
        let family = family.ok_or(crate::i18n::tr("无法识别字体文件"))?;
        if self.1 == FontTarget::Emoji {
            let alias = gpui_wgpu::font_file_alias(&bytes);
            system.add_fonts(vec![std::borrow::Cow::Owned(bytes)]).map_err(|e| e.to_string())?;
            return Ok(alias.into());
        }
        if !system.all_font_names().contains(&family) {
            system.add_fonts(vec![std::borrow::Cow::Owned(bytes)]).map_err(|e| e.to_string())?;
        }
        Ok(family.into())
    }
}

pub(crate) struct WallpaperEditor {
    font: Entity<InputState>,
    code_font: Entity<InputState>,
    emoji_font: Entity<InputState>,
    font_picker: PanelPicker<FontTarget>,
    font_focus: [gpui::FocusHandle; 3],
    font_names: OnceCell<Rc<[PickerChoice<String>]>>,
    pub(crate) rows: Entity<InputState>,
    pub(crate) run_style: RunStyle,
    svg: Entity<InputState>,
    settings: WallpaperSettings,
    background: Section,
    blur: Rail,
    blur_value: Option<(f32, bool)>,
    blur_enabled: bool,
    colors: colors::ColorEditor,
    fonts: Section,
    composer: Section,
    previews: Vec<Option<Arc<RenderImage>>>,
    svg_preview: Option<Arc<RenderImage>>,
    pub(crate) previews_started: bool,
    pub(crate) pending_previews: Vec<Arc<str>>,
    active: bool,
    status: Option<String>,
    topbar_inset: Pixels,
    embedded: bool,
    palette: NativePalette,
}
impl EventEmitter<Edit> for WallpaperEditor {}
impl EventEmitter<WallpaperSettings> for WallpaperEditor {}
pub(crate) struct ImportPrint;
impl EventEmitter<ImportPrint> for WallpaperEditor {}
pub(crate) struct RowChoice(pub usize);
impl EventEmitter<RowChoice> for WallpaperEditor {}
impl EventEmitter<RunStyle> for WallpaperEditor {}
impl EventEmitter<FontChoice> for WallpaperEditor {}
pub(crate) struct BrowseFont(pub FontTarget);
impl EventEmitter<BrowseFont> for WallpaperEditor {}

impl Choice {
    fn current(settings: &WallpaperSettings) -> Self {
        match &settings.source {
            WallpaperSource::DawnProcedural => Self::Dawn,
            WallpaperSource::Landscape(scene) => Self::Landscape(*scene),
            WallpaperSource::Print(i) => Self::Print(*i),
            WallpaperSource::Svg(_) => Self::Svg,
        }
    }

    fn settings(self, current: &WallpaperSettings, svg: &str) -> WallpaperSettings {
        let source = match self {
            Self::Dawn => WallpaperSource::DawnProcedural,
            Self::Landscape(scene) => WallpaperSource::Landscape(scene),
            Self::Svg => WallpaperSource::Svg(svg.trim().into()),
            Self::Print(i) => WallpaperSource::Print(i),
        };
        WallpaperSettings { source, ..current.clone() }
    }
}

impl WallpaperEditor {
    pub(crate) fn new(window: &mut Window, forced_colors: bool, cx: &mut Context<Self>) -> Self {
        let svg = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::placeholder("/完整/本机风景.svg，按回车切换", window, cx)));
        cx.subscribe_in(&svg, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, secondary: false }) {
                this.select(Choice::Svg, window, cx);
            }
        }).detach();
        Self {
            font: cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::placeholder("系统字体名称或本机字体文件绝对路径", window, cx))),
            rows: cx.new(|cx| InputState::new(window, cx).placeholder("20")),
            colors: colors::ColorEditor::new(window, cx),
            run_style: RunStyle::default(),
            font_picker: PanelPicker::default(),
            font_focus: std::array::from_fn(|_| cx.focus_handle()),
            font_names: OnceCell::new(),
            code_font: cx.new(|cx| InputState::new(window, cx).placeholder(DEFAULT_CODE_FONT)),
            emoji_font: cx.new(|cx| InputState::new(window, cx).placeholder(gpui_wgpu::DEFAULT_EMOJI_FAMILY)),
            svg, settings: WallpaperSettings::default(),
            blur: Rail::new(slider_range(Control::WallpaperBlur).unwrap(), 0., cx),
            blur_value: None, blur_enabled: false,
            background: Section::new(true), fonts: Section::new(false), composer: Section::new(false),
            previews: vec![None; WallpaperGallery::BUILTINS], svg_preview: None,
            previews_started: false, pending_previews: Vec::new(),
            active: false, status: None, topbar_inset: px(0.), embedded: false,
            palette: if forced_colors { NativePalette::Contrast } else { NativePalette::DivisionDark },
        }
    }
    fn font_field(&self, target: FontTarget) -> &Entity<InputState> {
        match target {
            FontTarget::Ui => &self.font,
            FontTarget::Code => &self.code_font,
            FontTarget::Emoji => &self.emoji_font,
        }
    }
    pub(crate) fn set_font(&self, choice: &FontChoice, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.font_field(choice.1);
        field.update(cx, |input, cx| input.set_value(choice.0.clone(), window, cx));
    }
    pub(crate) fn set_palette(&mut self, palette: NativePalette, cx: &mut Context<Self>) {
        if self.palette != palette { self.palette = palette; cx.notify(); }
    }

    pub(crate) fn set_active(&mut self, active: bool) {
        if !active {
            self.colors.stop_drag();
            self.font_picker.retire();
            self.font_names.take();
        }
        self.active = active;
    }
    /// Share the PreferencesPanel scroller while retaining the same inputs and drafts.
    pub(crate) fn set_embedded(&mut self, embedded: bool, cx: &mut Context<Self>) {
        if self.embedded != embedded {
            self.embedded = embedded;
            cx.notify();
        }
    }
    pub(crate) fn set_topbar_inset(&mut self, inset: Pixels, cx: &mut Context<Self>) {
        if self.topbar_inset == inset { return; }
        self.topbar_inset = inset;
        cx.notify();
    }
    pub(crate) fn set_settings(&mut self, settings: &WallpaperSettings, window: &mut Window, cx: &mut Context<Self>) {
        if let WallpaperSource::Svg(path) = &settings.source {
            self.svg.update(cx, |input, cx| input.set_value(path.to_string_lossy().into_owned(), window, cx));
        }
        self.adopt(settings, window, cx);
    }

    pub(crate) fn adopt(&mut self, settings: &WallpaperSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.imports != settings.imports {
            let old = self.previews.split_off(WallpaperGallery::BUILTINS);
            let mut previous: Vec<_> = self.settings.imports.iter().zip(old).collect();
            for text in &settings.imports {
                let image = match previous.iter().position(|(s, _)| Arc::ptr_eq(s, text)) {
                    Some(i) => previous.swap_remove(i).1,
                    None => { self.pending_previews.push(text.clone()); None }
                };
                self.previews.push(image);
            }
            for (_, image) in previous {
                if let Some(image) = image { let _ = window.drop_image(image); }
            }
        }
        self.settings = settings.clone();
        cx.notify();
    }

    pub(crate) fn set_status(&mut self, status: Option<String>, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    pub(crate) fn show_gallery(&mut self, imported: Option<&Arc<str>>, result: Result<Vec<u8>, String>, cx: &mut Context<Self>) {
        let start = if let Some(text) = imported {
            let Some(i) = self.settings.imports.iter().position(|s| Arc::ptr_eq(s, text)) else { return };
            WallpaperGallery::BUILTINS + i
        } else { 0 };
        match result {
            Ok(bytes) => {
                let (w, h) = WallpaperGallery::SIZE;
                for (slot, pixels) in self.previews[start..].iter_mut().zip(bytes.chunks_exact(WallpaperGallery::FRAME_BYTES)) {
                    let image = image::RgbaImage::from_raw(w, h, pixels.to_vec()).unwrap();
                    *slot = Some(Arc::new(RenderImage::new([image::Frame::new(image)])));
                }
            }
            Err(error) => self.status = Some(crate::tr_format!("背景预览失败：{error}", "Background preview failed: {error}")),
        }
        cx.notify();
    }

    pub(crate) fn set_svg_preview(&mut self, image: Arc<RenderImage>, window: &mut Window) {
        if let Some(old) = self.svg_preview.replace(image) {
            let _ = window.drop_image(old);
        }
    }

    fn visible_inputs(&self) -> impl Iterator<Item = &Entity<InputState>> {
        self.background.open().then_some(&self.svg).into_iter()
            .chain(self.fonts.open().then_some([&self.font, &self.code_font, &self.emoji_font]).into_iter().flatten())
            .chain(self.colors.section.open().then_some(&self.colors.input))
            .chain(self.composer.open().then_some(&self.rows))
    }

    pub(crate) fn navigation_composing(&self, window: &mut Window, cx: &mut App) -> bool {
        self.active && self.visible_inputs().any(|input| input.focus_handle(cx).is_focused(window)
            && input.update(cx, |input, cx| input.marked_text_range(window, cx).is_some()))
    }

    fn editing(&self, window: &mut Window, cx: &mut App) -> bool {
        let active = window.is_window_active();
        #[cfg(test)]
        let active = active || cx.try_global::<tests::GalleryLayout>().is_some();
        self.active && active && !self.visible_inputs()
            .any(|input| input.update(cx, |input, cx| input.marked_text_range(window, cx).is_some()))
    }

    #[cfg(test)]
    pub(crate) fn test_visible_input(&self) -> Entity<InputState> { self.visible_inputs().next().unwrap().clone() }

    fn select(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if !self.background.open() || !self.editing(window, cx) { return; }
        let path = self.svg.read(cx).value();
        if choice == Choice::Svg && path.trim().is_empty() {
            self.svg.focus_handle(cx).focus(window, cx);
            return;
        }
        let settings = choice.settings(&self.settings, path.as_ref());
        match settings.validate() {
            Ok(()) => cx.emit(settings),
            Err(error) => self.set_status(Some(error), cx),
        }
    }

    pub(crate) fn sync_blur(&mut self, value: Option<(f32, bool)>, enabled: bool, cx: &mut Context<Self>) {
        if (self.blur_value, self.blur_enabled) != (value, enabled) {
            self.blur_value = value;
            self.blur_enabled = enabled;
            cx.notify();
        }
    }

    fn gallery(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let enabled = self.active && self.background.open();
        let mut grid = div().w_full().min_w_0().flex().flex_wrap().gap_3();
        for (i, (choice, label)) in cards(&self.settings).enumerate() {
            let label = gpui::SharedString::from(label.to_owned());
            let id = ElementId::from(("wallpaper-source", i));
            let selected = Choice::current(&self.settings) == choice;
            let ink = if selected { p.selection_ink() } else { p.colors().text };
            let mut preview = div().relative().w_full().aspect_ratio(16. / 9.).rounded(px(10.))
                .flex().items_center().justify_center();
            let image = if choice == Choice::Svg { &self.svg_preview } else { &self.previews[i] };
            if let Some(image) = image.clone() {
                preview = preview.bg(rgb(0)).child(gpui::img(image).absolute().inset_0().size_full()
                    .object_fit(gpui::ObjectFit::Contain).rounded(px(10.)));
            } else if choice == Choice::Svg {
                preview = preview.text_color(rgb(p.colors().muted)).text_size(px(18.)).child(crate::i18n::tr("＋  本机 SVG"));
            }
            let button = panel_style::selection_card(Button::new(id.clone()).disabled(!enabled)
                .when(enabled, |b| b.cursor_pointer()).accessibility_label(label.clone())
                .focus_visible(|s| s.underline()), selected, p)
                .w(px(270.)).h_auto().flex_grow(1.).gap_2()
                .child(panel_style::locate::marker(&label, p)).child(preview)
                .child(div().w_full().flex().items_center().gap_2().text_size(px(18.)).text_color(rgb(ink))
                    .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD).child("✓"))
                    .child(div().flex_1().min_w_0().whitespace_normal().text_left().child(label)));
            grid = grid.child(panel_style::selection_feedback(button, id, 0, enabled, 15., p, window, cx)
                .on_click(cx.listener(move |view, _, window, cx| view.select(choice, window, cx))).with_images());
        }
        #[cfg(test)]
        let grid = grid.on_children_prepainted(|cards, _, cx| {
            if let Some(layout) = cx.try_global::<tests::GalleryLayout>() { layout.0.replace(cards.to_vec()); }
        });
        let mut actions = panel_style::actions().child(panel_style::action("wallpaper-import",
            crate::i18n::tr("导入程序化壁纸"), enabled, 0, p, window, cx)
            .on_click(cx.listener(|this, _, window, cx| {
                if this.background.open() && this.editing(window, cx) { cx.emit(ImportPrint); }
            })));
        if let WallpaperSource::Print(i) = self.settings.source && i >= PRINTS.len() {
            actions = actions.child(panel_style::action("wallpaper-remove",
                crate::i18n::tr("移除当前壁纸"), enabled, 0, p, window, cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.settings.source != WallpaperSource::Print(i) || !this.background.open() || !this.editing(window, cx) { return; }
                    let mut settings = this.settings.clone();
                    settings.imports.remove(i - PRINTS.len());
                    settings.source = WallpaperSource::DawnProcedural;
                    cx.emit(settings);
                })));
        }
        let blur = self.blur_value.map(|(value, explicit)| {
            let name = crate::i18n::tr("背景模糊");
            let enabled = self.blur_enabled && self.background.open();
            let rail = self.blur.render(name, value, p, enabled, true,
                |view: &Self| view.blur_value.filter(|_| view.blur_enabled && view.background.open()).map(|v| v.0),
                |_, edit, cx| cx.emit(edit), window, cx);
            let reset = panel_style::action("wallpaper-blur-reset", crate::i18n::tr("重置"), enabled && explicit, 0, p, window, cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Edit::Reset)));
            div().flex_none().flex().flex_col().child(panel_style::settings_row(name, "", p)
                .child(panel_style::actions().child(format!("{value:.2}")).child(reset))).child(rail)
        });
        div().w_full().flex().flex_col().gap_3().children(blur).child(actions
            .child(panel_style::locate::marker(crate::i18n::tr("导入程序化壁纸"), p))
            .child(panel_style::locate::marker(crate::i18n::tr("移除当前壁纸"), p))).child(grid)
            .child(panel_style::settings_row(crate::i18n::tr("本机 SVG 路径"), "", p))
            .child(panel_style::input(&self.svg, p, cx))
    }

    fn font_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut body = panel_style::settings_surface(p, cx);
        let enabled = self.active && self.fonts.open();
        let choices = self.font_names.get_or_init(|| {
            let reset = PickerChoice { label: crate::i18n::tr("恢复默认").to_owned(), value: String::new() };
            std::iter::once(reset).chain(cx.text_system().all_font_names().into_iter()
                .map(|value| PickerChoice { label: value.clone(), value })).collect()
        });
        for (target, id, name, hint) in [
            (FontTarget::Ui, "font-apply", crate::i18n::tr("界面字体"), crate::i18n::tr("系统字体名称或本机文件路径，留空恢复默认")),
            (FontTarget::Code, "code-font-apply", crate::i18n::tr("代码字体"), crate::i18n::tr("用于代码块、差异预览和终端，留空恢复 Maple Mono")),
            (FontTarget::Emoji, "emoji-font-apply", crate::i18n::tr("Emoji 字体"), crate::i18n::tr("留空恢复内置 Noto Color Emoji")),
        ] {
            let picker = self.font_picker.render_with_search(PickerView {
                kind: target, id, title: crate::i18n::tr("系统字体").to_owned(),
                choices: choices.clone(), enabled, focus: &self.font_focus[target as usize],
                palette: p, group: |_| None,
            }, Some(crate::i18n::tr("搜索")),
                |view: &mut Self| (view.active && view.fonts.open()).then_some(&mut view.font_picker),
                |_| {}, move |_, value, cx| cx.emit(target.choice(&value)), window, cx);
            let browse = panel_style::action((ElementId::from(id), "browse"), crate::i18n::tr("选择文件…"), enabled, 0, p, window, cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.fonts.open() && this.editing(window, cx) { cx.emit(BrowseFont(target)); }
                }));
            let action = panel_style::action((ElementId::from(id), "apply"), crate::i18n::tr("应用"), enabled, 0, p, window, cx)
                .accessibility_label(crate::tr_format!("应用{name}", "Apply {name}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.fonts.open() && this.editing(window, cx) {
                        cx.emit(target.choice(this.font_field(target).read(cx).value().as_ref()));
                    }
                }));
            body = body.child(panel_style::settings_row(name, "", p)
                    .child(div().w(px(170.)).max_w_full().child(picker)).child(browse).child(action))
                .child(div().id(target.key()).aria_description(hint).child(panel_style::input(self.font_field(target), p, cx)));
        }
        body
    }

    fn row_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let enabled = self.active && self.composer.open();
        let mut styles = panel_style::actions();
        for (id, label, style) in [("run-text", crate::i18n::tr("动态文字"), RunStyle::Text), ("run-pixels", crate::i18n::tr("像素动画"), RunStyle::Pixels)] {
            let selected = self.run_style == style;
            styles = styles.child(panel_style::action(id, label, enabled, 0, p, window, cx)
                .selected(selected)
                .aria_toggled(if selected { gpui::Toggled::True } else { gpui::Toggled::False })
                .when(selected, |b| b.text_color(rgb(p.selection_ink())).underline())
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.run_style != style && this.composer.open() && this.editing(window, cx) { cx.emit(style); }
                })));
        }
        let action = panel_style::action("composer-rows-apply", crate::i18n::tr("应用行数"), enabled, 0, p, window, cx)
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.composer.open() || !this.editing(window, cx) { return; }
                let value = this.rows.read(cx).value();
                match value.trim().parse::<usize>() {
                    Ok(rows) if rows > 0 => cx.emit(RowChoice(rows)),
                    _ => this.set_status(Some(crate::i18n::tr("可见行数请填写正整数").into()), cx),
                }
            }));
        panel_style::settings_surface(p, cx)
            .child(panel_style::settings_row(crate::i18n::tr("状态栏运行提示"), "", p).child(styles))
            .child(panel_style::settings_row(crate::i18n::tr("最大可见行数"), "", p).child(action))
            .child(panel_style::input(&self.rows, p, cx))
    }
}

impl Render for WallpaperEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        if let Some(key) = panel_style::locate::expand(window, cx, |key| key != "启动动画") {
            match key {
                "界面字体" | "代码字体" | "Emoji 字体" => self.fonts.reveal(),
                "状态栏运行提示" | "最大可见行数" => self.composer.reveal(),
                "界面配色" | "文字与图标" | "控件与状态灯" | "消息与附件灯" => self.colors.section.reveal(),
                _ if crate::theme::Role::ALL.iter().any(|r| r.title() == key) => self.colors.section.reveal(),
                _ if landscape_names().any(|s| s == key) || matches!(key, "背景" | "背景模糊" | "导入程序化壁纸" | "移除当前壁纸" | "本机 SVG 路径") => self.background.reveal(),
                _ => {}
            }
        }
        let gallery = self.background.visible().then(|| self.gallery(window, cx));
        let colors = self.colors.section.visible().then(|| self.color_controls(window, cx));
        let fonts = self.fonts.visible().then(|| self.font_controls(window, cx));
        let rows = self.composer.visible().then(|| self.row_controls(window, cx));
        let current = Choice::current(&self.settings);
        let name = cards(&self.settings).find(|(choice, _)| *choice == current).unwrap().1.to_owned();
        let form = div().w_full().min_w_0().flex().flex_col().gap_4()
            .child(self.background.render("appearance-background", crate::i18n::tr("背景"), name,
                self.active, p, gallery, |view, window, cx| {
                    if view.editing(window, cx) { view.background.toggle(cx); cx.notify(); }
                }, window, cx))
            .child(self.colors.section.render("appearance-colors", crate::i18n::tr("界面配色"), crate::i18n::tr("强调色 · 选区 · 灯光").into(),
                self.active, p, colors, |view, window, cx| {
                    if view.editing(window, cx) { view.colors.stop_drag(); view.colors.section.toggle(cx); cx.notify(); }
                }, window, cx))
            .child(self.fonts.render("appearance-fonts", crate::i18n::tr("页面字体"), crate::i18n::tr("界面 · 代码 · Emoji").into(),
                self.active, p, fonts, |view, window, cx| {
                    if view.editing(window, cx) {
                        view.font_picker.retire();
                        view.fonts.toggle(cx);
                        cx.notify();
                    }
                }, window, cx))
            .child(self.composer.render("appearance-composer", crate::i18n::tr("输入框"), crate::i18n::tr("运行提示 · 自动增高").into(),
                self.active, p, rows, |view, window, cx| {
                    if view.editing(window, cx) { view.composer.toggle(cx); cx.notify(); }
                }, window, cx));
        if let Some(title) = self.status.take() { panel_style::notifications::show(&title, window, cx); }
        if self.embedded { return form.into_any_element(); }
        div().id("wallpaper-editor").size_full().flex().flex_col()
            .map(|v| panel_style::locate::viewport(v, None, self.topbar_inset, window, cx))
            .child(panel_style::scroll_body(self.topbar_inset, panel_style::settings_page(p).child(form))).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_families_use_installed_names_or_platform_fallbacks() {
        use super::FontTarget;
        let ui = FontTarget::Ui.choice("  ");
        let pixel = "Fusion Pixel 10px Mono zh-Hans";
        assert_eq!(ui.0, pixel);
        assert_eq!(ui.named_family(vec![pixel.into()]).unwrap().as_str(), pixel);
        assert_eq!(ui.named_family(vec![]).unwrap().as_str(), ".SystemUIFont");
        assert_eq!(FontTarget::Code.choice("").named_family(vec![]).unwrap().as_str(), "monospace");
        assert!(FontTarget::Ui.choice("Missing").named_family(vec![]).is_err());
    }

    #[test]
    fn local_font_family_matches_the_bundled_face() {
        let (_, family) = gpui_wgpu::font_file_family(oneiron_native_dev::emoji::FONT.to_vec());
        assert_eq!(family.as_deref(), Some(gpui_wgpu::DEFAULT_EMOJI_FAMILY));
    }

    #[derive(Default)]
    pub(super) struct GalleryLayout(pub(super) std::cell::RefCell<Vec<gpui::Bounds<Pixels>>>);
    impl gpui::Global for GalleryLayout {}

    #[test]
    fn gallery_wraps_and_clicking_an_image_emits_the_choice_immediately() {
        use gpui::{AnyWindowHandle, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput,
            WindowBounds, WindowOptions, bounds, point, size};
        use std::{cell::RefCell, rc::Rc};
        gpui_platform::headless().run(|cx| {
            gpui_base::init(cx);
            cx.set_global(GalleryLayout::default());
            for width in [1000., 390.] {
                let selected = Rc::new(RefCell::new(Vec::new()));
                let mut editor = None;
                let win = cx.open_window_sync(WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds(point(px(0.), px(0.)), size(px(width), px(900.))))),
                    ..Default::default()
                }, |window, cx| {
                    let view = cx.new(|cx| WallpaperEditor::new(window, false, cx));
                    view.update(cx, |view, cx| {
                        view.set_active(true);
                        view.set_settings(&WallpaperSettings { dawn_seed: 42, ..Default::default() }, window, cx);
                        let pixels = image::RgbaImage::new(16, 9);
                        view.previews[1] = Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])));
                    });
                    let output = selected.clone();
                    cx.subscribe(&view, move |_, event: &WallpaperSettings, _| output.borrow_mut().push(event.clone())).detach();
                    editor = Some(view.clone());
                    cx.new(|cx| gpui_base::Root::new(view, window, cx))
                }).unwrap();
                AnyWindowHandle::from(win).update(cx, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                    let cards = cx.global::<GalleryLayout>().0.take();
                    assert_eq!(cards.len(), WallpaperGallery::BUILTINS + 1);
                    assert_eq!(cards[0].top() == cards[1].top(), width > 700., "{cards:?}");
                    assert!(cards.iter().all(|r| r.size.height > px(140.) && r.right() <= px(width)), "{cards:?}");
                    let position = cards[1].center();
                    window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left, position, click_count: 1, ..Default::default()
                    }), cx);
                    window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left, position, click_count: 1, ..Default::default()
                    }), cx);
                    editor.as_ref().unwrap().update(cx, |view, cx| {
                        view.fonts.reveal();
                        view.font.update(cx, |field, cx| field.set_value("In progress", window, cx));
                        view.fonts.toggle(cx);
                        assert!(!view.visible_inputs().any(|input| *input == view.font));
                        view.fonts.reveal();
                        assert_eq!(view.font.read(cx).value().as_ref(), "In progress");
                        cx.notify();
                    });
                    window.refresh();
                    window.draw(cx).clear(cx);
                    editor.as_ref().unwrap().update(cx, |view, cx| {
                        let names = view.font_names.get().unwrap();
                        assert_eq!(names[1..].iter().map(|item| item.value.clone()).collect::<Vec<_>>(),
                            cx.text_system().all_font_names());
                        for target in [FontTarget::Ui, FontTarget::Code, FontTarget::Emoji] {
                            assert_eq!(target.choice(&names[0].value).0, target.default_name());
                        }

                        let mut copies = view.settings.clone();
                        copies.import("oneiron-wallpaper 1 A\nsky 12 300 23".into());
                        copies.import("oneiron-wallpaper 1 B\nsky 21 300 42".into());
                        view.adopt(&copies, window, cx);
                        let requested = std::mem::take(&mut view.pending_previews);
                        assert_eq!(requested, copies.imports);
                        copies.imports.remove(0);
                        copies.source = WallpaperSource::Print(PRINTS.len());
                        view.adopt(&copies, window, cx);
                        assert!(view.pending_previews.is_empty());
                        let frame = || Ok(vec![64; WallpaperGallery::FRAME_BYTES]);
                        view.show_gallery(Some(&requested[0]), frame(), cx);
                        assert!(view.previews.last().unwrap().is_none());
                        view.show_gallery(Some(&requested[1]), frame(), cx);
                        assert!(view.previews.last().unwrap().is_some());
                    });
                }).unwrap();
                assert_eq!(*selected.borrow(), [WallpaperSettings { source: WallpaperSource::Landscape(Landscape::Trail), dawn_seed: 42, ..Default::default() }], "width {width}");
            }
            cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
        });
    }

    #[test]
    fn each_thumbnail_selects_its_source_with_the_existing_dawn_seed() {
        let current = WallpaperSettings { dawn_seed: 42, ..Default::default() };
        for (index, (choice, label)) in cards(&current).enumerate() {
            let settings = choice.settings(&current, "/local/test.svg");
            assert!(Choice::current(&settings) == choice);
            assert_eq!(settings.dawn_seed, 42);
            assert!(settings.validate().is_ok());
            match settings.source {
                WallpaperSource::DawnProcedural => assert_eq!(label, "黎明海面"),
                WallpaperSource::Landscape(scene) => assert_eq!(scene, Landscape::ALL[index - 1]),
                WallpaperSource::Svg(path) => assert_eq!(path.to_str(), Some("/local/test.svg")),
                WallpaperSource::Print(i) => assert_eq!(label, Print::title(PRINTS[i].1).unwrap()),
            }
        }
    }
}
