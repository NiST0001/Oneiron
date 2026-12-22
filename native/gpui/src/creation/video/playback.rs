//! A visit owns the live composition or cached decoder and its optional audio pipeline. While it drains,
//! keep just the latest requested playhead; the UI never waits for a process to close.
use super::*;
use super::monitor::Interval;
mod audio;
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
    frame: Option<(f64, FrameViews)>,
    muted: bool,
    paused: bool,
    stop: bool,
    finished: bool,
    next: Option<Target>,
    error: Option<String>,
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
            if let Some(visit) = visit.upgrade() { visit.lock().unwrap().stop = true; }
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
                start: 0, width: w as u32, height: h as u32, view_height: None, video,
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
    source.to_string().hash(&mut hasher);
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

impl VideoSurface {
    fn new() -> Self {
        let placeholder = Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::new(1, 1))]));
        let texture = gpui_wgpu::VideoTexture::new(placeholder.id, 1, 1);
        Self(Arc::new(SurfaceInner { placeholder, texture, geometry: Mutex::new(SurfaceGeometry::default()) }))
    }

    fn update(&self, views: &FrameViews) {
        let Some(first) = views.first() else { return; };
        let frame = &first.frame;
        if let Some(yuv) = &frame.yuv {
            let cw = frame.width as usize / 2;
            let ch = frame.height as usize / 2;
            let y_size = frame.width as usize * frame.height as usize;
            let uv_size = cw * ch;
            self.0.texture.update_i420(frame.width, frame.height,
                &yuv.data[..y_size], yuv.y_stride,
                &yuv.data[yuv.u_offset..yuv.u_offset + uv_size], yuv.u_stride,
                &yuv.data[yuv.v_offset..yuv.v_offset + uv_size], yuv.v_stride, yuv.info);
        } else {
            self.0.texture.update_rgba(frame.width, frame.height, &frame.rgba);
        }
        *self.0.geometry.lock().unwrap() = SurfaceGeometry {
            width: frame.width, height: frame.height,
            view_height: first.rect.height, views: views.len() as u32,
        };
    }

    fn clear(&self) { *self.0.geometry.lock().unwrap() = SurfaceGeometry::default(); }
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
    still_source: Option<u64>,
    still_request: Option<(u64, i64)>,
    play_source: Option<(u64, f64)>,
    paused: bool,
    wants_preroll: bool,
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
        self.still_request = None;
        self.play_source = None;
        self.paused = false;
        if let Some(visit) = &self.active {
            let mut slot = visit.lock().unwrap();
            slot.stop = true;
            slot.paused = false;
            slot.frame = None;
        }
    }

    pub(super) fn pause(&mut self) {
        if matches!(self.target, Some(Target::Play { .. })) && self.active.is_some() {
            self.paused = true;
            if let Some(visit) = &self.active { visit.lock().unwrap().paused = true; }
        } else {
            self.interrupt();
        }
    }

    pub(super) fn resume_matching(&mut self, repeat: Option<Interval>) -> bool {
        if !self.paused || self.active.is_none() { return false; }
        let Some(Target::Play { repeat: old, .. }) = self.target else { return false; };
        if old != repeat { self.interrupt(); return false; }
        self.paused = false;
        if let Some(visit) = &self.active { visit.lock().unwrap().paused = false; }
        true
    }

    pub(in crate::creation) fn stop(&mut self) {
        self.interrupt();
        self.started = false;
        self.paused = false;
        self.wants_preroll = false;
        self.image = None;
        if let Some(surface) = &self.surface { surface.clear(); }
        self.stills.clear();
        self.still_source = None;
    }

    pub(super) fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(visit) = &self.active { visit.lock().unwrap().muted = self.muted; }
    }

    // Retarget the same view without dropping the displayed picture or the still cache.
    // The next paint resolves this position against the current recipe or cached movie.
    pub(super) fn seek_still(&mut self, frame: i64) {
        if self.target == Some(Target::Still(frame)) && self.active.is_some() {
            return;
        }
        self.interrupt();
        self.started = false;
        self.wants_preroll = true;
        self.target = Some(Target::Still(frame));
    }

    fn cache_frame(&mut self, key: u64, frame: i64, views: &FrameViews) {
        let bytes = views.first().map_or(0, |view| view.frame.yuv.as_ref().map_or(view.frame.rgba.len(), |yuv| yuv.data.len()));
        self.stills.insert(key, frame, views.clone(), bytes);
    }

    pub(super) fn start(&mut self, first: i64, repeat: Option<Interval>) {
        self.interrupt();
        self.started = false;
        self.paused = false;
        self.wants_preroll = false;
        self.target = Some(Target::Play { first, repeat });
    }

    fn launch(&mut self, source: Source, target: Target, rate: f64, cx: &mut App) {
        if !cx.has_global::<Jobs>() {
            cx.on_app_quit(|cx| {
                let drain = CreationPanel::finish_playback(cx);
                async move { if let Err(error) = drain.await { eprintln!("[oneiron-native] {error}"); } }
            }).detach();
        }
        let retained = cx.default_global::<Jobs>().retained.clone();
        let visit = Arc::new(Mutex::new(Output { retained, muted: self.muted, paused: self.paused, ..Default::default() }));
        self.active = Some(visit.clone());
        let output = visit.clone();
        self.started = true;
        let clock = cx.background_executor().clone();
        let task = cx.background_executor().spawn(async move {
            let wait = || clock.timer(Duration::from_millis(5));
            let result = match source {
                Source::Movie(movie) => play(&movie, target, rate, &output, wait).await,
                Source::Audio(file) => audio::listen(&file, &output, wait).await,
            };
            let mut slot = output.lock().unwrap();
            if let Err(error) = result { slot.error = Some(crate::tr_format!("播放失败：{error}", "Playback failed: {error}")); }
            slot.finished = true;
        });
        let jobs = &mut cx.default_global::<Jobs>().visits;
        jobs.retain(|(_, task)| !task.is_ready());
        jobs.push((Arc::downgrade(&visit), task));
    }

    fn collect(&mut self, seq: &Value, cursor: &mut i64, error: &mut Option<String>) {
        if let Some(pts) = self.receive_frame(error) { *cursor = seconds_to_frames(seq, pts); }
    }

    fn receive_frame(&mut self, error: &mut Option<String>) -> Option<f64> {
        let still = match self.target { Some(Target::Still(frame)) => Some(frame), _ => None };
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
        let play_key = self.play_source;
        let position = taken.map(|(pts, views)| {
            if let Some(frame) = still {
                if let Some((key, _)) = self.still_request.take().filter(|(_, requested)| *requested == frame) {
                    self.cache_frame(key, frame, &views);
                }
            } else if let Some((key, rate)) = play_key {
                self.cache_frame(key, (pts * rate).round() as i64, &views);
            }
            self.surface.get_or_insert_with(VideoSurface::new).update(&views);
            #[cfg(test)]
            { self.image = Some(adapt_views(views)); }
            #[cfg(not(test))]
            { let _ = views; }
            pts
        });
        if finished { self.active = None; }
        position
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
                self.launch(Source::result(asset, path), target, asset["fps"].as_f64().unwrap_or(30.), cx);
            }
            window.request_animation_frame();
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
            if self.started { self.stop(); }
            return;
        }
        let requested = self.target;
        self.collect(seq, cursor, error);
        if let Some(Target::Still(frame)) = self.target
            && self.active.is_none()
            && let Some(source) = source
        {
            let key = source_key(source);
            if self.still_source != Some(key) {
                self.stills.clear();
                self.still_source = Some(key);
            }
            if let Some(views) = self.stills.get(key, frame) {
                self.surface.get_or_insert_with(VideoSurface::new).update(&views);
                #[cfg(test)]
                { self.image = Some(adapt_views(views)); }
                #[cfg(not(test))]
                { let _ = views; }
                self.target = None;
                self.started = false;
                self.still_request = None;
            }
        }
        if self.target.is_none() && self.wants_preroll && self.active.is_none() && let Some(source) = source {
            let cursor = *cursor;
            if cursor >= 0 && cursor < extent(seq)
                && let Ok(movie) = Movie::deserialize(source)
                && !matches!(&movie, Movie::Composite { live } if live.start != cursor) {
                self.wants_preroll = false;
                self.paused = true;
                self.started = true;
                self.target = Some(Target::Play { first: cursor, repeat: None });
                self.play_source = Some((source_key(source), fps(seq)));
                self.launch(Source::Movie(movie), Target::Play { first: cursor, repeat: None }, fps(seq), cx);
            }
        }
        if let Some(target) = self.target {
            // A loop returning to an earlier in-point needs that frame's recipe on the next paint.
            if self.active.is_none() && self.target == requested && let Some(source) = source {
                if let Target::Still(frame) = target {
                    let key = source_key(source);
                    if self.still_source != Some(key) {
                        self.stills.clear();
                        self.still_source = Some(key);
                    }
                    self.still_request = Some((key, frame));
                } else {
                    self.play_source = Some((source_key(source), fps(seq)));
                }
                match Movie::deserialize(source) {
                    Ok(movie) => self.launch(Source::Movie(movie), target, fps(seq), cx),
                    Err(e) => {
                        self.stop();
                        *error = Some(crate::tr_format!("读取播放数据失败：{e}", "Playback data unavailable: {e}"));
                        return;
                    }
                }
            }
            let waiting = !matches!(self.target, Some(Target::Play { .. })) || self.playing() || self.surface.is_none();
            if waiting { window.request_animation_frame(); }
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
                Ok(VideoFrame { width, height, rgba, .. }) => {
                    let pixels = MediaPreview { width, height, rgba }.into_bgra().expect("frame bytes validated");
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

async fn play<F: Future>(movie: &Movie, target: Target, rate: f64, output: &Visit, wait: impl Fn() -> F) -> Result<(), String> {
    let (mut first, repeat) = match target {
        Target::Still(frame) => (frame, None),
        Target::Play { first, repeat, .. } => (first, repeat),
    };
    while !output.lock().unwrap().stop {
        let mut video = movie.video(first, rate)?;
        let result = play_pass(movie, target, first, rate, output, &mut video, &wait).await;
        if let Err(error) = video.finish_blocking() {
            output.lock().unwrap().retained.lock().unwrap().video.push(video);
            return Err(error);
        }
        result?;
        let Some(range) = repeat else { break };
        if matches!(movie, Movie::Composite { live } if range.first < live.start) {
            output.lock().unwrap().next = Some(Target::Play { first: range.first, repeat });
            break;
        }
        first = range.first;
    }
    Ok(())
}

async fn play_pass<F: Future>(movie: &Movie, target: Target, first: i64, rate: f64,
    output: &Visit, video: &mut VideoSource, wait: &impl Fn() -> F) -> Result<(), String> {
    let mut transport = None;
    let mut origin = 0.;
    let mut end = 0.;
    let mut has_first = false;
    let play_target = matches!(target, Target::Play { .. });
    let until = match target {
        Target::Play { repeat: Some(range), .. } => Some((range.last + 1) as f64 / rate),
        _ => None,
    };
    // A monotonic playback clock that stops while paused so both video and audio
    // resume at the exact position instead of counting the idle time.
    let mut active = Duration::ZERO;
    let mut segment: Option<Instant> = None;
    let mut was_playing = false;
    loop {
        let (paused, sound) = {
            let slot = output.lock().unwrap();
            if slot.stop { break; }
            (play_target && slot.paused, play_target && !slot.muted)
        };
        if paused {
            if was_playing {
                let now = active + segment.map_or(Duration::ZERO, |start| start.elapsed());
                if let Some(bus) = &mut transport {
                    match movie.tick(bus, now, false, until) {
                        Ok(_) => {}
                        Err(error) => {
                            let mut slot = output.lock().unwrap();
                            slot.error = Some(crate::tr_format!("{error}，已静音", "{error}, muted"));
                            slot.muted = true;
                        }
                    }
                }
                active = now;
                segment = None;
                was_playing = false;
            }
            wait().await;
            continue;
        }
        if !was_playing {
            segment = Some(Instant::now());
            was_playing = true;
        }
        let now = active + segment.map_or(Duration::ZERO, |start| start.elapsed());
        let elapsed = if let Some(bus) = &mut transport {
            let position = match movie.tick(bus, now, sound, until) {
                Ok(pts) => pts,
                Err(error) => {
                    let mut slot = output.lock().unwrap();
                    slot.error = Some(crate::tr_format!("{error}，已静音", "{error}, muted"));
                    slot.muted = true;
                    continue;
                }
            };
            if until.is_some_and(|limit| position >= limit) { break; }
            if !video.needs_tick(true) && position >= end {
                if let Some(error) = video.error() { return Err(error); }
                break;
            }
            Duration::from_secs_f64((position - origin).max(0.))
        } else { Duration::ZERO };
        let frame = if !play_target {
            video.poll_frame(elapsed, true)?
        } else {
            video.poll_latest_due(elapsed, true)?
        };
        if let Some(frame) = frame {
            let pts = frame.pts_seconds;
            if !has_first {
                if (pts * rate).round() as i64 != first { return Err(crate::tr_format!("未找到第 {first} 帧", "Frame {first} not found")); }
                origin = pts;
                has_first = true;
                transport = Some(Transport::new(pts, now, output.lock().unwrap().retained.clone()));
            }
            end = pts + 1. / rate;
            let view = match movie { Movie::Composite { live } => live.view_height, _ => None };
            let views = frame_views(frame, view)?;
            let mut slot = output.lock().unwrap();
            if slot.stop { break; }
            slot.frame = Some((pts, views));
            if !play_target { break; }
        } else if transport.is_none() && !video.needs_tick(true) {
            return Err(video.error().unwrap_or_else(|| crate::tr_format!("未找到第 {first} 帧", "Frame {first} not found")));
        }
        wait().await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_helpers_respect_per_tool_overrides_and_native_search_paths() {
        let custom = if cfg!(windows) { r"D:\媒体 工具\probe.exe" } else { "/媒体 工具/probe" };
        let env = |key: &str| match key {
            "ONEIRON_CREATION_FFPROBE" => Some(custom.into()),
            "PATH" if cfg!(windows) => Some(r#"D:\missing;"C:\Program Files\媒体""#.into()),
            "PATH" => Some("/usr/bin".into()),
            _ => None,
        };
        assert_eq!(resolve_helper("ffprobe", env, |_| false).unwrap(), PathBuf::from(custom));
        let expected = if cfg!(windows) { r"C:\Program Files\媒体\ffplay.exe" }
            else if cfg!(target_os = "macos") { "/opt/homebrew/bin/ffplay" } else { "/usr/bin/ffplay" };
        let expected = PathBuf::from(expected);
        assert_eq!(resolve_helper("ffplay", env, |file| file == expected.as_path()).unwrap(), expected);
        #[cfg(not(target_os = "linux"))]
        assert!(resolve_helper("ffmpeg", env, |_| false).unwrap_err().contains("ONEIRON_CREATION_FFMPEG"));
    }

    #[test]
    #[ignore = "requires a temporary 96-frame 30000/1001 BT.709 fixture with inter-frame compression"]
    fn creation_monitor_yuv_original_preserves_planes_and_pts() {
        use gpui_wgpu::video::{ChromaSiting, YuvRange, YuvTransfer};
        use std::{thread, time::Instant};
        let path = PathBuf::from(std::env::var_os("ONEIRON_CREATION_SEEK_FIXTURE").unwrap());
        let config = || VideoConfig { path: path.clone(), ffmpeg_path: helper("ffmpeg").unwrap(), ffprobe_path: helper("ffprobe").unwrap() };
        let rate = 30_000. / 1001.;
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut source = VideoSource::start_monitor_yuv(config(), seek_seconds(0, rate)).unwrap();
        let first = loop {
            if let Some(frame) = source.poll_frame(Duration::ZERO, true).unwrap() { break frame; }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        };
        let yuv = first.yuv.as_ref().expect("tagged SDR original uses I420 transfer");
        assert!(first.rgba.is_empty());
        assert_eq!((first.width, first.height, first.sequence), (96, 64, 0));
        assert_eq!(yuv.data.len(), 96 * 64 * 3 / 2);
        assert_eq!((yuv.y_stride, yuv.u_stride, yuv.v_stride), (96, 48, 48));
        assert_eq!((yuv.u_offset, yuv.v_offset), (96 * 64, 96 * 64 + 48 * 32));
        assert_eq!(yuv.info, gpui_wgpu::video::Yuv420Info {
            range: YuvRange::Limited, transfer: YuvTransfer::Bt709, siting: ChromaSiting::LeftTop,
        });
        let mut sequences = vec![first.sequence];
        while source.needs_tick(true) {
            if let Some(frame) = source.poll_frame(Duration::from_secs(100), true).unwrap() {
                assert_eq!(frame.yuv.as_ref().unwrap().data.len(), 96 * 64 * 3 / 2);
                sequences.push(frame.sequence);
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        source.finish_blocking().unwrap();
        assert_eq!(sequences, (0..96).collect::<Vec<_>>());
    }

    #[test]
    #[ignore = "requires a temporary 96-frame 30000/1001 BT.709 fixture with inter-frame compression"]
    fn creation_monitor_local_seek_matches_linear_decode_and_leaves_background_live() {
        use std::{thread, time::Instant};
        let path = PathBuf::from(std::env::var_os("ONEIRON_CREATION_SEEK_FIXTURE").unwrap());
        let config = || VideoConfig { path: path.clone(), ffmpeg_path: helper("ffmpeg").unwrap(), ffprobe_path: helper("ffprobe").unwrap() };
        let mut background = VideoSource::start(config()).unwrap();
        let next = |source: &mut VideoSource, now| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(frame) = source.poll_frame(now, true).unwrap() { return frame; }
                assert!(source.needs_tick(true) && Instant::now() < deadline, "missing frame: {:?}", source.error());
                thread::sleep(Duration::from_millis(1));
            }
        };
        let rate = 30_000. / 1001.;
        let linear = (0..96).map(|i| {
            let frame = next(&mut background, Duration::from_secs(i));
            assert!((frame.pts_seconds * rate - i as f64).abs() < 1e-6);
            frame
        }).collect::<Vec<_>>();
        background.finish_blocking().unwrap();
        let mut background = VideoSource::start(config()).unwrap();
        let wallpaper = next(&mut background, Duration::ZERO);
        let mut times = vec![];
        for i in [0, 87, 1, 29, 30, 31, 60, 95, 47, 8] {
            let start = Instant::now();
            let mut source = VideoSource::start_monitor(config(), seek_seconds(i, rate)).unwrap();
            let frame = next(&mut source, Duration::ZERO);
            times.push(start.elapsed().as_millis());
            assert_ne!(frame.source, wallpaper.source);
            assert_eq!(frame.pts_seconds, linear[i as usize].pts_seconds, "seek {i}");
            assert_eq!(frame.rgba, linear[i as usize].rgba, "pixels {i}");
            source.finish_blocking().unwrap();
        }
        eprintln!("seek to RGBA (ms): {times:?}");
        // A live cut retains the GOP preroll and lets the fps filter select the source frame.
        let live = CompositeInput {
            sources: vec![path.clone()], decoders: vec![], seeks: vec![Some(86. / rate)],
            graph: "[0:V:0]fps=30000/1001:start_time=0,trim=start_frame=87,\
                colorspace=all=bt709:trc=iec61966-2-1:format=yuv444p,format=rgba,setpts=N+87".into(),
        };
        let mut cut = VideoSource::start_composite(helper("ffmpeg").unwrap(), live, linear[0].width, linear[0].height, 0).unwrap();
        for (n, expected) in linear[87..].iter().enumerate() {
            let frame = next(&mut cut, Duration::from_secs(n as u64));
            assert_eq!(frame.pts_seconds, expected.pts_seconds);
            assert_eq!(frame.rgba, expected.rgba, "live frame {}", n + 87);
        }
        cut.finish_blocking().unwrap();
        let second = next(&mut background, Duration::from_secs(1));
        assert_eq!((second.source, second.sequence), (wallpaper.source, 1));
        background.finish_blocking().unwrap();
        let mut beyond = VideoSource::start_monitor(config(), 15.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while beyond.needs_tick(true) && beyond.error().is_none() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        }
        assert!(beyond.error().is_some());
        beyond.finish_blocking().unwrap();
    }

    #[test]
    #[ignore = "local FFmpeg and test-only SDL dummy output"]
    fn creation_monitor_local_direct_layers_loop_pause_and_silent_resume() {
        use std::cell::RefCell;

        let mut data = json!({"live":{"width":16, "height":8,
            "video":{"sources":[], "graph":concat!(
                "color=red:s=16x8:r=20:d=1,format=rgb24[base];",
                "color=blue:s=8x8:r=20:d=1,format=rgba[layer];",
                "[base][layer]overlay=format=rgb:enable='gte(n,9)',settb=1/20,setpts=N,format=rgba"
            )},
            "audio":{"sources":[], "graph":"sine=f=550:r=48000:d=1,pan=stereo|c0=c0|c1=c0"}
        }});
        let run = |movie: &Value, target: Target, limit: usize| {
            let movie = Movie::deserialize(movie).unwrap();
            let visit = Visit::default();
            let began = Instant::now();
            let frames = RefCell::new(Vec::new());
            pollster::block_on(play(&movie, target, 20., &visit, || {
                assert!(began.elapsed() < Duration::from_secs(10));
                let mut slot = visit.lock().unwrap();
                if let Some((pts, views)) = slot.frame.take() {
                    let image = adapt_views(views);
                    let mut shown = frames.borrow_mut();
                    let frame = (pts * 20.).round() as i64;
                    let bgra = image[0].as_bytes(0).unwrap();
                    assert!(bgra[12 * 4 + 2] > 240);
                    assert!(bgra[if frame >= 9 { 0 } else { 2 }] > 240, "layer at {frame}");
                    shown.push(frame);
                    if shown.len() == limit { slot.stop = true; }
                }
                drop(slot);
                std::thread::sleep(Duration::from_millis(3));
                std::future::ready(())
            })).unwrap();
            let slot = visit.lock().unwrap();
            assert!(slot.error.is_none(), "{:?}", slot.error);
            let pending = slot.retained.lock().unwrap();
            assert!(pending.audio.is_empty() && pending.video.is_empty());
            (frames.into_inner(), slot.next)
        };
        let repeat = Some(Interval { first: 4, last: 14 });
        let at = |mut data: Value, start| {
            let live = &mut data["live"];
            live["start"] = json!(start);
            live["video"]["graph"] = json!(format!("{},trim=start_frame={start}", label(&live["video"]["graph"])));
            data
        };
        let (first, next) = run(&at(data.clone(), 6), Target::Play { first: 6, repeat }, 22);
        assert_eq!(first, (6..=14).collect::<Vec<_>>());
        assert_eq!(next, Some(Target::Play { first: 4, repeat }));
        let (played, _) = run(&at(data.clone(), 4), next.unwrap(), 13);
        assert_eq!(played, (4..=14).chain(4..=5).collect::<Vec<_>>());
        data["live"].as_object_mut().unwrap().remove("audio");
        let last = *played.last().unwrap();
        let (resumed, _) = run(&at(data, last), Target::Play { first: last, repeat: None }, 6);
        assert_eq!(resumed, [5, 6, 7, 8, 9, 10]);
    }

    // Encode both the camera and its source frame in each channel. The monitor
    // must present three pictures from the same PTS, even after a non-zero seek.
    #[test]
    #[ignore = "local FFmpeg vstack and SDL dummy mix only"]
    fn creation_monitor_local_switcher_cuts_and_recuts_one_decoded_sheet() {
        use std::cell::RefCell;
        let movie = Movie::deserialize(json!({"live":{"width":16,"height":24,"viewHeight":8,
            "video":{"sources":[],"graph":concat!(
                "nullsrc=s=16x8:r=10:d=1,format=gbrp,geq=r=N+20:g=0:b=0,format=rgba[a];",
                "nullsrc=s=16x8:r=10:d=1,format=gbrp,geq=r=0:g=N+50:b=0,format=rgba[b];",
                "nullsrc=s=16x8:r=10:d=1,format=gbrp,geq=r=0:g=0:b=N+100,format=rgba[c];",
                "[a][b][c]vstack=inputs=3")},
            "audio":{"sources":[],"graph":"sine=f=550:r=48000:d=1,pan=stereo|c0=c0|c1=c0"}
        }})).unwrap();
        let seq = json!({"id":"s","fps":10,"fpsDen":1,"compositions":[{
            "id":"live","start":2,"duration":8,"angles":[{"id":"a"},{"id":"b"},{"id":"c"}],
            "audioId":"b","cuts":[{"at":2,"angleId":"c"},{"at":4,"angleId":"b"}]}]});
        let visit = Visit::default();
        let mut desk = CreationPanel::new(Default::default());
        desk.video.switcher = "live".into();
        desk.video.playback.start(2, None);
        desk.video.playback.active = Some(visit.clone());
        let target = desk.video.playback.target.unwrap();
        let desk = RefCell::new(desk);
        let shown = RefCell::new(Vec::new());
        let began = Instant::now();
        pollster::block_on(play(&movie, target, 10., &visit, || {
            assert!(began.elapsed() < Duration::from_secs(10));
            if visit.lock().unwrap().frame.is_some() {
                let desk = &mut *desk.borrow_mut();
                desk.video.playback.collect(&seq, &mut desk.video.cursor, &mut desk.error);
                assert_eq!(desk.error, None);
                let n = desk.video.cursor;
                let active = desk.program_angle(&seq);
                for (i, base) in [20, 50, 100].into_iter().enumerate() {
                    let image = desk.video.playback.view(i).unwrap();
                    let pixels = image.as_bytes(0).unwrap();
                    assert_eq!(pixels.len(), 16 * 8 * 4);
                    assert_eq!(pixels[2 - i], base + n as u8);
                }
                shown.borrow_mut().push((n, active));
                if n == 7 { visit.lock().unwrap().stop = true; }
            }
            std::thread::sleep(Duration::from_millis(3));
            std::future::ready(())
        })).unwrap();
        assert_eq!(shown.into_inner(), [(2,0),(3,0),(4,2),(5,2),(6,1),(7,1)]);
        let desk = desk.into_inner();
        let mut revised = seq;
        revised["compositions"][0]["cuts"][1]["angleId"] = json!("a");
        let angle = desk.program_angle(&revised);
        assert_eq!(angle, 0);
        assert_eq!(desk.video.playback.view(angle).unwrap().as_bytes(0).unwrap()[2], 27);
        let slot = visit.lock().unwrap();
        assert!(slot.stop && slot.error.is_none());
        let pending = slot.retained.lock().unwrap();
        assert!(pending.audio.is_empty() && pending.video.is_empty());
    }

    #[test]
    #[ignore = "requires a short untagged 64×48 video with audio; SDL dummy output only"]
    fn node_history_plays_an_original_and_its_audio_and_retires_both() {
        let path = PathBuf::from(std::env::var_os("ONEIRON_CREATION_TAKE_FIXTURE").unwrap());
        let visit = Visit::default();
        let now = std::time::Instant::now();
        let wait = || {
            assert!(now.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
            std::future::ready(())
        };
        let asset = json!({"kind":"video","width":64,"height":48,"audioStreams":1});
        let Source::Movie(movie) = Source::result(&asset, &path) else { panic!() };
        let target = Target::Play { first: 0, repeat: None };
        pollster::block_on(play(&movie, target, 10., &visit, wait)).unwrap();
        let Source::Audio(file) = Source::result(&json!({"kind":"audio"}), &path) else { panic!() };
        pollster::block_on(audio::listen(&file, &visit, wait)).unwrap();
        let slot = visit.lock().unwrap();
        assert!(slot.frame.as_ref().unwrap().0 > 0.);
        assert!(slot.error.is_none() && !slot.muted, "{:?}", slot.error);
        let retained = slot.retained.lock().unwrap();
        assert!(retained.audio.is_empty() && retained.video.is_empty());
    }

    #[test]
    fn fractional_seek_keeps_absolute_sequence_pts_and_audio_offset() {
        let seq = json!({"fps":30000, "fpsDen":1001});
        let rate = fps(&seq);
        assert_eq!(seek_seconds(0, rate), 0.);
        for first in [1, 7, 97, 138_089] {
            let seek = seek_seconds(first, rate);
            let pts = first as f64 / rate;
            assert!((first - 1) as f64 / rate < seek && seek < pts);
            assert_eq!(seconds_to_frames(&seq, pts), first);
        }
        let command = audio::audio_command("ffplay".into(), "/project/a b.mp4", 1.001, Some(2.002));
        let args = command.get_args().map(|a| a.to_str().unwrap()).collect::<Vec<_>>();
        assert!(args.contains(&"-nodisp") && args.ends_with(&["-t", "1.001000", "-af", "atrim=start=1.001000:end=2.002000",
            "-ss", "1.001000", "file:/project/a b.mp4"]));
    }

    #[test]
    fn rapid_scrubs_keep_only_the_latest_target_and_ignore_retired_receipts() {
        let seq = json!({"fps":30000,"fpsDen":1001});
        let mut state = VideoState::default();
        state.playback.start(2, Some(Interval { first: 2, last: 12 }));
        let old = Arc::new(Mutex::new(Output::default()));
        state.playback.active = Some(old.clone());
        for at in [80, 230, 7] { state.seek(at); }
        let mut error = None;
        state.playback.collect(&seq, &mut state.cursor, &mut error);
        assert!(old.lock().unwrap().stop && state.playback.active.is_some());
        let views = || frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 0.,
            width: 1, height: 1, rgba: vec![0, 0, 0, 255] , yuv: None }, None).unwrap();
        {
            let mut slot = old.lock().unwrap();
            slot.finished = true;
            slot.frame = Some((1.001, views()));
            slot.error = Some("retired".into());
            slot.muted = true;
        }
        state.playback.collect(&seq, &mut state.cursor, &mut error);
        assert!(state.playback.active.is_none() && state.playback.image.is_none());
        assert!(!state.playback.muted && error.is_none());
        assert_eq!((state.cursor, state.playback.target), (7, Some(Target::Still(7))));
        state.playback.active = Some(Arc::new(Mutex::new(Output {
            frame: Some((7. / fps(&seq), views())), finished: true, ..Default::default()
        })));
        state.playback.collect(&seq, &mut state.cursor, &mut error);
        assert!(state.playback.target.is_none() && state.playback.image.is_some());
        state.seek(9);
        state.stop();
        assert!(state.playback.target.is_none() && state.playback.image.is_none());
    }

    #[test]
    fn one_sheet_advances_all_three_angles_together_and_keeps_the_paused_choice() {
        let mut playback = Playback::default();
        let views = frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 1.,
            width: 1, height: 3, rgba: vec![255,0,0,255, 0,255,0,255, 0,0,255,255] , yuv: None }, Some(1)).unwrap();
        playback.active = Some(Arc::new(Mutex::new(Output { frame: Some((1., views)), ..Default::default() })));
        let mut cursor = 0;
        playback.collect(&json!({"fps":24, "fpsDen":1}), &mut cursor, &mut None);
        playback.pause();
        assert_eq!(cursor, 24);
        for i in [2, 0, 1] { assert_eq!(playback.view(i).unwrap().as_bytes(0).unwrap()[2-i], 255); }
    }

    #[test]
    fn shared_frame_views_share_one_pixel_buffer_until_the_display_adapter_retires_it() {
        let views = frame_views(VideoFrame { source: 1, sequence: 2, pts_seconds: 1.,
            width: 2, height: 2, rgba: vec![255,0,0,255, 255,0,0,255, 0,0,255,255, 0,0,255,255] , yuv: None }, Some(1)).unwrap();
        assert_eq!(views.len(), 2);
        assert!(Arc::ptr_eq(&views[0].frame, &views[1].frame));
        assert_eq!(views[0].rect, PixelRect { x: 0, y: 0, width: 2, height: 1 });
        assert_eq!(views[1].rect, PixelRect { x: 0, y: 1, width: 2, height: 1 });
        let weak = Arc::downgrade(&views[0].frame);
        let pictures = adapt_views(views);
        assert_eq!(pictures.len(), 2);
        assert!(weak.upgrade().is_none());
        assert_eq!(&pictures[0].as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
        assert_eq!(&pictures[1].as_bytes(0).unwrap()[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn video_surface_uploads_the_strip_once_and_exposes_each_camera_view() {
        let mut playback = Playback::default();
        let rgba = vec![128u8; 2 * 6 * 4];
        let views = frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 1., width: 2, height: 6, rgba, yuv: None }, Some(2)).unwrap();
        playback.active = Some(Arc::new(Mutex::new(Output { frame: Some((1., views)), finished: true, ..Default::default() })));
        assert_eq!(playback.receive_frame(&mut None), Some(1.));
        assert!(playback.surface(0).is_some() && playback.surface(2).is_some());
        assert!(playback.surface(3).is_none());
        let inner = &playback.surface.as_ref().unwrap().0;
        assert_eq!(inner.texture.dimensions(), (2, 6));
        assert_eq!(inner.geometry.lock().unwrap().views, 3);
        playback.stop();
        assert!(playback.surface(0).is_none());
    }

    #[test]
    fn playback_frames_populate_the_same_still_cache() {
        let mut playback = Playback::default();
        playback.play_source = Some((42, 24.0));
        let views = frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 1.,
            width: 1, height: 1, rgba: vec![10, 20, 30, 255] , yuv: None }, None).unwrap();
        playback.active = Some(Arc::new(Mutex::new(Output { frame: Some((1., views)), finished: true, ..Default::default() })));
        assert_eq!(playback.receive_frame(&mut None), Some(1.));
        let cached = playback.stills.get(42, 24).unwrap();
        assert_eq!(cached[0].frame.pts_seconds, 1.);
        assert!(playback.image.is_some() && playback.active.is_none());
    }

    #[test]
    fn seek_still_retires_the_visit_without_dropping_the_transition_picture() {
        let visit = Arc::new(Mutex::new(Output::default()));
        let mut playback = Playback::default();
        playback.start(0, None);
        playback.active = Some(visit.clone());
        playback.started = true;
        playback.image = Some(render_frame(VideoFrame { source: 1, sequence: 0, pts_seconds: 1.,
            width: 1, height: 1, rgba: vec![12, 24, 36, 255] , yuv: None }, None).unwrap());
        playback.seek_still(7);
        assert!(visit.lock().unwrap().stop);
        assert_eq!(playback.target, Some(Target::Still(7)));
        assert!(playback.image.is_some());
        assert!(!playback.started);
        let pending = Arc::new(Mutex::new(Output::default()));
        playback.active = Some(pending.clone());
        playback.seek_still(7);
        assert!(Arc::ptr_eq(playback.active.as_ref().unwrap(), &pending));
        assert!(!pending.lock().unwrap().stop);
    }

    #[test]
    fn still_cache_hits_recent_frames_and_respects_its_byte_budget() {
        let mut cache = StillCache::default();
        let views = frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 0.,
            width: 1, height: 1, rgba: vec![0, 0, 0, 255] , yuv: None }, None).unwrap();
        let bytes = views[0].frame.rgba.len();
        cache.insert(11, 7, views.clone(), bytes);
        assert!(cache.get(11, 7).is_some());
        assert!(cache.get(12, 7).is_none());
        cache.insert(11, 8, views.clone(), STILL_CACHE_BYTES);
        assert_eq!(cache.bytes, STILL_CACHE_BYTES);
        assert!(cache.get(11, 7).is_none());
        cache.insert(11, 9, views, STILL_CACHE_BYTES + 1);
        assert_eq!(cache.bytes, STILL_CACHE_BYTES);
        assert!(cache.get(11, 9).is_none());
    }

    #[test]
    fn pause_keeps_the_visit_alive_for_resume_and_stop_retires_it() {
        let visit = Arc::new(Mutex::new(Output::default()));
        let mut playback = Playback::default();
        playback.start(0, None);
        playback.active = Some(visit.clone());
        playback.image = Some(render_frame(VideoFrame { source: 1, sequence: 0, pts_seconds: 1.,
            width: 1, height: 1, rgba: vec![12, 24, 36, 255] , yuv: None }, None).unwrap());
        playback.toggle_mute();
        assert!(visit.lock().unwrap().muted);
        playback.pause();
        assert!(!playback.playing() && !visit.lock().unwrap().stop && visit.lock().unwrap().paused);
        assert!(playback.resume_matching(None));
        assert!(playback.playing() && !visit.lock().unwrap().paused);
        playback.pause();
        assert_eq!(playback.view(0).unwrap().as_bytes(0).unwrap(), &[36, 24, 12, 255]);
        playback.stop();
        assert!(playback.image.is_none() && playback.muted && visit.lock().unwrap().stop);
    }
}
