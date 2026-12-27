//! Nested edits keep references to saved sequences. Offsets and cuts use the parent clock.
use super::*;
use std::collections::BTreeSet;

mod record;
use record::{Change, Take};

fn composition_scope(project: &str, seq: &Value) -> String {
    format!("composition:{}", json!([project, id(seq)]))
}

fn selected_part<'a>(seq: &'a Value, selection: &Value) -> Option<&'a Value> {
    find(&seq["compositions"], label(selection)).or_else(|| rows(&seq["compositions"]).last())
}

// A source that already depends on this sequence would make a cycle, even via an unused angle.
fn sources<'a>(sequences: &'a [Value], current: &'a str) -> Vec<&'a Value> {
    let mut parents = BTreeMap::<&str, Vec<&str>>::new();
    for seq in sequences {
        for part in rows(&seq["compositions"]) {
            for angle in rows(&part["angles"]) {
                parents.entry(label(&angle["sequenceId"])).or_default().push(id(seq));
            }
        }
    }
    let mut excluded = BTreeSet::new();
    let mut pending = vec![current];
    while let Some(key) = pending.pop() {
        if excluded.insert(key) { pending.extend(parents.remove(key).unwrap_or_default()); }
    }
    sequences.iter().filter(|seq| !excluded.contains(id(seq)) && extent(seq) > 0).collect()
}

impl VideoState {
    fn current_angle(&self, part: &Value, sheet: &Value) -> usize {
        let at = self.program_frame() - start(part);
        rows(&sheet["cuts"]).iter().filter(|c| frame(&c["at"]) <= at).max_by_key(|c| frame(&c["at"]))
            .and_then(|cut| rows(&part["angles"]).iter().position(|a| a["id"] == cut["angleId"])).unwrap_or_default()
    }
}

#[test]
fn camera_highlight_follows_skim_across_draft_cut_without_retargeting_edits() {
    let part = json!({"start":20,"duration":30,"angles":[{"id":"a"},{"id":"b"}]});
    let draft = json!({"cuts":[{"at":5,"angleId":"b"}]});
    let mut video = VideoState::default();
    video.cursor = 24;
    video.assist.preview = Some(25);
    assert_eq!(video.current_angle(&part, &draft), 1);
    assert_eq!(video.cursor - start(&part), 4);
    video.assist.preview = None;
    assert_eq!(video.current_angle(&part, &draft), 0);
}

fn cut(part: &mut Value, at: i64, angle: &str) {
    let cuts = list(part, "cuts");
    cuts.retain(|c| frame(&c["at"]) != at);
    cuts.push(json!({"at":at, "angleId":angle}));
    cuts.sort_by_key(|c| frame(&c["at"]));
}

fn properties(mut part: Value, read: impl Fn(&str) -> String) -> Result<Value, String> {
    let number = |key: &str| read(key).trim().parse::<i64>().map_err(|_| crate::i18n::tr("请填写整数帧数"));
    let (at, length) = (number("start")?, number("duration")?);
    if at < 0 || length < 1 { return Err(crate::i18n::tr("起帧至少为 0，时长至少为 1 帧").into()); }
    part["name"] = json!(read("name"));
    part["start"] = json!(at);
    part["duration"] = json!(length);
    for angle in list(&mut part, "angles") {
        angle["offset"] = json!(number(&format!("offset/{}", id(angle)))?);
    }
    Ok(part)
}

impl CreationPanel {
    fn edit_composition(&mut self, key: &str, cx: &mut Context<Self>, edit: impl FnOnce(&mut Value)) {
        self.video_edit(cx, |seq| {
            let part = list(seq, "compositions").iter_mut().find(|c| id(c) == key).ok_or(crate::i18n::tr("请选择嵌套段"))?;
            edit(part);
            Ok(())
        });
    }

