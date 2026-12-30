//! Selections and the local clipboard hold clip identities, never media or edited copies.
use super::*;
use std::collections::BTreeSet;

pub(super) const CLIPS: &str = "videoClips";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action { Copy, Paste, PasteHere, Move, MoveHere, Nudge(i64), Remove, RippleRemove }

fn available(track: &Value) -> bool { track["locked"] != true }

fn belongs_to(state: &Value, project: &Value, seq: &Value) -> bool {
    state["project"] == project["id"] && state["sequence"] == seq["id"]
}

fn bind(state: &mut Value, project: &Value, seq: &Value) {
    if !belongs_to(state, project, seq) {
        *state = json!({"project":project["id"], "sequence":seq["id"], "revision":project["revision"]});
    } else if state["revision"] != project["revision"] {
        let live: BTreeSet<_> = rows(&seq["tracks"]).iter().filter(|t| available(t))
            .flat_map(blocks).map(id).collect();
        if let Some(ids) = state["ids"].as_array_mut() { ids.retain(|key| live.contains(label(key))); }
        if rows(&state["clipboard"]).iter().any(|key| !live.contains(label(key))) { state["clipboard"] = Value::Null; }
        state["revision"] = project["revision"].clone();
    }
}

pub(super) fn members<'a>(seq: &'a Value, ids: &'a [String]) -> impl Iterator<Item = (&'a Value, &'a Value)> {
    let keys: BTreeSet<_> = ids.iter().map(String::as_str).collect();
    rows(&seq["tracks"]).iter().flat_map(|t| blocks(t).map(move |c| (t, c)))
        .filter(move |(_, c)| keys.contains(id(c)))
}

// The hit stays first for single-cut commands, including on overlapping clips.
// A press preserves the current multi-selection until release distinguishes a click from a drag.
pub(super) fn pick(seq: &Value, block: &Value, mut selected: Vec<String>) -> Vec<String> {
    let key = id(block);
    if let Some(index) = selected.iter().position(|k| k == key) {
        selected.swap(0, index);
    } else {
        selected = vec![key.to_owned()];
    }
    if let Some(group) = block["groupId"].as_str() {
        let seen: BTreeSet<_> = selected.iter().map(String::as_str).collect();
        let extra: Vec<_> = rows(&seq["tracks"]).iter().flat_map(blocks)
            .filter(|c| c["groupId"] == group && !seen.contains(id(c)))
            .map(|c| id(c).to_owned()).collect();
        selected.extend(extra);
    }
    selected
}

// Resolve implicit picture/sound pairs once against the untouched revision.
pub(super) struct MovePlan {
    pub(super) lanes: Vec<usize>,
    picks: BTreeSet<String>,
    links: BTreeSet<String>,
    first: Option<i64>,
    first_ai: Option<i64>,
}

impl MovePlan {
    pub(super) fn new(seq: &Value, ids: &[String]) -> Self {
        let picks: BTreeSet<_> = ids.iter().cloned().collect();
        let tracks = rows(&seq["tracks"]);
        let links: BTreeSet<_> = tracks.iter().flat_map(blocks).filter(|c| picks.contains(id(c)))
            .filter_map(link).map(str::to_owned).collect();
        let mut lanes = Vec::new();
        let mut first = None;
        let mut first_ai = None;
        for (i, lane) in tracks.iter().enumerate() {
            for c in blocks(lane) {
                if !picks.contains(id(c)) && !link(c).is_some_and(|key| links.contains(key)) { continue; }
                if lanes.last() != Some(&i) { lanes.push(i); }
                let at = start(c);
                first = Some(at.min(first.unwrap_or(at)));
                if ai(c) { first_ai = Some(at.min(first_ai.unwrap_or(at))); }
            }
        }
        Self { lanes, picks, links, first, first_ai }
    }

    // Clamp on the AI grid, not on the earlier media clip's arbitrary frame.
    pub(super) fn aligned_delta(&self, seq: &Value, delta: i64, nudge: bool) -> i64 {
        if delta == 0 { return 0; }
        let first = self.first.unwrap_or_default();
        let Some(at) = self.first_ai else { return delta.max(-first) };
        let target = if nudge {
            seconds_to_frames(seq, ((at as f64 / fps(seq)).round() + delta as f64).max(0.))
        } else { second_at(seq, at + delta) };
        let floor = at - first;
        if target >= floor { return target - at; }
        let seconds = (floor as f64 / fps(seq)).round();
        let nearest = seconds_to_frames(seq, seconds);
        let legal = if nearest < floor { seconds_to_frames(seq, seconds + 1.) } else { nearest };
        legal - at
    }
}

