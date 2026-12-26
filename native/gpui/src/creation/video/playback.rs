//! A visit owns the live composition or cached decoder and its optional audio pipeline. While it drains,
//! keep just the latest requested playhead; the UI never waits for a process to close.
use super::*;
use super::monitor::Interval;
mod audio;
mod preview;
mod scheduler;
use scheduler::play;
#[cfg(test)]
mod baseline;
use audio::Transport;
use crate::background_video::{CompositeInput, VideoConfig, VideoFrame, VideoSource};
use serde::Deserialize;
use gpui::{Bounds, Corners, Pixels, RenderImage, Task, Window, canvas, point, px, size};
#[cfg(test)]
use oneiron_native_dev::private_preview::MediaPreview;
use std::{path::PathBuf, process::{Child, Command, Stdio}, sync::{Arc, Mutex, Weak}, time::Duration};

type Pictures = Arc<[Arc<RenderImage>]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PixelRect { x: u32, y: u32, width: u32, height: u32 }

#[derive(Clone)]
struct FrameView { frame: Arc<VideoFrame>, rect: PixelRect }

type FrameViews = Vec<FrameView>;

#[derive(Default)]
struct Output {
    retained: Retained,
    preview: preview::Cache,
    frame: Option<(f64, FrameViews)>,
    muted: bool,
    paused: bool,
    resume_waker: Option<std::task::Waker>,
    display_waker: Option<std::task::Waker>,
    dirty: bool,
    step_to: Option<i64>,
    jog_head: Option<i64>,
    stop: bool,
    finished: bool,
    next: Option<Target>,
    error: Option<String>,
}

impl Output {
    fn publish(&mut self) {
        self.dirty = true;
        if let Some(waker) = self.display_waker.take() { waker.wake(); }
    }

    fn wake_player(&mut self) {
        if let Some(waker) = self.resume_waker.take() { waker.wake(); }
    }

    fn resume(&mut self) {
        self.paused = false;
        self.wake_player();
    }

    fn stop(&mut self) {
        self.stop = true;
        self.frame = None;
        self.resume();
    }
}

type Visit = Arc<Mutex<Output>>;

// A failed wait stays with the application, even after the visit's task returns.
#[derive(Default)]
struct Unclosed {
    audio: Vec<Child>,
    video: Vec<VideoSource>,
}
type Retained = Arc<Mutex<Unclosed>>;

#[derive(Default)]
struct Jobs {
    visits: Vec<(Weak<Mutex<Output>>, Task<()>)>,
    retained: Retained,
}
impl gpui::Global for Jobs {}

impl CreationPanel {
    pub(crate) fn finish_playback(cx: &mut App) -> impl Future<Output = Result<Option<String>, String>> + use<> {
        let state = cx.default_global::<Jobs>();
        let retained = state.retained.clone();
        let jobs = std::mem::take(&mut state.visits);
        for (visit, _) in &jobs {
            if let Some(visit) = visit.upgrade() { visit.lock().unwrap().stop(); }
        }
        async move {
            for (_, job) in jobs { job.await; }
            let mut pending = retained.lock().unwrap();
            pending.audio.retain_mut(|child| !matches!(child.try_wait(), Ok(Some(_))));
            if pending.audio.is_empty() && pending.video.is_empty() { Ok(None) }
            else { Err(crate::i18n::tr("创作监视器仍有媒体进程或管道尚未确认结束").into()) }
        }
    }
}

