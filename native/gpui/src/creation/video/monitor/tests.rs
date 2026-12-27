use super::*;

#[test]
fn editing_handles_keep_the_program_visible_and_trim_has_no_placement_layer() {
    let mut cover = Cover { layer: div().into_any_element(), hint: None, replaces_picture: false };
    assert!(show_program(false, Some(&cover)));
    cover.replaces_picture = true;
    assert!(!show_program(false, Some(&cover)));
    assert!(!show_program(true, None));
    let video = VideoState::default();
    assert!(video.show_placement(false, false));
    assert!(!video.show_placement(false, true));
}

#[test]
fn skim_uses_one_frame_for_generations_switcher_and_storyboard_without_moving_the_cursor() {
    let mut panel = CreationPanel::new(Default::default());
    panel.data = json!({"project":{"assets":[{"id":"a"},{"id":"b"}]}});
    panel.video.switcher = "take".into();
    panel.video.track = "t".into();
    let seq = json!({"id":"s","compositions":[{"id":"take","start":0,
        "angles":[{"id":"left"},{"id":"right"}],"cuts":[{"at":10,"angleId":"right"}]}],
        "tracks":[{"id":"t","kind":"video","clips":[{"assetId":"a","start":0,"duration":10}],
        "generations":[{"id":"g","kind":"aiVideo","start":10,"duration":10,"selectedId":"b"}]}]});
    panel.video.cursor = 3;
    panel.video.assist.preview = Some(10);
    assert!(!panel.video.show_placement(false, false));
    assert!(generating_at(&seq, "g", panel.video.program_frame()));
    assert_eq!(panel.program_angle(&seq), 1);
    assert_eq!(id(panel.storyboard_asset(&seq).unwrap()), "b");
    panel.video.assist.preview = None;
    assert_eq!(panel.video.program_frame(), 3);
    assert_eq!(panel.program_angle(&seq), 0);
    assert_eq!(id(panel.storyboard_asset(&seq).unwrap()), "a");
}

#[test]
fn generation_screen_uses_the_visible_clip_and_an_exclusive_end() {
    let mut seq = json!({"tracks":[{"id":"lane","kind":"video","generations":[
        {"id":"a","kind":"aiVideo","start":30,"duration":60},
        {"id":"b","kind":"aiVideo","start":90,"duration":30}
    ]}]});
    for at in [29, 30, 89, 90, 120] {
        assert_eq!(generating_at(&seq, "a", at), (30..90).contains(&at));
    }
    assert!(!generating_at(&seq, "lane", 30));
    seq["tracks"][0]["hidden"] = json!(true);
    assert!(!generating_at(&seq, "a", 30));
}

#[test]
fn live_recipe_follows_the_latest_seek_and_is_shared_with_play_at_that_frame() {
    let mut panel = CreationPanel::new(Default::default());
    panel.wire.set_scope(BusinessScope { epoch: 1, active: true, target: None, selection: 0 });
    panel.enabled = true;
    panel.page = CreationPage::Video;
    panel.data = json!({"project":{"id":"p","revision":7}});
    panel.video.project = "p".into();
    panel.video.sequence = "s".into();
    let request = panel.wire.request("generate.confirm", json!({"projectId":"p","sequenceId":"s","trackId":"clip"})).unwrap();
    assert!(!panel.ready() && panel.transport_ready());
    panel.video.seek(12);
    let old = panel.live_owner().unwrap();
    panel.wire.rejected(request.ticket);
    assert_eq!(old["start"], 12);
    panel.video.seek(21);
    let key = panel.live_owner().unwrap();
    assert_eq!(key["start"], 21);
    assert_eq!(key["maxSide"], 960);
    panel.video.quality.mode = Mode::Limit(480);
    panel.apply_quality(&Value::Null);
    assert_eq!(panel.live_owner().unwrap()["maxSide"], 480);
    panel.live_reply(&key, json!({"playback":{"live":{"start":21}}}));
    assert!(panel.data["playback"].is_null());
    panel.video.quality.mode = Mode::Auto;
    panel.apply_quality(&Value::Null);
    panel.live_reply(&old, json!({"playback":{"live":{"start":12}}}));
    assert!(panel.data["playback"].is_null());
    let mut movie = key.clone();
    movie["live"] = json!({"start":21, "width":16, "height":8, "video":{"sources":[], "graph":"color=red:s=16x8,setpts=N+21"}});
    panel.live_reply(&key, json!({"playback":movie}));
    panel.video.playback.start(21, None);
    assert!(panel.live_owner().is_none());
    assert_eq!(panel.video.movie(&panel.data, false), Some(&movie));
    assert_eq!(panel.video.cursor, 21);
    assert!(key.get("gpu").is_none());
    panel.video.gpu_composite = true;
    panel.video.cursor = 24;
    panel.apply_quality(&json!({"tracks":[{"clips":[{"start":0,"duration":48}]}]}));
    let gpu = panel.live_owner().unwrap();
    assert!(panel.data["playback"].is_null());
    assert_eq!(gpu["start"], 24);
    assert_eq!(gpu["gpu"], true);
    movie["live"]["start"] = json!(24);
    panel.live_reply(&gpu, json!({"playback":movie}));
    movie["gpu"] = json!(true);
    assert!(panel.live_owner().is_none());
    panel.video.switcher = "take".into();
    let switcher = panel.live_owner().unwrap();
    assert_eq!(switcher["compositionId"], "take");
    assert!(switcher.get("gpu").is_none());
    panel.video.switcher.clear();
    panel.live_reply(&switcher, json!({"playback": switcher}));
    assert_eq!(panel.video.movie(&panel.data, false), Some(&movie));
    panel.video.playback.pause();
    panel.video.playback.start(28, None);
    assert_eq!(panel.live_owner().unwrap()["start"], 28);
    panel.data["project"]["revision"] = json!(8);
    panel.live_reply(&key, json!({"error":"old"}));
    assert!(panel.error.is_none() && panel.video.movie(&panel.data, false).is_none());
    let pending = panel.live_owner().unwrap();
    panel.video.stop();
    panel.live_reply(&pending, json!({"error":"stopped"}));
    assert!(panel.error.is_none() && panel.live_owner().is_none());
    panel.video.seek(7);
    panel.live_reply(&pending, json!({"error":"旧位置已失效"}));
    assert!(panel.error.is_none());
    let current = panel.live_owner().unwrap();
    panel.live_reply(&current, json!({"error":"素材已离线"}));
    assert_eq!(panel.error.as_deref(), Some("素材已离线"));
    assert!(panel.live_owner().is_none());
}