pub(super) fn move_preview(seq: &mut Value, ids: &[String], delta: i64, target: Option<&str>) -> Result<(), String> {
    let plan = MovePlan::new(seq, ids);
    apply_move(seq, &plan, delta, target)
}

// Collect first, then append: dragging down must not move a cut twice.
pub(super) fn apply_move(seq: &mut Value, plan: &MovePlan, delta: i64, target: Option<&str>) -> Result<(), String> {
    let tracks = list(seq, "tracks");
    let destination = if let Some(key) = target {
        let index = tracks.iter().position(|t| id(t) == key).ok_or(crate::i18n::tr("请选择目标轨道"))?;
        editable(&tracks[index])?;
        Some(index)
    } else { None };
    let sound = destination.map(|i| audio(&tracks[i]));
    let mut moved = Vec::new();
    for &index in &plan.lanes {
        let track = &mut tracks[index];
        editable(track)?;
        let soundtrack = audio(track);
        let same_kind = sound == Some(soundtrack);
        if sound.is_some() && !same_kind && blocks(track).any(|c| plan.picks.contains(id(c)) && !(soundtrack && c["link"].is_string())) {
            return Err(crate::i18n::tr("片段和目标轨道类型不匹配").into());
        }
        let change_lane = destination.is_some_and(|dest| index != dest);
        for group in ["clips", "generations"] {
            let Some(items) = track.get_mut(group).and_then(Value::as_array_mut) else { continue };
            items.retain_mut(|block| {
                let explicit = plan.picks.contains(id(block));
                if !explicit && !link(block).is_some_and(|key| plan.links.contains(key)) { return true; }
                block["start"] = json!(start(block) + delta);
                if change_lane && same_kind && (explicit || !soundtrack) {
                    moved.push((group, block.take()));
                    return false;
                }
                true
            });
        }
        if destination != Some(index) { refresh_extent(track); }
    }
    if let Some(i) = destination {
        let to = &mut tracks[i];
        for (group, block) in moved { list(to, group).push(block); }
        refresh_extent(to);
    }
    Ok(())
}

pub(super) fn link(block: &Value) -> Option<&str> {
    if kind(block) == "aiVideo" { Some(id(block)) } else { block["link"].as_str() }
}

// A missing trackId preserves all original lanes. The backend expands linked audio once.
pub(super) fn edit(op: &str, ids: &[String], delta: Option<i64>, track: Option<&str>) -> Value {
    let mut args = json!({"ids":ids});
    if let Some(n) = delta { args["delta"] = json!(n); }
    if let Some(key) = track { args["trackId"] = json!(key); }
    json!({"op":op, "args":args})
}

fn command_at(action: Action, seq: &Value, ids: &[String], playhead: i64, track: &str) -> Option<Value> {
    let op = match action {
        Action::Remove | Action::RippleRemove => return Some(edit("clips.remove", ids, None, None)),
        Action::Nudge(_) => "clips.move",
        Action::MoveHere => return Some(edit("clips.move", ids, None, Some(track))),
        Action::Paste | Action::PasteHere => "clips.copy",
        Action::Move => "clips.move",
        Action::Copy => return None,
    };
    let plan = MovePlan::new(seq, ids);
    let delta = if let Action::Nudge(step) = action { step } else { playhead - plan.first? };
    let delta = plan.aligned_delta(seq, delta, matches!(action, Action::Nudge(_)));
    Some(edit(op, ids, Some(delta), (action == Action::PasteHere).then_some(track)))
}

impl CreationPanel {
    pub(in crate::creation) fn timeline_selection(&self) -> Value {
        let mut value = self.video_position().unwrap_or_else(|| json!({}));
        if let Some(seq) = self.sequence() {
            let ids = self.selected_clip_ids(seq);
            value["clipId"] = json!(ids.first());
            value["clipIds"] = json!(ids);
            value["range"] = self.form["videoRange"].clone();
            value["assetId"] = json!(self.video.asset);
        }
        value
    }

