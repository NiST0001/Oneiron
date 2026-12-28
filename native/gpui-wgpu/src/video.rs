//! Stable RGBA and planar video textures for the existing GPUI polychrome sprite batch.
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
pub enum ChromaSiting { Center, Left, LeftTop }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Yuv420Info {
    pub range: YuvRange,
    pub transfer: YuvTransfer,
    pub siting: ChromaSiting,
}

/// Plane offsets refer to one decoded buffer, including any row padding.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Yuv420Layout {
    pub y_stride: usize,
    pub u_offset: usize, pub u_stride: usize,
    pub v_offset: usize, pub v_stride: usize,
    pub info: Yuv420Info,
}

pub type VideoBytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

pub(crate) struct SlotState {
    pub(crate) width: u32,
    pub(crate) height: u32,
    // Identifies plane bytes and addressing. Colour metadata only changes the binding.
    pub(crate) version: u64,
    pub(crate) pixels: VideoBytes,
    pub(crate) yuv: Option<Yuv420Layout>,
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
            state: Mutex::new(SlotState { width, height, version: 0, pixels: Arc::new([]), yuv: None }),
            uploads: AtomicU64::new(0),
            uploaded_bytes: AtomicU64::new(0),
        });
        if let Ok(mut map) = registry().lock() {
            map.insert(image_id, Arc::downgrade(&slot));
        }
        Self { slot }
    }

    pub fn image_id(&self) -> ImageId { self.slot.image_id }

    /// Keep the decoder's allocation for deferred upload and device recovery.
    /// No plane layout means tightly packed RGBA.
    pub fn update(&self, width: u32, height: u32, pixels: VideoBytes, yuv: Option<Yuv420Layout>) -> bool {
        let len = pixels.as_ref().as_ref().len();
        let (w, h) = (width as usize, height as usize);
        if let Some(p) = yuv {
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            if w == 0 || h == 0 || p.y_stride < w || p.u_stride < cw || p.v_stride < cw
                || p.u_offset < p.y_stride * h || p.v_offset < p.u_offset + p.u_stride * ch
                || len < p.v_offset + p.v_stride * ch { return false; }
        } else if w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(len) {
            return false;
        }
        let mut state = self.slot.state.lock().unwrap();
        if (state.width, state.height) == (width, height) && Arc::ptr_eq(&state.pixels, &pixels) {
            if let (Some(old), Some(new)) = (&mut state.yuv, yuv) {
                old.info = new.info;
            }
            if state.yuv == yuv { return true; }
        }
        *state = SlotState { width, height, version: state.version.wrapping_add(1), pixels, yuv };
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
