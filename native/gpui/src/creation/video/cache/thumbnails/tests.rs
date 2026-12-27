use super::*;

#[test]
fn thumbnail_clock_keeps_fractional_phase_and_rate() {
    let a = json!({"id":"a"});
    let key = |at, rate| thumb_key(&a, &json!({"offset":at,"duration":80}), rate, 3);
    assert_ne!(key(0.25,24.), key(0.75,24.));
    assert_ne!(key(0.25,24.), key(0.25,30.));
}

fn read(video: &mut VideoState, key: &str, revision: u64) -> Value {
    let owner = json!({"projectId":"p", "revision":revision, "sequenceId":"s", "trackId":"t", "clipId":"c", "key":key});
    video.thumbs.pending = Some(Rc::new(owner.clone()));
    owner
}

fn reply(video: &mut VideoState, owner: &Value, count: usize) {
    let mut sheet = owner.clone();
    sheet["file"] = json!(format!("{:0>8}.png", label(&owner["key"])));
    sheet["count"] = json!(count);
    sheet["order"] = json!((0..24).map(|i| i % count).collect::<Vec<_>>());
    video.thumb_reply(owner, &json!({"thumbs":sheet}));
}

#[test]
fn old_receipts_leave_the_same_key_on_the_new_revision_alone() {
    let mut video = VideoState::default();
    let project = json!({"id":"p", "revision":2});
    let old = read(&mut video, "a", 1);
    reply(&mut video, &old, 1);
    video.thumbs.begin_frame(&project, false);
    assert!(video.thumbs.lookup("a", 2).is_none());
    let new = read(&mut video, "a", 2);
    video.thumb_cancel(&old);
    reply(&mut video, &old, 1);
    reply(&mut video, &new, 2);
    video.thumbs.begin_frame(&project, false);
    assert_eq!(video.thumbs.lookup("a", 3).flatten().unwrap().count, 2);
    let bad = read(&mut video, "bad", 2);
    video.thumb_reply(&bad, &Value::Null);
    video.thumbs.begin_frame(&project, false);
    assert!(matches!(video.thumbs.lookup("bad", 2), Some(None)));
    assert!(video.thumbs.lookup("bad", 3).is_none());
}

#[test]
fn crowded_view_stops_reading_until_a_visible_sheet_leaves() {
    let project = json!({"id":"p", "revision":1});
    let mut sample = VideoState::default();
    let owner = read(&mut sample, "a", 1);
    reply(&mut sample, &owner, 1);
    let entry = sample.thumbs.received.unwrap().1;
    let bytes = entry.index_bytes + entry.pixel_bytes;
    for (budget, limit, expected) in [(bytes * 2 + 1, 8, 2), (bytes * 4, 2, 2)] {
        let mut video = VideoState::default();
        let frame = |video: &mut VideoState, keys: &[&str]| {
            video.thumbs.advance(&project, budget, limit);
            assert!(video.thumbs.bytes <= budget && video.thumbs.entries.len() <= limit);
            for &key in keys {
                if video.thumbs.lookup(key, 1).is_none() {
                    video.thumbs.consider(key, || json!({"projectId":"p", "revision":1, "key":key}));
                }
            }
            if let Some(owner) = video.thumbs.next_request(budget, limit) {
                reply(video, &owner, 1);
                return true;
            }
            false
        };
        let reads = (0..12).filter(|_| frame(&mut video, &["a", "a", "b", "c", "d"])).count();
        assert_eq!(reads, expected);
        assert!(!frame(&mut video, &["c", "a", "b"]));
        assert!(frame(&mut video, &["c", "b"]));
        assert!(!frame(&mut video, &["c", "b"]));
        assert!(!video.thumbs.entries.contains_key("a"));
    }
}

#[test]
fn large_misses_before_a_visible_hit_leave_room_for_a_small_sheet() {
    let mut video = VideoState::default();
    let project = json!({"id":"p", "revision":1});
    let budget = WIDTH * HEIGHT * 4 * 3;
    let hot = read(&mut video, "hot", 1);
    reply(&mut video, &hot, 1);
    for (expected, count) in [("a", 3), ("b", 2), ("small", 1)] {
        video.thumbs.advance(&project, budget, MAX_ENTRIES);
        for key in ["a", "b", "small", "hot"] {
            if video.thumbs.lookup(key, 1).is_none() {
                video.thumbs.consider(key, || json!({"projectId":"p", "revision":1, "key":key}));
            }
        }
        let owner = video.thumbs.next_request(budget, MAX_ENTRIES).unwrap();
        assert_eq!(owner["key"], expected);
        reply(&mut video, &owner, count);
    }
    video.thumbs.advance(&project, budget, MAX_ENTRIES);
    assert!(video.thumbs.entries.contains_key("small"));
    assert!(video.thumbs.entries.contains_key("hot"));
    assert_eq!(video.thumbs.blocked.len(), 2);
    video.thumbs.advance(&project, budget, MAX_ENTRIES);
    assert!(video.thumbs.blocked.is_empty());
}

