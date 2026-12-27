use super::*;

#[test]
fn successive_moves_reuse_owned_frames_but_keep_absolute_edits() {
    let original=json!({"tracks":[{"id":"v","kind":"video","clips":[{"id":"a","link":"l","start":10,"duration":3}]},
        {"id":"s","kind":"audio","clips":[{"id":"b","link":"l","start":10,"duration":3}]}]});
    let ui=VideoState{track:"v".into(),..Default::default()};
    let mut drag=Drag{ids:vec!["a".into()],..edge_drag(Some("a"),Edge::Body,3)};
    let mut held=None;
    for delta in [3,12,1,-8,6] {
        drag.delta=delta;
        drop(held.replace(check_frame(&drag, &original, &ui)));
    }
}

// Compare a rendered frame and its release batch with a projection from the untouched source.
fn check_frame(drag: &Drag, original: &Value, ui: &VideoState) -> Rc<Value> {
    let frame = drag.preview(original, ui).unwrap();
    let cached = drag.projection(original, ui);
    let (seq, ops, cursor) = cached.result.as_ref().unwrap();
    let (expected, edits, at) = drag.project(original, ui).unwrap();
    assert!(Rc::ptr_eq(&frame, seq));
    assert_eq!((&**seq, ops, *cursor), (&expected, &edits, at));
    drag.preview.set(Some(cached));
    frame
}

#[test]
fn movement_restores_sort_ties_and_each_buffers_previous_destination() {
    let original = json!({"tracks":[
        {"id":"v","kind":"video","clips":[{"id":"a","link":"pair","start":10,"duration":5},
            {"id":"stationary","start":20,"duration":4}]},
        {"id":"s","kind":"audio","clips":[{"id":"b","link":"pair","start":10,"duration":5}]},
        {"id":"dest","kind":"video","clips":[{"id":"c","start":12,"duration":3}]},
        {"id":"locked","kind":"video","locked":true}
    ]});
    let ui = VideoState { track:"v".into(), ..Default::default() };
    let mut drag = Drag { ids:vec!["a".into()], ..edge_drag(Some("a"), Edge::Body, 18) };
    drop(check_frame(&drag, &original, &ui));
    drag.delta = 10;
    let mut held = check_frame(&drag, &original, &ui);
    assert_eq!(id(&held["tracks"][0]["clips"][0]), "a");
    let insert = |index| Destination::Insert { index, lane:json!({"id":"new","kind":"video","clips":[]}) };
    for (delta, to) in [(0, Some(Destination::Lane("dest".into()))), (5, Some(insert(3))),
        (-6, Some(insert(0))), (11, Some(Destination::Lane("dest".into()))), (2, None), (-20, None)] {
        drag.delta = delta;
        drag.destination = to;
        let next = check_frame(&drag, &original, &ui);
        assert!(!Rc::ptr_eq(&held, &next));
        held = next;
    }
    drag.destination = Some(Destination::Lane("locked".into()));
    assert!(drag.preview(&original, &ui).is_none());
    drag.destination = None;
    check_frame(&drag, &original, &ui);
}

