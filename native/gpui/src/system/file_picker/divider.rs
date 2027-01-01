use super::{browser::Browser, places::Appearance};
use crate::{controls::{content_glass::{self, SurfaceLevel}, slider::SliderInput}, p4_models::panel_style as style, theme::NativePalette};
use gpui::{Context, MouseButton, Pixels, Window, div, prelude::*, px, rgb};
use std::path::PathBuf;

pub(super) struct Resize {
    path: Option<PathBuf>,
    start: Pixels,
    width: f32,
    previous: Option<f32>,
}

impl Browser {
    pub(super) fn sidebar_width(&self, window: &Window) -> f32 {
        (self.picker.borrow().appearance().sidebar as f32).min(window.viewport_size().width.as_f32() * 0.4)
    }

    pub(super) fn divider(&self, index: Option<usize>, width: f32, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = gpui::ElementId::from(("files-divider", index.map_or(0, |i| i + 1)));
        let path = index.map(|i| self.column_path(i).to_owned());
        let active = self.views.resize.as_ref().is_some_and(|r| r.path == path);
        let strip = div().id(id.clone()).h_full().w(px(14.)).flex_none().flex().justify_center().items_center()
            .cursor(gpui::CursorStyle::ResizeLeftRight);
        let (strip, hover) = style::feedback(strip, id, 0, true, self.palette, window, cx);
        let gain = if active { 1. } else { hover };
        let glass = self.palette != NativePalette::Contrast;
        strip.child(div().relative().h_full().w(px(4. + gain * 2.))
            .when(glass, |d| d.child(content_glass::surface(SurfaceLevel::PopupRaised, 3.)))
            .when(!glass, |d| d.bg(rgb(self.palette.colors().text))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let previous = path.as_ref().and_then(|p| this.views.widths.get(p).copied());
                if e.click_count == 2 {
                    if let Some(path) = &path { this.views.widths.remove(path); }
                    else { this.save_appearance(Appearance { sidebar: Appearance::default().sidebar, ..this.appearance() }); }
                } else {
                    this.views.resize = Some(Resize { path: path.clone(), start: e.position.x, width, previous });
                }
                cx.notify();
            }))
    }

    pub(super) fn resize_column(&mut self, input: SliderInput, window: &Window) -> bool {
        let Some(drag) = self.views.resize.take() else { return false; };
        let width = match input {
            SliderInput::Preview(x) | SliderInput::Release(x) => Some(drag.width + (x - drag.start).as_f32()),
            SliderInput::Cancel => None,
        };
        if let Some(path) = &drag.path {
            if let Some(w) = width.map(|v| v.clamp(140., 720.)).or(drag.previous) {
                self.views.widths.insert(path.clone(), w);
            } else { self.views.widths.remove(path); }
        } else if let Some(w) = width {
            let max = (window.viewport_size().width.as_f32() * 0.4).clamp(160., 400.);
            let value = Appearance { sidebar: w.clamp(160., max).round() as u16, ..self.appearance() };
            if matches!(input, SliderInput::Release(_)) { self.save_appearance(value); }
            else { self.picker.borrow_mut().appearance_preview = Some(value); }
        } else { self.picker.borrow_mut().appearance_preview = None; }
        if matches!(input, SliderInput::Preview(_)) { self.views.resize = Some(drag); }
        true
    }
}
