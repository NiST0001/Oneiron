//! Local SDR media. FFmpeg decodes RGBA or planar I420 into a bounded channel.
mod decode;
mod pipes;
#[cfg(test)]
mod tests;

use decode::decode;
use pipes::wait_pipes;
pub(crate) use pipes::read_pipe;
#[cfg(unix)]
pub(crate) use pipes::nonblocking;
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::{collections::VecDeque, path::{Path, PathBuf},
    process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}, mpsc::{self, Receiver, SyncSender}},
    thread::{self, JoinHandle}, time::Duration};
use crate::video_clock::VideoClock;
use gpui_wgpu::video::Yuv420Info;
#[cfg(feature = "creation")]
use gpui_wgpu::video::{ChromaSiting, YuvRange, YuvTransfer};

pub struct VideoConfig { pub path: PathBuf, pub ffmpeg_path: PathBuf, pub ffprobe_path: PathBuf }
#[cfg(feature = "creation")]
#[derive(Clone, serde::Deserialize)]
pub(crate) struct CompositeInput {
    pub sources: Vec<PathBuf>,
    #[serde(default)]
    pub decoders: Vec<Option<String>>,
    #[serde(default)]
    pub seeks: Vec<Option<f64>>,
    pub graph: String,
    #[serde(default, rename = "gpuGraph")]
    pub gpu_graph: Option<String>,
}
#[cfg(feature = "creation")]
impl CompositeInput {
    pub(crate) fn command(&self, ffmpeg: &Path, tail: &str, filter_threads: usize) -> Command {
        self.graph_command(ffmpeg, tail, filter_threads, None)
    }
    fn video_command(&self, ffmpeg: &Path, gpu: Option<&str>, first: i64, delivered: u64) -> Command {
        // Trim after compositing to preserve absolute PTS across a device failure.
        let start = i128::from(first) + i128::from(delivered);
        self.graph_command(ffmpeg, &format!(",trim=start_frame={start},showinfo=checksum=0"), 4, gpu)
    }
    fn graph_command(&self, ffmpeg: &Path, tail: &str, filter_threads: usize, gpu: Option<&str>) -> Command {
        let mut command = ffmpeg_command(ffmpeg);
        if gpu.is_some() { command.args(["-init_hw_device", "vulkan=vk", "-filter_hw_device", "vk"]); }
        command.args(["-filter_complex_threads"]).arg(filter_threads.to_string());
        // Keep the original media clock and keyframe preroll. The graph samples on the sequence grid.
        if !self.seeks.is_empty() { command.args(["-copyts", "-start_at_zero"]); }
        for (index, source) in self.sources.iter().enumerate() {
            command.args(["-threads", "1", "-protocol_whitelist", "file"]);
            if let Some(Some(t)) = self.seeks.get(index) && *t > 0. {
                command.args(["-noaccurate_seek", "-ss"]).arg(format!("{t:.6}"));
            }
            if let Some(Some(decoder)) = self.decoders.get(index) { command.args(["-c:v", decoder]); }
            file_input(&mut command, source);
        }
        let graph = gpu.unwrap_or(&self.graph);
        command.arg("-filter_complex").arg(format!("{graph}{tail}[out]")).args(["-map", "[out]"]);
        command
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameFormat { Rgba, Yuv420 }

impl FrameFormat {
    fn showinfo(self) -> &'static str {
        match self { Self::Rgba => "rgba", Self::Yuv420 => "yuv420p" }
    }
}

pub struct Yuv420Frame {
    pub data: Vec<u8>,
    pub y_stride: usize, pub u_offset: usize, pub u_stride: usize,
    pub v_offset: usize, pub v_stride: usize,
    pub info: Yuv420Info,
}

pub struct VideoFrame {
    pub source: u64, pub sequence: u64, pub pts_seconds: f64,
    pub width: u32, pub height: u32, pub rgba: Vec<u8>,
    pub yuv: Option<Yuv420Frame>,
    pub(crate) recycle: Option<SyncSender<Vec<u8>>>,
}

impl Drop for VideoFrame {
    fn drop(&mut self) {
        // Only the final owner (including the texture and recent-frame cache)
        // can return this allocation. Never wait for the decoder on the UI thread.
        if let Some(recycle) = &self.recycle {
            let pixels = match &mut self.yuv { Some(yuv) => &mut yuv.data, None => &mut self.rgba };
            if !pixels.is_empty() { let _ = recycle.try_send(std::mem::take(pixels)); }
        }
    }
}

struct Process {
    child: Child, stdout: Option<ChildStdout>, stderr: Option<ChildStderr>,
    out_end: bool, err_end: bool, status: Option<ExitStatus>, killed: bool,
}
struct Shared {
    stop: AtomicBool, paused: AtomicBool, done: AtomicBool, closed: AtomicBool,
    error: Mutex<Option<String>>, queued: AtomicUsize, ready: Mutex<Option<std::task::Waker>>,
    // The controller retains the exact process and pipes, including if the worker panics.
    process: Mutex<Option<Process>>,
}
impl Shared {
    fn signal(&self) {
        let waiter = self.ready.lock().unwrap().take();
        if let Some(waker) = waiter { waker.wake(); }
    }
}

pub struct VideoSource {
    shared: Arc<Shared>, frames: Option<Receiver<VideoFrame>>, worker: Option<JoinHandle<()>>,
    next: Option<VideoFrame>, clock: VideoClock, presented: bool,
}
impl VideoSource {
    pub fn start(config: VideoConfig) -> Result<Self, String> {
        Self::start_inner(config, 0., false, None)
    }
    #[cfg(all(test, feature = "creation"))]
    pub(crate) fn start_monitor(config: VideoConfig, seek_seconds: f64) -> Result<Self, String> {
        Self::start_inner(config, seek_seconds, false, None)
    }
    #[cfg(feature = "creation")]
    pub(crate) fn start_monitor_yuv(config: VideoConfig, seek_seconds: f64) -> Result<Self, String> {
        Self::start_inner(config, seek_seconds, true, None)
    }
    #[cfg(feature = "creation")]
    pub(crate) fn start_composite(ffmpeg: PathBuf, input: CompositeInput, width: u32, height: u32, first: i64) -> Result<Self, String> {
        let info = VideoInfo { width, height, format: FrameFormat::Rgba, yuv: None };
        info.frame_bytes()?;
        Self::start_worker(move |source, state, tx| {
            decode_with_fallback(state, input.gpu_graph.as_deref(), || {}, |gpu, delivered| {
                let command = input.video_command(&ffmpeg, gpu, first, *delivered);
                decode_raw(command, state, source, info, "rgba", &tx, delivered)
            })
        })
    }
    fn start_inner(config: VideoConfig, seek_seconds: f64, allow_yuv: bool, hwaccel: Option<String>) -> Result<Self, String> {
        for path in [&config.path, &config.ffmpeg_path, &config.ffprobe_path] {
            if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) { return Err("video requires explicit absolute file/helper paths".into()); }
        }
        if !std::fs::metadata(&config.path).map_err(|e| format!("video source unavailable: {e}"))?.is_file() {
            return Err("video source must be a local regular file".into());
        }
        Self::start_worker(move |source, state, tx| run_worker(&config, source, state, tx, seek_seconds, allow_yuv, hwaccel))
    }
    fn start_worker(run: impl FnOnce(u64, &Shared, SyncSender<VideoFrame>) -> Result<(), String> + Send + 'static) -> Result<Self, String> {
        static NEXT_SOURCE: AtomicU64 = AtomicU64::new(1);
        let source = NEXT_SOURCE.try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .map_err(|_| "video source identity exhausted")?;
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), paused: AtomicBool::new(false),
            done: AtomicBool::new(false), closed: AtomicBool::new(true), error: Mutex::new(None), ready: Mutex::new(None), queued: AtomicUsize::new(0), process: Mutex::new(None) });
        let (tx, frames) = mpsc::sync_channel(1);
        let state = shared.clone();
        let worker = thread::Builder::new().name("oneiron-video-decode".into()).spawn(move || {
            let result = run(source, &state, tx);
            if let Err(error) = result { if let Ok(mut slot) = state.error.lock() { *slot = Some(error); } }
            let closed = state.process.lock().is_ok_and(|slot| slot.is_none());
            state.closed.store(closed, Ordering::Release);
            state.done.store(true, Ordering::Release);
            state.signal();
        }).map_err(|e| format!("video worker unavailable: {e}"))?;
        Ok(Self { shared, frames: Some(frames), worker: Some(worker), next: None, clock: VideoClock::default(), presented: false })
    }
    pub fn poll_frame(&mut self, now: Duration, playing: bool) -> Result<Option<VideoFrame>, String> {
        self.shared.paused.store(!playing, Ordering::Release);
        self.clock.settle(now, playing);
        if let Some(error) = self.error() { return Err(error); }
        if self.next.is_none() { self.next = self.receive(); }
        let Some(frame) = &self.next else { return Ok(None); };
        if !self.clock.due(now, playing, frame.pts_seconds)? { return Ok(None); }
        self.presented = true;
        Ok(self.next.take())
    }
    fn receive(&mut self) -> Option<VideoFrame> {
        let frame = self.frames.as_ref()?.try_recv().ok()?;
        self.shared.queued.fetch_sub(1, Ordering::AcqRel);
        Some(frame)
    }

    // Read ahead on the paused composite without advancing its presentation clock.
    #[cfg(feature = "creation")]
    pub(crate) fn take_ready(&mut self) -> Option<VideoFrame> {
        self.next.take().or_else(|| self.receive())
    }

    #[cfg(feature = "creation")]
    pub(crate) fn anchor_cached(&mut self, pts: f64) -> Result<(), String> {
        self.clock = VideoClock::default();
        self.clock.due(Duration::ZERO, true, pts)?;
        self.presented = true;
        Ok(())
    }

    pub fn needs_tick(&self, playing: bool) -> bool {
        self.frames.is_some() && (!self.presented || playing)
            && (!self.shared.done.load(Ordering::Acquire) || self.next.is_some() || self.shared.queued.load(Ordering::Acquire) > 0)
    }
    /// Sequential playback keeps only the newest frame already due at `now` and leaves
    /// the future frame in the next slot. The wallpaper keeps its per-frame `poll_frame`.
    #[cfg(any(test, feature = "creation"))]
    pub(crate) fn poll_latest_due(&mut self, now: Duration, playing: bool) -> Result<Option<VideoFrame>, String> {
        let mut latest = None;
        while let Some(frame) = self.poll_frame(now, playing)? { latest = Some(frame); }
        Ok(latest)
    }
    pub fn error(&self) -> Option<String> {
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) && !self.shared.done.load(Ordering::Acquire) {
            return Some("video worker stopped without a completion receipt".into());
        }
        match self.shared.error.lock() { Ok(error) => error.clone(), Err(_) => Some("video error state unavailable".into()) }
    }
    #[cfg(feature = "creation")]
    pub(crate) fn poll_prime(&mut self) -> Result<Option<VideoFrame>, String> {
        self.clock = VideoClock::default();
        self.poll_frame(Duration::ZERO, true)
    }

    #[cfg(feature = "creation")]
    pub(crate) fn next_pts(&self) -> Option<f64> { self.next.as_ref().map(|frame| frame.pts_seconds) }

    #[cfg(feature = "creation")]
    pub(crate) fn data_ready(&mut self, waker: &std::task::Waker) -> bool {
        let mut waiter = self.shared.ready.lock().unwrap();
        if self.shared.done.load(Ordering::Acquire) || self.shared.queued.load(Ordering::Acquire) != 0 { return true; }
        *waiter = Some(waker.clone());
        false
    }

    pub(crate) fn request_stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        // Disconnect before joining: a paused consumer may leave the
        // decoder asleep in send() with a full one-frame channel.
        self.frames = None;
        self.next = None;
    }

    #[cfg(feature = "creation")]
    pub(crate) fn worker_finished(&self) -> bool { self.worker.as_ref().is_none_or(JoinHandle::is_finished) }

    pub fn finish_blocking(&mut self) -> Result<(), String> {
        self.request_stop();
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| "video worker panicked; original process resources retained".to_string())?;
        }
        if !self.shared.closed.load(Ordering::Acquire) { return Err("video process/stdio completion unknown; resources retained".into()); }
        Ok(())
    }
}
impl Drop for VideoSource {
    fn drop(&mut self) {
        if let Err(error) = self.finish_blocking() {
            eprintln!("[oneiron-native] {error}; video owner retained");
            // The worker has joined. Keep its actual process/pipe holder
            // alive on an unknown close without blocking the dropping thread.
            std::mem::forget(self.shared.clone());
        }
    }
}

