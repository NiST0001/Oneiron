//! A visit owns the live composition or cached decoder and its optional audio pipeline. While it drains,
//! keep just the latest requested playhead; the UI never waits for a process to close.
use super::*;
use super::monitor::Interval;
mod audio;
mod frames;
mod surface;
use frames::{FrameViews, STILL_CACHE_BYTES, StillCache, frame_views, source_key};
pub(in crate::creation) use surface::{VideoPicture, VideoSurface};
#[cfg(test)]
mod pixels;
#[cfg(test)]
use pixels::{adapt_views, render_frame};
mod preview;
mod scheduler;
use scheduler::play;
#[cfg(test)]
mod baseline;
use audio::Transport;
use crate::background_video::{CompositeInput, VideoConfig, VideoFrame, VideoSource};
use serde::Deserialize;
use gpui::{Task, Window};
use std::{path::PathBuf, process::{Child, Command, Stdio}, sync::{Arc, Mutex, Weak}, time::Duration};

#[derive(Default)]
struct Output {
    peaks: Option<[f32;2]>,
    replacement: Option<(Movie, u64)>,
    adopted: Option<u64>,
    rejected: bool,
    retained: Retained,
    preview: preview::Cache,
    frame: Option<(f64, FrameViews)>,
    muted: bool,
    paused: bool,
    cached_start: bool,
    resume_waker: Option<std::task::Waker>,
    display_waker: Option<std::task::Waker>,
    dirty: bool,
    step_to: Option<i64>,
    jog_head: Option<i64>,
    recent: Option<(u64, StillCache)>,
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
                sources: vec![path.into()], seeks: vec![], decoders: vec![], graph: graph.into(), gpu_graph: None,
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

// Measure distinct timeline frames adopted by the monitor, not worker throughput or display refresh.
#[derive(Default)]
struct PlaybackStats {
    samples: std::collections::VecDeque<Instant>,
    last: Option<i64>,
    dropped: i64,
}

impl PlaybackStats {
    fn sample(&mut self, at: i64, now: Instant, repeat: Option<Interval>) {
        if let Some(last) = self.last.replace(at) {
            if at == last { return; }
            let delta = if at < last {
                repeat.map_or(1, |r| r.last - last + 1 + at - r.first)
            } else { at - last };
            self.dropped += (delta - 1).max(0);
        }
        self.samples.push_back(now);
        while self.samples.len() > 2 && now.duration_since(self.samples[1]) >= Duration::from_secs(1) {
            self.samples.pop_front();
        }
    }

    fn rate(&self) -> Option<f64> {
        let seconds = self.samples.back()?.duration_since(*self.samples.front()?).as_secs_f64();
        (seconds > 0.).then(|| (self.samples.len() - 1) as f64 / seconds)
    }
}

#[derive(Default)]
pub(in crate::creation) struct Playback {
    active: Option<Visit>,
    target: Option<Target>,
    started: bool,
    #[cfg(test)]
    image: Option<pixels::Pictures>,
    surface: Option<VideoSurface>,
    stills: StillCache,
    preview: preview::Cache,
    play_source: Option<(u64, f64)>,
    candidate: Option<Value>,
    pub(super) picture_reply: Option<Result<Value, u64>>,
    parked: Option<Target>,
    stats: PlaybackStats,
    pub(super) peaks: Option<[f32;2]>,
    pub(super) result_pts: f64,
    pub(super) show_stats: bool,
    pub(super) safe_areas: bool,
    pub(super) thirds: bool,
    paused: bool,
    pub(super) muted: bool,
}

impl Playback {
    pub(in crate::creation) fn playing(&self) -> bool { matches!(self.target, Some(Target::Play { .. })) && !self.paused }

    pub(super) fn requested_start(&self) -> Option<i64> {
        if self.started { return None; }
        match self.target? {
            Target::Still(first) | Target::Play { first, .. } => Some(first),
        }
    }

    pub(super) fn running_live(&self) -> bool {
        self.playing() && self.started && self.active.is_some()
    }

    pub(super) fn switching_picture(&self) -> bool { self.candidate.is_some() }

    pub(super) fn resize_start(&self, cursor: i64) -> i64 {
        match self.target {
            Some(Target::Play { repeat: Some(range), .. }) => range.first,
            _ => cursor,
        }
    }

    pub(super) fn replace_picture(&mut self, source: Value) -> bool {
        let Some(visit) = &self.active else { return false };
        let Ok(movie @ Movie::Composite { .. }) = Movie::deserialize(&source) else { return false };
        let mut slot = visit.lock().unwrap();
        if slot.finished || slot.stop { return false; }
        slot.replacement = Some((movie, source_key(&source)));
        self.candidate = Some(source);
        slot.wake_player();
        true
    }

