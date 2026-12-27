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
        range: YuvRange::Limited, transfer: YuvTransfer::Bt709, siting: ChromaSiting::Left,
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
        sources: vec![path.clone()], decoders: vec![], seeks: vec![Some(86. / rate)], gpu_graph: None,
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
#[ignore = "local FFmpeg; no window, disk cache or audio device"]
fn creation_monitor_local_idle_complex_region_is_exact_and_reusable() {
    let movie = |key| Movie::deserialize(json!({"live":{
        "width":16,"height":8,"start":0,
        "preview":{"sources":[], "key":key, "end":7,"length":12},
        "video":{"sources":[], "graph":"testsrc=s=16x8:r=20:d=0.6,format=rgba,hflip,settb=1/20,setpts=N"}
    }})).unwrap();
    let visit = Visit::default();
    visit.lock().unwrap().paused = true;
    let mut frames = preview::Frames::open(&movie("a"), 0, None, 20., &visit).unwrap();
    let begin = Instant::now();
    let next = |frames: &mut preview::Frames, at: i64, origin: i64| {
        let clock = (at > origin).then(|| (origin as f64 / 20., Duration::from_millis(((at - origin) * 50 + 1) as u64)));
        loop {
            if let Some(views) = frames.poll(clock, 20.).unwrap() {
                let frame = views.frame.clone();
                assert!((frame.pts_seconds - at as f64 / 20.).abs() < 1e-6);
                break frame;
            }
            assert!(begin.elapsed() < Duration::from_secs(6));
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let first = next(&mut frames, 0, 0);
    let delay = |d| { assert_eq!(d, Duration::from_millis(250)); std::future::ready(()) };
    pollster::block_on(frames.warm(&visit, 1, 20., &delay)).unwrap();
    assert!(visit.lock().unwrap().frame.is_none());
    let cache = visit.lock().unwrap().preview.clone();
    assert_eq!(cache.lock().unwrap().len(), 7);
    let reference: Vec<_> = (1..12).map(|at| next(&mut frames, at, 0)).collect();
    frames.decoder.take().unwrap().finish_blocking().unwrap();
    let start = Instant::now();
    let range = Some(Interval { first: 2, last: 6 });
    let mut hit = preview::Frames::open(&movie("a"), 2, range, 20., &visit).unwrap();
    assert!(hit.decoder.is_none());
    for at in 2..7 {
        assert!(Arc::ptr_eq(&next(&mut hit, at, 2), &reference[at as usize - 1]));
    }
    assert!(!hit.pending());
    eprintln!("five cached frames without a decoder: {:?}", start.elapsed());
    // A cached prefix reanchors the new decoder, then hands off at the exact cut.
    let mut partial = preview::Frames::open(&movie("a"), 3, None, 20., &visit).unwrap();
    for at in 3..12 {
        let frame = next(&mut partial, at, 3);
        assert_eq!(frame.source == first.source, at < 7);
        assert_eq!(frame.rgba, reference[at as usize - 1].rgba);
    }
    partial.decoder.take().unwrap().finish_blocking().unwrap();
    let mut changed = preview::Frames::open(&movie("b"), 2, range, 20., &visit).unwrap();
    assert_ne!(next(&mut changed, 2, 2).source, first.source);
    changed.decoder.take().unwrap().finish_blocking().unwrap();
}

#[test]
#[ignore = "local FFmpeg; checks a real queued decoder, no audio device"]
fn creation_monitor_local_seek_primes_one_decoder_and_sleeps_until_resume_or_stop() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context as TaskContext, Wake, Waker};
    struct Signal(AtomicUsize);
    impl Wake for Signal {
        fn wake(self: Arc<Self>) { self.0.fetch_add(1, Ordering::Relaxed); }
    }
    let signal = Arc::new(Signal(AtomicUsize::new(0)));
    let waker = Waker::from(signal.clone());
    let mut task = TaskContext::from_waker(&waker);
    let movie = Movie::deserialize(json!({"live":{"width":16,"height":8,"start":7,
        "video":{"sources":[], "graph":"testsrc=s=16x8:r=20:d=1,format=rgba,settb=1/20,setpts=N+7"}
    }})).unwrap();
    let mut playback = Playback::default();
    playback.seek_still(7);
    let visit = Arc::new(Mutex::new(Output { paused: true, ..Default::default() }));
    playback.active = Some(visit.clone());
    playback.started = true;
    let start = Instant::now();
    let mut run = std::pin::pin!(play(&movie, playback.target.unwrap(), 20., &visit, |_| {
        assert!(start.elapsed() < Duration::from_secs(5));
        let mut slot = visit.lock().unwrap();
        if slot.frame.is_some() { slot.paused = true; }
        drop(slot);
        std::thread::sleep(Duration::from_millis(1));
        std::future::ready(())
    }));
    // Before the first decoded picture the task waits on the pipe.
    // A published frame and a parked player must both be observable.
    let poll_picture = |mut f: std::pin::Pin<&mut dyn Future<Output = Result<(), String>>>, cx: &mut TaskContext<'_>| {
        loop {
            assert!(f.as_mut().poll(cx).is_pending());
            if visit.lock().unwrap().frame.is_some() { break; }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    poll_picture(run.as_mut(), &mut task);
    let sample = || {
        let mut slot = visit.lock().unwrap();
        assert!(slot.resume_waker.is_some());
        let (pts, views) = slot.frame.take().unwrap();
        ((pts * 20.).round() as i64, views.frame.source, views.frame.sequence)
    };
    let (n, source, index) = sample();
    assert_eq!((n, index), (7, 0));
    playback.play_source = Some((1, 20.));
    playback.seek_still(9);
    playback.seek_still(12);
    poll_picture(run.as_mut(), &mut task);
    assert_eq!(sample(), (12, source, 5));
    assert!(playback.requested_start().is_none());
    assert!(!playback.resume_matching(0, None));
    assert!(!playback.resume_matching(12, Some(Interval { first: 7, last: 12 })));
    for step in 1..=2 {
        std::thread::sleep(Duration::from_millis(125));
        let resume = Instant::now();
        let wakes = signal.0.load(Ordering::Relaxed);
        assert!(playback.resume_matching(11 + step, None));
        assert_eq!(signal.0.load(Ordering::Relaxed), wakes + 1);
        poll_picture(run.as_mut(), &mut task);
        assert_eq!(sample(), (12 + step, source, 5 + step as u64));
        eprintln!("resume to next 20 fps frame: {:?}", resume.elapsed());
        playback.pause();
    }
    let wakes = signal.0.load(Ordering::Relaxed);
    playback.stop();
    assert_eq!(signal.0.load(Ordering::Relaxed), wakes + 1);
    pollster::block_on(run).unwrap();
    assert!(visit.lock().unwrap().retained.lock().unwrap().video.is_empty());
}

#[test]
#[ignore = "local FFmpeg and test-only SDL dummy output"]
fn creation_monitor_local_resolution_switch_preserves_clock_and_mix() {
    use std::cell::RefCell;
    let recipe = |width, start| Movie::deserialize(json!({"live":{
        "start":start, "width":width, "height":8,
        "video":{"sources":[],"graph":format!("color=red:s={width}x8:r=20:d=2,settb=1/20,setpts=N,trim=start_frame={start},format=rgba")},
        "audio":{"sources":[],"graph":"sine=f=550:r=48000:d=2,pan=stereo|c0=c0|c1=c0"}
    }})).unwrap();
    let visit = Visit::default();
    let began = Instant::now();
    let seen = RefCell::new(Vec::new());
    let tried_bad_source = std::cell::Cell::new(false);
    let movie = recipe(32, 3);
    visit.lock().unwrap().paused = true;
    let mut run = std::pin::pin!(play(&movie, Target::Still(3), 20., &visit, |_| {
        assert!(began.elapsed() < Duration::from_secs(10));
        let mut slot = visit.lock().unwrap();
        if let Some((pts, views)) = slot.frame.take() {
            let at = (pts * 20.).round() as i64;
            let mut frames = seen.borrow_mut();
            if frames.len() == 2 { slot.replacement = Some((recipe(16, at), 88)); }
            if views.frame.width == 16 && !tried_bad_source.replace(true) {
                let mut bad = recipe(8, at);
                if let Movie::Composite { live } = &mut bad {
                    live.video.graph = "oneiron_missing_test_filter".into();
                }
                slot.replacement = Some((bad, 89));
            }
            frames.push((at, views.frame.width, slot.peaks));
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(2));
        std::future::ready(())
    }));
    // A paused seek keeps its decoder when Space resumes. The scheduler's
    // original target remains Still even after the transport begins to play.
    pollster::block_on(std::future::poll_fn(|cx| {
        let result = run.as_mut().poll(cx);
        let mut slot = visit.lock().unwrap();
        if slot.paused && slot.frame.is_some() { slot.resume(); }
        result
    })).unwrap();
    let frames = seen.borrow();
    assert_eq!(frames[0].0, 3);
    assert_eq!(frames[0].1, 32);
    assert!(frames.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 >= w[1].1));
    assert_eq!(frames.last().unwrap().1, 16);
    let slot = visit.lock().unwrap();
    assert_eq!(slot.adopted, Some(88));
    assert!(slot.rejected);
    assert!(frames.iter().filter(|f| f.1 == 16).count() > 1);
    assert!(slot.error.is_none() && !slot.muted);
    if frames.iter().any(|f| f.2.is_some()) {
        assert!(frames.iter().any(|f| f.1 == 16 && f.2.is_some_and(|p| p[0] > 0.)));
    }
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
        pollster::block_on(play(&movie, target, 20., &visit, |_| {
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

#[test]
#[ignore = "local FFmpeg"]
fn creation_monitor_local_loop_adopts_at_in_point_and_recovers_from_failed_change() {
    use std::cell::RefCell;
    let recipe = |width, broken| {
        let graph = if broken { "oneiron_invalid_filter".to_owned() } else {
            format!("color=red:s={width}x8:r=20:d=1,format=rgba,settb=1/20,setpts=N,trim=start_frame=3")
        };
        Movie::deserialize(json!({"live":{"start":3,"width":width,"height":8,"video":{"sources":[],"graph":graph}}})).unwrap()
    };
    let visit = Visit::default();
    let seen = RefCell::new(Vec::new());
    let began = Instant::now();
    let target = Target::Play { first: 3, repeat: Some(Interval { first: 3, last: 5 }) };
    pollster::block_on(play(&recipe(32, false), target, 20., &visit, |_| {
        assert!(began.elapsed() < Duration::from_secs(8));
        let mut slot = visit.lock().unwrap();
        if let Some((pts, views)) = slot.frame.take() {
            let mut seen = seen.borrow_mut();
            seen.push(((pts * 20.).round() as i64, views.frame.width));
            match seen.len() {
                1 => slot.replacement = Some((recipe(16, false), 7)),
                4 => {
                    assert_eq!(slot.adopted.take(), Some(7));
                    slot.replacement = Some((recipe(8, true), 8));
                }
                8 => {
                    assert!(slot.rejected && slot.adopted.is_none());
                    slot.stop = true;
                }
                _ => {}
            }
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(2));
        std::future::ready(())
    })).unwrap();
    assert_eq!(seen.into_inner(), [(3,32),(4,32),(5,32),(3,16),(4,16),(5,16),(3,16),(4,16)]);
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
    pollster::block_on(play(&movie, target, 10., &visit, |_| {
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
    pollster::block_on(play(&movie, target, 10., &visit, |_| wait())).unwrap();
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
        width: 1, height: 1, rgba: vec![0, 0, 0, 255], yuv: None, recycle: None }, None).unwrap();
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
fn jog_neighborhood_follows_the_decoder_not_the_pointer() {
    let mut player = Playback::default();
    player.seek_still(20);
    player.started = true;
    player.play_source = Some((1, 20.));
    let visit = Visit::default();
    player.active = Some(visit.clone());
    for at in 21..=30 { player.seek_still(at); }
    assert_eq!(visit.lock().unwrap().step_to, Some(30));
    player.seek_still(31);
    assert!(visit.lock().unwrap().stop);
    assert_eq!(player.requested_start(), Some(31));
}

#[test]
fn one_sheet_advances_all_three_angles_together_and_keeps_the_paused_choice() {
    let mut playback = Playback::default();
    let views = frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 1.,
        width: 1, height: 3, rgba: vec![255,0,0,255, 0,255,0,255, 0,0,255,255], yuv: None, recycle: None }, Some(1)).unwrap();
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
        width: 2, height: 2, rgba: vec![255,0,0,255, 255,0,0,255, 0,0,255,255, 0,0,255,255], yuv: None, recycle: None }, Some(1)).unwrap();
    assert_eq!((views.count, views.view_height, views.frame.width), (2, 1, 2));
    assert_eq!(Arc::strong_count(&views.frame), 1);
    let weak = Arc::downgrade(&views.frame);
    let pictures = adapt_views(views);
    assert_eq!(pictures.len(), 2);
    assert!(weak.upgrade().is_none());
    assert_eq!(&pictures[0].as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    assert_eq!(&pictures[1].as_bytes(0).unwrap()[..4], &[255, 0, 0, 255]);
}

#[test]
fn playback_frames_populate_the_same_still_cache() {
    let mut playback = Playback::default();
    let mut data = json!({"projectId":"p","sequenceId":"s","revision":3,
        "live":{"start":0,"video":{"sources":["a"],"graph":"setpts=N"}}});
    let key = source_key(&data);
    playback.prepare_target(Target::Play { first: 0, repeat: None }, &data, 24.);
    let views = frame_views(VideoFrame { source: 1, sequence: 0, pts_seconds: 1.,
        width: 1, height: 1, rgba: vec![10, 20, 30, 255], yuv: None, recycle: None }, None).unwrap();
    playback.active = Some(Arc::new(Mutex::new(Output { frame: Some((1., views)), finished: true, ..Default::default() })));
    assert_eq!(playback.receive_frame(&mut None), Some(1.));
    data["live"]["start"] = json!(24);
    data["live"]["video"]["graph"] = json!("trim=start_frame=24,setpts=N+24");
    playback.seek_still(24);
    assert_eq!(source_key(&data), key);
    let warm = playback.prepare_target(Target::Still(24), &data, 24.);
    assert_eq!(warm, Target::Play { first: 24, repeat: None });
    assert!(playback.surface(0).is_some());
    let cached = playback.stills.get(key, 24).unwrap();
    assert_eq!(cached.frame.pts_seconds, 1.);
    for (field, value) in [("revision", json!(4)), ("compositionId", json!("take")), ("useProxies", json!(true))] {
        let mut other = data.clone();
        other[field] = value;
        assert_ne!(source_key(&other), key);
    }
    data["live"]["video"]["sources"] = json!(["b"]);
    assert_eq!(playback.prepare_target(Target::Still(24), &data, 24.), Target::Still(24));
    assert_eq!(playback.stills.bytes, 0);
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
        width: 1, height: 1, rgba: vec![12, 24, 36, 255], yuv: None, recycle: None }, None).unwrap());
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
        width: 1, height: 1, rgba: vec![0, 0, 0, 255], yuv: None, recycle: None }, None).unwrap();
    let bytes = views.frame.rgba.len();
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
fn quality_waits_for_the_decoder_and_discards_interrupted_changes() {
    let visit = Visit::default();
    let mut player = Playback::default();
    player.active = Some(visit.clone());
    let source = json!({"maxSide":480, "live":{"start":0, "width":16, "height":8,
        "video":{"sources":[], "graph":"color=red:s=16x8"}}});
    assert!(player.replace_picture(source.clone()));
    player.receive_frame(&mut None);
    assert!(player.switching_picture() && player.picture_reply.is_none());
    {
        let mut slot = visit.lock().unwrap();
        slot.replacement.take();
        slot.rejected = true;
    }
    player.receive_frame(&mut None);
    assert_eq!(player.picture_reply.take(), Some(Err(480)));
    assert!(!player.switching_picture());
    assert!(player.replace_picture(source.clone()));
    visit.lock().unwrap().adopted = Some(source_key(&source));
    player.receive_frame(&mut None);
    assert_eq!(player.picture_reply.take(), Some(Ok(source.clone())));
    player.target = Some(Target::Play { first: 9, repeat: Some(Interval { first: 4, last: 16 }) });
    assert_eq!(player.resize_start(11), 4);
    assert!(player.replace_picture(source));
    player.stop();
    assert!(!player.switching_picture() && player.picture_reply.is_none());
}

