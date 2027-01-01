use super::*;
use super::fence::{Fence, in_code};
use gpui_base::input::InputEditsEvent;
use oneiron_native_dev::scroll::SmoothViewport;

#[derive(Clone)]
struct Chapter(String, String, usize, String);
impl Render for Chapter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().max_w(px(320.)).truncate().child(self.3.clone())
    }
}

// Drop above an earlier sibling or below a later sibling, including its descendants.
fn reorder(source: &str, outline: &[OutlineItem], from: usize, to: usize) -> Option<(std::ops::Range<usize>, String)> {
    let (a,b) = (from.min(to), from.max(to));
    let level = outline.get(a)?.level;
    if a == b || outline.get(b)?.level != level || outline[a..b].iter().any(|i| i.level < level) { return None; }
    let end = |i| outline[i+1..].iter().find(|h| h.level <= level).map_or(source.len(), |h| h.offset);
    let range = outline[a].offset..end(b);
    let split = if from == a { end(a) } else { outline[b].offset };
    let (left, right) = (&source[range.start..split], &source[split..range.end]);
    let value = if right.ends_with('\n') { format!("{right}{left}") } else {
        let left = left.strip_suffix("\r\n").or_else(|| left.strip_suffix('\n'))?;
        format!("{right}{}{left}", &source[range.start+left.len()..split])
    };
    Some((range, value))
}

fn changes(old: &str, new: &str) -> String {
    let before: Vec<_> = old.split_inclusive('\n').collect();
    let mut positions = BTreeMap::<_,Vec<usize>>::new();
    for (i,line) in before.iter().enumerate() { positions.entry(*line).or_default().push(i); }
    let mut at = 0;
    let mut result = String::new();
    let removed = |i: usize, result: &mut String| result.push_str(&format!("− {}  {}\n", i+1, before[i].trim_end_matches('\n')));
    for (i,line) in new.split_inclusive('\n').enumerate() {
        if let Some(&next) = positions.get(line).and_then(|v| v.get(v.partition_point(|p| *p < at))) {
            for j in at..next { removed(j, &mut result); }
            at = next + 1;
        } else { result.push_str(&format!("+ {}  {}\n", i+1, line.trim_end_matches('\n'))); }
    }
    for j in at..before.len() { removed(j, &mut result); }
    if result.is_empty() { crate::tr_format!("无差异", "No differences") } else { result }
}

fn breakdown(source: &str) -> String {
    let mut groups: [BTreeMap<&str, usize>; 3] = Default::default();
    let mut section = None;
    let mut fence = None;
    for line in source.lines() {
        if in_code(&mut fence, Fence::mark(line)) { continue; }
        let line = line.trim();
        if line.starts_with('#') {
            section = match line.trim_start_matches('#').trim() {
                "角色" | "人物" | "Characters" => Some(0), "场景" | "Scenes" => Some(1), "道具" | "Props" => Some(2), _ => None,
            };
            continue;
        }
        let plain = line.trim_start_matches("- ").trim_matches('*');
        let (key,value) = plain.split_once(['：',':']).unwrap_or((plain,""));
        let (kind, names) = match key.trim().trim_matches('*') {
            "角色" | "人物" | "Cast" | "Characters" => (0,value),
            "场景" | "地点" | "Scene" => (1,value),
            "道具" | "物品" | "Props" => (2,value),
            _ if line.starts_with("- ") && section.is_some() => (section.unwrap(),key),
            _ if ["内景", "外景", "INT", "EXT"].iter().any(|s| plain.starts_with(*s)) => (1,plain),
            _ if line.starts_with("**") && line.ends_with("**") => (0,plain),
            _ => continue,
        };
        for name in names.split(['、',',','，',';','；']).map(|s| s.trim().trim_matches('*')).filter(|s| !s.is_empty()) {
            *groups[kind].entry(name).or_default() += 1;
        }
    }
    [crate::i18n::tr("角色"), crate::i18n::tr("场景"), crate::i18n::tr("道具")].into_iter().zip(groups).map(|(title, items)| {
        format!("{title} · {}\n{}", items.len(), items.into_iter().map(|(name,n)| format!("{name} × {n}")).collect::<Vec<_>>().join("、"))
    }).collect::<Vec<_>>().join("\n\n")
}

impl CreationPanel {
    pub(super) fn chapter_drag(&self, button: Button, index: usize, cx: &Context<Self>) -> Button {
        let drag = Chapter(self.text.project.clone(), self.text.loaded.clone(), index, self.text.outline[index].title.clone());
        button.on_drag(drag, |item, _, _, cx| cx.new(|_| item.clone()))
            .on_drop(cx.listener(move |this, item: &Chapter, window, cx| {
                if item.0 != this.text.project || item.1 != this.text.loaded || this.settings_composing(window,cx) { return; }
                let Some(value) = this.text_current_value(cx) else { return };
                let Some((range, replacement)) = reorder(&value, &this.text.outline, item.2, index) else { return };
                this.text_set_mode(Mode::Code, window, cx);
                if let Some(editor) = this.text.editor.clone() {
                    editor.update(cx, |state,cx| state.replace_ranges([(range, replacement.as_str())], window,cx));
                }
                cx.stop_propagation();
            }))
    }