    pub(in crate::creation) fn select_timeline_target(&mut self, sequence: Option<&str>, clip: Option<&str>,
        frame: Option<i64>, cx: &mut Context<Self>) -> Result<(), String> {
        let sequences = &self.data["project"]["sequences"];
        let seq = match sequence {
            Some(key) => find(sequences, key),
            None if clip.is_some() => rows(sequences).iter().find(|s| rows(&s["tracks"]).iter()
                .flat_map(blocks).any(|c| c["id"].as_str() == clip)),
            None => self.video_position().and_then(|pos| find(sequences, label(&pos["sequenceId"])))
                .or_else(|| find(sequences, label(&self.data["videoPosition"]["last"]))).or_else(|| rows(sequences).first()),
        }.ok_or("视频不存在")?;
        let hit = if let Some(key) = clip {
            let (lane, block) = rows(&seq["tracks"]).iter().find_map(|lane| blocks(lane)
                .find(|block| id(block) == key).map(|block| (lane, block))).ok_or("片段不存在")?;
            Some((id(if ai(block) { block } else { lane }).to_owned(), start(block)))
        } else { None };
        let key = id(seq).to_owned();
        self.collaboration_show(CreationPage::Video, cx);
        self.selected = key;
        self.sync_video_position();
        self.video.format = false;
        if let Some((track, at)) = hit {
            self.video.track = track;
            self.video.desk.active_row = None;
            let project = &self.data["project"];
            let seq = find(&project["sequences"], &self.video.sequence).ok_or("视频不存在")?;
            bind(&mut self.form[CLIPS], project, seq);
            self.form[CLIPS]["ids"] = json!([clip]);
            self.timeline_seek(frame.unwrap_or(at));
        } else if let Some(at) = frame {
            self.clear_clip_selection();
            self.timeline_seek(at);
        }
        Ok(())
    }

    pub(in crate::creation::video) fn clear_clip_selection(&mut self) {
        self.form[CLIPS]["ids"] = Value::Null;
    }

    pub(super) fn clip_sequence(&self) -> Option<&Value> {
        self.sequence().filter(|seq| belongs_to(&self.form[CLIPS], &self.data["project"], seq))
    }