#[derive(Clone, Copy)]
struct VideoInfo { width: u32, height: u32, format: FrameFormat, yuv: Option<Yuv420Info> }
impl VideoInfo {
    fn frame_bytes(self) -> Result<usize, String> {
        if self.width == 0 || self.height == 0 { return Err("empty video frame".into()); }
        let pixels = self.width as usize * self.height as usize;
        let bytes = match self.format {
            FrameFormat::Rgba => pixels.checked_mul(4),
            FrameFormat::Yuv420 => (pixels / 4).checked_mul(6),
        };
        bytes.filter(|&size| size <= isize::MAX as usize).ok_or_else(|| "video frame size overflow".into())
    }
}
fn probe_info(bytes: &[u8]) -> Result<VideoInfo, String> {
    let json: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| "invalid video probe response")?;
    let streams = json["streams"].as_array().filter(|s| s.len() == 1).ok_or("video requires one selected video stream")?;
    let s = &streams[0];
    let dimension = |key| s[key].as_u64().and_then(|v| u32::try_from(v).ok()).ok_or("video dimensions unavailable".to_string());
    let info = VideoInfo { width: dimension("width")?, height: dimension("height")?, format: FrameFormat::Rgba, yuv: None }; info.frame_bytes()?;
    if s["color_primaries"].as_str() != Some("bt709")
        || !matches!(s["color_transfer"].as_str(), Some("bt709" | "iec61966-2-1"))
        || !matches!(s["color_space"].as_str(), Some("bt709" | "gbr" | "rgb")) {
        return Err("video requires declared SDR BT.709/sRGB color metadata; HDR or unknown color is unsupported".into());
    }
    if let Some(data) = s["side_data_list"].as_array() {
        for item in data {
            if let Some(rotation) = item.get("rotation") {
                let rotation = rotation.as_f64().ok_or("invalid video rotation")?;
                if !rotation.is_finite() || rotation.rem_euclid(360.0) != 0.0 { return Err("rotated video is unsupported in this preview".into()); }
            }
        }
    }
    Ok(info)
}