    pub(super) fn review_tools(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let pinned = !self.text.pinned.is_empty();
        let title = if pinned { crate::tr_format!("取消并排", "Unpin") } else { crate::tr_format!("固定到右栏", "Pin right") };
        let mut bar = style::actions().child(self.action("text-pin", &title, window, cx, move |this,_| {
            this.text.pinned = if pinned { String::new() } else { this.text.loaded.clone() };
            this.text.side = None;
        }).selected(pinned));
        for (key,title) in [("saved",crate::tr_format!("对比已保存", "Compare saved")), ("previous",crate::tr_format!("对比上一版", "Compare previous")), ("cast",crate::tr_format!("剧本汇总", "Script breakdown"))] {
            if key == "previous" && !self.text.previous.contains_key(&self.text.loaded) { continue; }
            let open = self.text.report.as_ref().is_some_and(|(k,_)| k == key);
            bar = bar.child(self.action(format!("text-{key}"), &title, window, cx, move |this,cx| {
                if open { this.text.report = None; return; }
                let Some(value) = this.text_current_value(cx) else { return };
                let id = &this.text.loaded;
                let body = match key {
                    "cast" => breakdown(&value),
                    "previous" => changes(&this.text.previous[id], &value),
                    _ => changes(&this.text.docs[id].content, &value),
                };
                this.text.report = Some((key.into(),body));
            }).selected(open));
        }
        let open = self.form["scriptPick"].is_object();
        bar = bar.child(self.action("script-pick", &crate::tr_format!("关联片段", "Link clips"), window, cx,
            move |this,cx| this.pick_script_line(open, cx)).selected(open));
        let mut panel = div().flex_none().flex().flex_col().child(bar);
        if open { panel = panel.child(self.script_clips(window, cx)); }
        if let Some((_, report)) = &self.text.report {
            panel = panel.child(div().id("text-report").max_h(px(205.)).smooth_y(window,cx,None).child(report.clone()));
        }
        panel
    }

    pub(super) fn save_side(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.text.side {
            let content = editor.read(cx).value().to_string();
            self.save_document(self.text.pinned.clone(), content, cx);
        }
    }

    pub(super) fn parallel_document(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.text.pinned.clone();
        if id == self.text.selected { return None; }
        let doc = self.text.docs.get(&id)?;
        let asset = studio::find(&self.data["project"]["assets"], &id)?;
        let palette = self.palette;
        if self.text.side.is_none() {
            let value = self.text.drafts.get(&id).unwrap_or(&doc.content).clone();
            let editor = cx.new(|cx| {
                let state = EditorState::new(window,cx).auto_close(false).smart_indent(false).soft_wrap(true).default_value(value);
                let mut state = oneiron_native_dev::scroll::with_editor_scroll_handle(state, cx, self.text.side_motion.clone());
                state.set_editor_style(editor::text_editor_style(palette));
                state
            });
            cx.subscribe(&editor, |this,editor,_: &InputEditsEvent,cx| {
                if this.text.side.as_ref() != Some(&editor) { return; }
                let id = this.text.pinned.clone();
                this.text.drafts.insert(id.clone(),editor.read(cx).value().to_string());
                if this.text.pending_save.as_ref().is_none_or(|(key,_)| key != &id) { this.text.clear_saved_draft(&id); }
                this.schedule_text_save(id, cx);
                cx.notify();
            }).detach();
            Self::watch_mentions("text.side", &editor, window, cx);
            self.text.side = Some(editor);
        }
        let editor = self.text.side.as_ref()?;
        let header = style::actions().child(div().flex_1().min_w_0().truncate().child(label(&asset["name"]).to_owned()))
            .child(self.action("save-side",crate::i18n::tr("保存"),window,cx,Self::save_side).selected(self.text.drafts.contains_key(&id)));
        Some(div().flex_1().min_w_0().min_h_0().flex().flex_col().gap_2().child(header)
            .child(self.text_source_view(editor, window, cx)))
    }
}

#[test]
fn code_examples_stay_out_of_chapters_and_script_lists() {
    for marker in ["~~~~", "````"] {
        let source = format!("# 正文\n  {marker}md\n{}\n# 示例\n{marker}text\n场景：假景\n{marker}{}\n# 继续\n道具：信封",
            &marker[..3], &marker[..1]);
        let (_, outline) = summarize(lines(&source));
        assert_eq!(outline.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["正文", "继续"]);
        let report = breakdown(&source);
        assert!(!report.contains("假景"));
        assert!(report.contains("信封"));
    }
}

#[test]
fn moving_chapters_keeps_children_and_eof() {
    let s = "# A\n## Child\nbody\n# B\nlast";
    let (_, outline) = summarize(lines(s));
    assert!(reorder(s,&outline,0,1).is_none());
    assert_eq!(reorder(s,&outline,0,2).unwrap().1,"# B\nlast\n# A\n## Child\nbody");
    assert!(breakdown("道具：钥匙、书\n**小明**").contains("钥匙"));
    assert_eq!(changes("a\nb\n", "a\nx\nb\n"), "+ 2  x\n");
}