    fn composition_sources(&self, seq: &Value, part: Option<&Value>, scope: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let choices = sources(rows(&self.data["project"]["sequences"]), id(seq));
        let key = format!("{scope}/source");
        let source = choices.iter().copied().find(|s| id(s) == label(&self.form[&key])).or_else(|| choices.first().copied());
        let Some(source) = source else {
            return creation_hint(crate::i18n::tr("请先给其他视频添加素材。已引用当前视频的作品会从候选中移除。"), self.palette);
        };
        let mut bar = style::actions().items_center().child(crate::i18n::tr("来源"));
        for s in choices {
            let key = key.clone();
            let choice = id(s).to_owned();
            let active = choice == id(source);
            bar = bar.child(self.action(format!("{key}/{choice}"), label(&s["name"]), window, cx,
                move |this, _| this.form[&key] = json!(choice)).selected(active).when(active, |b| b.underline()));
        }
        let length = seconds_to_frames(seq, extent(source) as f64 / fps(source)).max(1);
        let source_id = id(source).to_owned();
        let title = label(&source["name"]).to_owned();
        let selected = scope.to_owned();
        bar = bar.child(self.action(format!("{scope}/insert"), crate::i18n::tr("在播放头叠放"), window, cx, move |this, cx| {
            let key = uid();
            let part = json!({"id":key, "name":title, "start":this.video.cursor, "duration":length,
                "angles":[{"id":uid(), "sequenceId":source_id, "offset":0}], "cuts":[]});
            this.form[&selected] = json!(key);
            this.video_edit(cx, |seq| { list(seq, "compositions").push(part); Ok(()) });
        }));
        if let Some(part) = part && !rows(&part["angles"]).iter().any(|a| a["sequenceId"] == id(source)) {
            let key = id(part).to_owned();
            let source = id(source).to_owned();
            bar = bar.child(self.action(format!("{scope}/add/{key}"), crate::i18n::tr("加入所选段的机位"), window, cx, move |this, cx| {
                this.edit_composition(&key, cx, |part| {
                    list(part, "angles").push(json!({"id":uid(), "sequenceId":source, "offset":0}));
                });
            }));
        }
        bar
    }

    fn composition_settings(&mut self, part: &Value, prefix: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut bar = style::actions().items_end();
        let mut fields = vec![("name".into(), crate::i18n::tr("段名").into(), label(&part["name"]).to_owned()),
            ("start".into(), crate::i18n::tr("起帧").into(), start(part).to_string()),
            ("duration".into(), crate::i18n::tr("时长（帧）").into(), duration(part).to_string())];
        for (i, angle) in rows(&part["angles"]).iter().enumerate() {
            fields.push((format!("offset/{}", id(angle)), crate::tr_format!("{} 号偏移（帧）", "Offset {} (frames)", i + 1), frame(&angle["offset"]).to_string()));
        }
        for (path, title, initial) in fields {
            let key = format!("{prefix}/{path}");
            if self.video.originals.get(&key) != Some(&initial) {
                self.fields.remove(&key);
                self.video.originals.insert(key.clone(), initial.clone());
            }
            bar = bar.child(self.field(&key, &title, &initial, window, cx).w(px(if path == "name" { 174. } else { 128. })));
        }
        let prefix = prefix.to_owned();
        let key = id(part).to_owned();
        bar.child(self.action(format!("{prefix}/apply"), crate::i18n::tr("保存位置与偏移"), window, cx, move |this, cx| {
            let Some(part) = this.sequence().and_then(|s| find(&s["compositions"], &key)) else { return };
            match properties(part.clone(), |field| this.value(&format!("{prefix}/{field}"), cx)) {
                Ok(updated) => this.edit_composition(&key, cx, |part| *part = updated),
                Err(error) => this.error = Some(error),
            }
        }))
    }

    pub(super) fn program_angle(&self, seq: &Value) -> usize {
        if self.video.switcher.is_empty() { return 0; }
        let Some(part) = find(&seq["compositions"], &self.video.switcher) else { return 0 };
        let scope = composition_scope(&self.video.project, seq);
        let take = Take::new(&format!("{scope}/{}", id(part)), &self.data["project"]);
        let sheet = take.draft(&self.form).unwrap_or(part);
        self.video.current_angle(part, sheet)
    }

    fn camera_rolling(&self) -> bool {
        self.video.playback.playing() || self.video.playing.is_some()
    }