#[test]
fn saving_keeps_matching_sheets_and_skips_unsaved_trim_requests() {
    let mut panel = CreationPanel::new(Default::default());
    panel.wire.set_scope(crate::creation::BusinessScope { epoch:1, active:true, target:None, selection:0 });
    panel.enabled = true;
    panel.data["project"] = json!({"id":"p","revision":1,"assets":[{"id":"a","kind":"video"}]});
    panel.video.project = "p".into();
    panel.video.sequence = "s".into();
    let track = json!({"id":"t"});
    let mut clip = json!({"id":"c","duration":10});
    let key = thumb_key(&panel.data["project"]["assets"][0], &clip, 24., 1);
    let owner = read(&mut panel.video, &key, 1);
    reply(&mut panel.video, &owner, 1);
    panel.video.thumbs.begin_frame(&panel.data["project"], false);
    let req = panel.wire.request("timeline.edit", json!({"projectId":"p","revision":1,"sequenceId":"s"})).unwrap();
    assert!(panel.clip_thumb(&track, &clip, 0, 1, 24.).is_some());
    clip["offset"] = json!(3);
    assert!(panel.clip_thumb(&track, &clip, 0, 1, 24.).is_none());
    assert!(panel.video.thumbs.candidates.is_empty());
    panel.wire.rejected(req.ticket);
    assert!(panel.clip_thumb(&track, &clip, 0, 1, 24.).is_none());
    assert_eq!(panel.video.thumbs.candidates.len(), 1);
}

#[test]
fn shared_pixels_fit_with_two_independent_visible_indices() {
    let mut thumbs = Thumbnails::default();
    let project = json!({"id":"p","revision":1});
    let sheet = json!({"file":"shared.png", "count":2, "order":[0,1]});
    let a = json!({"projectId":"p","revision":1,"key":"a"});
    let b = json!({"projectId":"p","revision":1,"key":"b"});
    let first = Entry::from_reply(&a, &sheet);
    let pixels = WIDTH * HEIGHT * 8;
    let one = pixels + first.index_bytes;
    let budget = one + first.index_bytes;
    thumbs.admit(&a, first, budget, 2);
    thumbs.advance(&project, budget, 2);
    thumbs.consider("b", || b.clone());
    assert!(thumbs.lookup("a", 1).flatten().is_some());
    let owner = thumbs.next_request(budget, 2).unwrap();
    thumbs.received = Some((owner, Entry::from_reply(&b, &sheet)));
    thumbs.advance(&project, budget, 2);
    for key in ["b", "a", "b"] { assert!(thumbs.lookup(key, 1).flatten().is_some()); }
    assert_eq!((thumbs.bytes, thumbs.visible_bytes, thumbs.visible_count), (budget, budget, 2));
    let old = thumbs.entries.remove("a").unwrap();
    thumbs.retire(old);
    assert_eq!(thumbs.bytes, one);
    let old = thumbs.entries.remove("b").unwrap();
    thumbs.retire(old);
    assert_eq!(thumbs.bytes, 0);
}

#[test]
fn shared_picture_retires_only_after_the_last_sheet_is_evicted() {
    let mut thumbs = Thumbnails::default();
    let add = |thumbs: &mut Thumbnails, key: &str, file: &str| {
        let owner = json!({"revision":1, "key":key});
        let entry = Entry::from_reply(&owner, &json!({"file":file, "count":1, "order":[0]}));
        thumbs.admit(&owner, entry, BUDGET, 2);
    };
    add(&mut thumbs, "a", "shared.png");
    add(&mut thumbs, "b", "shared.png");
    assert_eq!(thumbs.pictures.borrow()["shared.png"].sheets, 2);
    add(&mut thumbs, "c", "new.png");
    assert_eq!(thumbs.pictures.borrow()["shared.png"].sheets, 1);
    add(&mut thumbs, "d", "next.png");
    assert!(!thumbs.pictures.borrow().contains_key("shared.png"));
}

#[test]
fn unique_tiles_drive_the_budget_and_hits_refresh_recency() {
    let mut video = VideoState::default();
    let project = json!({"id":"p", "revision":1});
    let add = |video: &mut VideoState, key: &str, count| {
        let owner = read(video, key, 1);
        reply(video, &owner, count);
        video.thumbs.begin_frame(&project, false);
    };
    add(&mut video, "hot", 1);
    assert!((WIDTH * HEIGHT * 4..WIDTH * HEIGHT * 8).contains(&video.thumbs.bytes));
    add(&mut video, "cold", 24);
    let cold = &video.thumbs.entries["cold"];
    let full = cold.index_bytes + cold.pixel_bytes;
    let hot = &video.thumbs.entries["hot"];
    for i in 1..(BUDGET - hot.index_bytes - hot.pixel_bytes) / full {
        add(&mut video, &i.to_string(), 24);
    }
    assert!(video.thumbs.lookup("hot", 1).flatten().is_some());
    add(&mut video, "next", 24);
    assert!(video.thumbs.bytes <= BUDGET);
    assert!(video.thumbs.entries.contains_key("hot"));
    assert!(!video.thumbs.entries.contains_key("cold"));
}
