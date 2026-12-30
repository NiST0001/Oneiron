//! Script links live on individual cuts. The text view derives the reverse list.
use super::*;
use crate::controls::RowBand;
use oneiron_native_dev::scroll::SmoothViewport;

fn set_link(sequence: &mut Value, clip: &str, link: Option<&Value>) -> Option<()> {
    for lane in sequence["tracks"].as_array_mut()? {
        if lane["locked"] == true { continue; }
        for key in ["clips", "generations"] {
            if let Some(items) = lane.get_mut(key).and_then(Value::as_array_mut)
                && let Some(item) = items.iter_mut().find(|c| c["id"] == clip) {
                if let Some(link) = link { item["scriptLink"] = link.clone(); }
                else { item.as_object_mut()?.remove("scriptLink"); }
                return Some(());
            }
        }
    }
    None
}

impl CreationPanel {
    pub(super) fn pick_script_line(&mut self, open: bool, cx: &mut Context<Self>) {
        self.form["scriptPick"] = Value::Null;
        if open { return; }
        let id = &self.text.loaded;
        let Some(doc) = self.text.docs.get(id) else { return };
        if self.text.dirty {
            self.notice = Some(crate::tr_format!("请先保存剧本，再关联片段。", "Save the script before linking clips."));
            return;
        }
        let cursor = if let Some(rich) = &self.text.rich { rich.active_source_offset(cx) }
            else { self.text.editor.as_ref().map(|e| e.read(cx).selected_range().start) };
        if let Some(link) = cursor.and_then(|at| anchor::capture(&doc.content, at, id, doc.updated_at)) {
            self.form["scriptPick"] = link;
            self.text.report = None;
        } else {
            self.notice = Some(crate::tr_format!("请把光标放在有文字的剧本行。", "Place the cursor on a nonempty script line."));
        }
    }

    fn save_script_link(&mut self, sequence: &str, clip: &str, link: Option<&Value>, cx: &mut Context<Self>) {
        let Some(mut seq) = studio::find(&self.data["project"]["sequences"], sequence).cloned() else { return };
        if set_link(&mut seq, clip, link).is_some() {
            self.send("sequences.save", json!({"sequence":seq}), cx);
        }
    }

    pub(super) fn script_clips(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let pick = &self.form["scriptPick"];
        let line = &pick["line"];
        let text = label(&pick["text"]);
        let mut panel = div().flex().flex_col().min_w_0().gap_1()
            .child(studio::caption(&crate::tr_format!("第 {line} 行 · {text}", "Line {line} · {text}"), self.palette).truncate());
        let mut slots = Vec::new();
        for (s, sequence) in rows(&self.data["project"]["sequences"]).iter().enumerate() {
            for (t, lane) in rows(&sequence["tracks"]).iter().enumerate() {
                if lane["kind"] != "video" { continue; }
                for key in ["clips", "generations"] {
                    for (i, clip) in rows(&lane[key]).iter().enumerate() {
                        let old = &clip["scriptLink"];
                        let rank = if old == pick { 0 } else if old["assetId"] == pick["assetId"] { 1 } else { 2 };
                        slots.push((rank, s, clip["start"].as_u64().unwrap_or_default(), t, key, i));
                    }
                }
            }
        }
        if slots.is_empty() { return panel.child(studio::caption(&crate::tr_format!("请先在视频轨添加片段。", "Add clips to a video track first."), self.palette)); }
        slots.sort_unstable();
        let owner = cx.weak_entity();
        let height = px(40. * slots.len().min(5) as f32);
        let band = RowBand::new(slots.len(), 38., 2., move |visible,_,window,cx| {
            owner.update(cx, |view,cx| visible.map(|row| {
                let (_,s,frame,t,key,i) = slots[row];
                let seq = &view.data["project"]["sequences"][s];
                let lane = &seq["tracks"][t];
                let clip = &lane[key][i];
                let seq_id = studio::id(seq).to_owned();
                let clip_id = studio::id(clip).to_owned();
                let old = &clip["scriptLink"];
                let pick = &view.form["scriptPick"];
                let linked = old == pick;
                let title = [label(&clip["name"]),label(&clip["director"]["prompt"]),label(&lane["name"]),&clip_id]
                    .into_iter().find(|s| !s.is_empty()).unwrap_or_default();
                let mut title = format!("{} · {frame}f · {title}",label(&seq["name"]));
                if old.is_object() { title.push_str(&format!(" · {}",label(&old["text"]))); }
                let target = (seq_id.clone(),clip_id.clone());
                let mut bar = div().flex().items_center().min_w_0().gap_1().child(view.action(format!("script-locate-{row}"), &title, window,cx,move |this,cx| {
                    this.text_store_current(cx);
                    if let Err(error) = this.select_timeline_target(Some(&target.0),Some(&target.1),None,cx) { this.error = Some(error); }
                    else { this.form["scriptClip"] = json!(target.1); }
                }).flex_1().min_w_0().selected(linked));
                if lane["locked"] != true {
                    let title = if linked { crate::tr_format!("解除关联", "Unlink") }
                        else if old.is_object() { crate::tr_format!("改关联到此行", "Relink here") }
                        else { crate::tr_format!("关联", "Link") };
                    let link = (!linked).then(|| pick.clone());
                    bar = bar.child(view.action(format!("script-bind-{row}"), &title, window,cx,move |this,cx| {
                        this.save_script_link(&seq_id,&clip_id,link.as_ref(),cx);
                    }));
                }
                bar.into_any_element()
            }).collect()).unwrap_or_default()
        });
        panel = panel.child(div().id("script-clips").h(height).flex().flex_col().smooth_y(window,cx,None).child(band));
        panel
    }

