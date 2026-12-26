//! A decoded strip has one timestamp and one pixel allocation, regardless of camera count.
use super::{Arc, Value, VideoFrame};
use std::collections::VecDeque;

#[derive(Clone)]
pub(super) struct FrameViews {
    pub(super) frame: Arc<VideoFrame>,
    pub(super) view_height: u32,
    pub(super) count: u32,
}

impl FrameViews {
    pub(super) fn byte_len(&self) -> usize { self.frame.as_ref().as_ref().len() }
}

impl AsRef<[u8]> for VideoFrame {
    fn as_ref(&self) -> &[u8] {
        match &self.yuv { Some(yuv) => &yuv.data, None => &self.rgba }
    }
}

pub(super) fn frame_views(frame: VideoFrame, view_height: Option<u32>) -> Result<FrameViews, String> {
    if let Some(yuv) = &frame.yuv {
        let cw = frame.width as usize / 2;
        let ch = frame.height as usize / 2;
        if frame.width % 2 != 0 || frame.height % 2 != 0 || yuv.y_stride < frame.width as usize
            || yuv.u_stride < cw || yuv.v_stride < cw || yuv.data.len() < yuv.v_offset + yuv.v_stride * ch
            || yuv.v_offset > yuv.data.len() { return Err(crate::i18n::tr("画面尺寸与像素不符").into()); }
    } else {
        let expected = (frame.width as usize).checked_mul(frame.height as usize)
            .and_then(|pixels| pixels.checked_mul(4)).ok_or(crate::i18n::tr("画面尺寸与像素不符"))?;
        if frame.rgba.len() != expected { return Err(crate::i18n::tr("画面尺寸与像素不符").into()); }
    }
    let (view_height, count) = match view_height {
        Some(height) if height < frame.height => (height, frame.height / height),
        _ => (frame.height, 1),
    };
    Ok(FrameViews { frame: Arc::new(frame), view_height, count })
}

pub(super) const STILL_CACHE_BYTES: usize = 64 * 1024 * 1024;

struct StillEntry { source: u64, frame: i64, views: FrameViews, bytes: usize }

#[derive(Default)]
pub(super) struct StillCache { entries: VecDeque<StillEntry>, pub(super) bytes: usize }

impl StillCache {
    #[cfg(test)]
    pub(super) fn len(&self) -> usize { self.entries.len() }

    pub(super) fn clear(&mut self) { self.entries.clear(); self.bytes = 0; }

    pub(super) fn remember(&mut self, key: u64, at: i64, views: &FrameViews) {
        let bytes = views.byte_len();
        self.insert(key, at, views.clone(), bytes);
    }

    fn take(&mut self, source: u64, frame: i64) -> Option<StillEntry> {
        let index = self.entries.iter().position(|entry| entry.source == source && entry.frame == frame)?;
        self.entries.remove(index)
    }

    pub(super) fn get(&mut self, source: u64, frame: i64) -> Option<FrameViews> {
        let entry = self.take(source, frame)?;
        let views = entry.views.clone();
        self.entries.push_back(entry);
        Some(views)
    }

    pub(super) fn insert(&mut self, source: u64, frame: i64, views: FrameViews, bytes: usize) {
        if bytes > STILL_CACHE_BYTES { return; }
        if let Some(old) = self.take(source, frame) { self.bytes -= old.bytes; }
        while self.bytes + bytes > STILL_CACHE_BYTES && let Some(old) = self.entries.pop_front() {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        self.entries.push_back(StillEntry { source, frame, views, bytes });
    }
}

pub(super) fn source_key(source: &Value) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // The live graph and its trim change at every seek. Reuse pixels only
    // within the same edit, camera bank, proxy choice and set of inputs.
    let live = &source["live"];
    if live.is_object() {
        for field in ["projectId", "revision", "sequenceId", "useProxies", "compositionId"] {
            source[field].hash(&mut hasher);
        }
        for field in ["width", "height", "viewHeight"] { live[field].hash(&mut hasher); }
        live["video"]["sources"].hash(&mut hasher);
        live["video"]["decoders"].hash(&mut hasher);
    } else {
        source.hash(&mut hasher);
    }
    hasher.finish()
}