#[test]
fn trims_reuse_unrelated_lane_and_keep_original_offsets_through_reversals() {
    let original = json!({"tracks":[
        {"id":"v","kind":"video","clips":[{"id":"c","link":"l","start":20,"duration":40,"offset":6.5},
            {"id":"fixed","start":30,"duration":4}]},
        {"id":"s","kind":"audio","clips":[{"id":"sound","link":"l","start":20,"duration":40,"offset":6.5}]},
        {"id":"unrelated","kind":"video","clips":[{"id":"other","start":10,"duration":1}]}
    ]});
    let ui = VideoState { track:"v".into(), ..Default::default() };
    for edge in [Edge::Head, Edge::Tail] {
        let mut drag = edge_drag(Some("c"), edge, 15);
        let frame = check_frame(&drag, &original, &ui);
        let untouched = rows(&frame["tracks"][2]["clips"]).as_ptr();
        drop(frame);
        for delta in [10, -19, 80, 3] {
            drag.delta = delta;
            let frame = check_frame(&drag, &original, &ui);
            assert_eq!(rows(&frame["tracks"][2]["clips"]).as_ptr(), untouched);
        }
    }
}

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
    let mut drag = edge_drag(None, Edge::Head, 130);
    for delta in [130, 305, -60, 130] {
        drag.delta = delta;
        check_frame(&drag, &seq, &ui);
    }
    let (mut preview, edit, cursor) = drag.project(&seq, &ui).unwrap();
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
fn nested_generation_trim_orders_the_lane_and_guides_the_projected_cut() {
    for kind in ["aiVideo", "aiAudio"] {
        let seq = json!({"fps":24,"fpsDen":1,"tracks":[{"id":"lane","start":48,"duration":96,
            "generations":[{"id":"first","kind":kind,"start":48,"duration":24},
                {"id":"g","kind":kind,"start":96,"duration":48}]}]});
        let ui = VideoState { track:"g".into(), ..Default::default() };
        let mut drag = Drag { edges:vec![96], ..edge_drag(None, Edge::Head, -68) };
        let frame = check_frame(&drag, &seq, &ui);
        let lane = &frame["tracks"][0];
        assert_eq!(id(&lane["generations"][0]), "g");
        assert_eq!((start(lane), end(lane)), (24, 144));
        assert_eq!(drag.projected_delta(), Some(-72));
        drag.delta = -4;
        check_frame(&drag, &seq, &ui);
        assert_eq!(drag.projected_delta(), None);
    }
}

#[test]
fn pending_retimed_trim_keeps_the_original_clock_for_linked_audio() {
    let seq = json!({"id":"s","tracks":[
        {"id":"v","kind":"video","clips":[{"id":"c","link":"l","start":20,"duration":40,"speed":-1}]},
        {"id":"a","kind":"audio","clips":[{"id":"sound","link":"l","start":20,"duration":40,"speed":-1}]}]});
    let mut panel = CreationPanel::new(Default::default());
    panel.wire.set_scope(BusinessScope { epoch:1, active:true, target:None, selection:0 });
    panel.data["project"] = json!({"id":"p","revision":1,"sequences":[seq]});
    panel.video.sequence = "s".into();
    panel.video.track = "v".into();
    for pointer in [Pointer::Select, Pointer::Ripple] {
        panel.video.desk.pointer = pointer;
        for (edge, delta, offset) in [(Edge::Head, 5, 5), (Edge::Head, -5, -5), (Edge::Tail, -5, 0)] {
            let (preview, edits, _) = edge_drag(Some("c"), edge, delta).projection(&seq, &panel.video).result.unwrap();
            let req = panel.wire.request("timeline.edit", json!({"projectId":"p","revision":1,"sequenceId":"s","edits":edits})).unwrap();
            panel.video.pending_drop = Some(preview.clone());
            let clip = &preview["tracks"][1]["clips"][0];
            assert_eq!(panel.trim_clock("a", clip), Some((&seq["tracks"][1]["clips"][0], offset)));
            panel.wire.rejected(req.ticket);
            assert_eq!(panel.trim_clock("a", clip), Some((clip, 0)));
        }
    }
}

#[test]
fn control_reserves_generation_edges_for_scaling() {
    for edge in [Edge::Head, Edge::Tail, Edge::Body] {
        let generation = Target::Block { clip: None, edge };
        assert_eq!(generation.toggle_selection(true, false), edge == Edge::Body);
        let media = Target::Block { clip: Some("c".into()), edge };
        assert!(media.toggle_selection(true, false));
        assert!(!media.toggle_selection(true, true));
        assert!(!media.toggle_selection(false, false));
    }
}