#[cfg(feature = "creation")]
fn yuv_video_info(bytes: &[u8]) -> Option<VideoInfo> {
    let json: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let s = json["streams"].as_array()?.first()?;
    if s["pix_fmt"].as_str() != Some("yuv420p") || s["field_order"].as_str() != Some("progressive") { return None; }
    if s["tags"].as_object().is_some_and(|tags| tags.keys().any(|key| matches!(key.as_str(), "alpha_mode" | "ALPHA_MODE"))) { return None; }
    let width = u32::try_from(s["width"].as_u64()?).ok()?;
    let height = u32::try_from(s["height"].as_u64()?).ok()?;
    if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 { return None; }
    let range = match s["color_range"].as_str()? { "tv" => YuvRange::Limited, "pc" => YuvRange::Full, _ => return None };
    let transfer = match s["color_transfer"].as_str()? { "bt709" => YuvTransfer::Bt709, "iec61966-2-1" => YuvTransfer::Srgb, _ => return None };
    let siting = match s["chroma_location"].as_str()? { "left" => ChromaSiting::Left, "topleft" => ChromaSiting::LeftTop, "center" => ChromaSiting::Center, _ => return None };
    if s["color_space"].as_str() != Some("bt709") || s["color_primaries"].as_str() != Some("bt709") { return None; }
    let info = VideoInfo { width, height, format: FrameFormat::Yuv420,
        yuv: Some(Yuv420Info { range, transfer, siting }) };
    info.frame_bytes().ok()?;
    Some(info)
}

