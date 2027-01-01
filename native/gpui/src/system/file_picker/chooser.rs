use super::{Picker, PickerOutcome, panel};
use crate::theme::NativePalette;
use gpui::{AnyElement, App, Bounds, Context, MouseButton, Render, ResizeEdge, Window, WindowBounds,
    WindowBackgroundAppearance, WindowOptions, div, prelude::*, px, rgb, rgba, size};

fn background(palette: NativePalette) -> (WindowBackgroundAppearance, gpui::Rgba) {
    let panel = palette.colors().panel;
    match palette {
        NativePalette::Contrast => (WindowBackgroundAppearance::Opaque, rgb(panel)),
        NativePalette::DivisionDark => (WindowBackgroundAppearance::Blurred, rgba(panel << 8 | 0xb8)),
    }
}

struct Chooser {
    picker: Picker,
    project: Option<String>,
    palette: NativePalette,
}

pub(crate) fn window_palette(window: &Window, cx: &App) -> Option<NativePalette> {
    let view = window.root::<gpui_base::Root>()??.read(cx).view().clone().downcast::<Chooser>().ok()?;
    Some(view.read(cx).palette)
}

pub(crate) fn present(picker: Picker, project: Option<&str>, palette: NativePalette,
    window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let (id, _) = picker.borrow().pending()?;
    let parent = window.window_handle();
    window.use_keyed_state(("chooser-request", id), cx, |window, cx| {
        let display = window.display(cx);
        let display_id = display.as_ref().map(|d| d.id());
        let mut extent = size(px(1440.), px(960.));
        if let Some(display) = display {
            let available = display.visible_bounds().size;
            extent.width = extent.width.min(available.width * 0.92);
            extent.height = extent.height.min(available.height * 0.90);
        }
        let options = WindowOptions {
            window_background: background(palette).0,
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(display_id, extent, cx))),
            display_id, window_min_size: Some(size(px(540.), px(380.))), is_resizable: true,
            app_id: Some("dev.oneiron.OneironFiles".into()), ..Default::default()
        };
        if picker.borrow().child.is_some() { return; }
        let state = picker.clone();
        let project = project.map(str::to_owned);
        let opened = cx.open_window(options, move |window, cx| {
            // The owner can close or retire this request before GPUI builds the window.
            if state.borrow().pending().map(|p| p.0) != Some(id) || state.borrow().child.is_some() {
                window.defer(cx, |window, _| window.remove_window());
                let empty = cx.new(|_| gpui::Empty);
                return cx.new(|cx| gpui_base::Root::new(empty, window, cx));
            }
            window.set_window_title("OneironFiles");
            state.borrow_mut().child = Some(window.window_handle());
            let closing = state.clone();
            window.on_window_should_close(cx, move |_, _| {
                closing.borrow_mut().resolve(id, PickerOutcome::Cancelled);
                true
            });
            let view = cx.new(|cx| {
                cx.on_release(move |_: &mut Chooser, cx| {
                    let _ = parent.update(cx, |_, window, _| { window.activate_window(); window.refresh(); });
                }).detach();
                Chooser { picker: state, project, palette }
            });
            cx.new(|cx| gpui_base::Root::new(view, window, cx))
        });
        let owner = picker.clone();
        let opening = cx.spawn(async move |_, cx| {
            if let Err(error) = opened.await {
                owner.borrow_mut().resolve(id, PickerOutcome::Unknown(crate::tr_format!("打开文件管理器失败：{error}", "Cannot open file manager: {error}")));
                cx.update(|cx| { let _ = parent.update(cx, |_, window, _| window.refresh()); });
            }
        });
        picker.borrow_mut().reads.push(opening);
    });
    // Keep the original request modal in the workspace. A click raises its own window.
    Some(div().id("chooser-owner").absolute().inset_0().occlude()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            if let Some(child) = picker.borrow().child {
                let _ = child.update(cx, |_, w, _| w.activate_window());
            }
            cx.stop_propagation();
        }).on_scroll(|_, w, cx| { w.prevent_default(); cx.stop_propagation(); }).into_any_element())
}

impl Render for Chooser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.palette.colors();
        let a = self.picker.borrow().appearance();
        let accent = rgb(self.palette.selection_ink());
        let optical = [
            [a.frost, a.reflection, a.refraction, a.dispersion].map(|v| v as f32 / 100.),
            [a.bevel as f32 / 100., a.pointer_light as f32 / 100., a.corner_light as f32 / 100., a.light_radius as f32],
            [accent.r, accent.g, accent.b, 1.],
        ];
        let mut tint = background(self.palette).1;
        if self.palette != NativePalette::Contrast { tint.a = a.opacity as f32 / 100.; }
        let popup = gpui_base::DialogPopup::new().relative().flex().flex_col().overflow_hidden()
            .w(window.viewport_size().width).bg(tint).text_color(rgb(colors.text)).text_size(px(17.));
        let body = panel::overlay(self.picker.clone(), self.project.as_deref(), popup, self.palette, window, cx);
        div().relative().size_full()
            .when(self.palette != NativePalette::Contrast, |root| root.child(gpui::canvas(|_, _, _| (), move |_, _, window, _| {
                window.set_picker_optics(optical);
                // The dialog occludes its parent. Follow motion inside a single hitbox too.
                window.on_mouse_event(|_: &gpui::MouseMoveEvent, phase, window, _| {
                    if phase.capture() { window.refresh(); }
                });
            }).absolute().inset_0()))
            .children(body)
            .child(crate::p4_models::panel_style::notifications::mount(self.palette, 0., window, cx))
    }
}

#[test]
fn chooser_blurs_only_the_translucent_palette() {
    let (mode, tint) = background(NativePalette::DivisionDark);
    assert_eq!(mode, WindowBackgroundAppearance::Blurred);
    assert!(tint.a > 0. && tint.a < 1.);
    let (mode, tint) = background(NativePalette::Contrast);
    assert_eq!(mode, WindowBackgroundAppearance::Opaque);
    assert_eq!(tint.a, 1.);
}

pub(super) fn handles() -> impl Iterator<Item = gpui::Div> {
    use gpui::CursorStyle::{ResizeLeftRight, ResizeUpDown};
    use ResizeEdge::*;
    [Left, Right, Top, Bottom].into_iter().map(|edge| {
        let strip = div().absolute().occlude();
        let strip = match edge {
            Left => strip.left_0().top_0().h_full().w(px(7.)).cursor(ResizeLeftRight),
            Right => strip.right_0().top_0().h_full().w(px(7.)).cursor(ResizeLeftRight),
            Top => strip.left_0().top_0().w_full().h(px(7.)).cursor(ResizeUpDown),
            _ => strip.left_0().bottom_0().w_full().h(px(7.)).cursor(ResizeUpDown),
        };
        strip.on_mouse_down(MouseButton::Left, move |_, w, cx| {
            w.start_window_resize(edge);
            cx.stop_propagation();
        })
    })
}
