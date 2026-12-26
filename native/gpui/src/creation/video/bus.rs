//! Stereo bus, selected dialogue clips and analysis of the saved mix.
use super::*;
use crate::controls::StatusHint;

fn set_bus(seq: &mut Value, gain: &str, limit: &str, normalize: bool) -> Result<(), String> {
    let mut bus = json!({});
    if normalize { bus["normalize"] = json!(true); }
    if !gain.trim().is_empty() {
        let volume = gain.trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.)
            .ok_or(crate::i18n::tr("总线增益请填写非负倍数"))?;
        if volume != 1. { bus["volume"] = json!(volume); }
    }
    if !limit.trim().is_empty() {
        let peak = limit.trim().parse::<f64>().ok().filter(|n| (0.0625..=1.).contains(n))
            .ok_or(crate::i18n::tr("样本限幅范围 0.0625–1，留空关闭"))?;
        bus["limit"] = json!(peak);
    }
    if bus.as_object().unwrap().is_empty() { seq.as_object_mut().unwrap().remove("bus"); }
    else { seq["bus"] = bus; }
    Ok(())
}

// Inspect compares the two original streams from source zero. Account for both
// trimmed heads and both timeline positions when moving the second selection.
fn sync_delta(reference: &Value, target: &Value, offset: i64) -> i64 {
    start(reference) - frame(&reference["offset"]) + offset + frame(&target["offset"]) - start(target)
}

fn beat_markers(seq: &mut Value, beats: &[Value], color: &str) {
    let markers = list(seq, "markers");
    let mut occupied: BTreeSet<_> = markers.iter().map(|m| frame(&m["at"])).collect();
    for (index, at) in beats.iter().filter_map(Value::as_i64).enumerate() {
        if occupied.insert(at) {
            let name = crate::tr_format!("节拍 {}", "Beat {}", index + 1);
            markers.push(json!({"id":uid(), "name":name, "at":at, "color":color}));
        }
    }
    markers.sort_by_key(|m| frame(&m["at"]));
}