    // Keep the explicitly picked cut on top when several blocks cover the same frame.
    pub(in crate::creation::video) fn picked_block<'a>(&self, lane: &'a Value) -> Option<&'a Value> {
        let key = rows(&self.form[CLIPS]["ids"]).first()?;
        blocks(lane).find(|c| id(c) == label(key) && contains(c, self.video.cursor))
    }

    pub(super) fn selected_clip_ids(&self, seq: &Value) -> Vec<String> {
        let selected = &self.form[CLIPS]["ids"];
        if selected.is_array() { return rows(selected).iter().map(|key| label(key).to_owned()).collect(); }
        owner(seq, &self.video.track).filter(|t| available(t))
            .and_then(|t| generation_at(t, self.video.cursor).or_else(|| clip_at(t, self.video.cursor))).map(|c| id(c).to_owned()).into_iter().collect()
    }

    pub(super) fn group_clips(&mut self, ungroup: bool, cx: &mut Context<Self>) {
        let Some(seq) = self.clip_sequence() else { return };
        let ids = self.selected_clip_ids(seq);
        if ungroup {
            if !members(seq, &ids).any(|(_, c)| c["groupId"].is_string()) { return; }
        } else if ids.len() < 2 { return; }
        let action = if ungroup { "clips.ungroup" } else { "clips.group" };
        self.send("video.edit", json!({"sequenceId":id(seq), "action":action, "clipIds":ids}), cx);
    }

    pub(super) fn clip_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(seq) = self.clip_sequence() else { return };
        let paste = matches!(action, Action::Paste | Action::PasteHere);
        let ids = if paste { rows(&self.form[CLIPS]["clipboard"]).iter().map(|key| label(key).to_owned()).collect() }
            else { self.selected_clip_ids(seq) };
        if ids.is_empty() { return; }
        if action == Action::Copy {
            self.form[CLIPS]["clipboard"] = json!(ids);
        } else if let Some(lane) = owner(seq, &self.video.track)
            && let Some(edit) = command_at(action, seq, &ids, self.video.cursor, id(lane)) {
            let mut edits = vec![edit];
            if action == Action::RippleRemove { edits.extend(ripple::close_gaps(seq, &ids)); }
            if matches!(action, Action::Nudge(_)) { self.form[CLIPS]["ids"] = json!(ids); }
            self.timeline_batch(edits, cx);
        }
    }

    pub(in crate::creation::video) fn batch_properties(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let selected = self.selected_clip_ids(seq);
        if selected.len() < 2 || !belongs_to(&self.form[CLIPS], &self.data["project"], seq) { return None; }
        let mut picture = Vec::new();
        let mut sound = Vec::new();
        for (lane, clip) in members(seq, &selected) {
            if !available(lane) || !clip["assetId"].is_string() { continue; }
            let list = if audio(lane) { &mut sound } else { &mut picture };
            list.push(id(clip));
        }
        if sound.len() + picture.len() < 2 { return None; }
        let title = crate::tr_format!("批量修改 · 画面 {} / 音频 {}", "Batch edit · video {} / audio {}", picture.len(), sound.len());
        let mut panel = div().flex_none().flex().flex_col().gap_1().child(studio::heading(&title));
        let mut fields = style::actions();
        let mut changes = Vec::new();
        for (ids, params) in [(&picture, &[
            ("x","X"), ("y","Y"), ("scale",crate::i18n::tr("缩放")), ("rotation",crate::i18n::tr("旋转")),
            ("opacity",crate::i18n::tr("不透明度"))][..]),
            (&sound, &[("volume",crate::i18n::tr("音量")),("pan",crate::i18n::tr("声像"))][..])] {
            if ids.is_empty() { continue; }
            for &(field, name) in params {
                let key = format!("batch-clip-{field}");
                fields = fields.child(self.field(&key,name,"",window,cx).w(px(106.)));
            }
            changes.push((ids.clone(), params.iter().map(|p| p.0).collect::<Vec<_>>()));
        }
        panel = panel.child(fields);
        for (ids, fields) in changes {
            let title = if fields.contains(&"volume") { crate::tr_format!("应用音频参数", "Apply audio") }
                else { crate::tr_format!("应用画面参数", "Apply video") };
            let sequence = id(seq).to_owned();
            let ids = json!(ids);
            panel = panel.child(self.action(format!("batch-apply-{}", fields[0]), &title, window, cx, move |this,cx| {
                let mut values = json!({});
                for &field in &fields {
                    let key = format!("batch-clip-{field}");
                    let text = this.value(&key,cx);
                    if text.trim().is_empty() { continue; }
                    let Some(number) = text.trim().parse::<f64>().ok().filter(|v| v.is_finite()) else {
                        this.error = Some(crate::tr_format!("请填写有效数字：{field}", "Enter a number for {field}"));
                        return;
                    };
                    values[field] = json!(number);
                }
                if values == json!({}) { return; }
                this.send("video.edit", json!({"sequenceId":sequence,"action":"clips.setAttributes","clipIds":ids,"values":values}),cx);
            }));
        }
        Some(panel)
    }

    pub(super) fn clip_actions(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        bind(&mut self.form[CLIPS], &self.data["project"], seq);
        let count = self.selected_clip_ids(seq).len();
        let copied = rows(&self.form[CLIPS]["clipboard"]).len();
        let here = owner(seq, &self.video.track).is_some_and(available);
        // Keep a single row even in gaps: cursor movement must not resize the program view.
        let mut bar = style::actions().gap_1().min_h(px(32.)).flex_shrink_0();
        for (action, title, enabled) in [
            (Action::Copy, crate::i18n::tr("复制"), count > 0), (Action::Paste, crate::i18n::tr("粘贴到播放头"), copied > 0),
            (Action::Move, crate::i18n::tr("移到播放头"), count > 0), (Action::PasteHere, crate::i18n::tr("粘贴至当前轨"), here && copied > 0),
            (Action::MoveHere, crate::i18n::tr("仅换至当前轨"), here && count > 0), (Action::Remove, crate::i18n::tr("删除所选"), count > 0),
            (Action::RippleRemove, crate::i18n::tr("波纹删除"), count > 0),
        ] {
            if !enabled { continue; }
            let button = self.action(format!("video-clips-{title}"), title, window, cx,
                move |this, cx| this.clip_action(action, cx)).px_2().h(px(32.)).text_size(type_px(15.))
                .on_any_mouse_down(|_, window, _| window.prevent_default());
            bar = bar.child(button);
        }
        if here {
            let ids = self.selected_clip_ids(seq);
            let plain = !ids.is_empty() && members(seq, &ids).all(|(_, c)| c["assetId"].is_string());
            for (action, title, enabled) in [
                ("clips.insert", crate::tr_format!("磁性插入", "Insert at playhead"), plain),
                ("clips.closeGaps", crate::tr_format!("消除轨道空隙", "Close track gaps"), true),
                ("clips.splitAtMarkers", crate::tr_format!("按标记切分", "Split at markers"), plain && !rows(&seq["markers"]).is_empty()),
            ] {
                if !enabled { continue; }
                bar = bar.child(self.action(action, &title, window, cx, move |this, cx| {
                    let Some(seq) = this.clip_sequence() else { return };
                    let mut args = json!({"sequenceId":id(seq),"action":action});
                    if action == "clips.closeGaps" {
                        let Some(track) = owner(seq, &this.video.track) else { return };
                        args["trackId"] = json!(id(track));
                    } else {
                        args["clipIds"] = json!(this.selected_clip_ids(seq));
                        if action == "clips.insert" { args["at"] = json!(this.video.cursor); }
                    }
                    this.send("video.edit", args, cx);
                }).px_2().h(px(32.)).text_size(type_px(15.)));
            }
        }
        let mut summary = crate::tr_format!("第 {} 帧", "Frame {}", self.video.cursor);
        if count > 0 { summary.push_str(&crate::tr_format!(" · 选中 {count} 段", " · {count} segments selected")); }
        if copied > 0 { summary.push_str(&crate::tr_format!(" · 已复制 {copied} 段", " · {copied} segments copied")); }
        bar.child(studio::caption(&summary, self.palette).ml_auto().truncate())
    }
}

