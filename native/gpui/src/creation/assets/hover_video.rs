//! Hold still for the existing loop; move across the card to scrub the full original.
use super::*;
use crate::background_video::CompositeInput;
use gpui::{Bounds, HitboxBehavior, ObjectFit, RenderImage, StyledImage};
use std::{collections::VecDeque, sync::Arc, time::Duration};

type Picture = Arc<RenderImage>;

#[derive(Default)]
pub(in crate::creation) struct Preview {
    busy: bool,
    frames: VecDeque<(String, i64, Option<Picture>)>,
}

fn position(x: f32, width: f32, duration: f64, fps: f64) -> i64 {
    let last = (duration * fps).round().max(1.) as i64 - 1;
    (f64::from((x / width).clamp(0., 1.)) * last as f64).round() as i64
}

fn decode(path: PathBuf, decoder: Option<String>, seconds: f64, width: u32, height: u32) -> Option<Picture> {
    let ffmpeg = video::helper("ffmpeg").ok()?;
    // Input seeking keeps the keyframe preroll. Trim it before resizing the one requested frame.
    let input = CompositeInput {
        sources: vec![path], decoders: vec![decoder], seeks: vec![Some(seconds)], gpu_graph: None,
        graph: format!("[0:V:0]trim=start={seconds:.6},scale={width}:{height},format=bgra"),
    };
    let result = input.command(&ffmpeg, "", 1)
        .args(["-an", "-frames:v", "1", "-threads", "1", "-f", "rawvideo", "pipe:1"])
        .output().ok()?;
    let pixels = image::RgbaImage::from_raw(width, height, result.stdout)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

impl CreationPanel {
    pub(super) fn video_hover(&self, asset: &Value, slot: Bounds<Pixels>, width: f32, height: f32,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let visible = slot.intersect(&window.content_mask().bounds);
        let mouse = window.mouse_position();
        let duration = asset["duration"].as_f64().unwrap_or_default();
        if asset["kind"] != "video" || !visible.contains(&mouse) || !self.ready() || duration <= 0.
            || width <= 0. || height <= 0. || !window.is_visible() || !window.is_window_active()
            || !window.is_window_hovered() || window.last_input_was_keyboard() || window.last_input_was_touch()
            || cx.has_active_drag() || cx.reduce_motion() || self.palette == NativePalette::Contrast {
            return self.library_thumb(asset, slot, width, height, window, cx);
        }
        let project = &self.data["project"];
        let owner = format!("asset-scrub-{}-{}-{}-{}", self.wire.scope().epoch, project["id"], project["revision"], asset["id"]);
        let now = cx.background_executor().now();
        let visit = window.use_keyed_state(owner.clone(), cx, |_, _| (mouse.x, now, Cell::new(false)));
        let (start, entered, scrubbing) = visit.read(cx);
        if (mouse.x - *start).abs() >= px(3.) { scrubbing.set(true); }
        let redraw = cx.listener(|_, _: &gpui::MouseMoveEvent, _, cx| cx.notify());
        if !scrubbing.get() || now.saturating_duration_since(*entered) < Duration::from_millis(180) {
            return self.library_thumb(asset, slot, width, height, window, cx).on_mouse_move(redraw);
        }
        let fps = asset["fps"].as_f64().filter(|v| *v > 0.).unwrap_or(30.);
        let x = (mouse.x - slot.center().x).as_f32() + width * 0.5;
        let frame = position(x, width, duration, fps);
        let preview = &self.asset_grid.hover_video;
        let cached = preview.frames.iter().find(|(key, at, _)| key == &owner && *at == frame);
        if cached.is_none() && !preview.busy && let Some(path) = self.original_path(asset) {
            let hit = window.insert_hitbox(visible, HitboxBehavior::Normal);
            let visit = visit.downgrade();
            let key = owner.clone();
            let decoder = asset["videoDecoder"].as_str().map(str::to_owned);
            let w = asset["width"].as_f64().unwrap_or(320.);
            let h = asset["height"].as_f64().unwrap_or(180.);
            let scale = (384. / w.max(h)).min(1.);
            let (w, h) = ((w * scale).round().max(1.) as u32, (h * scale).round().max(1.) as u32);
            cx.defer_in(window, move |this, window, cx| {
                let preview = &mut this.asset_grid.hover_video;
                if preview.busy || !hit.is_hovered(window) || visit.upgrade().is_none() { return; }
                // Only the next paint chooses a successor; intermediate mouse positions never queue.
                preview.busy = true;
                cx.spawn(async move |this, cx| {
                    let image = cx.background_executor().spawn(async move {
                        decode(path, decoder, (frame as f64 - 0.5).max(0.) / fps, w, h)
                    }).await;
                    let _ = this.update(cx, |this, cx| {
                        let preview = &mut this.asset_grid.hover_video;
                        preview.busy = false;
                        preview.frames.push_front((key, frame, image));
                        preview.frames.truncate(24);
                        cx.notify();
                    });
                }).detach();
            });
        }
        let picture = cached.or_else(|| preview.frames.iter().filter(|(key, _, image)| key == &owner && image.is_some())
            .min_by_key(|(_, at, _)| at.abs_diff(frame)));
        let thumb = if let Some((_, at, Some(image))) = picture {
            let image = window.use_keyed_state(format!("{owner}-frame-{at}"), cx, |window, cx: &mut Context<Picture>| {
                cx.on_release_in(window, |image, window, _| { let _ = window.drop_image(image.clone()); }).detach();
                image.clone()
            });
            self.thumb("", width, height).child(gpui::img(image.read(cx).clone()).size_full().object_fit(ObjectFit::Contain))
        } else { self.library_thumb(asset, slot, width, height, window, cx) };
        thumb.on_mouse_move(redraw)
    }
}

#[cfg(test)]
#[test]
fn scrub_maps_the_padded_edges_to_real_frames() {
    assert_eq!(position(-8., 100., 4., 25.), 0);
    assert_eq!(position(50., 100., 4., 25.), 50);
    assert_eq!(position(107., 100., 4., 25.), 99);
    assert_eq!(position(100., 100., 0.01, 30.), 0);
}