    fn camera_buttons(&self, part: &Value, prefix: &str, rate: f64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let take = Take::new(prefix, &self.data["project"]);
        let draft = take.draft(&self.form);
        let rolling = self.camera_rolling();
        let angles = rows(&part["angles"]);
        let cuts = rows(&draft.unwrap_or(part)["cuts"]);
        let local = self.video.cursor - start(part);
        let inside = contains(part, self.video.cursor);
        let shown = self.video.program_frame();
        let selected = self.video.current_angle(part, draft.unwrap_or(part));
        let switching = self.video.switcher == id(part);
        let mix = part["audioId"].as_str();
        let title = if !inside { crate::i18n::tr("播放头在段外") } else if rolling { crate::i18n::tr("点机位记切") }
            else if draft.is_some() { crate::i18n::tr("修改切点草稿") } else { crate::i18n::tr("在播放头切换画面") };
        let mut picture = style::actions().items_center().child(title);
        if angles.len() > 1 || switching {
            let key = id(part).to_owned();
            let first = start(part);
            picture = picture.child(self.action(format!("{prefix}/switcher"),
                if switching { crate::i18n::tr("退出切台") } else { crate::i18n::tr("实时切台") }, window, cx, move |this, _| {
                    this.video.switcher = if switching { String::new() } else { key.clone() };
                    this.video.seek(if inside { this.video.cursor } else { first });
                }).selected(switching));
        }
        let (mut picture, items) = if inside && !switching {
            self.compare_controls(picture, compare::Target::Angles(id(part).to_owned()), rate, window, cx)
        } else { (picture, &Value::Null) };
        let mut sound = style::actions().items_center().child(crate::i18n::tr("声音"));
        for (mode, title) in [(None, crate::i18n::tr("随画面")), (Some(""), crate::i18n::tr("静音"))] {
            let key = id(part).to_owned();
            sound = sound.child(self.action(format!("{prefix}/{title}"), title, window, cx, move |this, cx| {
                this.edit_composition(&key, cx, |part| {
                    if let Some(mode) = mode { part["audioId"] = json!(mode); }
                    else { part.as_object_mut().unwrap().remove("audioId"); }
                });
            }).selected(mix == mode).when(mix == mode, |b| b.underline()));
        }
        let mut remove = style::actions().items_center();
        for (i, angle) in angles.iter().enumerate() {
            let source = label(&angle["sequenceId"]);
            let name = find(&self.data["project"]["sequences"], source).map(|s| label(&s["name"])).unwrap_or(source);
            let title = format!("{} · {name}", i + 1);
            let key = id(part).to_owned();
            let camera = id(angle).to_owned();
            if inside {
                let active = contains(part, shown) && selected == i;
                let (take, camera) = (take.clone(), camera.clone());
                let item = find(items, &camera);
                let short = crate::tr_format!("{} {} 号", "{} #{}", if active { "✓" } else { crate::i18n::tr("切至") }, i + 1);
                let button = self.action(format!("{prefix}/cut/{camera}"), if item.is_some() { &short } else { &title }, window, cx, move |this, cx| {
                    take.apply(this, Change::Pick(&camera), cx);
                }).selected(active).when(active, |b| b.underline());
                picture = if switching && let Some(frame) = self.video.playback.surface(i) {
                    compare::camera(picture, frame, button)
                } else { compare::choice(picture, item, button) };
            }
            if angles.len() > 1 {
                let (key, camera) = (key.clone(), camera.clone());
                remove = remove.child(self.action(format!("{prefix}/remove/{camera}"), &crate::tr_format!("移除 {} 号机位", "Remove angle {}", i + 1), window, cx, move |this, cx| {
                    this.edit_composition(&key, cx, |part| {
                        list(part, "angles").retain(|a| id(a) != camera);
                        list(part, "cuts").retain(|c| c["angleId"] != camera);
                        if part["audioId"] == camera { part["audioId"] = json!(""); }
                    });
                }).px_2());
            }
            let active = mix == Some(id(angle));
            sound = sound.child(self.action(format!("{prefix}/audio/{camera}"), &title, window, cx, move |this, cx| {
                this.edit_composition(&key, cx, |part| part["audioId"] = json!(camera));
            }).selected(active).when(active, |b| b.underline()));
        }
        let mut marks = style::actions().items_center().child(if draft.is_some() { crate::i18n::tr("切点草稿") } else { crate::i18n::tr("切点") });
        if draft.is_some() {
            if rolling {
                marks = marks.child(self.action(format!("{prefix}/pause"), crate::i18n::tr("暂停记切"), window, cx, |this, _| {
                    this.video.playback.pause();
                    this.video.playing = None;
                }));
            } else {
                let save = take.clone();
                let discard = take.clone();
                marks = marks.child(self.action(format!("{prefix}/save-cuts"), crate::i18n::tr("保存全部切点"), window, cx,
                    move |this, cx| save.apply(this, Change::Save, cx)))
                    .child(self.action(format!("{prefix}/discard-cuts"), crate::i18n::tr("放弃记切"), window, cx,
                        move |this, cx| discard.apply(this, Change::Discard, cx)));
            }
        }
        let head = start(part);
        marks = marks.child(self.action(format!("{prefix}/head"), crate::i18n::tr("到段首"), window, cx, move |this, _| this.timeline_seek(head)));
        for c in cuts {
            let at = frame(&c["at"]);
            let number = angles.iter().position(|a| a["id"] == c["angleId"]).map(|n| n + 1).unwrap_or_default();
            let text = crate::tr_format!("{} 帧 · {} 号{}", "{} frames · #{} {}", at, number, if at < duration(part) { "" } else { crate::i18n::tr(" · 段外") });
            marks = marks.child(self.action(format!("{prefix}/jump/{at}"), &text, window, cx,
                move |this, _| this.timeline_seek(head + at)).selected(head + at == shown).px_2());
        }
        if !rolling && cuts.iter().any(|c| frame(&c["at"]) == local) {
            marks = marks.child(self.action(format!("{prefix}/delete-cut"), crate::i18n::tr("移除此切点"), window, cx, move |this, cx| {
                take.apply(this, Change::Remove, cx);
            }));
        }
        let key = id(part).to_owned();
        remove = remove.child(self.action(format!("{prefix}/remove"), crate::i18n::tr("移除嵌套段"), window, cx, move |this, cx| {
            this.video_edit(cx, |seq| { list(seq, "compositions").retain(|p| id(p) != key); Ok(()) });
        }));
        div().flex().flex_col().gap_2().child(picture)
            .child(creation_hint(if switching {
                crate::i18n::tr("点播放，同帧监看各路。点机位即时切画面并记录，声音沿用已保存的混音。暂停后改切、保存或放弃。")
            } else { crate::i18n::tr("播放时点机位记录切点，暂停后改切、保存或放弃。开启实时切台可同步切换监视器画面。") }, self.palette))
            .child(marks).child(sound).child(remove)
    }

