//! CPU snapshots for pixel assertions and the legacy conversion benchmark only.
use super::{Arc, FrameViews, Playback, VideoFrame, frame_views};
use gpui::RenderImage;
use oneiron_native_dev::private_preview::MediaPreview;

pub(super) type Pictures = Arc<[Arc<RenderImage>]>;

impl Playback {
    pub(in crate::creation::video) fn view(&self, angle: usize) -> Option<Arc<RenderImage>> {
        self.image.as_ref()?.get(angle).cloned()
    }
}

pub(super) fn adapt_views(views: FrameViews) -> Pictures {
    let FrameViews { frame, view_height, count } = views;
    let width = frame.width;
    let picture = |rgba| {
        let pixels = MediaPreview { width, height: view_height, rgba }.into_bgra().expect("validated frame region");
        Arc::new(RenderImage::new([image::Frame::new(pixels)]))
    };
    if view_height == frame.height {
        let rgba = match Arc::try_unwrap(frame) {
            Ok(mut frame) => std::mem::take(&mut frame.rgba),
            Err(frame) => frame.rgba.clone(),
        };
        return Arc::new([picture(rgba)]);
    }
    let bytes = width as usize * view_height as usize * 4;
    (0..count as usize).map(|i| picture(frame.rgba[i * bytes..(i + 1) * bytes].to_vec())).collect()
}

pub(super) fn render_frame(frame: VideoFrame, view_height: Option<u32>) -> Result<Pictures, String> {
    frame_views(frame, view_height).map(adapt_views)
}