#[test]
fn quality_reissues_the_browsed_frame_without_moving_the_edit_cursor() {
    let mut panel = CreationPanel::new(Default::default());
    panel.video.cursor = 10;
    panel.video.assist.preview = Some(80);
    panel.video.gpu_composite = true;
    panel.apply_quality(&json!({"tracks":[{"clips":[{"start":0,"duration":100}]}]}));
    assert_eq!(panel.video.playback.requested_start(), Some(80));
    assert_eq!(panel.video.cursor, 10);
}

#[test]
fn movie_survives_scrubbing_only_on_its_own_project_revision_and_sequence() {
    let mut state = VideoState { project: "p".into(), sequence: "s".into(), ..Default::default() };
    let data = json!({"project":{"id":"p","revision":3},
        "playback":{"projectId":"p","revision":3,"sequenceId":"s","file":"/project/proxy.mp4","hasAudio":true}});
    state.seek(191);
    assert_eq!(state.movie(&data, false).unwrap()["file"], "/project/proxy.mp4");
    assert!(state.movie(&data, true).is_none());
    for (key, value) in [("projectId", json!("q")), ("revision", json!(2)), ("sequenceId", json!("s2"))] {
        let mut stale = data.clone();
        stale["playback"][key] = value;
        assert!(state.movie(&stale, false).is_none());
    }
    state.switch("other");
    assert!(state.movie(&data, false).is_none());
}

#[test]
fn leaving_skim_restores_the_exact_program_without_requesting_a_proxy() {
    let mut video = VideoState { project: "p".into(), sequence: "s".into(), cursor: 7, preview_revision: Some(3), ..Default::default() };
    let mut data = json!({"project":{"id":"p","revision":3},
        "preview":{"projectId":"p","revision":3,"sequenceId":"s","frame":7,"file":"still.png"}});
    let original = video.program_picture(&data, 0);
    assert!(original == Some(ProgramPicture::Still("still.png".into())));
    video.assist.preview = Some(18);
    video.playback.seek_still(18);
    assert!(video.program_picture(&data, 0).is_none());
    video.finish_skim(&data);
    assert_eq!(video.playback.requested_start(), None);
    assert!(video.program_picture(&data, 0) == original);
    data["preview"]["file"] = json!("new.png");
    assert!(video.program_picture(&data, 0) != original);

    video.assist.preview = Some(18);
    video.playback.seek_still(18);
    data["project"]["revision"] = json!(4);
    video.finish_skim(&data);
    assert_eq!(video.playback.requested_start(), Some(7));
    assert!(video.program_picture(&data, 0).is_none());
}

#[test]
fn exact_still_belongs_to_one_revision_sequence_frame_and_visible_visit() {
    let mut state = VideoState { project: "p".into(), sequence: "s".into(), cursor: 7, preview_revision: Some(3), ..Default::default() };
    let data = json!({"project":{"id":"p","revision":3},
        "preview":{"projectId":"p","revision":3,"sequenceId":"s","frame":7,"file":"still.png"}});
    assert_eq!(state.preview_file(&data), Some("still.png"));
    for (key, value) in [("projectId", json!("q")), ("revision", json!(2)), ("sequenceId", json!("s2")), ("frame", json!(6))] {
        let mut stale = data.clone();
        stale["preview"][key] = value;
        assert_eq!(state.preview_file(&stale), None);
    }
    state.seek(8);
    state.seek(7);
    assert_eq!(state.preview_file(&data), None);
    state.preview_revision = Some(3);
    state.stop();
    assert_eq!(state.preview_file(&data), None);
}