    pub(super) fn composition_controls(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scope = composition_scope(&self.video.project, seq);
        let parts = rows(&seq["compositions"]);
        let mut bar = style::actions().child(studio::heading(crate::i18n::tr("嵌套与多机位")));
        let active = selected_part(seq, &self.form[&scope]);
        for part in parts {
            let selected = active.is_some_and(|a| id(a) == id(part));
            let (scope, key, at) = (scope.clone(), id(part).to_owned(), start(part));
            let title = crate::tr_format!("{} · {}–{} 帧", "{} · Frames {}–{}", label(&part["name"]), at, end(part));
            bar = bar.child(self.action(format!("{scope}/{key}"), &title, window, cx, move |this, _| {
                this.form[&scope] = json!(key);
                if this.video.switcher != key { this.video.switcher.clear(); }
                this.timeline_seek(at);
            }).selected(selected).when(selected, |b| b.underline()));
        }
        let mut panel = pane(self.palette, cx).child(bar).child(self.composition_sources(seq, active, &scope, window, cx));
        if let Some(part) = active {
            let prefix = format!("{scope}/{}", id(part));
            panel = panel.child(self.camera_buttons(part, &prefix, fps(seq), window, cx))
                .child(self.composition_settings(part, &prefix, window, cx))
                .child(creation_hint(crate::i18n::tr("点击切点后选机位可改切。偏移用本片帧数，正数跳过源片开头，负数延后入画。用精确预览或预渲染查看合成。"), self.palette));
        }
        panel
    }
}