#[test]
fn pause_during_recipe_read_retains_the_requested_frame() {
    let mut player = Playback::default();
    player.start(17, None);
    player.pause();
    assert_eq!(player.target, Some(Target::Still(17)));
    assert_eq!(player.requested_start(), Some(17));
    assert!(!player.playing());
}

#[test]
#[ignore = "local FFmpeg"]
fn creation_monitor_local_pause_before_first_picture_primes_only_the_start_frame() {
    let movie = Movie::deserialize(json!({"live":{"width":16,"height":8,"start":7,
        "video":{"sources":[], "graph":"testsrc=s=16x8:r=20:d=1,format=rgba,settb=1/20,setpts=N+7"}
    }})).unwrap();
    let visit = Visit::default();
    let mut playback = Playback::default();
    playback.start(7, None);
    playback.started = true;
    playback.active = Some(visit.clone());
    playback.pause();
    let mut run = std::pin::pin!(play(&movie, playback.target.unwrap(), 20., &visit, |_| std::future::ready(())));
    let began = Instant::now();
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        assert!(run.as_mut().poll(&mut cx).is_pending());
        if let Some(pts) = playback.receive_frame(&mut None) {
            assert_eq!((pts * 20.).round(), 7.);
            assert!(visit.lock().unwrap().paused);
            break;
        }
        assert!(began.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(run.as_mut().poll(&mut cx).is_pending());
    assert!(playback.receive_frame(&mut None).is_none());
    playback.stop();
    pollster::block_on(run).unwrap();
}

#[test]
fn pause_keeps_the_visit_alive_for_resume_and_stop_retires_it() {
    let visit = Arc::new(Mutex::new(Output::default()));
    let mut playback = Playback::default();
    playback.start(0, None);
    playback.active = Some(visit.clone());
    playback.started = true;
    playback.image = Some(render_frame(VideoFrame { source: 1, sequence: 0, pts_seconds: 1.,
        width: 1, height: 1, rgba: vec![12, 24, 36, 255], yuv: None, recycle: None }, None).unwrap());
    playback.toggle_mute();
    assert!(visit.lock().unwrap().muted);
    playback.pause();
    assert!(!playback.playing() && !visit.lock().unwrap().stop && visit.lock().unwrap().paused);
    assert!(playback.resume_matching(0, None));
    assert!(playback.playing() && !visit.lock().unwrap().paused);
    playback.pause();
    assert_eq!(playback.view(0).unwrap().as_bytes(0).unwrap(), &[36, 24, 12, 255]);
    playback.stop();
    assert!(playback.image.is_none() && playback.muted && visit.lock().unwrap().stop);
}
