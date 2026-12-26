//! Fixed ruler. Use the lane grid's post-scroll origin for both ticks and the playhead.
use super::*;
use gpui::{canvas, fill, size};
use std::rc::Rc;

const OVERVIEW: f32 = 14.;

// The overview always spans the entire edit, even when the ruler shows just a few frames.
fn overview_frame(x: Pixels, width: Pixels, length: i64) -> i64 {
    ((x / width).clamp(0., 1.) as f64 * length as f64).round().min((length - 1) as f64) as i64
}

impl CreationPanel {
    pub(super) fn video_ruler(&self, seq: &Value, length: i64, scale: f64, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let pps = self.video.pixels_per_second();
        let clock = Clock::new(seq);
        let range = self.marked_interval(length);
        let contrast = self.palette == NativePalette::Contrast;
        let markers: Rc<Vec<_>> = Rc::new(rows(&seq["markers"]).iter().map(|m| {
            let color = if contrast { crate::theme::WHITE } else {
                crate::theme::label_rgb(label(&m["color"])).unwrap_or(self.palette.colors().accent)
            };
            (frame(&m["at"]), color, id(m).to_owned(), label(&m["name"]).to_owned())
        }).collect());
        let length = length.max(markers.iter().map(|m| m.0 + 1).max().unwrap_or(1));
        let clips: Rc<Vec<_>> = Rc::new(rows(&seq["tracks"]).iter().flat_map(|lane| {
            blocks(lane).map(move |clip| (start(clip), end(clip), audio(lane)))
        }).collect());
        RowBand::new(1, RULER, 0., move |visible, grid, window, cx| {
            if visible.is_empty() { return vec![]; }
            let slot = grid.bounds(0);
            let shown = slot.intersect(&window.content_mask().bounds);
            owner.update(cx, |view, cx| {
                let origin = view.video.timeline_origin();
                let shift = origin - slot.left();
                let x = |at| shift + px(x_at(at, scale));
                let ink = view.palette.colors();
                let mut bar = div().relative().size_full().cursor(gpui::CursorStyle::Crosshair);
                if let Some(span) = range {
                    let a = x(span.first).max(px(0.));
                    let b = x(span.last + 1).min(slot.size.width);
                    if b > a {
                        bar = bar.child(div().absolute().left(a).top(px(OVERVIEW)).w((b - a).max(px(2.))).h(px(3.)).bg(rgb(ink.accent)));
                    }
                }
                let frames = pps > 96. || scale >= 6.;
                let unit = if frames { scale } else { pps };
                let spacing = if frames { 116. } else { 90. };
                let major = (spacing / unit).ceil().max(1.) as i64;
                let step = if unit >= 6. { 1 } else { major };
                let first = ((shown.left() - origin).as_f32() as f64 / unit) as i64 / major * major;
                let end = ((shown.right() - origin).as_f32() as f64 / unit).ceil() as i64;
                for n in (first..end).step_by(step as usize) {
                    let tick = div().absolute().left(shift + px(x_at(n, unit))).bottom_0();
                    let color = rgb(ink.muted);
                    bar = bar.child(if n % major == 0 {
                        let text = if frames { clock.non_drop(n) } else { format!("{}:{:02}", n / 60, n % 60) };
                        tick.border_l_1().border_color(color).pl_1().text_size(type_px(13.)).line_height(px(20.))
                            .text_color(color).whitespace_nowrap().child(style::CodeText(div().child(text)))
                    } else { tick.w(px(1.)).h(px(7.)).bg(color) });
                }
                let at = x(view.video.cursor);
                if at >= px(0.) && at < slot.size.width {
                    let cap = div().absolute().left(at - px(5.)).bottom_0().w(px(12.)).flex().flex_col().items_center()
                        .children([12., 8., 4.].map(|w| div().w(px(w)).h(px(3.)).bg(rgb(ink.accent))));
                    bar = bar.child(cap);
                }
                for (i, (frame, color, key, name)) in markers.iter().enumerate() {
                    let left = x(*frame);
                    if left < px(0.) || left >= slot.size.width { continue; }
                    let key = key.clone();
                    let hint = format!("{} · {name}", clock.non_drop(*frame));
                    let flag = div().id(("video-marker", i)).absolute().left(left - px(5.)).top(px(OVERVIEW + 2.))
                        .w(px(11.)).h(px(13.)).cursor_pointer().flex().flex_col().items_center()
                        .children([11., 9., 5., 1.].map(|w| div().w(px(w)).h(px(3.)).bg(rgb(*color))))
                        .tooltip(move |_, cx| cx.new(|_| crate::controls::StatusHint(hint.clone().into(), contrast)).into())
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            if this.transport_ready() { this.goto_marker(&key); cx.notify(); }
                        }));
                    bar = bar.child(flag);
                }
                let cursor = view.video.cursor;
                let (markers, clips) = (markers.clone(), clips.clone());
                let overview = div().absolute().top_0().w_full().h(px(OVERVIEW)).overflow_hidden().cursor_pointer()
                    .child(canvas(|_, _, _| (), move |bounds, _, window, _| {
                        let ratio = bounds.size.width.as_f32() as f64 / length as f64;
                        let x = |frame| px(x_at(frame, ratio));
                        let mut strip = |left, top, width, height, color| {
                            let rect = Bounds::new(bounds.origin + point(left, px(top)), size(width, px(height)));
                            window.paint_quad(fill(rect, color));
                        };
                        strip(px(0.), 0., bounds.size.width, OVERVIEW, rgb(ink.muted).opacity(0.18));
                        for &(first, end, sound) in clips.iter() {
                            strip(x(first), if sound { 8. } else { 2. }, (x(end - first) - px(1.)).max(px(1.)), 4., rgb(ink.text).opacity(0.56));
                        }
                        let factor = (ratio / scale) as f32;
                        strip(-shift * factor, 0., (slot.size.width * factor).max(px(2.)), OVERVIEW, rgb(ink.accent).opacity(0.35));
                        for (at, color, ..) in markers.iter() {
                            strip(x(*at), 0., px(2.), OVERVIEW, rgb(*color).opacity(1.));
                        }
                        strip(x(cursor), 0., px(2.), OVERVIEW, rgb(ink.accent).opacity(1.));
                    }).size_full())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        if !this.transport_ready() { return; }
                        let frame = overview_frame(event.position.x - slot.left(), slot.size.width, length);
                        this.timeline_seek(frame);
                        cx.notify();
                    }));
                vec![view.time_grab(bar.child(overview), "", Target::Seek, cx).into_any_element()]
            }).unwrap_or_default()
        })
    }
}

#[test]
fn overview_maps_the_right_edge_to_the_last_frame() {
    assert_eq!(overview_frame(px(0.), px(100.), 200), 0);
    assert_eq!(overview_frame(px(50.), px(100.), 200), 100);
    assert_eq!(overview_frame(px(100.), px(100.), 200), 199);
}