impl CreationPanel {
    fn mix_selection<'a>(&self, seq: &'a Value) -> Vec<&'a Value> {
        let picks = &self.form["videoClips"]["ids"];
        if picks.is_array() {
            return rows(picks).iter().filter_map(|key| rows(&seq["tracks"]).iter()
                .filter(|t| audio(t) && t["locked"] != true)
                .find_map(|t| find(&t["clips"], label(key)))).collect();
        }
        owner(seq, &self.video.track).filter(|t| audio(t) && t["locked"] != true)
            .and_then(|t| clip_at(t, self.video.cursor)).into_iter().collect()
    }

    pub(super) fn bus_controls(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scope = format!("bus:{}", json!([self.video.project, id(seq)]));
        let gain = format!("{scope}/volume");
        let limit = format!("{scope}/limit");
        let saved = &seq["bus"];
        if self.form[&scope]["source"] != *saved {
            self.fields.remove(&gain);
            self.fields.remove(&limit);
            self.form[&scope] = json!({"source":saved, "normalize":saved["normalize"] == true});
        }
        let normalize = self.form[&scope]["normalize"] == true;
        let volume = saved["volume"].as_f64().unwrap_or(1.);
        let peak = saved["limit"].as_f64().map(|n| n.to_string()).unwrap_or_default();
        let bypass = saved["normalize"] != true && volume == 1. && peak.is_empty();
        let title = if bypass { crate::i18n::tr("立体声总线 · 已旁路") } else { crate::i18n::tr("立体声总线") };
        let forced = self.palette == NativePalette::Contrast;
        let mut bar = style::actions().items_end()
            .child(self.action(format!("{scope}/normalize"), if normalize { crate::i18n::tr("✓ 归一至 -16 LUFS") } else { crate::i18n::tr("归一至 -16 LUFS") }, window, cx,
                move |this, _| this.form[&scope]["normalize"] = json!(!normalize)).selected(normalize)
                .tooltip(move |_, cx| cx.new(|_| StatusHint(
                    crate::i18n::tr("先将混音归一到目标响度，再应用总增益和样本限幅。限幅值按满幅比例填写，范围 0.0625–1。").into(), forced)).into()))
            .child(self.field(&gain, crate::i18n::tr("总增益 ×"), &volume.to_string(), window, cx).w(px(106.)))
            .child(self.field(&limit, crate::i18n::tr("样本限幅 · 留空关闭"), &peak, window, cx).w(px(176.)))
            .child(self.action("video-bus-save", crate::i18n::tr("保存总线"), window, cx, move |this, cx| {
                let gain = this.value(&gain, cx);
                let limit = this.value(&limit, cx);
                this.video_edit(cx, |seq| set_bus(seq, &gain, &limit, normalize));
            }));
        if !bypass {
            bar = bar.child(self.action("video-bus-bypass", crate::i18n::tr("复位并旁路"), window, cx,
                |this, cx| this.video_edit(cx, |seq| set_bus(seq, "", "", false)))
                .tooltip(move |_, cx| cx.new(|_| StatusHint(
                    crate::i18n::tr("将总增益恢复为 1，关闭归一与限幅。各片段的音量、声像与效果保持。").into(), forced)).into()));
        }
        bar = bar.child(self.action("video-bus-analyze", crate::i18n::tr("分析已保存混音"), window, cx, |this, cx| {
            this.video.stop();
            this.data["analysis"] = Value::Null;
            this.send("mix.analyze", json!({"sequenceId":this.video.sequence}), cx);
        }).tooltip(move |_, cx| cx.new(|_| StatusHint(
            crate::i18n::tr("离线测量已保存视频的整段播放文件。读数包含 AAC 编码的影响；静音或片段过短时，缺少的读数显示为 —。").into(), forced)).into()));
        for (mode, name) in [("beats", crate::i18n::tr("检测节拍")), ("silence", crate::i18n::tr("查找静音")),
            ("levels", crate::i18n::tr("分析电平"))] {
            bar = bar.child(self.action(format!("video-bus-{mode}"), name, window, cx, move |this, cx| {
                this.video.stop();
                this.data["videoReport"] = Value::Null;
                this.send("video.inspect", json!({"sequenceId":this.video.sequence, "mode":mode}), cx);
            }));
        }
        let mut panel = pane(self.palette, cx).child(title).child(bar);
        let clips = self.mix_selection(seq);
        let keys: Vec<_> = clips.iter().map(|c| id(c)).collect();
        let mut tools = style::actions();
        if !clips.is_empty() {
            let on = clips.iter().all(|c| c["voiceEnhance"] == true);
            let selected: BTreeSet<_> = keys.iter().map(|s| s.to_string()).collect();
            let title = crate::tr_format!("对白增强 · {} 段", "Voice enhancement · {} clips", selected.len());
            tools = tools.child(self.action("mix-voice", &title, window, cx, move |this, cx| {
                this.video_edit(cx, |seq| {
                    for lane in list(seq, "tracks").iter_mut().filter(|t| audio(t) && t["locked"] != true) {
                        for clip in list(lane, "clips").iter_mut().filter(|c| selected.contains(id(c))) {
                            clip["voiceEnhance"] = json!(!on);
                        }
                    }
                    Ok(())
                });
            }).selected(on));
        }
        let report = &self.data["videoReport"];
        if let [reference, target] = clips.as_slice() {
            let args = json!({"sequenceId":id(seq), "mode":"sync", "assetId":target["assetId"], "referenceId":reference["assetId"]});
            let duck = json!({"sequenceId":id(seq),"action":"audio.duck","clipId":id(target),
                "ranges":[{"start":start(reference),"end":start(reference)+duration(reference)}]});
            tools = tools.child(self.action("mix-duck", &crate::tr_format!("第一段期间压低第二段 12 dB", "Duck second clip by 12 dB during first"), window, cx,
                move |this, cx| this.send("video.edit", duck.clone(), cx)));
            let pair = json!(keys);
            let same_pair = self.form["mixSyncPair"] == pair;
            tools = tools.child(self.action("mix-sync", crate::i18n::tr("检测偏移 · 先选为参考"), window, cx, move |this, cx| {
                this.video.stop();
                this.form["mixSyncPair"] = pair.clone();
                this.data["videoReport"] = Value::Null;
                this.send("video.inspect", args.clone(), cx);
            }));
            if report["mode"] == "sync" && report["projectId"] == self.video.project && report["sequenceId"] == id(seq)
                && report["revision"] == self.data["project"]["revision"] && same_pair {
                panel = panel.child(studio::caption(label(&report["summary"]), self.palette));
                if let Some(offset) = report["offsetFrames"].as_i64() {
                    let delta = sync_delta(reference, target, offset);
                    if clips.iter().any(|c| c["speed"].as_f64().unwrap_or(1.) != 1. || !rows(&c["speedKeys"]).is_empty() || frame(&c["stream"]) != 0) {
                        panel = panel.child(crate::i18n::tr("自动对齐适用于原速、第一音频流的片段"));
                    } else if start(target) + delta < 0 {
                        panel = panel.child(crate::i18n::tr("对齐后起点早于第 0 帧，请交换选择顺序"));
                    } else if delta == 0 {
                        panel = panel.child(crate::i18n::tr("片段已对齐"));
                    } else {
                        let key = id(target).to_owned();
                        let title = crate::tr_format!("对齐第二段 · {delta:+} 帧", "Align second clip · {delta:+} frames");
                        tools = tools.child(self.action("mix-align", &title, window, cx, move |this, cx| {
                            this.timeline_batch(vec![json!({"op":"clips.move", "args":{"ids":[key], "delta":delta}})], cx);
                        }));
                    }
                }
            }
        } else {
            panel = panel.child(studio::caption(crate::i18n::tr("选中音频片段可增强对白，Ctrl 加选第二段可按声音对齐。"), self.palette));
        }
        if let Some(summary) = report["summary"].as_str()
            && report["mode"].as_str().is_none_or(|mode| matches!(mode, "beats" | "silence" | "levels"))
            && report["sequenceId"].as_str().is_none_or(|s| s == id(seq))
            && (report["revision"].is_null() || report["revision"] == self.data["project"]["revision"]) {
            panel = panel.child(studio::caption(summary, self.palette));
            if report["mode"] == "silence" && report["projectId"] == self.video.project
                && let [clip] = clips.as_slice() && !rows(&report["intervals"]).is_empty() {
                let args = json!({"sequenceId":id(seq),"action":"clips.removeSilence","clipId":id(clip),
                    "intervals":report["intervals"],"clock":"timeline"});
                tools = tools.child(self.action("mix-cut-silence", &crate::tr_format!("按混音静音区间裁剪所选段", "Cut mix silence from selected clip"),
                    window, cx, move |this, cx| this.send("video.edit", args.clone(), cx)));
            }
            if report["mode"] == "beats" && report["projectId"] == self.video.project && !rows(&report["beats"]).is_empty() {
                tools = tools.child(self.action("mix-beat-markers", crate::i18n::tr("节拍转时间线标记"), window, cx, |this, cx| {
                    let color = format!("#{:06X}", this.palette.colors().accent);
                    let beats = this.data["videoReport"]["beats"].clone();
                    this.video_edit(cx, |seq| { beat_markers(seq, rows(&beats), &color); Ok(()) });
                }));
            }
        }
        panel = panel.child(tools);
        let result = &self.data["analysis"];
        if result["projectId"] == self.video.project && result["sequenceId"] == id(seq)
            && result["revision"] == self.data["project"]["revision"] {
            let level = |key: &str| result[key].as_f64().map(|n| format!("{n:.2}")).unwrap_or_else(|| "—".into());
            panel = panel.child(crate::tr_format!("播放文件实测 · 综合响度 {} LUFS · 真峰值 {} dBTP · 响度范围 {} LU", "Measured playback · Integrated {} LUFS · True peak {} dBTP · Loudness range {} LU",
                level("integratedLufs"), level("truePeakDbtp"), level("rangeLu")));
        }
        panel
    }
}

#[cfg(test)]
#[test]
fn sync_uses_both_trimmed_heads_and_absolute_starts() {
    let reference = json!({"start":50, "offset":12});
    let target = json!({"start":60, "offset":19});
    assert_eq!(sync_delta(&reference, &target, 3), 0);
    assert_eq!(sync_delta(&reference, &target, -2), -5);
}

#[cfg(test)]
#[test]
fn beat_markers_keep_existing_notes_and_one_marker_per_new_frame() {
    let mut seq = json!({"markers":[{"at":24,"note":"cut"}]});
    beat_markers(&mut seq, rows(&json!([0, 0, 24, 48])), "#FF8800");
    let markers = rows(&seq["markers"]);
    assert_eq!(markers.iter().map(|m| frame(&m["at"])).collect::<Vec<_>>(), [0, 24, 48]);
    assert_eq!(markers[1]["note"], "cut");
    assert_ne!(id(&markers[0]), id(&markers[2]));
}
