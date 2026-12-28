//! Second display shares the program's frame, never its transport or audio output.
use super::*;
use gpui::{FocusHandle, KeyDownEvent, Render, WindowBounds, WindowOptions};

pub(in crate::creation::video) struct Output {
    focus: FocusHandle,
    image: Option<ProgramPicture>,
}

impl Render for Output {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let screen = div().relative().size_full().bg(rgb(0));
        let screen = if let Some(image) = &self.image { image.draw(screen) } else { screen };
        screen.track_focus(&self.focus)
            .on_key_down(|event:&KeyDownEvent, window, _| {
                if event.keystroke.key=="escape" {window.remove_window();}
            })
    }
}

impl CreationPanel {
    pub(super) fn open_output(&self, window:&mut Window, cx:&mut Context<Self>) -> style::Projected<Button> {
        let current=window.display(cx).map(|d|d.id());
        let other=cx.displays().into_iter().find(|d|Some(d.id())!=current);
        let bounds=other.as_ref().map(|d|WindowBounds::Fullscreen(d.bounds()))
            .unwrap_or_else(||WindowBounds::Windowed(Bounds::centered(current,size(px(880.),px(495.)),cx)));
        let display_id=other.map(|d|d.id()).or(current);
        let parent=window.window_handle();
        self.action("program-output",&crate::tr_format!("独立监看","Pop out"),window,cx,move|this,cx|{
            if let Some(view)=this.video.output.as_ref().and_then(|e|e.upgrade()){
                if let Some(handle)=this.video.output_window {
                    let _=handle.update(cx,|_,w,_|w.activate_window());
                }
                drop(view);
                return;
            }
            let options=WindowOptions{display_id,window_bounds:Some(bounds),app_id:Some("dev.oneiron.native".into()),..Default::default()};
            // Share the pending view with repeated clicks and incoming frames.
            let focus = cx.focus_handle();
            let view = cx.new(|_| Output { focus: focus.clone(), image: None });
            this.video.output = Some(view.downgrade());
            this.video.output_window = None;
            let owner = cx.weak_entity();
            let opening = cx.open_window(options, move |w, cx| {
                w.set_window_title("Oneiron · Program");
                w.focus(&focus, cx);
                let _ = owner.update(cx, |this, cx| {
                    this.video.output_window = Some(w.window_handle());
                    cx.notify();
                });
                cx.new(|cx| gpui_base::Root::new(view, w, cx))
            });
            cx.spawn(async move |_, cx| {
                if opening.await.is_ok() {
                    let _ = parent.update(cx, |_, w, _| w.activate_window());
                }
            }).detach();
        })
    }
}

impl VideoState {
    pub(in crate::creation) fn publish_program(&self, image: Option<ProgramPicture>, cx: &mut App) {
        let Some(output) = self.output.as_ref().and_then(|view| view.upgrade()) else { return; };
        if output.read(cx).image == image { return; }
        output.update(cx, |view, cx| {
            view.image = image;
            cx.notify();
        });
    }
}