fn helper_command(exe: &Path) -> Command {
    let mut c = oneiron_native_dev::background_command(exe);
    c.env_clear().env("LANG", "C").env("LC_ALL", "C")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}
fn ffmpeg_command(exe: &Path) -> Command {
    let mut c = helper_command(exe);
    c.args(["-hide_banner", "-nostdin", "-nostats", "-loglevel", "info"]);
    c
}
fn file_input(command: &mut Command, source: &Path) {
    // A file URL prevents a path from being interpreted as a protocol or command.
    let mut file_url = std::ffi::OsString::from("file:"); file_url.push(source);
    command.arg("-i").arg(file_url);
}
fn spawn_process(state: &Shared, mut command: Command) -> Result<(), String> {
    let mut slot = state.process.lock().map_err(|_| "video process owner poisoned")?;
    if slot.is_some() { return Err("video process owner is occupied".into()); }
    if state.stop.load(Ordering::Acquire) { return Err("video startup cancelled".into()); }
    let child = command.spawn().map_err(|e| format!("video helper spawn failed: {e}"))?;
    state.closed.store(false, Ordering::Release);
    *slot = Some(Process { child, stdout: None, stderr: None, out_end: false, err_end: false, status: None, killed: false });
    let process = slot.as_mut().expect("captured process");
    process.stdout = process.child.stdout.take(); process.stderr = process.child.stderr.take();
    let _out = process.stdout.as_ref().ok_or("video stdout unavailable")?;
    let _err = process.stderr.as_ref().ok_or("video stderr unavailable")?;
    #[cfg(unix)]
    { nonblocking(_out.as_raw_fd())?; nonblocking(_err.as_raw_fd())?; }
    Ok(())
}