#[cfg(test)]
#[test]
fn grouped_pick_preserves_the_hit_and_expands_across_lanes_once() {
    let seq = json!({"tracks":[{"clips":[{"id":"a","groupId":"g"},{"id":"other"}]},
        {"clips":[{"id":"b","groupId":"g"},{"id":"c","groupId":"h"}]}]});
    let hit = &seq["tracks"][1]["clips"][0];
    assert_eq!(pick(&seq, hit, vec!["other".into()]), ["b", "a"]);
    assert_eq!(pick(&seq, hit, vec!["other".into(), "b".into(), "a".into()]), ["b", "other", "a"]);
    assert_eq!(pick(&seq, hit, vec![]), ["b", "a"]);
}

#[cfg(test)]
#[test]
fn group_gestures_share_one_offset_and_change_lanes_only_on_explicit_target() {
    let seq = json!({"tracks":[
        {"id":"v","kind":"video","clips":[{"id":"a","start":20,"duration":10,"offset":2,"link":"pair"},
            {"id":"b","start":50,"duration":5,"offset":0}]},
        {"id":"s","kind":"audio","clips":[{"id":"sound","start":20,"duration":10,"offset":2,"link":"pair"}]}
    ]});
    let ids = vec!["b".to_owned(), "a".to_owned()];
    let at = |action| command_at(action, &seq, &ids, 12, "dest").unwrap();
    assert_eq!(at(Action::Remove), json!({"op":"clips.remove","args":{"ids":ids}}));
    assert_eq!(at(Action::Nudge(-1)), json!({"op":"clips.move","args":{"ids":ids,"delta":-1}}));
    assert_eq!(at(Action::Paste), json!({"op":"clips.copy","args":{"ids":ids,"delta":-8}}));
    assert_eq!(at(Action::PasteHere)["args"], json!({"ids":ids,"delta":-8,"trackId":"dest"}));
    assert_eq!(at(Action::MoveHere)["args"], json!({"ids":ids,"trackId":"dest"}));
    let drag = Drag { anchor: 52, snap: false, edges: vec![50,55,20,30], ids, ..edge_drag(Some("b"), Edge::Body, -32) };
    let ui = VideoState { track: "v".into(), ..Default::default() };
    let (preview, edit, cursor) = drag.project(&seq, &ui).unwrap();
    assert_eq!(edit, [json!({"op":"clips.move","args":{"ids":["b","a"],"delta":-20}})]);
    assert_eq!(cursor, 30);
    assert_eq!(preview["tracks"][0]["clips"][1]["start"], 30);
    for track in rows(&preview["tracks"]) { assert_eq!(start(&track["clips"][0]), 0); }
}

#[cfg(test)]
#[test]
fn generation_edits_share_whole_seconds_on_both_lanes() {
    for kind in ["aiVideo", "aiAudio"] {
        let mut seq = json!({"fps":30000,"fpsDen":1001,"tracks":[]});
        let key = insert_generation(&mut seq, "", new_track(kind, 44, 90));
        let ids = vec![key.clone()];
        let ui = VideoState { track: key.clone(), ..Default::default() };
        assert_eq!(start(subject(&seq, &key).unwrap()), 30);
        let drag = Drag { ids: ids.clone(), snap: false, ..edge_drag(None, Edge::Body, 47) };
        let (preview, commands, _) = drag.project(&seq, &ui).unwrap();
        assert_eq!(start(subject(&preview, &key).unwrap()), 90);
        assert_eq!(commands[0]["args"]["delta"], 60);
        assert_eq!(command_at(Action::Nudge(1), &seq, &ids, 0, "").unwrap()["args"]["delta"], 30);
        assert_eq!(command_at(Action::Paste, &seq, &ids, 301, "").unwrap()["args"]["delta"], 270);
        let trim = Drag { snap: false, ..edge_drag(None, Edge::Tail, 20) };
        let (preview, commands, _) = trim.project(&seq, &ui).unwrap();
        assert_eq!(duration(subject(&preview, &key).unwrap()), 120);
        assert_eq!(commands[0]["args"]["duration"], 120);
    }
}