    pub(super) fn needs_source(&self) -> bool { self.requested_start().is_some() }

    pub(super) fn statistics(&self) -> (Option<f64>, i64) { (self.stats.rate(), self.stats.dropped) }

    fn interrupt(&mut self) {
        self.candidate = None;
        self.picture_reply = None;
        self.parked = None;
        self.target = None;
        self.paused = false;
        if let Some(visit) = &self.active {
            let mut slot = visit.lock().unwrap();
            slot.stop();
            if let Some((_, cache)) = slot.recent.take() { self.stills = cache; }
        }
    }

    pub(super) fn pause(&mut self) {
        if let Some(Target::Play { first, .. }) = self.target && !self.started {
            self.restart_still(first);
        } else if let (Some(Target::Play { .. }), Some(visit)) = (self.target, &self.active) {
            self.paused = true;
            let mut slot = visit.lock().unwrap();
            if !slot.paused {
                slot.paused = true;
                slot.wake_player();
            }
        } else {
            self.interrupt();
        }
    }

    pub(super) fn resume_matching(&mut self, first: i64, repeat: Option<Interval>) -> bool {
        if !self.paused || !self.started || self.parked.is_some() { return false; }
        match self.target {
            Some(Target::Still(frame)) if frame == first && repeat.is_none() => {}
            Some(Target::Play { repeat: old, .. }) if old == repeat => {}
            _ => return false,
        }
        let Some(visit) = &self.active else { return false; };
        let mut slot = visit.lock().unwrap();
        if slot.stop || slot.finished { return false; }
        self.stats = PlaybackStats::default();
        self.target = Some(Target::Play { first, repeat });
        self.paused = false;
        slot.resume();
        true
    }

    pub(in crate::creation) fn stop(&mut self) {
        self.interrupt();
        self.started = false;
        self.clear_surface();
        self.stills.clear();
        self.stats = PlaybackStats::default();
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
        if let Some(target) = self.target && let Some(visit) = &self.active {
            if target == Target::Still(frame) { return; }
            if self.started && let Some((key, rate)) = self.play_source {
                let mut slot = visit.lock().unwrap();
                let decoder = self.parked.unwrap_or(target);
                if !slot.stop && !slot.finished {
                    let hit = slot.recent.as_mut().map_or(&mut self.stills, |(_, cache)| cache).get(key, frame);
                    // Stay ahead of the furthest outstanding step. A reverse cache hit
                    // only changes the visible picture; the worker can finish that step.
                    if let Target::Still(previous) = decoder && frame > previous
                        && (frame - *slot.jog_head.get_or_insert(previous)) as f64 <= (rate * 0.5).ceil() {
                        slot.frame = None;
                        slot.step_to = Some(frame);
                        slot.wake_player();
                        self.parked = None;
                    } else if hit.is_some() {
                        slot.paused = true;
                        slot.wake_player();
                        self.parked = (decoder != Target::Still(frame)).then_some(decoder);
                    } else {
                        drop(slot);
                        self.restart_still(frame);
                        return;
                    }
                    drop(slot);
                    self.paused = true;
                    self.target = Some(Target::Still(frame));
                    if let Some(hit) = hit { self.present(hit); }
                    return;
                }
            }
        }
        self.restart_still(frame);
    }

    pub(super) fn restart_still(&mut self, frame: i64) {
        self.interrupt();
        self.started = false;
        self.paused = true;
        self.target = Some(Target::Still(frame));
    }

    #[cfg(test)]
    fn cache_frame(&mut self, key: u64, frame: i64, views: &FrameViews) {
        self.stills.remember(key, frame, views);
    }

