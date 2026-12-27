//! A single GPUI texture backs the program and every camera button.
use super::*;
use gpui::{Bounds, Corners, Pixels, RenderImage, canvas, point, px, size};

#[derive(Clone, Copy, Default)]
struct SurfaceGeometry { width: u32, height: u32, view_height: u32, views: u32, generation: u64 }

struct SurfaceInner {
    placeholder: Arc<RenderImage>,
    texture: gpui_wgpu::VideoTexture,
    geometry: Mutex<SurfaceGeometry>,
}

#[derive(Clone)]
pub(in crate::creation) struct VideoSurface(Arc<SurfaceInner>);

#[derive(Clone)]
pub(in crate::creation) struct VideoPicture {
    surface: VideoSurface,
    // Snapshot at publication: both pictures can point at the same mutable texture.
    generation: u64,
    angle: usize,
}

impl PartialEq for VideoPicture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.surface.0, &other.surface.0)
            && self.generation == other.generation && self.angle == other.angle
    }
}

impl VideoSurface {
    pub(super) fn new() -> Self {
        let placeholder = Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::new(1, 1))]));
        let texture = gpui_wgpu::VideoTexture::new(placeholder.id, 1, 1);
        Self(Arc::new(SurfaceInner { placeholder, texture, geometry: Mutex::new(SurfaceGeometry::default()) }))
    }

    pub(super) fn update(&self, views: &FrameViews) {
        let frame = &views.frame;
        let layout = frame.yuv.as_ref().map(|p| gpui_wgpu::video::Yuv420Layout {
            y_stride: p.y_stride, u_offset: p.u_offset, u_stride: p.u_stride,
            v_offset: p.v_offset, v_stride: p.v_stride, info: p.info,
        });
        if !self.0.texture.update(frame.width, frame.height, frame.clone(), layout) { return; }
        let mut geometry = self.0.geometry.lock().unwrap();
        *geometry = SurfaceGeometry {
            generation: geometry.generation.wrapping_add(1),
            width: frame.width, height: frame.height,
            view_height: views.view_height, views: views.count,
        };
    }
}

impl VideoPicture {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let geometry = *self.surface.0.geometry.lock().unwrap();
        if geometry.width == 0 || geometry.height == 0 || geometry.view_height == 0
            || self.angle as u32 >= geometry.views { return; }
        let view_width = geometry.width as f32;
        let view_height = geometry.view_height as f32;
        let area_width = bounds.size.width.as_f32();
        let area_height = bounds.size.height.as_f32();
        if area_width <= 0. || area_height <= 0. { return; }
        let scale = (area_width / view_width).min(area_height / view_height);
        let width = view_width * scale;
        let height = view_height * scale;
        let left = bounds.origin.x.as_f32() + (area_width - width) * 0.5;
        let top = bounds.origin.y.as_f32() + (area_height - height) * 0.5;
        let display = Bounds {
            origin: point(px(left), px(top)),
            size: size(px(width), px(height)),
        };
        let full_height = geometry.height as f32;
        let source_offset = self.angle as f32 * view_height * scale;
        let image = Bounds {
            origin: point(px(left), px(top - source_offset)),
            size: size(px(width), px(height * (full_height / view_height))),
        };
        let _ = window.paint_image(display, image, Corners::default(), self.surface.0.placeholder.clone(), 0, false);
    }

    pub(in crate::creation) fn element(&self) -> impl IntoElement + use<> {
        let picture = self.clone();
        canvas(|_, _, _| (), move |bounds, _, window, _| picture.paint(bounds, window))
            .absolute().inset_0().size_full()
    }
}

impl Playback {
    pub(in crate::creation) fn surface(&self, angle: usize) -> Option<VideoPicture> {
        let surface = self.surface.as_ref()?;
        let geometry = *surface.0.geometry.lock().unwrap();
        (angle < geometry.views as usize).then(|| VideoPicture {
            surface: surface.clone(), generation: geometry.generation, angle,
        })
    }

    pub(super) fn present(&mut self, views: FrameViews) {
        self.surface.get_or_insert_with(VideoSurface::new).update(&views);
        #[cfg(test)]
        if views.frame.yuv.is_none() { self.image = Some(adapt_views(views)); }
    }

    pub(super) fn clear_surface(&mut self) {
        #[cfg(test)]
        { self.image = None; }
        if let Some(surface) = self.surface.take() {
            *surface.0.geometry.lock().unwrap() = SurfaceGeometry::default();
        }
    }
}

#[cfg(test)]
#[test]
fn program_publication_tracks_surface_frame_angle_and_clear() {
    let mut playback = Playback::default();
    let frame = || frame_views(VideoFrame {
        source: 1, sequence: 0, pts_seconds: 0., width: 2, height: 4,
        rgba: vec![128; 2 * 4 * 4], yuv: None, recycle: None,
    }, Some(2)).unwrap();
    playback.present(frame());
    let first = playback.surface(0);
    assert!(first.is_some() && first == playback.surface(0));
    assert!(playback.surface(1).is_some() && first != playback.surface(1));
    playback.present(frame());
    assert!(first != playback.surface(0));
    playback.clear_surface();
    let cleared = playback.surface(0);
    assert!(cleared.is_none() && cleared == playback.surface(0));
    playback.present(frame());
    let reopened = playback.surface(0);
    assert!(reopened.is_some() && reopened != first && reopened != cleared);
}

#[cfg(test)]
#[test]
fn video_surface_uploads_the_strip_once_and_exposes_each_camera_view() {
    let mut playback = Playback::default();
    let rgba = vec![128u8; 2 * 6 * 4];
    let ptr = rgba.as_ptr();
    let (recycle, spare) = std::sync::mpsc::sync_channel(1);
    let views = frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 1., width: 2, height: 6,
        rgba, yuv: None, recycle: Some(recycle) }, Some(2)).unwrap();
    let weak = Arc::downgrade(&views.frame);
    playback.active = Some(Arc::new(Mutex::new(Output { frame: Some((1., views)), finished: true, ..Default::default() })));
    assert_eq!(playback.receive_frame(&mut None), Some(1.));
    assert_eq!(weak.strong_count(), 1, "the texture owns the original allocation");
    assert!(playback.surface(0).is_some() && playback.surface(2).is_some());
    assert!(playback.surface(3).is_none());
    let inner = &playback.surface.as_ref().unwrap().0;
    assert_eq!(inner.texture.dimensions(), (2, 6));
    assert_eq!(inner.geometry.lock().unwrap().views, 3);
    assert!(spare.try_recv().is_err());
    playback.stop();
    assert!(playback.surface(0).is_none());
    assert!(weak.upgrade().is_none());
    let recycled = spare.try_recv().unwrap();
    assert_eq!(recycled.as_ptr(), ptr);
}