#[derive(Deserialize)]
struct Plan {
    #[serde(default)]
    start: i64,
    width: u32,
    height: u32,
    #[serde(rename = "viewHeight")]
    view_height: Option<u32>,
    preview: Option<preview::Span>,
    video: CompositeInput,
    audio: Option<CompositeInput>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Movie {
    Cached { file: String, #[serde(rename = "hasAudio")] audio: bool },
    Composite { live: Plan },
}

impl Movie {
    fn video(&self, first: i64, rate: f64) -> Result<VideoSource, String> {
        let ffmpeg = helper("ffmpeg")?;
        match self {
            Self::Cached { file, .. } => VideoSource::start_monitor_yuv(VideoConfig {
                path: file.into(), ffmpeg_path: ffmpeg, ffprobe_path: helper("ffprobe")?
            }, seek_seconds(first, rate)),
            Self::Composite { live } => VideoSource::start_composite(ffmpeg, live.video.clone(), live.width, live.height, first - live.start),
        }
    }

    fn tick(&self, bus: &mut Transport, now: Duration, sound: bool, until: Option<f64>) -> Result<f64, String> {
        match self {
            Self::Cached { file, audio } => bus.tick(file, now, sound && *audio, until),
            Self::Composite { live } => match &live.audio {
                Some(input) => bus.tick_live(input, now, sound, until),
                None => Ok(bus.silent(now)),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Still(i64),
    Play { first: i64, repeat: Option<Interval> },
}

enum Source { Movie(Movie), Audio(String) }

impl Source {
    fn result(asset: &Value, path: &std::path::Path) -> Self {
        let file = || path.to_string_lossy().into_owned();
        if kind(asset) == "audio" { return Self::Audio(file()); }
        let audio = asset["audioStreams"].as_u64().unwrap_or(0) > 0;
        // Originals can lack a color tag (including VP9 with alpha). Use the editor's
        // direct decode rather than treating them as a tagged monitor proxy.
        if asset["color"].is_null()
            && let (Some(w), Some(h)) = (asset["width"].as_u64(), asset["height"].as_u64()) {
            let input = |graph: &str| CompositeInput {
                sources: vec![path.into()], seeks: vec![], decoders: vec![], graph: graph.into(),
            };
            let mut video = input("[0:V:0]setpts=PTS-STARTPTS,format=rgba");
            if let Some(decoder) = asset["videoDecoder"].as_str() { video.decoders.push(Some(decoder.into())); }
            return Self::Movie(Movie::Composite { live: Plan {
                start: 0, width: w as u32, height: h as u32, view_height: None, preview: None, video,
                audio: audio.then(|| input("[0:a:0]asetpts=PTS-STARTPTS")),
            } });
        }
        Self::Movie(Movie::Cached { file: file(), audio })
    }
}

const STILL_CACHE_BYTES: usize = 64 * 1024 * 1024;

struct StillEntry { source: u64, frame: i64, views: FrameViews, bytes: usize }

#[derive(Default)]
struct StillCache { entries: Vec<StillEntry>, bytes: usize }

impl StillCache {
    fn clear(&mut self) { self.entries.clear(); self.bytes = 0; }

    fn get(&mut self, source: u64, frame: i64) -> Option<FrameViews> {
        let index = self.entries.iter().position(|entry| entry.source == source && entry.frame == frame)?;
        let entry = self.entries.remove(index);
        let views = entry.views.clone();
        self.entries.push(entry);
        Some(views)
    }

    fn insert(&mut self, source: u64, frame: i64, views: FrameViews, bytes: usize) {
        if bytes > STILL_CACHE_BYTES || views.is_empty() { return; }
        if let Some(index) = self.entries.iter().position(|entry| entry.source == source && entry.frame == frame) {
            let old = self.entries.remove(index);
            self.bytes -= old.bytes;
        }
        while self.bytes + bytes > STILL_CACHE_BYTES && !self.entries.is_empty() {
            let old = self.entries.remove(0);
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        self.entries.push(StillEntry { source, frame, views, bytes });
    }
}

fn source_key(source: &Value) -> u64 {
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

#[derive(Clone, Copy, Default)]
struct SurfaceGeometry { width: u32, height: u32, view_height: u32, views: u32 }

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
    angle: usize,
}

impl AsRef<[u8]> for VideoFrame {
    fn as_ref(&self) -> &[u8] {
        match &self.yuv { Some(yuv) => &yuv.data, None => &self.rgba }
    }
}

impl VideoSurface {
    fn new() -> Self {
        let placeholder = Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::new(1, 1))]));
        let texture = gpui_wgpu::VideoTexture::new(placeholder.id, 1, 1);
        Self(Arc::new(SurfaceInner { placeholder, texture, geometry: Mutex::new(SurfaceGeometry::default()) }))
    }

    fn update(&self, views: &FrameViews) {
        let Some(first) = views.first() else { return; };
        let frame = &first.frame;
        let layout = frame.yuv.as_ref().map(|p| gpui_wgpu::video::Yuv420Layout {
            y_stride: p.y_stride, u_offset: p.u_offset, u_stride: p.u_stride,
            v_offset: p.v_offset, v_stride: p.v_stride, info: p.info,
        });
        if !self.0.texture.update(frame.width, frame.height, frame.clone(), layout) { return; }
        *self.0.geometry.lock().unwrap() = SurfaceGeometry {
            width: frame.width, height: frame.height,
            view_height: first.rect.height, views: views.len() as u32,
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

#[derive(Default)]
pub(in crate::creation) struct Playback {
    active: Option<Visit>,
    target: Option<Target>,
    started: bool,
    image: Option<Pictures>,
    surface: Option<VideoSurface>,
    stills: StillCache,
    preview: preview::Cache,
    play_source: Option<(u64, f64)>,
    paused: bool,
    pub(super) muted: bool,
}

impl Playback {
    #[cfg(test)]
    pub(super) fn view(&self, angle: usize) -> Option<Arc<RenderImage>> {
        self.image.as_ref()?.get(angle).cloned()
    }

    pub(in crate::creation) fn surface(&self, angle: usize) -> Option<VideoPicture> {
        let surface = self.surface.as_ref()?;
        let geometry = *surface.0.geometry.lock().unwrap();
        (angle < geometry.views as usize).then(|| VideoPicture { surface: surface.clone(), angle })
    }

    pub(in crate::creation) fn playing(&self) -> bool { matches!(self.target, Some(Target::Play { .. })) && !self.paused }

    pub(super) fn requested_start(&self) -> Option<i64> {
        if self.started { return None; }
        match self.target? {
            Target::Still(first) | Target::Play { first, .. } => Some(first),
        }
    }

    pub(super) fn needs_source(&self) -> bool { self.requested_start().is_some() }

    fn interrupt(&mut self) {
        self.target = None;
        self.paused = false;
        if let Some(visit) = &self.active { visit.lock().unwrap().stop(); }
    }

    pub(super) fn pause(&mut self) {
        if matches!(self.target, Some(Target::Play { .. })) && self.active.is_some() {
            self.paused = true;
            if let Some(visit) = &self.active {
                let mut slot = visit.lock().unwrap();
                if !slot.paused {
                    slot.paused = true;
                    slot.wake_player();
                }
            }
        } else {
            self.interrupt();
        }
    }

    pub(super) fn resume_matching(&mut self, first: i64, repeat: Option<Interval>) -> bool {
        if !self.paused || !self.started { return false; }
        match self.target {
            Some(Target::Still(frame)) if frame == first && repeat.is_none() => {}
            Some(Target::Play { repeat: old, .. }) if old == repeat => {}
            _ => return false,
        }
        let Some(visit) = &self.active else { return false; };
        let mut slot = visit.lock().unwrap();
        if slot.stop || slot.finished { return false; }
        self.target = Some(Target::Play { first, repeat });
        self.paused = false;
        slot.resume();
        true
    }

    pub(in crate::creation) fn stop(&mut self) {
        self.interrupt();
        self.started = false;
        self.image = None;
        if let Some(surface) = self.surface.take() {
            *surface.0.geometry.lock().unwrap() = SurfaceGeometry::default();
        }
        self.stills.clear();
        self.play_source = None;
    }

    pub(super) fn reset_preview(&mut self) { self.preview = Default::default(); }

    pub(super) fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(visit) = &self.active {
            let mut slot = visit.lock().unwrap();
            slot.muted = self.muted;
            if !slot.paused { slot.wake_player(); }
        }
    }

    // Retarget the same view without dropping the displayed picture or the still cache.
    // The next paint resolves this position against the current recipe or cached movie.
    pub(super) fn seek_still(&mut self, frame: i64) {
        if let Some(Target::Still(previous)) = self.target && let Some(visit) = &self.active {
            if previous == frame { return; }
            // A forward jog shares the current decoder. Never queue every drag
            // event: the worker sees only the last requested frame.
            if self.started && let Some((key, rate)) = self.play_source && frame > previous {
                let mut slot = visit.lock().unwrap();
                // Measure from the last picture, not from the previous pointer
                // event: many short moves can outrun a slow decoder.
                let head = *slot.jog_head.get_or_insert(previous);
                if !slot.stop && !slot.finished && (frame - head) as f64 <= (rate * 0.5).ceil() {
                    slot.frame = None;
                    slot.step_to = Some(frame);
                    slot.wake_player();
                    drop(slot);
                    self.target = Some(Target::Still(frame));
                    if let Some(hit) = self.stills.get(key, frame) { self.present(hit); }
                    return;
                }
            }
        }
        self.interrupt();
        self.started = false;
        self.paused = true;
        self.target = Some(Target::Still(frame));
    }

    fn cache_frame(&mut self, key: u64, frame: i64, views: &FrameViews) {
        let bytes = views.first().map_or(0, |view| view.frame.as_ref().as_ref().len());
        self.stills.insert(key, frame, views.clone(), bytes);
    }

    pub(super) fn start(&mut self, first: i64, repeat: Option<Interval>) {
        self.interrupt();
        self.started = false;
        self.target = Some(Target::Play { first, repeat });
    }

    fn launch(&mut self, source: Source, target: Target, rate: f64, window: &Window, cx: &mut App) {
        if !cx.has_global::<Jobs>() {
            cx.on_app_quit(|cx| {
                let drain = CreationPanel::finish_playback(cx);
                async move { if let Err(error) = drain.await { eprintln!("[oneiron-native] {error}"); } }
            }).detach();
        }
        let retained = cx.default_global::<Jobs>().retained.clone();
        let visit = Arc::new(Mutex::new(Output { retained, preview: self.preview.clone(), muted: self.muted, paused: self.paused, ..Default::default() }));
        self.active = Some(visit.clone());
        let output = visit.clone();
        self.started = true;
        // Match request_animation_frame's view identity, but only notify it for
        // a new picture, error or completion. Coalesce writes before UI adoption.
        let view = window.current_view();
        let display = visit.clone();
        cx.spawn(async move |cx| {
            loop {
                let finished = std::future::poll_fn(|cx| {
                    let mut slot = display.lock().unwrap();
                    if std::mem::take(&mut slot.dirty) { return std::task::Poll::Ready(slot.finished); }
                    slot.display_waker = Some(cx.waker().clone());
                    std::task::Poll::Pending
                }).await;
                cx.update(|cx| cx.notify(view));
                if finished { break; }
            }
        }).detach();
        let clock = cx.background_executor().clone();
        let task = cx.background_executor().spawn(async move {
            let result = match source {
                Source::Movie(movie) => play(&movie, target, rate, &output, |delay| clock.timer(delay)).await,
                Source::Audio(file) => audio::listen(&file, &output, || clock.timer(Duration::from_millis(25))).await,
            };
            let mut slot = output.lock().unwrap();
            if let Err(error) = result { slot.error = Some(crate::tr_format!("播放失败：{error}", "Playback failed: {error}")); }
            slot.finished = true;
            slot.publish();
        });
        let jobs = &mut cx.default_global::<Jobs>().visits;
        jobs.retain(|(_, task)| !task.is_ready());
        jobs.push((Arc::downgrade(&visit), task));
    }

    fn collect(&mut self, seq: &Value, cursor: &mut i64, error: &mut Option<String>) {
        if let Some(pts) = self.receive_frame(error) { *cursor = seconds_to_frames(seq, pts); }
    }

    fn receive_frame(&mut self, error: &mut Option<String>) -> Option<f64> {
        let visit = self.active.as_ref()?;
        let mut slot = visit.lock().unwrap();
        let taken = if slot.stop { None } else {
            self.muted = slot.muted;
            if let Some(message) = slot.error.take() { *error = Some(message); }
            if slot.finished {
                self.target = slot.next.take();
                if self.target.is_some() { self.started = false; }
            }
            slot.frame.take()
        };
        let finished = slot.finished;
        drop(slot);
        let position = taken.map(|(pts, views)| {
            if let Some((key, rate)) = self.play_source {
                self.cache_frame(key, (pts * rate).round() as i64, &views);
            }
            self.present(views);
            pts
        });
        if finished { self.active = None; }
        position
    }

    fn present(&mut self, views: FrameViews) {
        self.surface.get_or_insert_with(VideoSurface::new).update(&views);
        #[cfg(test)]
        if views[0].frame.yuv.is_none() { self.image = Some(adapt_views(views)); }
    }

    fn prepare_target(&mut self, target: Target, source: &Value, rate: f64) -> Target {
        let key = source_key(source);
        if self.play_source != Some((key, rate)) {
            self.stills.clear();
            self.play_source = Some((key, rate));
        }
        if let Target::Still(first) = target && let Some(views) = self.stills.get(key, first) {
            self.present(views);
            // A cached picture is already on screen. Leave the decoder's
            // first frame queued until Play, as for a normal paused visit.
            return Target::Play { first, repeat: None };
        }
        target
    }

    pub(in crate::creation) fn toggle_result(&mut self) {
        if self.playing() { self.stop(); }
        else { self.muted = false; self.start(0, None); }
    }

    // A history take plays its own local original, independent of the timeline cursor and recipe.
    pub(in crate::creation) fn result_frame(&mut self, asset: &Value, path: &std::path::Path, error: &mut Option<String>,
        window: &mut Window, cx: &mut App) -> Option<VideoPicture> {
        self.receive_frame(error);
        if let Some(target) = self.target {
            if self.active.is_none() {
                self.launch(Source::result(asset, path), target, asset["fps"].as_f64().unwrap_or(30.), window, cx);
            }
        }
        self.retain_image(window, cx);
        self.surface(0)
    }

    pub(super) fn update(&mut self, source: Option<&Value>, seq: &Value, cursor: &mut i64, error: &mut Option<String>,
        window: &mut Window, cx: &mut App) {
        if let Some(Target::Still(frame)) = self.target && (frame != *cursor || frame >= extent(seq)) {
            self.stop();
            return;
        }
        // A job update may advance the project revision mid-play. The running decoder
        // owns its recipe; only a new visit (seek, loop, replay) needs a current source.
        if source.is_none() && !(self.playing() && self.active.is_some() && self.started) {
            if self.started {
                let target = self.target;
                self.stop();
                if let Some(Target::Still(at)) = target {
                    self.seek_still(at);
                    window.request_animation_frame();
                }
            }
            return;
        }
        let requested = self.target;
        self.collect(seq, cursor, error);
        if let Some(target) = self.target {
            // A loop returning to an earlier in-point needs that frame's recipe on the next paint.
            if self.active.is_none() && self.target == requested && let Some(source) = source {
                match Movie::deserialize(source) {
                    Ok(movie) => {
                        let rate = fps(seq);
                        let target = self.prepare_target(target, source, rate);
                        self.launch(Source::Movie(movie), target, rate, window, cx);
                    }
                    Err(e) => {
                        self.stop();
                        *error = Some(crate::tr_format!("读取播放数据失败：{e}", "Playback data unavailable: {e}"));
                        return;
                    }
                }
            }
            if self.target != requested { window.request_animation_frame(); }
        }
        self.retain_image(window, cx);
    }

    fn retain_image(&self, window: &mut Window, cx: &mut App) {
        let Some(image) = self.image.as_ref() else { return };
        // All visible views of a frame share one atlas lifetime, including a paused program.
        let atlas = window.use_keyed_state("video-monitor-atlas", cx, |window, cx: &mut Context<Option<Pictures>>| {
            cx.on_release_in(window, |slot, window, _| retire(slot.take(), window)).detach();
            None
        });
        if !atlas.read(cx).as_ref().is_some_and(|old| Arc::ptr_eq(old, image)) {
            atlas.update(cx, |slot, _| retire(slot.replace(image.clone()), window));
        }
    }
}

fn retire(pictures: Option<Pictures>, window: &mut Window) {
    if let Some(pictures) = pictures {
        for image in pictures.iter() { let _ = window.drop_image(image.clone()); }
    }
}

impl Drop for Playback {
    fn drop(&mut self) { self.stop(); }
}

// Match src/main/creation/programs.ts. Resolve before the decoder clears its environment.
fn helper(tool: &str) -> Result<PathBuf, String> {
    resolve_helper(tool, |key| std::env::var_os(key), |file| {
        let Ok(meta) = file.metadata() else { return false; };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 { return false; }
        }
        meta.is_file()
    })
}

fn resolve_helper(tool: &str, env: impl Fn(&str) -> Option<std::ffi::OsString>,
    installed: impl Fn(&std::path::Path) -> bool) -> Result<PathBuf, String> {
    let key = format!("ONEIRON_CREATION_{}", tool.to_ascii_uppercase());
    if let Some(value) = env(&key).filter(|v| !v.is_empty()) { return Ok(value.into()); }
    #[cfg(target_os = "linux")]
    {
        let file = PathBuf::from("/usr/bin").join(tool);
        if installed(&file) { return Ok(file); }
    }
    let path = env("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&path).filter(|dir| !dir.as_os_str().is_empty());
    #[cfg(target_os = "macos")]
    let dirs = dirs.chain([PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")]);
    let file = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
    dirs.filter_map(|dir| std::path::absolute(dir.join(&file)).ok()).find(|candidate| installed(candidate))
        .ok_or_else(|| crate::tr_format!("未找到 {tool}，请设置 {key}", "{tool} missing. Set {key}."))
}

// Seek between two consecutive CFR timestamps. Rounding -ss to microseconds
// must not move the first accepted frame one frame past the playhead.
fn seek_seconds(first: i64, rate: f64) -> f64 { (first as f64 - 0.5).max(0.) / rate }

// The producer owns one shared RGBA frame. Views are source rectangles into it; the
// existing GPUI image adapter below consumes a view set only when the UI presents it.
fn frame_views(frame: VideoFrame, view_height: Option<u32>) -> Result<FrameViews, String> {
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
    let frame = Arc::new(frame);
    let whole = PixelRect { x: 0, y: 0, width: frame.width, height: frame.height };
    let Some(view) = view_height.filter(|h| *h < frame.height) else {
        return Ok(vec![FrameView { frame, rect: whole }]);
    };
    // One FFmpeg frame, one PTS. Both the program and camera buttons use these views.
    Ok((0..frame.height / view).map(|i| FrameView {
        frame: frame.clone(), rect: PixelRect { x: 0, y: i * view, width: frame.width, height: view },
    }).collect())
}

#[cfg(test)]
fn view_image(view: &FrameView) -> image::RgbaImage {
    let FrameView { frame, rect } = view;
    let stride = frame.width as usize * 4;
    let row = rect.width as usize * 4;
    let mut pixels = Vec::with_capacity(rect.width as usize * rect.height as usize * 4);
    for y in rect.y..rect.y + rect.height {
        let start = y as usize * stride + rect.x as usize * 4;
        for pixel in frame.rgba[start..start + row].chunks_exact(4) {
            pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    image::RgbaImage::from_raw(rect.width, rect.height, pixels).expect("validated frame region")
}

#[cfg(test)]
fn adapt_views(mut views: FrameViews) -> Pictures {
    if views.len() == 1 {
        let view = views.pop().unwrap();
        if view.rect.x == 0 && view.rect.y == 0 && view.rect.width == view.frame.width && view.rect.height == view.frame.height {
            match Arc::try_unwrap(view.frame) {
                Ok(mut frame) => {
                    let pixels = MediaPreview { width: frame.width, height: frame.height, rgba: std::mem::take(&mut frame.rgba) }
                        .into_bgra().expect("frame bytes validated");
                    return Arc::new([Arc::new(RenderImage::new([image::Frame::new(pixels)]))]);
                }
                Err(frame) => {
                    let pixels = view_image(&FrameView { frame, rect: view.rect });
                    return Arc::new([Arc::new(RenderImage::new([image::Frame::new(pixels)]))]);
                }
            }
        }
        let pixels = view_image(&view);
        return Arc::new([Arc::new(RenderImage::new([image::Frame::new(pixels)]))]);
    }
    views.iter().map(|view| Arc::new(RenderImage::new([image::Frame::new(view_image(view))]))).collect()
}

#[cfg(test)]
fn render_frame(frame: VideoFrame, view_height: Option<u32>) -> Result<Pictures, String> {
    Ok(adapt_views(frame_views(frame, view_height)?))
}

#[cfg(test)]
mod tests;
