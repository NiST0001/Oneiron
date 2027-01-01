//! OneironFiles settings and the shared pointer owner for sliders and splitters.
use super::{PlaceEdit, browser::Browser, management::Rows, panel::popup_button, places::Appearance};
use crate::controls::{primary_activation, slider::{self, Edit, Rail, SliderInput}};
use gpui::{Bounds, Context, Div, Pixels, Window, div, prelude::*, px, rgb};
use oneiron_ui::ValueRange;

struct Field {
    label: &'static str,
    unit: &'static str,
    range: ValueRange,
    value: fn(&mut Appearance) -> &mut u16,
}

macro_rules! field {
    ($key:ident, $name:literal, $min:literal, $max:literal, $unit:literal) => {
        Field { label: $name, unit: $unit, range: ValueRange { min: $min, max: $max, step: 1. }, value: |a| &mut a.$key }
    };
}

const FIELDS: &[Field] = &[
    field!(pointer_light, "指针灯亮度", 0., 300., "%"),
    field!(corner_light, "角灯亮度", 0., 300., "%"),
    field!(light_radius, "照明范围", 32., 360., " px"),
    field!(opacity, "背景不透明度", 0., 100., "%"),
    field!(frost, "毛玻璃模糊", 0., 200., "%"),
    field!(reflection, "反射强度", 0., 200., "%"),
    field!(refraction, "折射强度", 0., 200., "%"),
    field!(dispersion, "色散强度", 0., 150., "%"),
    field!(bevel, "倒角宽度", 10., 200., "%"),
    field!(sidebar, "侧栏宽度", 160., 400., " px"),
    field!(column, "默认栏宽", 140., 720., " px"),
    field!(preview, "预览栏宽度", 140., 720., " px"),
    field!(grid, "网格尺寸", 104., 280., " px"),
];

impl Field {
    fn get(&self, mut a: Appearance) -> f32 { *(self.value)(&mut a) as f32 }
}

#[derive(Default)]
pub(super) struct Settings {
    rails: Vec<Rail>,
    drag: Option<(usize, Bounds<Pixels>)>,
}

impl Browser {
    pub(super) fn appearance(&self) -> Appearance { self.picker.borrow().appearance() }

    pub(super) fn save_appearance(&mut self, value: Appearance) {
        let mut picker = self.picker.borrow_mut();
        picker.appearance_preview = None;
        let reset = picker.places.appearance.column != value.column;
        self.issue = picker.change_places(PlaceEdit::Appearance(value)).err();
        if reset && self.issue.is_none() { self.views.widths.clear(); }
    }

    pub(super) fn settings_open(&self) -> bool {
        self.manager.sheet.as_ref().is_some_and(|s| s.rows == Some(Rows::Settings))
    }

    pub(super) fn capture_adjustments(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        gpui::canvas(|_, _, _| (), move |_, _, window, _| {
            slider::capture_with_window(window, |_| Some(gpui::MouseButton::Left), move |input, _, window, cx| {
                let Some(view) = owner.upgrade() else { return false };
                if view.read(cx).settings.drag.is_none() && view.read(cx).views.resize.is_none() { return false; }
                view.update(cx, |this, cx| {
                    if !this.resize_column(input, window) { this.slide(input); }
                    cx.notify();
                });
                true
            });
        }).absolute().inset_0()
    }

    fn slide(&mut self, input: SliderInput) {
        let Some((i, bounds)) = self.settings.drag else { return };
        if !matches!(input, SliderInput::Preview(_)) { self.settings.drag = None; }
        let field = &FIELDS[i];
        if let SliderInput::Preview(x) | SliderInput::Release(x) = input
            && self.settings_open() && let Some(value) = slider::drag_value(field.range, bounds, x) {
            let mut a = self.appearance();
            *(field.value)(&mut a) = value as u16;
            if matches!(input, SliderInput::Release(_)) { self.save_appearance(a); }
            else { self.picker.borrow_mut().appearance_preview = Some(a); }
        } else { self.picker.borrow_mut().appearance_preview = None; }
    }

    pub(super) fn cancel_adjustment(&mut self, window: &Window) -> bool {
        if self.resize_column(SliderInput::Cancel, window) { return true; }
        if self.settings.drag.is_none() { return false; }
        self.slide(SliderInput::Cancel);
        true
    }

    pub(super) fn prepare_settings(&mut self, cx: &mut Context<Self>) {
        if self.settings.rails.is_empty() {
            let a = self.appearance();
            self.settings.rails = FIELDS.iter().map(|f| Rail::new(f.range, f.get(a), cx)).collect();
        }
    }

    pub(super) fn settings_body(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let a = self.appearance();
        let p = self.palette;
        let mut body = div().flex().flex_col().w_full().max_w(px(740.)).gap_2();
        for (i, field) in FIELDS.iter().enumerate() {
            let section = match i { 0 => Some("灯光"), 3 => Some("玻璃"), 9 => Some("布局"), _ => None };
            if let Some(title) = section {
                body = body.child(div().flex_none().pt_2().text_size(px(19.)).text_color(rgb(p.selection_ink())).child(crate::i18n::tr(title)));
            }
            let label = crate::i18n::tr(field.label);
            let value = field.get(a);
            let bar = self.settings.rails[i].render(label, value, p, true, true,
                move |this: &Browser| this.settings_open().then(|| FIELDS[i].get(this.appearance())),
                move |this, edit, cx| {
                    match edit {
                        Edit::Begin(bounds, x) => {
                            this.settings.drag = Some((i, bounds));
                            this.slide(SliderInput::Preview(x));
                        }
                        _ => {
                            let mut a = this.appearance();
                            *(FIELDS[i].value)(&mut a) = match edit {
                                Edit::Set(value) => value as u16,
                                _ => FIELDS[i].get(Appearance::default()) as u16,
                            };
                            this.save_appearance(a);
                        }
                    }
                    cx.notify();
                }, window, cx);
            body = body.child(div().flex_none().w_full().flex().items_center().gap_3().text_size(px(16.))
                .child(div().w(px(156.)).max_w(gpui::relative(0.42)).child(label))
                .child(div().flex_1().min_w_0().child(bar))
                .child(div().flex_none().w(px(68.)).text_right().child(format!("{value:.0}{}", field.unit))));
        }
        body.child(popup_button("files-defaults", crate::i18n::tr("恢复默认"), true, p, window, cx)
            .on_click(cx.listener(|this, e, _, cx| {
                if primary_activation(e) {
                    this.save_appearance(Default::default());
                    if this.issue.is_none() { this.views.widths.clear(); }
                    cx.notify();
                }
            })))
    }
}