fn poll_process(process: &mut Process, stop: bool) -> Result<(), String> {
    if stop && process.status.is_none() && !process.killed {
        match process.child.kill() {
            Ok(()) => process.killed = true,
            Err(error) => {
                process.status = process.child.try_wait().map_err(|e| format!("video wait failed: {e}"))?;
                if process.status.is_none() { return Err(format!("video stop completion unknown: {error}")); }
            }
        }
    }
    if process.status.is_none() { process.status = process.child.try_wait().map_err(|e| format!("video wait completion unknown: {e}"))?; }
    Ok(())
}

fn probe(state: &Shared) -> Result<Vec<u8>, String> {
    let mut slot = state.process.lock().map_err(|_| "video process owner poisoned")?;
    let process = slot.as_mut().ok_or("video probe owner unavailable")?;
    let mut output = Vec::new(); let mut scratch = vec![0u8; 64 * 1024];
    loop {
        let stop = state.stop.load(Ordering::Acquire);
        poll_process(process, stop)?;
        if !process.out_end {
            if let Some(n) = read_pipe(process.stdout.as_mut().unwrap(), &mut scratch)? {
                if n == 0 { process.out_end = true; }
                else if !stop { output.extend_from_slice(&scratch[..n]); }
            }
        }
        if !process.err_end {
            if let Some(n) = read_pipe(process.stderr.as_mut().unwrap(), &mut scratch)? { process.err_end = n == 0; }
        }
        if process.out_end && process.err_end && process.status.is_some() { break; }
        wait_pipes(process, true, true)?;
    }
    let status = process.status.unwrap(); *slot = None;
    if state.stop.load(Ordering::Acquire) { return Ok(Vec::new()); }
    if !status.success() { return Err("video metadata helper failed".into()); }
    Ok(output)
}

// Local to the process. A new edit at the same path must re-probe the file.
#[derive(PartialEq, Eq, Hash)]
struct ProbeKey {
    path: PathBuf, helper: PathBuf, len: u64, modified: std::time::SystemTime,
    #[cfg(unix)] identity: (u64, u64, i64, i64),
    #[cfg(windows)] created: std::time::SystemTime,
}
#[cfg(feature = "creation")]
pub(crate) fn preview_key(input: &str, sources: &[PathBuf]) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    input.hash(&mut hash);
    for path in sources { ProbeKey::file(path, Path::new(""))?.hash(&mut hash); }
    Some(hash.finish())
}