#[cfg(test)]
#[test]
fn mixed_paste_and_nudge_use_the_first_reachable_fractional_rate_second() {
    let seq = json!({"fps":30000,"fpsDen":1001,"tracks":[
        {"kind":"video","clips":[{"id":"c","start":46}],
         "generations":[{"id":"g","kind":"aiVideo","start":539}]},
        {"kind":"audio","clips":[{"id":"s","link":"g","start":539}]}
    ]});
    for selected in ["g", "s"] {
        let ids = ["c".to_owned(), selected.to_owned()];
        for action in [Action::Paste, Action::Move, Action::Nudge(-1)] {
            let edit = command_at(action, &seq, &ids, 0, "").unwrap();
            assert_eq!(edit["args"]["delta"], -30);
        }
    }
}

#[cfg(test)]
#[test]
fn vertical_preview_moves_media_and_storyboards_without_retiming_local_marks() {
    let mut seq = json!({"tracks":[
        {"id":"v","kind":"video","generations":[{"id":"g","kind":"aiVideo","start":0,"duration":20,"frames":[{"at":3}]}],
            "clips":[{"id":"c","start":20,"duration":30,"link":"l"}]},
        {"id":"a","kind":"audio","clips":[{"id":"s","start":0,"duration":20,"link":"g"},{"id":"b","start":20,"duration":30,"link":"l"}]},
        {"id":"to","kind":"video","clips":[]}
    ]});
    let ui = VideoState { track: "g".into(), ..Default::default() };
    let mut drag = Drag { destination: Some(Destination::Lane("to".into())), ids: vec!["g".into(),"c".into()],
        ..edge_drag(None, Edge::Body, 0) };
    let landed = drag.preview(&seq, &ui).unwrap();
    drag.destination = None;
    assert!(drag.preview(&seq, &ui).is_none());
    drag.destination = Some(Destination::Insert { index: 1, lane: new_track("video", 0, 0) });
    let inserted = drag.preview(&seq, &ui).unwrap();
    assert_eq!(id(owner(&inserted, "g").unwrap()), id(&inserted["tracks"][1]));
    assert_eq!(rows(&landed["tracks"]).len(), 3);
    let mut moved = Rc::unwrap_or_clone(landed);
    assert_eq!(blocks(&moved["tracks"][0]).count(), 0);
    assert_eq!(id(owner(&moved,"g").unwrap()), "to");
    assert_eq!(moved["tracks"][1]["clips"], seq["tracks"][1]["clips"]);
    move_preview(&mut moved, &drag.ids, 6, Some("v")).unwrap();
    assert_eq!(moved["tracks"][0]["generations"][0]["frames"][0]["at"], 3);
    assert_eq!(moved["tracks"][1]["clips"][0]["start"], 6);
    assert_eq!(moved["tracks"][1]["clips"][1]["start"], 26);
    seq["tracks"][2]["locked"] = json!(true);
    assert!(move_preview(&mut seq, &drag.ids, 2, Some("to")).is_err());
}

#[cfg(test)]
#[test]
fn clipboard_and_selection_are_local_to_the_current_project_and_sequence() {
    let mut state = Value::Null;
    let mut project = json!({"id":"p","revision":1});
    let mut seq = json!({"id":"s","tracks":[{"kind":"video","clips":[{"id":"a"}]}]});
    bind(&mut state, &project, &seq);
    for change in ["revision", "sequence", "project"] {
        state["ids"] = json!(["a", "b"]);
        state["clipboard"] = state["ids"].clone();
        match change {
            "revision" => project["revision"] = json!(2),
            "sequence" => seq["id"] = json!("next"),
            _ => project["id"] = json!("other"),
        }
        bind(&mut state, &project, &seq);
        assert!(state["clipboard"].is_null());
        if change == "revision" { assert_eq!(state["ids"], json!(["a"])); } else { assert!(state["ids"].is_null()); }
    }
}
