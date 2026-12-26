//! Library tiles share decoded stills across directories and links. Only queued
//! work follows the viewport; an in-flight decode finishes under its source key.
use super::*;
use gpui::{Bounds, ObjectFit, RenderImage, StyledImage};
use oneiron_native_dev::{jpeg_preview_worker::decode_still, private_preview::MediaPreview};
use std::{cell::RefCell, collections::{HashMap, HashSet, VecDeque}, ops::Range, sync::Arc};

const COARSE: u32 = 96;
const POSTER: u32 = 384; // media.ts frame() preview edge

#[derive(Clone, Eq, Hash, PartialEq)]
struct Source {
    path: PathBuf,
    version: String,
}

struct Request {
    source: Source,
    side: u32,
    original: Option<PathBuf>,
}

struct Still {
    side: u32,
    pixels: Option<Arc<RenderImage>>,
    used: u64,
}

#[derive(Default)]
pub(in crate::creation) struct Cache(RefCell<Loader>);

#[derive(Default)]
struct Loader {
    entries: HashMap<Source, Still>,
    pending: HashSet<Source>,
    queue: VecDeque<Request>,
    ahead: VecDeque<Request>,
    visible: HashSet<Source>,
    offset: Pixels,
    upward: bool,
    frame: u64,
}

fn decode(request: Request) -> Option<Arc<RenderImage>> {
    let read = |path: &PathBuf| decode_still(&std::fs::read(path).ok()?).ok();
    let mut image = request.original.as_ref().and_then(read).or_else(|| read(&request.source.path))?;
    if image.width().max(image.height()) > request.side { image = image.thumbnail(request.side, request.side); }
    let preview = MediaPreview { width: image.width(), height: image.height(), rgba: image.into_rgba8().into_raw() };
    Some(Arc::new(RenderImage::new([image::Frame::new(preview.into_bgra()?)])))
}

impl Loader {
    fn begin(&mut self, offset: Pixels, window: &mut Window) {
        self.queue.clear();
        self.ahead.clear();
        self.visible.clear();
        if offset != self.offset { self.upward = offset > self.offset; }
        self.offset = offset;
        // Keep the last viewport intact even when it alone exceeds the warm cache.
        let mut warm = BTreeMap::<u64, u64>::new();
        for entry in self.entries.values().filter(|entry| entry.used < self.frame) {
            *warm.entry(entry.used).or_default() += u64::from(entry.side).pow(2) * 4;
        }
        let mut bytes = 0;
        if let Some((age, _)) = warm.into_iter().rev().find(|(_, size)| {
            bytes += *size;
            bytes > 64 * 1024 * 1024
        }) {
            self.entries.retain(|_, entry| {
                if entry.used > age { return true; }
                if let Some(image) = entry.pixels.take() { let _ = window.drop_image(image); }
                false
            });
        }
        self.frame += 1;
    }

    fn request(&mut self, panel: &CreationPanel, asset: &Value, side: u32, visible: bool) -> Option<&Still> {
        let path = label(&asset["thumbnail"]);
        if path.is_empty() || !matches!(label(&asset["kind"]), "image" | "video") { return None; }
        let source = Source {
            path: path.into(),
            version: asset["previewKey"].as_str().map(str::to_owned).unwrap_or_else(|| asset["updatedAt"].to_string()),
        };
        if visible { self.visible.insert(source.clone()); }
        let entry = self.entries.get_mut(&source).map(|still| { still.used = self.frame; &*still });
        if entry.is_none_or(|still| still.side < side) && !self.pending.contains(&source) {
            let original = (side > POSTER && asset["kind"] == "image").then(|| panel.original_path(asset)).flatten()
                .filter(|path| path != &source.path);
            let job = if entry.is_none() && original.is_some() {
                // Show the generated poster before reading a full-resolution original.
                Request { source, side: POSTER, original: None }
            } else { Request { source, side, original } };
            if !visible { self.ahead.push_back(job); }
            else if entry.is_none() { self.queue.push_front(job); }
            else { self.queue.push_back(job); }
        }
        entry
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<CreationPanel>) {
        while self.pending.len() < 2 {
            let Some(job) = self.queue.pop_front().or_else(|| self.ahead.pop_front()) else { break };
            if self.entries.get(&job.source).is_some_and(|entry| entry.side >= job.side)
                || !self.pending.insert(job.source.clone()) { continue; }
            let source = job.source.clone();
            let side = job.side;
            let work = cx.background_executor().spawn(async move { decode(job) });
            cx.spawn_in(window, async move |owner, cx| {
                let pixels = work.await;
                let _ = owner.update_in(cx, |panel, window, cx| {
                    let loader = panel.asset_grid.thumbs.0.get_mut();
                    loader.pending.remove(&source);
                    if loader.visible.contains(&source) { cx.notify(); }
                    let still = Still { side, pixels, used: loader.frame };
                    if let Some(old) = loader.entries.insert(source, still)
                        && let Some(image) = old.pixels { let _ = window.drop_image(image); }
                    loader.start(window, cx);
                });
            }).detach();
        }
    }
}

impl CreationPanel {
    pub(super) fn library_thumb(&self, asset: &Value, slot: Bounds<Pixels>, width: f32, height: f32,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        if label(&asset["thumbnail"]).is_empty() || !matches!(label(&asset["kind"]), "image" | "video") {
            return self.hover_thumb(asset, slot, width, height, window, cx);
        }
        if let Some(playing) = self.hover_frame(asset, slot, width, height, window, cx) {
            return playing;
        }
        let edge = width.max(height) * window.scale_factor();
        let limit = if asset["kind"] == "video" { POSTER } else { 768 };
        let side = [COARSE, 192, POSTER].into_iter().find(|&n| n as f32 >= edge).unwrap_or(limit);
        let mut loader = self.asset_grid.thumbs.0.borrow_mut();
        let tile = self.thumb("", width, height);
        match loader.request(self, asset, side, true) {
            Some(Still { pixels: Some(pixels), .. }) => tile.child(gpui::img(pixels.clone()).size_full().object_fit(ObjectFit::Contain)),
            Some(_) => self.thumb(label(&asset["thumbnail"]), width, height),
            None => tile,
        }
    }

    pub(super) fn preload_thumbs(&self, grid: RowGrid, range: Range<usize>, first: usize, order: &[usize],
        window: &mut Window, cx: &mut Context<Self>) {
        let mut loader = self.asset_grid.thumbs.0.borrow_mut();
        if loader.frame == 0 {
            cx.on_release_in(window, |panel, window, _| {
                for entry in panel.asset_grid.thumbs.0.get_mut().entries.values_mut() {
                    if let Some(image) = entry.pixels.take() { let _ = window.drop_image(image); }
                }
            }).detach();
        }
        loader.begin(self.scroll.offset().y, window);
        let upward = loader.upward;
        let ahead = range.len().min(3 * grid.columns);
        let mut enqueue = |slot: usize| {
            if let Some(index) = slot.checked_sub(first).and_then(|i| order.get(i)) {
                loader.request(self, &self.data["project"]["assets"][*index], COARSE, false);
            }
        };
        if upward {
            (range.start.saturating_sub(ahead)..range.start).rev().for_each(&mut enqueue);
        } else {
            (range.end..range.end + ahead).for_each(&mut enqueue);
        }
        // RowBand asks for the actual tile sizes during the remainder of this prepaint.
        cx.defer_in(window, |panel, window, cx| panel.asset_grid.thumbs.0.get_mut().start(window, cx));
    }
}