impl ProbeKey {
    fn read(config: &VideoConfig) -> Option<Self> {
        Self::file(&config.path, &config.ffprobe_path)
    }

    fn file(path: &Path, helper: &Path) -> Option<Self> {
        #[cfg(unix)] use std::os::unix::fs::MetadataExt;
        let meta = path.metadata().ok()?;
        Some(Self {
            path: path.into(), helper: helper.into(),
            len: meta.len(), modified: meta.modified().ok()?,
            #[cfg(unix)] identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
            #[cfg(windows)] created: meta.created().ok()?,
        })
    }
}

fn probe_file(config: &VideoConfig, state: &Shared, cache: bool) -> Result<Arc<Vec<u8>>, String> {
    static RECENT: Mutex<VecDeque<(ProbeKey, Arc<Vec<u8>>)>> = Mutex::new(VecDeque::new());
    let key = if cache { ProbeKey::read(config) } else { None };
    if let Some(key) = &key {
        let mut recent = RECENT.lock().unwrap();
        if let Some(i) = recent.iter().position(|(k, _)| k == key) {
            let entry = recent.remove(i).unwrap();
            let bytes = entry.1.clone();
            recent.push_front(entry);
            return Ok(bytes);
        }
    }
    let mut probe_command = helper_command(&config.ffprobe_path);
    probe_command.args(["-protocol_whitelist", "file,pipe", "-format_whitelist", "mov,matroska,avi"]);
    file_input(&mut probe_command, &config.path);
    probe_command.args(["-v", "error", "-select_streams", "v:0", "-show_entries",
        "stream=width,height,codec_name,duration,pix_fmt,color_range,color_primaries,color_transfer,color_space,chroma_location,field_order:stream_side_data=rotation:stream_tags=alpha_mode,ALPHA_MODE:format=duration", "-of", "json"]);
    spawn_process(state, probe_command)?;
    let bytes = Arc::new(probe(state)?);
    if let Some(key) = key && !bytes.is_empty() && ProbeKey::read(config).as_ref() == Some(&key) {
        let mut recent = RECENT.lock().unwrap();
        recent.retain(|(k, _)| k.path != key.path);
        recent.push_front((key, bytes.clone()));
        recent.truncate(32);
    }
    Ok(bytes)
}

// Reuse the long 4K HEVC policy measured on Linux. FFmpeg selects the
// Windows/macOS device on the first decode, without a separate probe process.
fn platform_accelerator(os: &str, nvidia: bool) -> Option<&'static str> {
    match os {
        "windows" => Some("d3d11va"),
        "macos" => Some("videotoolbox"),
        "linux" if nvidia => Some("cuda"),
        _ => None,
    }
}

// A failed device/driver combination is retired for this FFmpeg in this run.
static UNAVAILABLE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
fn accelerator(config: &VideoConfig, info: VideoInfo, metadata: &[u8], seek: f64) -> Option<&'static str> {
    if info.format != FrameFormat::Yuv420 || u64::from(info.width) * u64::from(info.height) < 3840 * 2160
        || UNAVAILABLE.lock().unwrap().contains(&config.ffmpeg_path) { return None; }
    let json: serde_json::Value = serde_json::from_slice(metadata).ok()?;
    let stream = &json["streams"][0];
    let duration = stream["duration"].as_str().or_else(|| json["format"]["duration"].as_str())?.parse::<f64>().ok()?;
    if stream["codec_name"] != "hevc" || duration - seek < 8. { return None; }
    platform_accelerator(std::env::consts::OS, cfg!(target_os = "linux") && Path::new("/dev/nvidia0").exists())
}

