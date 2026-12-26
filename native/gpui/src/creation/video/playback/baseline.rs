//! Headless baseline harness for the creation viewer. Enable with an explicit
//! manifest so ordinary tests never scan media or spawn helpers.
use super::*;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::future::ready;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
struct Usage {
    self_ms: f64,
    child_ms: f64,
    self_rss_kb: i64,
    child_rss_kb: i64,
}

#[cfg(unix)]
fn timeval_ms(value: libc::timeval) -> f64 {
    value.tv_sec as f64 * 1000. + value.tv_usec as f64 / 1000.
}

#[cfg(unix)]
fn usage() -> Usage {
    let mut own: libc::rusage = unsafe { std::mem::zeroed() };
    let mut children: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe {
        libc::getrusage(libc::RUSAGE_SELF, &mut own);
        libc::getrusage(libc::RUSAGE_CHILDREN, &mut children);
    }
    Usage {
        self_ms: timeval_ms(own.ru_utime) + timeval_ms(own.ru_stime),
        child_ms: timeval_ms(children.ru_utime) + timeval_ms(children.ru_stime),
        self_rss_kb: own.ru_maxrss as i64,
        child_rss_kb: children.ru_maxrss as i64,
    }
}

#[cfg(not(unix))]
fn usage() -> Usage { Usage::default() }

fn emit(label: &str, kind: &str, fields: Value) {
    let mut object = serde_json::Map::new();
    object.insert("benchmark".into(), json!("creation-playback"));
    object.insert("label".into(), json!(label));
    object.insert("kind".into(), json!(kind));
    if let Value::Object(fields) = fields {
        object.extend(fields);
    }
    println!("{}", Value::Object(object));
}

fn config(path: &Path) -> VideoConfig {
    VideoConfig { path: path.to_path_buf(), ffmpeg_path: helper("ffmpeg").unwrap(), ffprobe_path: helper("ffprobe").unwrap() }
}