    pub(super) fn start(&mut self, first: i64, repeat: Option<Interval>) {
        self.interrupt();
        self.stats = PlaybackStats::default();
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
        let recent = self.play_source.map(|(key, _)| (key, std::mem::take(&mut self.stills)));
        let cached_start = matches!(self.target, Some(Target::Still(_))) && matches!(target, Target::Play { .. });
        let visit = Arc::new(Mutex::new(Output { retained, recent, cached_start, preview: self.preview.clone(), muted: self.muted, paused: self.paused, ..Default::default() }));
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
        let playing = self.target.filter(|_| !self.paused);
        let taken = if slot.stop { None } else {
            self.muted = slot.muted;
            self.peaks = slot.peaks;
            if let Some(message) = slot.error.take() { *error = Some(message); }
            if slot.finished {
                self.target = slot.next.take().filter(|_| self.parked.is_none());
                if self.target.is_some() { self.started = false; }
            }
            slot.frame.take()
        };
        let finished = slot.finished;
        // Both looping and continuous playback confirm a change with its first picture.
        if slot.adopted.is_some() || slot.rejected || finished {
            if let Some(source) = self.candidate.take() {
                self.picture_reply = if slot.adopted.is_some() {
                    Some(Ok(source))
                } else { source["maxSide"].as_u64().map(Err) };
            }
            slot.rejected = false;
        }
        if let Some(key) = slot.adopted.take() && let Some((id, _)) = &mut self.play_source {
            *id = key;
            self.stills.clear();
        }
        if let Some((key, rate)) = self.play_source {
            if let Some((pts, views)) = &taken {
                let at = (pts * rate).round() as i64;
                // Primed stills already entered the visit cache during the jog.
                if let Some((_, cache)) = &mut slot.recent {
                    if !self.paused || self.parked.is_some() { cache.remember(key, at, views); }
                } else { self.stills.remember(key, at, views); }
                if let Some(Target::Play { repeat, .. }) = playing {
                    self.stats.sample(at, Instant::now(), repeat);
                }
            }
            if finished && let Some((_, cache)) = slot.recent.take() { self.stills = cache; }
        }
        drop(slot);
        let position = taken.filter(|_| self.parked.is_none()).map(|(pts, views)| {
            self.present(views);
            pts
        });
        if finished { self.active = None; }
        position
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
        if let Some(pts)=self.receive_frame(error) { self.result_pts=pts; }
        if let Some(target) = self.target && self.active.is_none() {
            self.launch(Source::result(asset, path), target, asset["fps"].as_f64().unwrap_or(30.), window, cx);
        }
        self.surface(0)
    }

    pub(super) fn update(&mut self, source: Option<&Value>, seq: &Value, length: i64, cursor: &mut i64, error: &mut Option<String>,
        window: &mut Window, cx: &mut App) {
        if let Some(Target::Still(frame)) = self.target && (frame != *cursor || frame >= length) {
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
        let Some(target) = self.target else { return; };
        // A loop returning to an earlier in-point needs that frame's recipe on the next paint.
        if self.target != requested {
            window.request_animation_frame();
            return;
        }
        let (None, Some(source)) = (&self.active, source) else { return; };
        match Movie::deserialize(source) {
            Ok(movie) => {
                let rate = fps(seq);
                let target = self.prepare_target(target, source, rate);
                self.launch(Source::Movie(movie), target, rate, window, cx);
            }
            Err(e) => {
                self.stop();
                *error = Some(crate::tr_format!("读取播放数据失败：{e}", "Playback data unavailable: {e}"));
            }
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) { self.stop(); }
}

// Match src/main/creation/programs.ts. Resolve before the decoder clears its environment.
pub(in crate::creation) fn helper(tool: &str) -> Result<PathBuf, String> {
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

#[cfg(test)]
mod tests;

#[cfg(test)]
mod jog_tests {
    use super::*;

    #[test]
    fn reverse_hit_parks_decoder_and_ignores_late_forward_picture() {
        let views = |at: i64| frame_views(VideoFrame { source: 1, sequence: at as u64,
            pts_seconds: at as f64 / 20., width: 1, height: 1, rgba: vec![0; 4], yuv: None, recycle: None }, None).unwrap();
        let mut cache = StillCache::default();
        cache.remember(1, 8, &views(8));
        let visit = Arc::new(Mutex::new(Output { paused: true, jog_head: Some(10),
            recent: Some((1, cache)), ..Default::default() }));
        let mut player = Playback::default();
        player.seek_still(10);
        player.active = Some(visit.clone());
        player.play_source = Some((1, 20.));
        player.started = true;
        player.seek_still(12);
        player.seek_still(8);
        assert!(player.requested_start().is_none() && !player.resume_matching(8, None));
        visit.lock().unwrap().frame = Some((0.6, views(12)));
        assert_eq!(player.receive_frame(&mut None), None);
        player.seek_still(13);
        assert_eq!(visit.lock().unwrap().step_to, Some(13));
        assert!(player.parked.is_none());
    }

    #[test]
    fn monitor_counts_distinct_frames_and_gaps_across_loop() {
        let mut stats = PlaybackStats::default();
        let start = Instant::now();
        for (ms, frame) in [(0, 9), (20, 9), (50, 10), (100, 5), (150, 7)] {
            stats.sample(frame, start + Duration::from_millis(ms), Some(Interval { first: 5, last: 10 }));
        }
        assert_eq!(stats.rate(), Some(20.));
        assert_eq!(stats.dropped, 1);
    }
}
