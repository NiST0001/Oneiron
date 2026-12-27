//! Local SDR media. FFmpeg decodes RGBA or planar I420 into a bounded channel.
#[cfg(unix)]
use std::os::fd::{AsRawFd as PipeHandle, RawFd};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle as PipeHandle;
use std::{collections::VecDeque, io::{self, Read}, path::{Path, PathBuf},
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
        let source = NEXT_SOURCE.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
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
#[cfg(unix)]
pub(crate) fn nonblocking(fd: RawFd) -> Result<(), String> {
    // Owned pipe descriptors stay alive in the process slot throughout these calls.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(format!("video pipe configuration failed: {}", io::Error::last_os_error()));
    }
    Ok(())
}
#[cfg(windows)]
fn peek_pipe(reader: &impl PipeHandle) -> Result<Option<usize>, String> {
    use std::{ffi::c_void, os::windows::io::RawHandle, ptr::null_mut};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn PeekNamedPipe(pipe: RawHandle, buffer: *mut c_void, size: u32, read: *mut u32,
            available: *mut u32, left: *mut u32) -> i32;
    }
    const ERROR_BROKEN_PIPE: i32 = 109;
    let mut available = 0;
    // Borrow the worker's pipe and query only the byte count, leaving buffered data in place.
    if unsafe { PeekNamedPipe(reader.as_raw_handle(), null_mut(), 0, null_mut(), &mut available, null_mut()) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_BROKEN_PIPE) { return Ok(Some(0)); }
        return Err(format!("video pipe completion unknown: {error}"));
    }
    // A connected but empty pipe is pending. Only a drained, closed pipe yields EOF.
    Ok((available != 0).then_some(available as usize))
}
pub(crate) fn read_pipe(reader: &mut (impl Read + PipeHandle), bytes: &mut [u8]) -> Result<Option<usize>, String> {
    // Each pipe has a single reader, so the bytes observed here stay available until read.
    #[cfg(windows)]
    let bytes = match peek_pipe(reader)? {
        Some(n) if n > 0 => { let len = bytes.len().min(n); &mut bytes[..len] }
        other => return Ok(other),
    };
    match reader.read(bytes) {
        Ok(count) => Ok(Some(count)),
        Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
        Err(error) => Err(format!("video pipe completion unknown: {error}")),
    }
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
#[cfg(windows)]
fn wait_pipes(process: &Process, read_stdout: bool, read_stderr: bool) -> Result<(), String> {
    let out = read_stdout && !process.out_end;
    let err = read_stderr && !process.err_end;
    // Drain successive chunks immediately; only sleep when neither pipe can make progress.
    if out && peek_pipe(process.stdout.as_ref().unwrap())?.is_some()
        || err && peek_pipe(process.stderr.as_ref().unwrap())?.is_some() { return Ok(()); }
    thread::sleep(Duration::from_millis(if out || err { 1 } else { 20 }));
    Ok(())
}
#[cfg(unix)]
fn wait_pipes(process: &Process, read_stdout: bool, read_stderr: bool) -> Result<(), String> {
    let mut fds = [
        libc::pollfd { fd: if read_stdout && !process.out_end { process.stdout.as_ref().unwrap().as_raw_fd() } else { -1 }, events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: if read_stderr && !process.err_end { process.stderr.as_ref().unwrap().as_raw_fd() } else { -1 }, events: libc::POLLIN, revents: 0 },
    ];
    let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 20) };
    if rc < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted { return Err("video pipe poll completion unknown".into()); }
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