fn next_frame(source: &mut VideoSource, began: Instant, deadline: Instant) -> Option<VideoFrame> {
    loop {
        let now = Duration::from_secs_f64(began.elapsed().as_secs_f64() * 100.);
        match source.poll_frame(now, true).unwrap() {
            Some(frame) => return Some(frame),
            None if !source.needs_tick(true) => return None,
            None => {
                assert!(Instant::now() < deadline, "timed out awaiting a decoded frame");
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }
}

// Exercise the production handoff up to (but excluding) the atlas/GPU write.
// Use a fast clock and keep the normal recent-frame cache alive throughout.
#[test]
#[ignore = "requires the synthetic playback baseline fixtures"]
fn creation_playback_handoff() {
    let dir = PathBuf::from(std::env::var_os("ONEIRON_PLAYBACK_BASELINE_DIR").unwrap());
    let manifest: Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    for item in ["fixtures", "livePlans"] {
        for entry in manifest[item].as_array().unwrap() {
            let label = entry["label"].as_str().unwrap();
            let rate = entry["fps"].as_f64().unwrap();
            let movie = if let Some(file) = entry["path"].as_str() {
                json!({"file": dir.join(file), "hasAudio": entry["hasAudio"]})
            } else { json!({"live": entry["live"]}) };
            let movie = Movie::deserialize(&movie).unwrap();
            let view_height = match &movie { Movie::Composite { live } => live.view_height, _ => None };
            let mut playback = Playback::default();
            let surface = VideoSurface::new();
            let mut updates = Vec::new();
            let before = usage();
            let began = Instant::now();
            let mut source = movie.video(0, rate).unwrap();
            while let Some(frame) = next_frame(&mut source, began, began + Duration::from_secs(30)) {
                let n = updates.len();
                assert_eq!(frame.sequence, n as u64);
                assert_eq!((frame.pts_seconds * rate).round() as usize, n);
                if item == "fixtures" { assert!(frame.yuv.is_some()); }
                let views = frame_views(frame, view_height).unwrap();
                playback.cache_frame(1, n as i64, &views);
                let start = Instant::now();
                surface.update(&views);
                updates.push(start.elapsed());
            }
            source.finish_blocking().unwrap();
            let elapsed = began.elapsed();
            let after = usage();
            updates.sort_unstable();
            let n = updates.len();
            assert_eq!(n, (rate * entry["duration"].as_f64().unwrap()).round() as usize);
            emit(label, "surface", json!({
                "frames": n, "parent_cpu_ms": after.self_ms - before.self_ms,
                "child_cpu_ms": after.child_ms - before.child_ms, "elapsed_ms": elapsed.as_millis(),
                "update_p95_us": updates[(95 * n).div_ceil(100) - 1].as_secs_f64() * 1e6,
            }));
        }
    }
}

// Measure the real destination of the current pipeline: process start/probe and
// first complete RGBA frame, supply rate, CPU conversion into RenderImage(s),
// and the bytes the GPUI atlas would be asked to store for each picture.
fn measure_decode(label: &str, path: &Path, width: u32, height: u32) {
    let before = usage();
    let began = Instant::now();
    let deadline = began + Duration::from_secs(120);
    let mut source = VideoSource::start_monitor(config(path), 0.0).unwrap();
    let mut first_ms = None;
    let mut first_image_ms = None;
    let mut arrivals = Vec::new();
    let mut frames = 0usize;
    let mut convert = Duration::ZERO;
    let mut bytes = 0usize;
    while let Some(frame) = next_frame(&mut source, began, deadline) {
        let reached = began.elapsed();
        if first_ms.is_none() { first_ms = Some(reached.as_secs_f64() * 1000.); }
        let frame_bytes = frame.rgba.len();
        assert_eq!(frame_bytes, width as usize * height as usize * 4);
        let started = Instant::now();
        let pictures = render_frame(frame, None).unwrap();
        convert += started.elapsed();
        if first_image_ms.is_none() { first_image_ms = Some(began.elapsed().as_secs_f64() * 1000.); }
        bytes += pictures.iter().map(|p| p.as_bytes(0).map_or(0, <[u8]>::len)).sum::<usize>();
        frames += 1;
        arrivals.push(reached.as_secs_f64());
        if frames >= 300 { break; }
    }
    source.finish_blocking().unwrap();
    let total = began.elapsed();
    let after = usage();
    let steady_ms = arrivals.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
    let mut sorted = steady_ms.clone();
    sorted.sort_by(f64::total_cmp);
    let percentile = |p: f64| sorted.get(((sorted.len() as f64 * p).ceil() as usize).saturating_sub(1)).copied().unwrap_or(0.) * 1000.;
    let steady_fps = if let (Some(first), Some(last)) = (arrivals.first(), arrivals.last()) {
        if last > first { (frames.saturating_sub(1)) as f64 / (last - first) } else { 0. }
    } else { 0. };
    emit(label, "decode", json!({
        "frames": frames,
        "width": width, "height": height, "frame_bytes": width as usize * height as usize * 4,
        "start_first_frame_ms": first_ms.unwrap_or(0.),
        "start_first_image_ms": first_image_ms.unwrap_or(0.),
        "total_ms": total.as_secs_f64() * 1000.,
        "steady_fps": steady_fps,
        "interval_p50_ms": percentile(0.5), "interval_p95_ms": percentile(0.95),
        "render_convert_ms": convert.as_secs_f64() * 1000.,
        "render_convert_ms_per_frame": if frames > 0 { convert.as_secs_f64() * 1000. / frames as f64 } else { 0. },
        "upload_candidate_bytes": bytes,
        "upload_candidate_mb_per_s": bytes as f64 / 1_000_000. / total.as_secs_f64(),
        "self_cpu_ms": after.self_ms - before.self_ms,
        "child_cpu_ms": after.child_ms - before.child_ms,
        "self_peak_rss_kb": after.self_rss_kb,
        "child_peak_rss_kb": after.child_rss_kb,
    }));
}

fn measure_seeks(label: &str, path: &Path, rate: f64, targets: &[i64]) {
    let mut times = Vec::new();
    for &target in targets {
        let began = Instant::now();
        let mut source = VideoSource::start_monitor(config(path), seek_seconds(target, rate)).unwrap();
        let frame = &mut source;
        let deadline = began + Duration::from_secs(30);
        let reached = loop {
            let now = Duration::from_secs_f64(began.elapsed().as_secs_f64() * 100.);
            match frame.poll_frame(now, true).unwrap() {
                Some(frame) => {
                    assert_eq!(frame.rgba.len(), frame.width as usize * frame.height as usize * 4);
                    break began.elapsed().as_secs_f64() * 1000.;
                }
                None => {
                    assert!(Instant::now() < deadline, "timed out seeking to {target}");
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
        };
        source.finish_blocking().unwrap();
        times.push(reached);
    }
    let mut sorted = times.clone();
    sorted.sort_by(f64::total_cmp);
    emit(label, "seek", json!({
        "targets": targets, "times_ms": times,
        "p50_ms": sorted[sorted.len() / 2], "max_ms": sorted[sorted.len() - 1],
        "helper_spawns": targets.len() * 2,
    }));
}

// Observe the normal playback clock through the same cache and texture slot as
// the handoff benchmark. Count each sheet once, using its actual I420/RGBA size.
fn measure_play(label: &str, kind: &str, movie: &Value, rate: f64, start: i64, duration: f64, muted: bool) {
    let movie = Movie::deserialize(movie).unwrap();
    let cache = RefCell::new(Playback::default());
    let surface = VideoSurface::new();
    let bytes = Cell::new(0usize);
    let visit = Visit::default();
    visit.lock().unwrap().muted = muted;
    let before = usage();
    let began = Instant::now();
    let limit = Duration::from_secs_f64((duration * 3. + 5.).max(10.));
    let arrivals: RefCell<Vec<(f64, f64)>> = RefCell::new(Vec::new());
    let stop = Cell::new(false);
    let waits = Cell::new(0_u64);
    let timed = Cell::new(0_u64);
    let wait = |delay: Duration| {
        waits.set(waits.get() + 1);
        if !delay.is_zero() { timed.set(timed.get() + 1); }
        let mut slot = visit.lock().unwrap();
        if let Some((pts, views)) = slot.frame.take() {
            cache.borrow_mut().cache_frame(1, (pts * rate).round() as i64, &views);
            surface.update(&views);
            bytes.set(bytes.get() + views[0].frame.as_ref().as_ref().len());
            arrivals.borrow_mut().push((pts, began.elapsed().as_secs_f64() * 1000.));
        }
        if began.elapsed() > limit { slot.stop = true; stop.set(true); }
        drop(slot);
        std::thread::sleep(delay);
        ready(())
    };
    let result = pollster::block_on(play(&movie, Target::Play { first: start, repeat: None }, rate, &visit, wait));
    let total_ms = began.elapsed().as_secs_f64() * 1000.;
    let after = usage();
    let arrivals = arrivals.into_inner();
    let (first_ms, lateness, late_max, intervals) = if let Some(&(first_pts, first_at)) = arrivals.first() {
        let mut late = Vec::new();
        let mut gaps = Vec::new();
        for (index, &(pts, at)) in arrivals.iter().enumerate() {
            late.push(at - (first_at + (pts - first_pts) * 1000.));
            if index > 0 { gaps.push(at - arrivals[index - 1].1); }
        }
        (first_at, late.iter().sum::<f64>() / late.len().max(1) as f64,
            late.iter().copied().fold(f64::NEG_INFINITY, f64::max), gaps)
    } else { (0., 0., 0., vec![]) };
    let first_pts = arrivals.first().map(|a| a.0).unwrap_or(0.);
    let last_pts = arrivals.last().map(|a| a.0).unwrap_or(0.);
    let expected = (duration * rate).round() as i64 - start;
    let missing = (expected - arrivals.len() as i64).max(0);
    let mut sorted = intervals.clone();
    sorted.sort_by(f64::total_cmp);
    let p50 = sorted.get((sorted.len() / 2).saturating_sub(1)).copied().unwrap_or(0.);
    let p95 = sorted.get(((sorted.len() as f64 * 0.95).ceil() as usize).saturating_sub(1)).copied().unwrap_or(0.);
    let effective_fps = if arrivals.len() > 1 {
        let span = arrivals.last().unwrap().1 - arrivals[0].1;
        if span > 0. { (arrivals.len() - 1) as f64 * 1000. / span } else { 0. }
    } else { 0. };
    let wall_after_first = arrivals.last().map(|a| a.1).unwrap_or(0.) - first_ms;
    let media_span = (last_pts - first_pts) * 1000.;
    emit(label, kind, json!({
        "result": result.as_ref().map_err(|e| e.clone()),
        "muted": muted, "start": start, "waits": waits.get(), "timed_waits": timed.get(),
        "unique_frames": arrivals.len(), "expected_frames": expected, "missing_frames": missing,
        "first_frame_ms": first_ms, "total_ms": total_ms,
        "effective_fps": effective_fps, "wall_after_first_ms": wall_after_first, "media_span_ms": media_span,
        "late_mean_ms": lateness, "late_max_ms": late_max,
        "interval_p50_ms": p50, "interval_p95_ms": p95,
        "timed_out": stop.get(),
        "candidate_upload_bytes": bytes.get(),
        "candidate_upload_mb_per_s": bytes.get() as f64 / 1_000_000. / (total_ms / 1000.),
        "self_cpu_ms": after.self_ms - before.self_ms,
        "child_cpu_ms": after.child_ms - before.child_ms,
        "self_peak_rss_kb": after.self_rss_kb,
        "child_peak_rss_kb": after.child_rss_kb,
    }));
}

// Measure the virtual output clock, not physical sound or device latency.
fn measure_audio(label: &str, file: Option<&Path>, live_audio: Option<&Value>) {
    let before = usage();
    let began = Instant::now();
    let mut transport = Transport::new(0.0, Duration::ZERO, Retained::default());
    let live: Option<CompositeInput> = live_audio.map(|audio| serde_json::from_value(audio.clone()).unwrap());
    let path = file.map(|p| p.to_string_lossy().into_owned());
    let mut first_ms = None;
    let mut last_position = 0.;
    let mut error = None;
    while began.elapsed() < Duration::from_millis(1300) {
        let now = began.elapsed();
        let tick = if let Some(input) = &live {
            transport.tick_live(input, now, true, None)
        } else {
            transport.tick(path.as_deref().unwrap(), now, true, None)
        };
        match tick {
            Ok(position) => {
                last_position = position;
                if first_ms.is_none() && position > 0.01 { first_ms = Some(now.as_secs_f64() * 1000.); }
            }
            Err(message) => { error = Some(message); break; }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let elapsed_ms = began.elapsed().as_secs_f64() * 1000.;
    drop(transport);
    let after = usage();
    emit(label, "audio", json!({
        "error": error, "first_audible_ms": first_ms, "position_ms": last_position * 1000.,
        "elapsed_ms": elapsed_ms,
        "self_cpu_ms": after.self_ms - before.self_ms,
        "child_cpu_ms": after.child_ms - before.child_ms,
        "child_peak_rss_kb": after.child_rss_kb,
    }));
}

#[test]
#[ignore = "requires a generated fixture manifest in ONEIRON_PLAYBACK_BASELINE_DIR"]
fn creation_playback_jog() {
    let dir = PathBuf::from(std::env::var_os("ONEIRON_PLAYBACK_BASELINE_DIR").unwrap());
    let manifest: Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    let plan = &manifest["livePlans"][0];
    let movie = Movie::deserialize(json!({"live":plan["live"]})).unwrap();
    let rate = plan["fps"].as_f64().unwrap();
    let visit = Visit::default();
    visit.lock().unwrap().paused = true;
    let mut playback = Playback::default();
    playback.seek_still(0);
    playback.started = true;
    playback.active = Some(visit.clone());
    playback.play_source = Some((1, rate));
    let mut samples = Vec::new();
    let began = Instant::now();
    std::thread::scope(|s| {
        let worker = s.spawn(|| pollster::block_on(play(&movie, Target::Still(0), rate, &visit, ready)));
        let mut decoder = None;
        for frame in 0..=40 {
            let request = Instant::now();
            playback.seek_still(frame);
            let (pts, views) = pollster::block_on(std::future::poll_fn(|cx| {
                let mut slot = visit.lock().unwrap();
                if let Some(picture) = slot.frame.take() { return std::task::Poll::Ready(picture); }
                assert!(!slot.finished, "{:?}", slot.error);
                slot.display_waker = Some(cx.waker().clone());
                std::task::Poll::Pending
            }));
            let elapsed = request.elapsed().as_secs_f64() * 1000.;
            if frame > 0 { samples.push(elapsed); }
            assert_eq!((pts * rate).round() as i64, frame);
            assert_eq!(*decoder.get_or_insert(views[0].frame.source), views[0].frame.source);
        }
        playback.stop();
        worker.join().unwrap().unwrap();
    });
    samples.sort_by(f64::total_cmp);
    emit(plan["label"].as_str().unwrap(), "jog", json!({
        "steps": samples.len(), "decoders": 1, "p50_ms": samples[19], "p95_ms": samples[37],
        "total_ms": began.elapsed().as_secs_f64() * 1000.,
    }));
}

#[test]
#[ignore = "requires a generated fixture manifest in ONEIRON_PLAYBACK_BASELINE_DIR"]
fn creation_playback_baseline() {
    let dir = PathBuf::from(std::env::var_os("ONEIRON_PLAYBACK_BASELINE_DIR")
        .expect("set ONEIRON_PLAYBACK_BASELINE_DIR to the generated media directory"));
    let manifest: Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    for fixture in manifest["fixtures"].as_array().unwrap() {
        let label = fixture["label"].as_str().unwrap();
        let path = dir.join(fixture["path"].as_str().unwrap());
        let width = fixture["width"].as_u64().unwrap() as u32;
        let height = fixture["height"].as_u64().unwrap() as u32;
        let rate = fixture["fps"].as_f64().unwrap();
        let duration = fixture["duration"].as_f64().unwrap();
        measure_decode(label, &path, width, height);
        let targets: Vec<i64> = fixture["seekFrames"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
        measure_seeks(label, &path, rate, &targets);
        let has_audio = fixture["hasAudio"].as_bool().unwrap();
        let cached = json!({"file": path.to_string_lossy(), "hasAudio": has_audio});
        measure_play(label, "cached_silent", &cached, rate, 0, duration, true);
        if has_audio {
            measure_audio(label, Some(&path), None);
        }
    }
    for plan in manifest["livePlans"].as_array().unwrap() {
        let label = plan["label"].as_str().unwrap();
        let rate = plan["fps"].as_f64().unwrap();
        let duration = plan["duration"].as_f64().unwrap();
        let movie = json!({"live": plan["live"].clone()});
        measure_play(label, "live_silent", &movie, rate, 0, duration, true);
        if plan["live"]["audio"].is_object() {
            measure_audio(label, None, Some(&plan["live"]["audio"]));
            if std::env::var("SDL_AUDIODRIVER").as_deref() == Ok("dummy") {
                measure_play(label, "live_dummy", &movie, rate, 0, duration, false);
            }
        }
    }
}