fn run_worker(config: &VideoConfig, source: u64, state: &Shared, tx: SyncSender<VideoFrame>, _seek_seconds: f64, allow_yuv: bool, hwaccel: Option<String>) -> Result<(), String> {
    let metadata = probe_file(config, state, allow_yuv)?;
    if state.stop.load(Ordering::Acquire) { return Ok(()); }
    let rgba_info = probe_info(&metadata)?;
    #[cfg(feature = "creation")]
    let info = if allow_yuv { yuv_video_info(&metadata).unwrap_or(rgba_info) } else { rgba_info };
    #[cfg(not(feature = "creation"))]
    let info = { let _ = allow_yuv; rgba_info };
    let auto = accelerator(config, info, &metadata, _seek_seconds);
    if let Some(hw) = hwaccel { return decode_file(config, source, state, &tx, info, _seek_seconds, Some(&hw), &mut 0); }
    adaptive_decode(config, state, auto, |hw, delivered| {
        decode_file(config, source, state, &tx, info, _seek_seconds, hw, delivered)
    })
}

fn adaptive_decode(config: &VideoConfig, state: &Shared, auto: Option<&str>,
    decode: impl FnMut(Option<&str>, &mut u64) -> Result<(), String>) -> Result<(), String> {
    decode_with_fallback(state, auto, || UNAVAILABLE.lock().unwrap().push(config.ffmpeg_path.clone()), decode)
}

fn decode_with_fallback(state: &Shared, auto: Option<&str>, on_fallback: impl FnOnce(),
    mut decode: impl FnMut(Option<&str>, &mut u64) -> Result<(), String>) -> Result<(), String> {
    let mut delivered = 0;
    let result = decode(auto, &mut delivered);
    if auto.is_none() || result.is_ok() || state.stop.load(Ordering::Acquire)
        || !state.process.lock().is_ok_and(|slot| slot.is_none()) { return result; }
    on_fallback();
    // Restart at the identical seek. Drop the already delivered prefix before
    // showinfo, preserving absolute PTS and the monotonically increasing index.
    decode(None, &mut delivered)
}

fn decode_file(config: &VideoConfig, source: u64, state: &Shared, tx: &SyncSender<VideoFrame>,
    info: VideoInfo, _seek_seconds: f64, hwaccel: Option<&str>, delivered: &mut u64) -> Result<(), String> {
    let mut decode_command = ffmpeg_command(&config.ffmpeg_path);
    decode_command.args(["-threads", "1", "-filter_threads", "4", "-protocol_whitelist", "file,pipe",
        "-format_whitelist", "mov,matroska,avi", "-noautorotate", "-copyts"]);
    // Input-side accurate seek preserves the proxy's absolute sequence PTS with -copyts.
    #[cfg(feature = "creation")]
    if _seek_seconds > 0. { decode_command.arg("-ss").arg(format!("{_seek_seconds:.6}")); }
    if info.format == FrameFormat::Yuv420 && let Some(hw) = hwaccel {
        decode_command.args(["-hwaccel", hw]);
    }
    file_input(&mut decode_command, &config.path);
    let (filter, format) = match info.format {
        FrameFormat::Rgba => ("colorspace=all=bt709:trc=iec61966-2-1:format=yuv444p,format=rgba,showinfo=checksum=0", "rgba"),
        FrameFormat::Yuv420 => ("format=yuv420p,showinfo=checksum=0", "yuv420p"),
    };
    let resume;
    let filter = if *delivered == 0 { filter } else {
        resume = format!("trim=start_frame={delivered},{filter}");
        &resume
    };
    decode_command.args(["-map", "0:v:0", "-an", "-sn", "-dn", "-vf", filter]);
    decode_raw(decode_command, state, source, info, format, tx, delivered)
}
fn decode_raw(mut command: Command, state: &Shared, source: u64, info: VideoInfo, format: &str,
    tx: &SyncSender<VideoFrame>, delivered: &mut u64) -> Result<(), String> {
    command.args(["-fps_mode", "passthrough", "-c:v", "rawvideo", "-threads:v", "1", "-pix_fmt", format, "-f", "rawvideo", "pipe:1"]);
    spawn_process(state, command)?;
    decode(state, source, info, tx, delivered)
}
