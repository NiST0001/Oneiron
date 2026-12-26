use super::*;

#[test]
fn snapping_keeps_stationary_keys_and_excludes_moving_linked_media() {
    let seq = json!({"markers":[{"at":50}],"captions":[{"start":48,"duration":7}],
        "compositions":[{"start":60,"duration":20,"cuts":[{"at":3}]}],
        "tracks":[{"kind":"video","clips":[
            {"id":"moving","start":10,"duration":40,"link":"pair"},
            {"id":"other","start":90,"duration":20,"offset":5,"animationShift":-2,
             "animation":{"x":[{"at":2},{"at":4}]},"effects":[{"keys":[{"at":8}]}],"speedKeys":[{"at":12}]}]},
            {"kind":"audio","clips":[{"id":"paired","start":10,"duration":40,"link":"pair"}]}]});
    let points = gesture_points(&seq, &["moving".into()], None, vec![21]);
    assert_eq!(points, [0,21,48,50,55,60,63,80,90,91,95,102,110]);
    assert_eq!(snap_shift(&points, 22, 8.), Some(-1));
    assert_eq!(snap_shift(&points, 22, 9.), None);
}

#[test]
fn clip_handles_edit_only_the_grabbed_edge_or_scalar() {
    let seq = json!({"tracks":[{"id":"a","kind":"audio","clips":[{"id":"c","start":7,"duration":60,
        "fadeIn":20,"fadeInElapsed":5,"fadeOut":24,"fadeOutTail":4,"volume":1.25}]}]});
    let ui = VideoState { track:"a".into(), cursor:13, ..Default::default() };
    for (field, delta, value) in [("fadeIn", 5, json!(20)), ("fadeOut", 8, json!(12)), ("volume", -50, json!(0.75))] {
        let drag = Drag { target:Target::Mark(field, "c".into()), ..edge_drag(Some("c"), Edge::Body, delta) };
        let (preview, edits, cursor) = drag.project(&seq, &ui).unwrap();
        assert!(edits.is_empty());
        assert_eq!(cursor, 13);
        let mut expected = seq.clone();
        let clip = &mut expected["tracks"][0]["clips"][0];
        clip[field] = value;
        if field != "volume" { clip.as_object_mut().unwrap().remove(if field == "fadeIn" { "fadeInElapsed" } else { "fadeOutTail" }); }
        assert_eq!(preview, expected);
    }
}

#[test]
fn version_drag_carries_the_source_cut_even_after_activating_the_drop_lane() {
    for kind in ["aiAudio", "aiVideo"] {
        let drag = AssetDrag::new(&json!({"kind":kind, "id":"source", "selectedId":"take"}));
        assert_eq!(drag.conversion("lane", 73), Some(json!({"op":"version.convert", "args":{
            "trackId":"source", "assetId":"take", "targetTrackId":"lane", "start":73}})));
    }
    assert!(AssetDrag::new(&json!({"kind":"video", "id":"take"})).conversion("lane", 73).is_none());
}

#[test]
fn asset_landing_respects_media_kind_locks_and_local_ai_targets() {
    for kind in ["image", "audio", "video"] {
        let mut track = json!({"kind":kind,"start":100,"duration":20});
        assert_eq!(placement(&track, kind, 32, 30, false), Some((30, Placement::Clip)));
        track["locked"] = json!(true);
        assert_eq!(placement(&track, kind, 32, 30, false), None);
    }
    assert_eq!(placement(&json!({"kind":"audio"}), "video", 1, 1, false), None);
    assert_eq!(placement(&json!({"kind":"audio","linkedTrackId":"v"}), "audio", 1, 1, false), None);
    let track = json!({"kind":"aiVideo","start":100,"duration":20});
    assert_eq!(placement(&track, "video", 100, 100, true), None);
    assert_eq!(placement(&track, "image", 103, 100, true), Some((100, Placement::CutFrame)));
    assert_eq!(placement(&track, "image", 119, 120, false), Some((119, Placement::Frame)));
    assert_eq!(placement(&track, "image", 120, 120, false), None);
}

#[test]
fn ai_head_fixes_the_end_and_restores_marks_and_the_edited_opening() {
    let seq = json!({"fps":30000,"fpsDen":1001,"tracks":[
        {"id":"v","kind":"aiVideo","start":90,"duration":450,"selectedId":"film",
         "model":"m","modelSpec":{"model":"m","durations":[5,10,15]},
         "shots":[{"id":"a","start":0},{"id":"b","start":120},{"id":"c","start":300}],
         "frames":[{"at":60},{"at":150}]},
        {"kind":"audio","id":"s","start":90,"duration":450,"clips":[{"link":"v","start":90,"duration":450,"offset":0}]}
    ]});
    let ui = VideoState { track: "v".into(), ..Default::default() };
    let (mut preview, edit, cursor) = edge_drag(None, Edge::Head, 130).project(&seq, &ui).unwrap();
    assert_eq!(edit, [command("v", "track.resize", json!({"head":true,"duration":300,"snap":false,"scale":false}))]);
    assert_eq!(cursor, 240);
    for t in rows(&preview["tracks"]) { assert_eq!((start(t), end(t)), (240, 540)); }
    let v = &mut preview["tracks"][0];
    assert_eq!(v["headTrim"], json!({"opening":-30,"shots":[{"id":"a","start":-150}],"frames":[{"at":-90}]}));
    assert_eq!(v["frames"], json!([{"at":0}]));
    v["shots"][0]["prompt"] = json!("接续");
    let (restored, _, _) = edge_drag(None, Edge::Head, -150).project(&preview, &ui).unwrap();
    let mut expected = seq;
    expected["tracks"][0]["shots"][1]["prompt"] = json!("接续");
    assert_eq!(restored, expected);
}