    pub(in crate::creation) fn script_origin(&self, seq: &Value, clip: &Value, locked: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let link = clip.get("scriptLink")?.clone();
        let id = link["assetId"].as_str()?.to_owned();
        let asset = studio::find(&self.data["project"]["assets"], &id);
        let name = asset.and_then(|a| a["name"].as_str()).unwrap_or(&id);
        let line = &link["line"];
        let mut panel = div().flex_none().flex().flex_col().gap_1().child(studio::caption(&crate::tr_format!("剧本 · {name} · 第 {line} 行", "Script · {name} · line {line}"), self.palette))
            .child(label(&link["text"]).to_owned());
        let mut bar = style::actions();
        if let Some(asset) = asset {
            if asset["updatedAt"] != link["updatedAt"] {
                panel = panel.child(studio::caption(&crate::tr_format!("剧本已更新，请核对原文", "Script updated — review the source"),self.palette));
            }
            bar = bar.child(self.action("script-open", &crate::tr_format!("跳到剧本", "Go to script"), window,cx,move |this,cx| {
                this.form["nextScript"] = link.clone();
                this.mount_page(CreationPage::Text, false, cx);
            }));
        } else { bar = bar.child(crate::tr_format!("剧本已移除", "Script removed")); }
        if !locked {
            let (sequence,cut) = (studio::id(seq).to_owned(),studio::id(clip).to_owned());
            bar = bar.child(self.action("script-unlink", &crate::tr_format!("解除关联", "Unlink"), window,cx,move |this,cx| {
                this.save_script_link(&sequence,&cut,None,cx);
            }));
        }
        Some(panel.child(bar))
    }

    pub(super) fn follow_script_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.form["scriptJump"]["assetId"].as_str().map(str::to_owned) else { return };
        if self.text.selected != id || self.text.project.is_empty() {
            let jump = self.form["scriptJump"].take();
            self.open_text_asset(&id,cx);
            self.form["scriptJump"] = jump;
            cx.notify();
            return;
        }
        if self.text.loaded != id || self.text.editor_pending.is_some() { return; }
        self.text.focus_mode = false;
        let link = self.form["scriptJump"].take();
        let Some(source) = self.text_current_value(cx) else { return };
        if let Some((at,changed)) = anchor::resolve(&source,&link) {
            if self.text.mode == Mode::Render { self.text_ensure_rich(window,cx); }
            self.text_goto(at,window,cx);
            if changed { self.notice = Some(crate::tr_format!("原文有改动或重复，请核对定位。", "Edited or repeated line — check the match.")); }
        } else {
            self.notice = Some(crate::tr_format!("未找到原段落，请重新关联。", "Original line not found. Relink the clip."));
        }
    }
}

#[test]
fn script_links_follow_exact_cuts_and_leave_directors_intact() {
    let mut seq = json!({"tracks":[{"clips":[{"id":"a"}],"generations":[{"id":"b","director":{"prompt":"shot"}}]}]});
    let link = anchor::capture("雨",0,"doc",1).unwrap();
    for key in ["a","b"] { assert!(set_link(&mut seq,key,Some(&link)).is_some()); }
    set_link(&mut seq,"a",None);
    assert!(seq["tracks"][0]["clips"][0].get("scriptLink").is_none());
    assert_eq!(seq["tracks"][0]["generations"][0]["scriptLink"],link);
    assert_eq!(seq["tracks"][0]["generations"][0]["director"]["prompt"],"shot");
}
