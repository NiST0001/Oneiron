use super::*;
use std::io;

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