#[test]
fn ai_scale_applies_to_both_edges_and_hidden_cues() {
    let mut track = json!({"id":"a","kind":"aiAudio","mode":"tts","start":20,"duration":120,
        "cues":[{"at":5,"duration":8},{"at":40,"duration":20}]});
    resize_track(&mut track, 100, false, true).unwrap();
    let seq = json!({"fps":25,"fpsDen":1,"tracks":[track]});
    for (edge, delta, at) in [(Edge::Head,50,90), (Edge::Tail,-50,40)] {
        let mut drag = edge_drag(None, edge, delta);
        drag.scale_key = edge == Edge::Head;
        let ui = VideoState { track: "a".into(), scale: edge == Edge::Tail, ..Default::default() };
        let (mut preview, edit, _) = drag.project(&seq, &ui).unwrap();
        assert_eq!(edit[0]["args"]["scale"], true);
        let t = &mut preview["tracks"][0];
        assert_eq!((start(t), duration(t)), (at, 50));
        assert_eq!(t["headTrim"]["cues"], json!([{"at":-7,"duration":4}]));
        resize_track(t, 60, false, true).unwrap();
        assert_eq!(t["cues"], json!([{"at":3,"duration":4},{"at":20,"duration":10}]));
        assert!(t.get("headTrim").is_none());
    }
}

#[test]
fn duration_steps_use_seconds_and_only_the_selected_model() {
    let seq = json!({"fps":30000,"fpsDen":1001});
    let mut track = json!({"model":"m","modelSpec":{"model":"m","durations":[30,60]}});
    assert_eq!(snap_track_duration(&seq, &track, 1349), 1798);
    for mode in ["tts", "sfx"] {
        track["mode"] = json!(mode);
        assert_eq!(snap_track_duration(&seq, &track, 1350), 1349);
    }
    for t in [json!({"model":"m"}), json!({"model":"m","modelSpec":{"model":"old","durations":[5]}})] {
        assert_eq!(snap_track_duration(&seq, &t, 1350), 1349);
    }
}

#[test]
fn source_phase_and_retimed_cuts_stay_with_the_timeline_service() {
    let ui = VideoState { track: "v".into(), ..Default::default() };
    for mut c in [json!({"offset":2.5}), json!({"offset":2,"speed":-1}),
        json!({"offset":2,"speedKeys":[{"at":3,"speed":0.5}]})] {
        c["id"] = json!("c"); c["start"] = json!(10); c["duration"] = json!(20);
        let seq = json!({"tracks":[{"kind":"video","id":"v","clips":[c]}]});
        for edge in [Edge::Head, Edge::Tail] {
            let (preview, edit, _) = edge_drag(Some("c"), edge, 4).project(&seq, &ui).unwrap();
            assert!(edit[0]["args"].get("offset").is_none());
            if c["offset"] == 2.5 && edge == Edge::Head { assert_eq!(preview["tracks"][0]["clips"][0]["offset"], 6.5); }
        }
    }
}

#[test]
fn drag_preview_and_command_share_trim_points_on_all_streams() {
    let seq = json!({"fps":24,"fpsDen":1,"tracks":[
        {"id":"video","kind":"video","clips":[{"id":"c","link":"l","start":20,"duration":120,"offset":10}]},
        {"id":"sound","kind":"audio","clips":[{"id":"a","link":"l","start":20,"duration":120,"offset":10}]}
    ]});
    let ui = VideoState { track: "sound".into(), ..Default::default() };
    let mut drag = Drag { points: snap_points(&seq), ..edge_drag(Some("a"), Edge::Head, 7) };
    let previous = drag.preview(&seq, &ui).unwrap();
    drag.delta = 8;
    let current = drag.preview(&seq, &ui).unwrap();
    assert!(!Rc::ptr_eq(&previous, &current));
    assert!(Rc::ptr_eq(&current, &drag.preview(&seq, &ui).unwrap()));
    assert_eq!(snap_shift(&drag.points, 137, 2.), Some(3));
    assert_eq!(snap_shift(&drag.points, 137, 4.), None);
    let (preview, edit, cursor) = drag.projection(&seq, &ui).result.unwrap();
    assert!(Rc::ptr_eq(&current, &preview));
    assert_eq!(cursor, 28);
    assert_eq!(edit, [json!({"op":"clip.trim","args":{"trackId":"sound","id":"a","start":28,"duration":112,"offset":18}})]);
    for t in rows(&preview["tracks"]) {
        let c = &t["clips"][0];
        assert_eq!((start(c), end(c), frame(&c["offset"])), (28, 140, 18));
    }
}
