//! Stable RGBA video textures for the existing GPUI polychrome sprite batch.
//! The caller paints a tiny placeholder `RenderImage`; the atlas intercepts its
//! `ImageId` and binds this slot's dedicated texture instead of the placeholder.
use gpui::ImageId;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak, atomic::{AtomicU64, Ordering}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YuvRange { Limited, Full }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YuvTransfer { Bt709, Srgb }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromaSiting { Center, LeftTop }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Yuv420Info {
    pub range: YuvRange,
    pub transfer: YuvTransfer,
    pub siting: ChromaSiting,
}

pub(crate) enum SlotPixels {
    Rgba(Vec<u8>),
    I420 {
        y: Vec<u8>, y_stride: usize,
        u: Vec<u8>, u_stride: usize,
        v: Vec<u8>, v_stride: usize,
        info: Yuv420Info,
    },
}

pub(crate) struct SlotState {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) version: u64,
    pub(crate) pixels: SlotPixels,
}

pub(crate) struct VideoSlot {
    pub(crate) image_id: ImageId,
    pub(crate) state: Mutex<SlotState>,
    pub(crate) uploads: AtomicU64,
    pub(crate) uploaded_bytes: AtomicU64,
}

pub struct VideoTexture {
    slot: Arc<VideoSlot>,
}

fn registry() -> &'static Mutex<HashMap<ImageId, Weak<VideoSlot>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<ImageId, Weak<VideoSlot>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn lookup(image_id: ImageId) -> Option<Arc<VideoSlot>> {
    registry().lock().ok()?.get(&image_id)?.upgrade()
}

impl VideoTexture {
    pub fn new(image_id: ImageId, width: u32, height: u32) -> Self {
        let slot = Arc::new(VideoSlot {
            image_id,
            state: Mutex::new(SlotState { width, height, version: 0, pixels: SlotPixels::Rgba(Vec::new()) }),
            uploads: AtomicU64::new(0),
            uploaded_bytes: AtomicU64::new(0),
        });
        if let Ok(mut map) = registry().lock() {
            map.insert(image_id, Arc::downgrade(&slot));
        }
        Self { slot }
    }

    pub fn image_id(&self) -> ImageId { self.slot.image_id }

    pub fn update_rgba(&self, width: u32, height: u32, pixels: &[u8]) {
        let Some(length) = (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(4)) else { return };
        if pixels.len() != length { return; }
        let mut state = self.slot.state.lock().unwrap();
        state.width = width;
        state.height = height;
        state.pixels = SlotPixels::Rgba(pixels.to_vec());
        state.version = state.version.wrapping_add(1);
    }

    /// Upload one 8-bit progressive I420 frame. Row pitches may exceed the
    /// visible width; only the meaningful rows are passed to the converter.
    pub fn update_i420(&self, width: u32, height: u32,
        y: &[u8], y_stride: usize, u: &[u8], u_stride: usize, v: &[u8], v_stride: usize,
        info: Yuv420Info,
    ) -> bool {
        let cw = (width as usize + 1) / 2;
        let ch = (height as usize + 1) / 2;
        if width == 0 || height == 0 || y_stride < width as usize || u_stride < cw || v_stride < cw
            || y.len() < y_stride * height as usize || u.len() < u_stride * ch || v.len() < v_stride * ch {
            return false;
        }
        let mut state = self.slot.state.lock().unwrap();
        state.width = width;
        state.height = height;
        state.pixels = SlotPixels::I420 {
            y: y.to_vec(), y_stride,
            u: u.to_vec(), u_stride,
            v: v.to_vec(), v_stride,
            info,
        };
        state.version = state.version.wrapping_add(1);
        true
    }

    pub fn upload_count(&self) -> u64 { self.slot.uploads.load(Ordering::Relaxed) }

    pub fn uploaded_bytes(&self) -> u64 { self.slot.uploaded_bytes.load(Ordering::Relaxed) }

    pub fn dimensions(&self) -> (u32, u32) {
        let state = self.slot.state.lock().unwrap();
        (state.width, state.height)
    }
}

impl Drop for VideoTexture {
    fn drop(&mut self) {
        if let Ok(mut map) = registry().lock() {
            if map.get(&self.slot.image_id).is_some_and(|weak| weak.upgrade().is_some_and(|slot| Arc::ptr_eq(&slot, &self.slot))) {
                map.remove(&self.slot.image_id);
            }
        }
    }
}
