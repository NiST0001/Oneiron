//! Inline HSV field and hue rail. HEX stays the single value submitted to the UI store.
use super::*;
use crate::controls::slider::{SliderInput, capture_with_window};
use gpui::{Hsla, KeyDownEvent, MouseButton, MouseDownEvent, Point, Rgba, canvas, hsla,
    linear_color_stop, linear_gradient, relative};
use gpui_base::slider::{SliderIndicator, SliderState};

#[derive(Clone, Copy, Default)]
struct Hsv { h: f32, s: f32, v: f32 }

impl Hsv {
    fn load(&mut self, value: u32) {
        // Keep the chosen hue at grey, saturation at black, and the red endpoint at 360°.
        if self.packed() == value { return; }
        let c = rgb(value);
        self.v = c.r.max(c.g).max(c.b);
        if self.v > 0. { self.s = 1. - c.r.min(c.g).min(c.b) / self.v; }
        if self.v * self.s > 0. { self.h = Hsla::from(c).h; }
    }

    fn hue(self) -> Rgba { hsla(self.h % 1., 1., 0.5, 1.).to_rgb() }

    fn packed(self) -> u32 {
        let c = self.hue();
        [c.r, c.g, c.b].into_iter().fold(0, |rgb, channel| {
            (rgb << 8) | (255. * self.v * (1. - self.s * (1. - channel))).round() as u32
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Area { Field, Hue }

pub(super) struct Spectrum {
    color: Hsv,
    drag: Option<Area>,
    tracks: [Entity<SliderState>; 2],
    focus: [gpui::FocusHandle; 2],
}

impl Spectrum {
    pub(super) fn new(cx: &mut App) -> Self {
        Self { color: Hsv::default(), drag: None, tracks: std::array::from_fn(|_| cx.new(|_| SliderState::new())),
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)) }
    }
    pub(super) fn stop(&mut self) { self.drag = None; }
    pub(super) fn load(&mut self, value: u32) { self.color.load(value); }
}

impl WallpaperEditor {
    fn sample_color(&mut self, area: Area, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &mut self.colors.spectrum;
        let bounds = picker.tracks[area as usize].read(cx).bounds();
        let x = ((pos.x - bounds.left()) / bounds.size.width).clamp(0., 1.);
        match area {
            Area::Hue => picker.color.h = x,
            Area::Field => {
                picker.color.s = x;
                picker.color.v = ((bounds.bottom() - pos.y) / bounds.size.height).clamp(0., 1.);
            }
        }
        self.preview_spectrum(window, cx);
    }

    fn preview_spectrum(&self, window: &mut Window, cx: &mut Context<Self>) {
        let color = self.colors.spectrum.color.packed();
        if label_rgb(&self.colors.input.read(cx).value()) != Some(color) {
            self.colors.input.update(cx, |s, cx| s.set_value(format!("#{color:06X}"), window, cx));
        }
        cx.notify();
    }

    fn spectrum_area(&self, area: Area, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let picker = &self.colors.spectrum;
        let color = picker.color;
        let hue = area == Area::Hue;
        let p = self.palette;
        let focus = picker.focus[area as usize].clone();
        let enabled = self.active && self.colors.section.open();
        let gradient = |a, b| linear_gradient(90., linear_color_stop(a, 0.), linear_color_stop(b, 1.));
        let mut track = SliderIndicator::new(&picker.tracks[area as usize]).relative().w_full().flex_none()
            .h(px(if hue { 28. } else { 176. })).rounded(px(10.))
            .aria_label(if hue { tr("色相") } else { tr("饱和度与明度") });
        let (x, y, ink) = if hue {
            let stops = [0xff0000, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000];
            track = track.child(div().size_full().flex()
                .children(stops.windows(2).enumerate().map(|(i, pair)| div().flex_1().h_full()
                    .when(i == 0, |d| d.rounded_l(px(10.)))
                    .when(i == 5, |d| d.rounded_r(px(10.)))
                    .bg(gradient(rgb(pair[0]), rgb(pair[1]))))));
            (color.h, 0.5, color.hue())
        } else {
            track = track.bg(gradient(rgb(0xffffff), color.hue()))
                .child(div().size_full().rounded(px(10.)).bg(linear_gradient(180.,
                    linear_color_stop(rgb(0).opacity(0.), 0.), linear_color_stop(rgb(0), 1.))));
            (color.s, 1. - color.v, rgb(color.packed()))
        };
        let thumb = crate::controls::slider_thumb(p, x, ink).top(relative(y)).border_2().border_color(rgb(0xffffff));
        track = track.child(crate::controls::slider_thumb(p, x, rgb(0)).top(relative(y)).size(px(18.)).ml(px(-9.)).mt(px(-9.)))
            .child(thumb);
        if enabled {
            track = track.cursor(gpui::CursorStyle::Crosshair).track_focus(&focus)
                .focus_visible(move |s| s.border_1().border_color(rgb(p.colors().text)))
                .on_mouse_down(MouseButton::Left, cx.listener(move |view, e: &MouseDownEvent, window, cx| {
                    if !view.editing(window, cx) { return; }
                    window.focus(&focus, cx);
                    view.colors.spectrum.drag = Some(area);
                    view.sample_color(area, e.position, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }))
                .on_key_down(cx.listener(move |view, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.modifiers.modified() || !view.editing(window, cx) { return; }
                    let c = &mut view.colors.spectrum.color;
                    match e.keystroke.key.as_str() {
                        "left" | "right" => {
                            let delta = if e.keystroke.key == "left" { -1. } else { 1. };
                            if hue { c.h = (c.h + delta / 360.).clamp(0., 1.); }
                            else { c.s = (c.s + delta / 100.).clamp(0., 1.); }
                        }
                        "up" if !hue => c.v = (c.v + 0.01).min(1.),
                        "down" if !hue => c.v = (c.v - 0.01).max(0.),
                        "enter" => { view.apply_color(window, cx); cx.stop_propagation(); return; }
                        _ => return,
                    }
                    view.preview_spectrum(window, cx);
                    cx.stop_propagation();
                    window.prevent_default();
                }));
        }
        div().id(("spectrum", area as usize)).w_full().flex_none().child(track)
    }

    pub(super) fn spectrum(&self, cx: &mut Context<Self>) -> Div {
        let owner = cx.weak_entity();
        let capture = canvas(|_, _, _| (), move |_, _, window, _| {
            capture_with_window(window, |_| Some(MouseButton::Left), move |input, position, window, cx| {
                let Some(view) = owner.upgrade() else { return false; };
                let Some(area) = view.read(cx).colors.spectrum.drag else { return false; };
                view.update(cx, |view, cx| {
                    if !matches!(input, SliderInput::Preview(_)) { view.colors.spectrum.stop(); }
                    if input != SliderInput::Cancel && window.is_window_active() {
                        view.sample_color(area, position, window, cx);
                    } else { view.colors.spectrum.stop(); }
                });
                true
            });
        });
        div().relative().flex_none().flex().flex_col().w_full().gap_3().px_2()
            .child(self.spectrum_area(Area::Field, cx)).child(self.spectrum_area(Area::Hue, cx))
            .child(capture.absolute().inset_0().size_full())
    }
}

#[test]
fn spectrum_roundtrips_hex_and_remembers_hue_through_black() {
    let mut color = Hsv::default();
    for value in [0xff681f, 0xff0000, 0x0080ff, 0x123456, 0xffffff, 0x808080, 0xff00ff, 0] {
        color.load(value);
        assert_eq!(color.packed(), value);
    }
    color.v = 1.;
    assert_eq!(color.packed(), 0xff00ff);
}
