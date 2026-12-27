//! Optional system SDL2 queue. Keep the device, queued PCM and FFmpeg pipe
//! together across Pause. No callback into Rust, no extra audio worker.
use super::*;
use std::{ffi::c_void, ptr, sync::OnceLock};

const RATE: usize = 48_000;
const BYTES: usize = RATE * 4;
const PERIOD: u16 = 512;
const AUDIO: u32 = 0x10;

// SDL2 SDL_AudioSpec, signed little-endian stereo, interleaved.
#[repr(C)]
struct Spec {
    rate: i32, format: u16, channels: u8, silence: u8, samples: u16, padding: u16,
    size: u32, callback: *const c_void, userdata: *mut c_void,
}
struct Api {
    _lib: libloading::Library,
    init: unsafe extern "C" fn(u32) -> i32,
    quit: unsafe extern "C" fn(u32),
    open: unsafe extern "C" fn(*const i8, i32, *const Spec, *mut Spec, i32) -> u32,
    close: unsafe extern "C" fn(u32),
    pause: unsafe extern "C" fn(u32, i32),
    queued: unsafe extern "C" fn(u32) -> u32,
    queue: unsafe extern "C" fn(u32, *const c_void, u32) -> i32,
    status: unsafe extern "C" fn(u32) -> i32,
}

static DEVICES: Mutex<()> = Mutex::new(());
impl Api {
    fn load() -> Option<Self> {
        #[cfg(target_os = "macos")] let name = "libSDL2-2.0.0.dylib";
        #[cfg(windows)] let name = "SDL2.dll";
        #[cfg(not(any(target_os = "macos", windows)))] let name = "libSDL2-2.0.so.0";
        // The loaded library owns the SDL2 function pointers for their full lifetime.
        unsafe {
            let lib = libloading::Library::new(name).ok()?;
            Some(Self {
                init: *lib.get(b"SDL_InitSubSystem").ok()?, quit: *lib.get(b"SDL_QuitSubSystem").ok()?,
                open: *lib.get(b"SDL_OpenAudioDevice").ok()?, close: *lib.get(b"SDL_CloseAudioDevice").ok()?,
                pause: *lib.get(b"SDL_PauseAudioDevice").ok()?, queued: *lib.get(b"SDL_GetQueuedAudioSize").ok()?,
                queue: *lib.get(b"SDL_QueueAudio").ok()?, status: *lib.get(b"SDL_GetAudioDeviceStatus").ok()?, _lib: lib,
            })
        }
    }
}

pub(super) struct Device {
    api: &'static Api,
    id: u32,
    paused: bool,
    eof: bool,
    written: u64,
    pub(super) meter: meter::Meter,
    partial: usize,
    buffer: Box<[u8]>,
    drained: Option<Duration>,
}
impl Device {
    pub(super) fn open() -> Option<Self> {
        #[cfg(test)]
        if std::env::var("SDL_AUDIODRIVER").as_deref() != Ok("dummy") { return None; }
        static API: OnceLock<Option<Api>> = OnceLock::new();
        let api = API.get_or_init(Api::load).as_ref()?;
        let _guard = DEVICES.lock().unwrap();
        let spec = Spec { rate: RATE as i32, format: 0x8010, channels: 2, samples: PERIOD,
            silence: 0, padding: 0, size: 0, callback: ptr::null(), userdata: ptr::null_mut() };
        // No allowed format changes: SDL performs any device conversion internally.
        let id = unsafe {
            if (api.init)(AUDIO) != 0 { return None; }
            let id = (api.open)(ptr::null(), 0, &spec, ptr::null_mut(), 0);
            if id == 0 { (api.quit)(AUDIO); return None; }
            id
        };
        Some(Self { api, id, paused: true, eof: false, written: 0, partial: 0,
            meter: meter::Meter::default(), buffer: vec![0; BYTES / 10].into_boxed_slice(), drained: None })
    }

    pub(super) fn pause(&mut self) {
        unsafe { (self.api.pause)(self.id, 1); }
        self.paused = true;
    }

    pub(super) fn poll(&mut self, mixer: &mut Child, now: Duration, reports: &mut Reports) -> Result<bool, String> {
        let time = |bytes: u64| reports.origin + bytes as f64 / BYTES as f64;
        let mut queued = unsafe { (self.api.queued)(self.id) } as usize;
        while !self.eof && queued < self.buffer.len() {
            let Some(n) = read_pipe(mixer.stdout.as_mut().unwrap(), &mut self.buffer[self.partial..])? else { break };
            if n == 0 { self.eof = true; break; }
            let total = n + self.partial;
            self.partial = total % 4;
            let bytes = total - self.partial;
            if bytes == 0 { continue; }
            // QueueAudio copies the complete samples before returning.
            if unsafe { (self.api.queue)(self.id, self.buffer.as_ptr().cast(), bytes as u32) } != 0 {
                return Err(crate::i18n::tr("ffplay 无法打开音频设备").into());
            }
            self.meter.queue(&self.buffer[..bytes], self.written, BYTES / 100, time);
            self.buffer.copy_within(bytes..total, 0);
            self.written += bytes as u64;
            queued += bytes;
        }
        if self.paused && (queued >= BYTES / 40 || self.eof) {
            unsafe { (self.api.pause)(self.id, 0); }
            self.paused = false;
        }
        if unsafe { (self.api.status)(self.id) } == 0 { return Err(crate::i18n::tr("ffplay 无法打开音频设备").into()); }
        let left = unsafe { (self.api.queued)(self.id) } as u64;
        let consumed = self.written - left;
        // One device period has left the software queue but may still be audible.
        let drained = self.eof && left == 0 && now.saturating_sub(*self.drained.get_or_insert(now)) >= Duration::from_secs_f64(f64::from(PERIOD) / RATE as f64);
        // SDL takes complete periods. Interpolate only inside the period it
        // already took, so a near-due PTS doesn't spin on the same queue size.
        let earliest = if drained { consumed } else { consumed.saturating_sub(u64::from(PERIOD) * 4) };
        let played = reports.position(now).unwrap_or(reports.origin).clamp(time(earliest), time(consumed));
        reports.anchor = Some((now, played));
        if drained && let Some(status) = mixer.try_wait().map_err(|e| e.to_string())? {
            if !status.success() { return Err(format!("ffmpeg: {status}")); }
            return Ok(false);
        }
        Ok(true)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _guard = DEVICES.lock().unwrap();
        unsafe { (self.api.close)(self.id); (self.api.quit)(AUDIO); }
    }
}