#[test]
fn mixed_move_keeps_one_legal_second_and_locked_pairs_block_the_preview() {
    let mut seq = json!({"fps":30000,"fpsDen":1001,"tracks":[
        {"id":"v","kind":"video","clips":[{"id":"c","start":46,"duration":3}],
            "generations":[{"id":"g","kind":"aiVideo","start":90,"duration":30}]},
        {"id":"a","kind":"audio","clips":[{"id":"s","link":"g","start":90,"duration":30}]}
    ]});
    let ui = VideoState { track:"v".into(), ..Default::default() };
    let mut drag = Drag { ids:vec!["c".into(), "g".into()], ..edge_drag(Some("c"), Edge::Body, -200) };
    for (delta, expected) in [(-200, -30), (21, 30), (-46, -30)] {
        drag.delta = delta;
        let frame = check_frame(&drag, &seq, &ui);
        assert_eq!(drag.projected_delta(), Some(expected));
        assert_eq!(start(&frame["tracks"][0]["clips"][0]), 46 + expected);
        assert_eq!(start(&frame["tracks"][0]["generations"][0]), 90 + expected);
        assert_eq!(start(&frame["tracks"][1]["clips"][0]), 90 + expected);
        let (_, edits, cursor) = drag.project(&seq, &ui).unwrap();
        assert_eq!(edits[0]["args"]["delta"], expected);
        assert_eq!(cursor, 46 + expected);
    }
    seq["tracks"][1]["locked"] = json!(true);
    assert!(drag.project(&seq, &ui).is_err());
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
fn media_edges_stop_at_source_boundaries_after_snapping_and_ripple_only_that_far() {
    let asset = json!({"kind":"video","duration":1.,"fps":60});
    let mut ui = VideoState { track:"v".into(), ..Default::default() };
    for (mut clip, head, tail) in [
        (json!({"offset":4.5}), 4, 15),
        (json!({"offset":4,"speed":2}), 2, 3),
        (json!({"offset":4,"speed":-2}), 3, 2),
        // Source boundaries: 10 -> 4 -> 9 -> 8. Both ends can cross old turns.
        (json!({"offset":4,"speed":-2,"speedKeys":[{"at":3,"speed":1},{"at":8,"speed":-0.5}]}), 10, 16),
    ] {
        clip["id"] = json!("c"); clip["start"] = json!(24); clip["duration"] = json!(10);
        let seq = json!({"fps":30000,"fpsDen":1001,"tracks":[{"id":"v","kind":"video","clips":[clip,
            {"id":"later","start":60,"duration":5,"offset":0}]}]});
        for pointer in [Pointer::Select, Pointer::Ripple] {
            ui.desk.pointer = pointer;
            for (edge, at, change) in [(Edge::Head, 24, -head), (Edge::Tail, 34, tail)] {
                let mut drag = edge_drag(Some("c"), edge, change);
                drag.trim = TrimLimit::new(&seq, &seq["tracks"][0], &clip, &asset, edge == Edge::Head);
                drag.edges = vec![at];
                drag.points = vec![at + change + change.signum()];
                drag.snap_delta(2.);
                let preview = check_frame(&drag, &seq, &ui);
                let clips = &preview["tracks"][0]["clips"];
                let growth = change.abs();
                assert_eq!(duration(&clips[0]), 10 + growth);
                let (_, edits, _) = drag.projection(&seq, &ui).result.unwrap();
                if pointer == Pointer::Ripple {
                    assert_eq!(start(&clips[0]), 24);
                    assert_eq!(start(&clips[1]), 60 + growth);
                    assert_eq!(edits[0]["args"]["delta"], growth);
                }
                if pointer != Pointer::Ripple || edge == Edge::Head {
                    assert_eq!(edits.last().unwrap()["args"]["duration"], 10 + growth);
                }
            }
        }
    }
}

#[test]
fn still_and_unknown_media_skip_the_out_point_but_reverse_keeps_source_zero() {
    let seq = json!({"fps":24,"fpsDen":1});
    let lane = json!({"kind":"video"});
    let clip = json!({"duration":10,"offset":3});
    let image = json!({"kind":"image","duration":0.1});
    for head in [true, false] {
        let limit = TrimLimit::new(&seq, &lane, &clip, &image, head);
        assert!(limit.still && limit.extension.is_none());
    }
    assert_eq!(TrimLimit::new(&seq, &lane, &clip, &Value::Null, false).extension, None);
    let reverse = json!({"duration":10,"offset":0.3,"speed":-0.1});
    assert_eq!(TrimLimit::new(&seq, &lane, &reverse, &Value::Null, true).extension, None);
    assert_eq!(TrimLimit::new(&seq, &lane, &reverse, &Value::Null, false).extension, Some(3));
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