#[derive(Clone, Copy, Debug)]
struct Stamp { sequence: u64, seconds: f64 }
#[derive(Default)]
struct Stamps { scanned: usize, timebase: Option<(u64, u64)>, queue: VecDeque<Stamp>, next: u64,
    last_seconds: Option<f64>, expected_format: Option<&'static str> }
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_once(key)?.1.split_whitespace().next()
}
impl Stamps {
    fn consume_lines(&mut self, lines: &mut Vec<u8>, info: VideoInfo) -> Result<(), String> {
        while self.queue.len() < 8 {
            let Some(delta) = lines[self.scanned..].iter().position(|b| *b == b'\n') else {
                self.scanned = lines.len();
                break;
            };
            let end = self.scanned + delta;
            self.line(std::str::from_utf8(&lines[..=end]).map_err(|_| "invalid video diagnostic encoding")?, info)?;
            lines.drain(..=end);
            self.scanned = 0;
        }
        Ok(())
    }
    fn line(&mut self, line: &str, info: VideoInfo) -> Result<(), String> {
        if !line.starts_with("[Parsed_showinfo_") { return Ok(()); }
        if let Some(value) = field(line, "config in time_base:") {
            let (num, den) = value.strip_suffix(',').unwrap_or(value).split_once('/').ok_or("invalid video time base")?;
            let pair = (num.parse::<u64>().map_err(|_| "invalid video time base")?, den.parse::<u64>().map_err(|_| "invalid video time base")?);
            if pair.0 == 0 || pair.1 == 0 || self.timebase.is_some_and(|old| old != pair) { return Err("video time base changed".into()); }
            self.timebase = Some(pair); return Ok(());
        }
        let Some(n) = field(line, " n:") else { return Ok(()); };
        let sequence = n.parse::<u64>().map_err(|_| "invalid video frame identity")?;
        let pts = field(line, " pts:").ok_or("video frame PTS unavailable")?.parse::<i64>().map_err(|_| "invalid video frame PTS")?;
        let (num, den) = self.timebase.ok_or("video time base unavailable")?;
        let seconds = pts as f64 * num as f64 / den as f64;
        let shape = field(line, " s:").ok_or("video frame dimensions unavailable")?;
        let expected = format!("{}x{}", info.width, info.height);
        if sequence != self.next || !seconds.is_finite() || self.last_seconds.is_some_and(|last| seconds < last)
            || shape != expected || field(line, " fmt:") != Some(self.expected_format.unwrap_or("rgba")) || self.queue.len() >= 8 {
            return Err("video frame identity, dimensions, PTS or metadata budget changed".into());
        }
        self.next = self.next.checked_add(1).ok_or("video sequence exhausted")?;
        self.last_seconds = Some(seconds); self.queue.push_back(Stamp { sequence, seconds }); Ok(())
    }
}
fn decode(state: &Shared, source: u64, info: VideoInfo, tx: &SyncSender<VideoFrame>, delivered: &mut u64) -> Result<(), String> {
    let offset = *delivered;
    let mut slot = state.process.lock().map_err(|_| "video process owner poisoned")?;
    let process = slot.as_mut().ok_or("video decoder owner unavailable")?;
    let frame_bytes = info.frame_bytes()?;
    // One spare allocation local to this fixed-size FFmpeg stream.
    let (recycle, spare) = mpsc::sync_channel(1);
    let mut data = Vec::new();
    let mut filled = 0;
    let mut stamps = Stamps { expected_format: Some(info.format.showinfo()), ..Default::default() };
    let mut lines = Vec::new();
    let mut scratch = vec![0u8; 64 * 1024]; let mut failure = None; let mut produced = 0_u64;
    loop {
        let stop = state.stop.load(Ordering::Acquire) || failure.is_some();
        poll_process(process, stop)?;
        let read_stdout = stop || (filled < frame_bytes && (!state.paused.load(Ordering::Acquire) || produced == 0));
        let mut progress = false;
        if !process.out_end && read_stdout {
            // Keep partial reads in their final allocation. On shutdown drain into
            // scratch instead of allocating another full-sized image.
            let dst = if stop { &mut scratch[..] } else {
                if data.is_empty() { data = spare.try_recv().unwrap_or_else(|_| vec![0; frame_bytes]); }
                &mut data[filled..]
            };
            if let Some(n) = read_pipe(process.stdout.as_mut().unwrap(), dst)? {
                if n == 0 { process.out_end = true; }
                else if !stop { filled += n; }
                progress = true;
            }
        }
        // Consume buffered complete lines before reading; metadata and RGBA both backpressure.
        if !stop && failure.is_none() {
            if let Err(error) = stamps.consume_lines(&mut lines, info) { failure = Some(error); }
        }
        let read_stderr = stop || (failure.is_none() && stamps.queue.len() < 8);
        if !process.err_end && read_stderr {
            if let Some(n) = read_pipe(process.stderr.as_mut().unwrap(), &mut scratch)? {
                if n == 0 { process.err_end = true; }
                else if !stop { lines.extend_from_slice(&scratch[..n]); }
                progress = true;
            }
        }
        if !stop && failure.is_none() {
            if let Err(error) = stamps.consume_lines(&mut lines, info) { failure = Some(error); }
            if process.status.is_some() && process.err_end && filled == frame_bytes && stamps.queue.is_empty() {
                failure = Some("video frame has no matching PTS".into());
            }
        }
        if !stop && failure.is_none() && filled == frame_bytes {
            if let Some(stamp) = stamps.queue.pop_front() {
                let pixels = std::mem::take(&mut data);
                filled = 0;
                let frame = match info.format {
                    FrameFormat::Rgba => VideoFrame { source, sequence: offset + stamp.sequence, pts_seconds: stamp.seconds,
                        width: info.width, height: info.height, rgba: pixels, yuv: None, recycle: Some(recycle.clone()) },
                    FrameFormat::Yuv420 => {
                        let cw = (info.width / 2) as usize;
                        let ch = (info.height / 2) as usize;
                        let y_size = info.width as usize * info.height as usize;
                        let uv_size = cw * ch;
                        VideoFrame { source, sequence: offset + stamp.sequence, pts_seconds: stamp.seconds,
                            width: info.width, height: info.height, rgba: Vec::new(), recycle: Some(recycle.clone()),
                            yuv: Some(Yuv420Frame { data: pixels, y_stride: info.width as usize,
                                u_offset: y_size, u_stride: cw, v_offset: y_size + uv_size, v_stride: cw,
                                info: info.yuv.expect("yuv metadata") }) }
                    }
                };
                state.queued.fetch_add(1, Ordering::AcqRel);
                if tx.send(frame).is_ok() { produced += 1; *delivered += 1; state.signal(); }
                else { state.queued.fetch_sub(1, Ordering::AcqRel); }
                progress = true;
            }
        }
        if process.out_end && process.err_end && process.status.is_some() {
            if !stop && failure.is_none() && (filled != 0 || !stamps.queue.is_empty()) {
                failure = Some("video ended with an incomplete frame/PTS pair".into());
            }
            break;
        }
        if !progress { wait_pipes(process, read_stdout && (stop || filled < frame_bytes), read_stderr)?; }
    }
    let status = process.status.unwrap(); *slot = None;
    if let Some(error) = failure { return Err(error); }
    if state.stop.load(Ordering::Acquire) { return Ok(()); }
    if !status.success() || produced == 0 { return Err("video decoder failed or produced no complete frames".into()); }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pipe_distinguishes_idle_buffered_and_drained_after_close() {
        use std::io::Write;
        let (mut reader, mut writer) = io::pipe().unwrap();
        #[cfg(unix)]
        nonblocking(reader.as_raw_fd()).unwrap();
        let mut bytes = [0; 2];
        assert_eq!(read_pipe(&mut reader, &mut bytes).unwrap(), None);
        writer.write_all(b"abc").unwrap();
        assert_eq!(read_pipe(&mut reader, &mut bytes).unwrap(), Some(2));
        assert_eq!(&bytes, b"ab");
        drop(writer);
        assert_eq!(read_pipe(&mut reader, &mut bytes).unwrap(), Some(1));
        assert_eq!(bytes[0], b'c');
        assert_eq!(read_pipe(&mut reader, &mut bytes).unwrap(), Some(0));
    }
    #[test]
    fn frame_layout_uses_real_byte_capacity() {
        assert_eq!(VideoInfo { width: 9000, height: 2000, format: FrameFormat::Rgba, yuv: None }.frame_bytes().unwrap(), 72_000_000);
        assert!(VideoInfo { width: u32::MAX, height: u32::MAX, format: FrameFormat::Rgba, yuv: None }.frame_bytes().is_err());
    }

    #[cfg(feature = "creation")]
    #[test]
    fn composite_vulkan_falls_back_at_the_next_frame_and_leaves_audio_on_cpu() {
        let input: CompositeInput = serde_json::from_value(serde_json::json!({
            "sources": ["a.mp4"], "seeks": [1.25], "graph": "cpu", "gpuGraph": "gpu"
        })).unwrap();
        let state = synthetic_source(&[]);
        let ffmpeg = Path::new("ffmpeg");
        let mut attempts = Vec::new();
        decode_with_fallback(&state.shared, input.gpu_graph.as_deref(), || {}, |gpu, delivered| {
            let command = input.video_command(ffmpeg, gpu, 7, *delivered);
            let args: Vec<_> = command.get_args().map(|s| s.to_str().unwrap()).collect();
            assert!(args.windows(2).any(|p| p == ["-ss", "1.250000"]));
            attempts.push(*delivered);
            if gpu.is_some() {
                assert!(args.windows(4).any(|p| p == ["-init_hw_device", "vulkan=vk", "-filter_hw_device", "vk"]));
                assert!(args.contains(&"gpu,trim=start_frame=7,showinfo=checksum=0[out]"));
                *delivered += 3;
                return Err("device lost".into());
            }
            assert!(!args.contains(&"-init_hw_device"));
            assert!(args.contains(&"cpu,trim=start_frame=10,showinfo=checksum=0[out]"));
            Ok(())
        }).unwrap();
        assert_eq!(attempts, [0, 3]);
        let audio = input.command(ffmpeg, ",asetpts=PTS", 1);
        assert!(audio.get_args().any(|s| s == "cpu,asetpts=PTS[out]"));
        assert!(!audio.get_args().any(|s| s == "-init_hw_device"));
    }

    #[cfg(feature = "creation")]
    #[test]
    #[ignore = "requires local /usr/bin/ffmpeg; uses synthetic colors only"]
    fn creation_monitor_local_composite_preserves_pts_pixels_and_close() {
        use std::time::Instant;
        let input = CompositeInput {
            sources: vec![], decoders: vec![], seeks: vec![], gpu_graph: None,
            graph: "color=red:s=16x8:r=4:d=1[base];color=blue:s=8x8:r=4:d=1[patch];\
                [base][patch]overlay=enable='gte(t,0.5)',setpts=N,format=rgba".into(),
        };
        let mut source = VideoSource::start_composite("/usr/bin/ffmpeg".into(), input, 16, 8, 1).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut count = 0;
        while source.needs_tick(true) {
            assert!(Instant::now() < deadline, "awaiting composite frame {count} or EOF");
            if let Some(frame) = source.poll_frame(Duration::from_millis(count * 250), true).unwrap() {
                assert_eq!(frame.sequence, count);
                assert_eq!(frame.pts_seconds, (count + 1) as f64 / 4.);
                assert_eq!(frame.rgba.len(), 16 * 8 * 4);
                let left = &frame.rgba[..4];
                let right = &frame.rgba[12 * 4..13 * 4];
                assert!(right[0] > 240 && right[2] < 15);
                if count == 0 { assert_eq!(left, right); }
                else { assert!(left[2] > 240 && left[0] < 15); }
                count += 1;
            } else { thread::sleep(Duration::from_millis(2)); }
        }
        source.finish_blocking().unwrap();
        assert_eq!(source.error(), None);
        assert_eq!(count, 3);
        assert!(source.shared.process.lock().unwrap().is_none());
    }

    #[test]
    #[ignore = "requires an explicitly supplied local SDR fixture and system helpers"]
    fn local_ffmpeg_pts_and_close_receipt() {
        use std::time::Instant;
        let path = PathBuf::from(std::env::var_os("ONEIRON_NATIVE_VIDEO_FIXTURE").expect("explicit fixture"));
        let config = || VideoConfig { path: path.clone(), ffmpeg_path: PathBuf::from("/usr/bin/ffmpeg"), ffprobe_path: PathBuf::from("/usr/bin/ffprobe") };
        let mut source = VideoSource::start(config()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let first = loop {
            if let Some(frame) = source.poll_frame(Duration::ZERO, false).unwrap() { break frame; }
            assert!(Instant::now() < deadline, "first decoded frame"); thread::sleep(Duration::from_millis(5));
        };
        assert_eq!((first.sequence, first.width, first.height), (0, 32, 16));
        assert!(source.poll_frame(Duration::from_secs(1000), false).unwrap().is_none());
        assert!(source.poll_frame(Duration::from_secs(1000), true).unwrap().is_none());
        let mut frames = vec![(first.sequence, first.pts_seconds)];
        while frames.len() < 4 {
            if let Some(frame) = source.poll_frame(Duration::from_secs(1002), true).unwrap() {
                assert_eq!(frame.source, first.source); frames.push((frame.sequence, frame.pts_seconds));
            }
            assert!(Instant::now() < deadline, "remaining decoded frames"); thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [0, 1, 2, 3]);
        for (frame, expected) in frames.iter().zip([0.0, 0.2, 0.6, 1.2]) { assert!((frame.1 - expected).abs() < 1e-6); }
        while !source.shared.done.load(Ordering::Acquire) {
            assert!(source.error().is_none()); assert!(Instant::now() < deadline); thread::sleep(Duration::from_millis(5));
        }
        assert!(source.error().is_none());
        source.finish_blocking().unwrap();
        assert!(source.shared.closed.load(Ordering::Acquire));
        assert!(source.shared.process.lock().unwrap().is_none());
        let cfg = config();
        let mut probe = VideoSource::start_worker(move |_, state, _| {
            let one = probe_file(&cfg, state, true)?;
            let two = probe_file(&cfg, state, true)?;
            assert!(Arc::ptr_eq(&one, &two));
            let mut changed = cfg;
            let copy = std::env::temp_dir().join(format!("oneiron-probe-{}.mp4", std::process::id()));
            std::fs::copy(&changed.path, &copy).unwrap();
            changed.path = copy;
            let initial = probe_file(&changed, state, true)?;
            let file = std::fs::OpenOptions::new().write(true).open(&changed.path).unwrap();
            file.set_len(file.metadata().unwrap().len() + 8).unwrap();
            drop(file);
            let updated = probe_file(&changed, state, true)?;
            std::fs::remove_file(&changed.path).unwrap();
            assert!(!Arc::ptr_eq(&initial, &updated));
            Ok(())
        }).unwrap();
        while !probe.shared.done.load(Ordering::Acquire) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        }
        assert!(probe.error().is_none());
        probe.finish_blocking().unwrap();
        let mut blocked = VideoSource::start(config()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        // The first slot is occupied and the second frame is in send().
        while blocked.shared.queued.load(Ordering::Acquire) < 2 {
            assert!(blocked.error().is_none()); assert!(Instant::now() < deadline); thread::sleep(Duration::from_millis(5));
        }
        blocked.finish_blocking().unwrap();
        assert!(!blocked.needs_tick(true));
        assert!(blocked.shared.process.lock().unwrap().is_none());
    }

    fn synthetic_source(points: &[f64]) -> VideoSource {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        let (tx, frames) = mpsc::sync_channel(points.len());
        for (index, &pts_seconds) in points.iter().enumerate() {
            tx.send(VideoFrame { source: 1, sequence: index as u64, pts_seconds,
                width: 1, height: 1, rgba: vec![0; 4], yuv: None, recycle: None }).unwrap();
        }
        drop(tx);
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), paused: AtomicBool::new(false),
            done: AtomicBool::new(true), closed: AtomicBool::new(true), error: Mutex::new(None),
            queued: AtomicUsize::new(points.len()), ready: Mutex::new(None), process: Mutex::new(None) });
        VideoSource { shared, frames: Some(frames), worker: None, next: None, clock: VideoClock::default(), presented: false }
    }

    #[test]
    fn controlled_clock_keeps_future_frame_and_picks_latest_due() {
        let mut source = synthetic_source(&[0.0, 0.033, 0.067, 0.100]);
        assert_eq!(source.poll_frame(Duration::ZERO, true).unwrap().unwrap().pts_seconds, 0.0);
        let latest = source.poll_latest_due(Duration::from_millis(80), true).unwrap().unwrap();
        assert_eq!(latest.pts_seconds, 0.067);
        assert!(source.poll_latest_due(Duration::from_millis(80), true).unwrap().is_none());
        let last = source.poll_latest_due(Duration::from_millis(100), true).unwrap().unwrap();
        assert_eq!(last.pts_seconds, 0.100);
        assert!(source.poll_latest_due(Duration::from_millis(100), true).unwrap().is_none());
    }

    #[test]
    fn variable_frame_rate_holds_future_frames_and_exact_steps_are_not_skipped() {
        let mut source = synthetic_source(&[0.0, 0.040, 0.125]);
        assert_eq!(source.poll_frame(Duration::ZERO, true).unwrap().unwrap().pts_seconds, 0.0);
        let latest = source.poll_latest_due(Duration::from_millis(80), true).unwrap().unwrap();
        assert_eq!(latest.pts_seconds, 0.040);
        assert!(source.poll_latest_due(Duration::from_millis(110), true).unwrap().is_none());
        let last = source.poll_latest_due(Duration::from_millis(130), true).unwrap().unwrap();
        assert_eq!(last.pts_seconds, 0.125);
        let mut exact = synthetic_source(&[0.0, 0.033, 0.067]);
        assert_eq!(exact.poll_frame(Duration::ZERO, true).unwrap().unwrap().pts_seconds, 0.0);
        assert!(exact.poll_frame(Duration::from_millis(20), true).unwrap().is_none());
        assert_eq!(exact.poll_frame(Duration::from_millis(33), true).unwrap().unwrap().pts_seconds, 0.033);
        assert_eq!(exact.poll_frame(Duration::from_millis(67), true).unwrap().unwrap().pts_seconds, 0.067);
    }

    #[test]
    fn automatic_decode_selects_native_backend_and_resumes_software_once() {
        assert_eq!(platform_accelerator("linux", false), None);
        assert_eq!(platform_accelerator("other", true), None);
        let state = synthetic_source(&[]);
        for (os, expected) in [("windows", "d3d11va"), ("macos", "videotoolbox"), ("linux", "cuda")] {
            let chosen = platform_accelerator(os, os == "linux");
            assert_eq!(chosen, Some(expected));
            let config = VideoConfig { path: "fixture.mp4".into(), ffmpeg_path: format!("test-{os}").into(), ffprobe_path: "probe".into() };
            let mut calls = Vec::new();
            let result = adaptive_decode(&config, &state.shared, chosen, |hw, delivered| {
                calls.push((hw.map(str::to_owned), *delivered));
                *delivered += 5;
                Err(if hw.is_some() { "device" } else { "software" }.into())
            });
            assert_eq!(result, Err("software".into()));
            assert_eq!(calls, [(Some(expected.to_owned()), 0), (None, 5)]);
            let mut unavailable = UNAVAILABLE.lock().unwrap();
            assert!(unavailable.contains(&config.ffmpeg_path));
            unavailable.retain(|path| path != &config.ffmpeg_path);
        }
    }

    #[cfg(feature = "creation")]
    #[test]
    fn automatic_decode_keeps_existing_i420_size_codec_and_seek_policy() {
        let config = VideoConfig { path: "fixture.mp4".into(), ffmpeg_path: "test-policy".into(), ffprobe_path: "probe".into() };
        let metadata = br#"{"streams":[{"width":3840,"height":2160,"codec_name":"hevc","pix_fmt":"yuv420p","color_range":"tv","color_primaries":"bt709","color_transfer":"bt709","color_space":"bt709","chroma_location":"left","field_order":"progressive"}],"format":{"duration":"10"}}"#;
        let info = yuv_video_info(metadata).unwrap();
        let native = platform_accelerator(std::env::consts::OS, cfg!(target_os = "linux") && Path::new("/dev/nvidia0").exists());
        assert_eq!(accelerator(&config, info, metadata, 2.), native);
        assert_eq!(accelerator(&config, info, metadata, 2.01), None);
        assert_eq!(accelerator(&config, VideoInfo { width: 1920, ..info }, metadata, 0.), None);
        assert_eq!(accelerator(&config, probe_info(metadata).unwrap(), metadata, 0.), None);
        let h264 = br#"{"streams":[{"codec_name":"h264","duration":"10"}]}"#;
        assert_eq!(accelerator(&config, info, h264, 0.), None);
    }

    #[cfg(feature = "creation")]
    #[test]
    #[ignore = "requires local FFmpeg hardware decode and ONEIRON_CREATION_HW_FIXTURE"]
    fn hardware_yuv_decode_matches_software_on_local_device() {
        use std::time::Instant;
        #[cfg(unix)]
        fn child_cpu_ms() -> f64 {
            let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
            unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut usage); }
            usage.ru_utime.tv_sec as f64 * 1000. + usage.ru_utime.tv_usec as f64 / 1000.
                + usage.ru_stime.tv_sec as f64 * 1000. + usage.ru_stime.tv_usec as f64 / 1000.
        }
        #[cfg(not(unix))]
        fn child_cpu_ms() -> f64 { 0. }
        let path = PathBuf::from(std::env::var_os("ONEIRON_CREATION_HW_FIXTURE").expect("fixture"));
        let hw = std::env::var("ONEIRON_CREATION_HWACCEL").unwrap_or_else(|_| {
            platform_accelerator(std::env::consts::OS, true).expect("native backend").into()
        });
        let config = || VideoConfig {
            path: path.clone(),
            ffmpeg_path: std::env::var_os("ONEIRON_CREATION_FFMPEG").map(PathBuf::from).unwrap_or_else(|| "/usr/bin/ffmpeg".into()),
            ffprobe_path: std::env::var_os("ONEIRON_CREATION_FFPROBE").map(PathBuf::from).unwrap_or_else(|| "/usr/bin/ffprobe".into()),
        };
        let run = |hwaccel: Option<String>| {
            let cpu_before = child_cpu_ms();
            let began = Instant::now();
            let deadline = began + Duration::from_secs(60);
            let mut source = VideoSource::start_inner(config(), 0., true, hwaccel).unwrap();
            let mut first_ms = None;
            let mut first_yuv = None;
            let mut points = Vec::new();
            loop {
                let now = if points.is_empty() { Duration::ZERO } else { Duration::from_secs(100) };
                if let Some(frame) = source.poll_frame(now, true).unwrap() {
                    if first_ms.is_none() {
                        first_ms = Some(began.elapsed().as_secs_f64() * 1000.);
                        first_yuv = frame.yuv.as_ref().map(|yuv| (frame.width, frame.height, yuv.data.clone()));
                    }
                    points.push((frame.sequence, frame.pts_seconds));
                } else if !source.needs_tick(true) {
                    break;
                }
                assert!(Instant::now() < deadline, "timed out awaiting decode");
                std::thread::sleep(Duration::from_millis(1));
            }
            source.finish_blocking().unwrap();
            (points, first_yuv.expect("first frame"), first_ms.unwrap(), began.elapsed().as_secs_f64() * 1000.,
                child_cpu_ms() - cpu_before)
        };
        let (software_points, (sw, sh, software_yuv), software_first, software_total, software_cpu) = run(Some("none".into()));
        let (hardware_points, (hw_w, hh, hardware_yuv), hardware_first, hardware_total, hardware_cpu) = run(Some(hw.clone()));
        assert_eq!((sw, sh), (hw_w, hh));
        assert_eq!(software_points.len(), hardware_points.len());
        for (software, hardware) in software_points.iter().zip(&hardware_points) {
            assert_eq!(software.0, hardware.0);
            assert!((software.1 - hardware.1).abs() < 1e-6, "PTS mismatch at {:?}", software.0);
        }
        let differing = software_yuv.iter().zip(&hardware_yuv).filter(|(a, b)| a != b).count();
        eprintln!("[hwdecode {hw}] frames={} bytes={} differing={} first_sw={software_first:.1}ms first_hw={hardware_first:.1}ms total_sw={software_total:.1}ms total_hw={hardware_total:.1}ms cpu_sw={software_cpu:.1}ms cpu_hw={hardware_cpu:.1}ms",
            hardware_points.len(), hardware_yuv.len(), differing);
        assert_eq!(software_yuv.len(), hardware_yuv.len());
        assert!(differing * 1000 <= hardware_yuv.len(), "hardware output differs in more than 0.1% of bytes");
        let cfg = config();
        let mut fallback = VideoSource::start_worker(move |source, state, tx| {
            let bytes = probe_file(&cfg, state, true)?;
            let info = yuv_video_info(&bytes).unwrap();
            let chosen = accelerator(&cfg, info, &bytes, 0.);
            eprintln!("automatic decoder: {chosen:?}");
            assert!(accelerator(&cfg, info, &bytes, 1e6).is_none());
            adaptive_decode(&cfg, state, Some("invalid_test_device"), |hw, delivered| {
                decode_file(&cfg, source, state, &tx, info, 0., hw, delivered)
            })
        }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut points = Vec::new();
        while fallback.needs_tick(true) {
            let now = if points.is_empty() { Duration::ZERO } else { Duration::from_secs(1000) };
            if let Some(frame) = fallback.poll_frame(now, true).unwrap() {
                points.push((frame.sequence, frame.pts_seconds));
            } else { thread::sleep(Duration::from_millis(1)); }
            assert!(Instant::now() < deadline);
        }
        fallback.finish_blocking().unwrap();
        assert_eq!(points, software_points);
        // A device that fails midstream keeps the prefix; software resumes
        // with the next index and the same timestamps.
        let cfg = config();
        let mut resumed = VideoSource::start_worker(move |source, state, tx| {
            let bytes = probe_file(&cfg, state, true)?;
            let mut delivered = 5;
            decode_file(&cfg, source, state, &tx, yuv_video_info(&bytes).unwrap(), 0., None, &mut delivered)
        }).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut tail = Vec::new();
        while resumed.needs_tick(true) {
            let now = if tail.is_empty() { Duration::ZERO } else { Duration::from_secs(1000) };
            if let Some(frame) = resumed.poll_frame(now, true).unwrap() {
                tail.push((frame.sequence, frame.pts_seconds));
            } else { thread::sleep(Duration::from_millis(1)); }
            assert!(Instant::now() < deadline);
        }
        resumed.finish_blocking().unwrap();
        assert_eq!(tail, software_points[5..]);
        UNAVAILABLE.lock().unwrap().retain(|path| path != &config().ffmpeg_path);
    }

    #[cfg(feature = "creation")]
    #[test]
    fn yuv_probe_accepts_only_declared_even_sdr_i420_files() {
        let metadata = br#"{"streams":[{"width":1920,"height":1080,"pix_fmt":"yuv420p","color_range":"tv","color_primaries":"bt709","color_transfer":"bt709","color_space":"bt709","chroma_location":"left","field_order":"progressive"}]}"#;
        let info = yuv_video_info(metadata).expect("supported metadata");
        assert_eq!(info.format, FrameFormat::Yuv420);
        assert_eq!(info.frame_bytes().unwrap(), 1920 * 1080 * 3 / 2);
        assert_eq!(info.yuv.unwrap().range, YuvRange::Limited);
        for rejected in [
            br#"{"streams":[{"width":1920,"height":1080,"pix_fmt":"yuv422p","color_range":"tv","color_primaries":"bt709","color_transfer":"bt709","color_space":"bt709","chroma_location":"left","field_order":"progressive"}]}"#.as_slice(),
            br#"{"streams":[{"width":1921,"height":1080,"pix_fmt":"yuv420p","color_range":"tv","color_primaries":"bt709","color_transfer":"bt709","color_space":"bt709","chroma_location":"left","field_order":"progressive"}]}"#.as_slice(),
            br#"{"streams":[{"width":1920,"height":1080,"pix_fmt":"yuv420p","color_range":"tv","color_primaries":"bt709","color_transfer":"bt709","color_space":"bt709","chroma_location":"left","field_order":"progressive","tags":{"alpha_mode":"1"}}]}"#.as_slice(),
        ] {
            assert!(yuv_video_info(rejected).is_none());
        }
    }

    #[test]
    fn actual_pts_pairing_and_color_metadata_are_strict() {
        let info = VideoInfo { width: 16, height: 8, format: FrameFormat::Rgba, yuv: None }; let mut stamps = Stamps::default();
        stamps.line("[Parsed_showinfo_2 @ 0x1] config in time_base: 1/1000, frame_rate: 0/0", info).unwrap();
        stamps.line("[Parsed_showinfo_2 @ 0x1] n: 0 pts: 120 pts_time:0.12 fmt:rgba s:16x8", info).unwrap();
        stamps.line("[Parsed_showinfo_2 @ 0x1] n: 1 pts: 180 pts_time:0.18 fmt:rgba s:16x8", info).unwrap();
        assert_eq!(stamps.queue.pop_front().unwrap().seconds, 0.12);
        assert_eq!(stamps.queue.pop_front().unwrap().sequence, 1);
        assert!(stamps.line("[Parsed_showinfo_2 @ 0x1] n: 2 pts: 100 fmt:rgba s:16x8", info).is_err());
        let metadata = br#"{"streams":[{"width":16,"height":8,"color_primaries":"bt709","color_transfer":"bt709","color_space":"bt709"}]}"#;
        assert_eq!(probe_info(metadata).unwrap().frame_bytes().unwrap(), 512);
        let mut burst = Stamps::default();
        let mut diagnostic = vec![b'x'; 70_000];
        burst.consume_lines(&mut diagnostic, info).unwrap();
        diagnostic.extend_from_slice(b"\n[Parsed_showinfo_2 @ 0x1] config in time_base: 1/1000\n");
        burst.consume_lines(&mut diagnostic, info).unwrap();
        assert!(diagnostic.is_empty());
        let mut lines: Vec<u8> = (0..20).flat_map(|n| format!("[Parsed_showinfo_2 @ 0x1] n: {n} pts: {n} fmt:rgba s:16x8\n").into_bytes()).collect();
        burst.consume_lines(&mut lines, info).unwrap();
        assert_eq!(burst.queue.len(), 8);
        for expected in 0..20 {
            assert_eq!(burst.queue.pop_front().unwrap().sequence, expected);
            burst.consume_lines(&mut lines, info).unwrap();
        }
        assert!(lines.is_empty());
        assert!(probe_info(br#"{"streams":[{"width":16,"height":8}]}"#).is_err());
    }
}
