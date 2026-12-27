//! Subtitle positions are sequence frames. Keep the editor on its chosen cue while scrubbing.
use oneiron_native_dev::scroll::SmoothViewport;
use super::*;

fn number(input: &str, minimum: i64) -> Result<i64, String> {
    input.trim().parse().ok().filter(|&n| n >= minimum)
        .ok_or_else(|| crate::i18n::tr("起帧请填非负整数，时长和字号请填正整数").into())
}

const STYLE_FIELDS: [&str; 3] = ["size", "color", "highlightColor"];

fn caption_style(value: impl Fn(&str) -> String) -> Result<Value, String> {
    let mut style = json!({});
    let size = value("size");
    if !size.trim().is_empty() { style["size"] = json!(number(&size, 1)?); }
    for key in ["color", "highlightColor"] {
        let color = value(key);
        let color = color.trim();
        if color.is_empty() { continue; }
        if !color.strip_prefix('#').is_some_and(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit())) {
            return Err(crate::i18n::tr("字幕颜色请用 #RRGGBB，例如 #FFFFFF").into());
        }
        style[key] = json!(color);
    }
    Ok(style)
}

fn apply_style(cue: &mut Value, style: &Value) {
    for key in STYLE_FIELDS {
        if style[key].is_null() { cue.as_object_mut().unwrap().remove(key); }
        else { cue[key] = style[key].clone(); }
    }
}

// Build the palette on open. Saved cues are the project's reusable styles, even after reopening it.
fn caption_templates(seq: &Value, sequences: &Value) -> Value {
    let edge = frame(&seq["width"]).min(frame(&seq["height"]));
    let size = |lines: i64| ((edge + lines / 2) / lines).max(1);
    let presets = [
        (crate::i18n::tr("默认对白"), json!({})), (crate::i18n::tr("双语小字"), json!({"size":size(26)})),
        (crate::i18n::tr("旁白蓝"), json!({"size":size(22), "color":"#ACE4FF"})),
        (crate::i18n::tr("强调金"), json!({"size":size(16), "color":"#FFD45C"})),
    ];
    let mut templates = json!(presets);
    let mut used = BTreeMap::new();
    for cue in rows(sequences).iter().flat_map(|seq| rows(&seq["captions"])) {
        used.entry((cue["size"].as_i64(), cue["color"].as_str(), cue["highlightColor"].as_str())).or_insert(cue);
    }
    for ((size, color, highlight), cue) in used {
        let mut style = json!({});
        apply_style(&mut style, cue);
        if presets.iter().any(|(_, preset)| preset == &style) { continue; }
        let size = size.map_or_else(|| crate::i18n::tr("自动").to_owned(), |n| format!("{n} px"));
        let mut title = format!("{size} · {}", color.unwrap_or(crate::i18n::tr("默认白")));
        if let Some(ink) = highlight { title.push_str(&format!(" → {ink}")); }
        templates.as_array_mut().unwrap().push(json!([title, style]));
    }
    templates
}

// SRT, VTT and the renderer share a single multiline text field.
fn caption_text(saved: &str, value: impl Fn(&str) -> String) -> String {
    let mut text = value("text");
    let translation = value("translation");
    if saved.split_once('\n') == Some((text.as_str(), translation.as_str())) { return saved.to_owned(); }
    if !translation.is_empty() {
        if !text.is_empty() { text.push('\n'); }
        text.push_str(&translation);
    }
    text
}

// Word offsets belong to the original text and cue, not its replacement or fragments.
fn replace_caption_text(cue: &mut Value, text: String) {
    cue.as_object_mut().unwrap().remove("words");
    cue["text"] = Value::String(text);
}

fn edited_caption(mut cue: Value, value: impl Fn(&str) -> String) -> Result<Value, String> {
    let text = caption_text(label(&cue["text"]), &value);
    if text.trim().is_empty() { return Err(crate::i18n::tr("请填写字幕正文").into()); }
    if text != label(&cue["text"]) { replace_caption_text(&mut cue, text); }
    cue["start"] = json!(number(&value("start"), 0)?);
    cue["duration"] = json!(number(&value("duration"), 1)?);
    apply_style(&mut cue, &caption_style(value)?);
    Ok(cue)
}

fn field_text(v: &Value) -> String {
    match v { Value::Number(n) => n.to_string(), _ => label(v).to_owned() }
}

// Alignment changes the draft. The out point, like SRT/VTT's end, is exclusive.
enum Fill { Move, In, Out, Fit(i64, i64), Style(Value), Highlight(&'static str) }

impl Fill {
    fn fields(&self, at: i64, value: impl Fn(&str) -> String) -> Result<Vec<(&'static str, String)>, String> {
        let from = || number(&value("start"), 0);
        let length = || number(&value("duration"), 1);
        let (start, duration) = match self {
            Self::Move => (at, length()?),
            Self::In => (at, from()? + length()? - at),
            Self::Out => { let start = from()?; (start, at - start) }
            Self::Fit(start, duration) => (*start, *duration),
            Self::Style(style) => return Ok(STYLE_FIELDS.map(|key| (key, field_text(&style[key]))).into()),
            Self::Highlight(ink) => return Ok(vec![("highlightColor", (*ink).to_owned())]),
        };
        if duration < 1 { return Err(crate::i18n::tr("字幕出点须晚于入点").into()); }
        Ok(vec![("start", start.to_string()), ("duration", duration.to_string())])
    }
}

fn edit_texts(cues: &mut [Value], edit: impl Fn(&Value) -> Option<String>) -> Result<(), String> {
    let mut changed = false;
    for (i, cue) in cues.iter_mut().enumerate() {
        let Some(updated) = edit(cue) else { continue };
        if updated == label(&cue["text"]) { continue; }
        if updated.trim().is_empty() { return Err(crate::tr_format!("第 {} 条字幕正文为空", "Caption {} is empty", i + 1)); }
        replace_caption_text(cue, updated);
        changed = true;
    }
    if !changed { return Err(crate::i18n::tr("没有改动的字幕正文").into()); }
    Ok(())
}

// Each line follows the same time cuts. Prefer nearby punctuation and word boundaries,
// leaving enough room for the remaining text within the requested character count.
fn segment_caption(cue: &Value, cut: Option<i64>, limit: usize) -> Result<Vec<Value>, String> {
    let frames = duration(cue);
    let text = label(&cue["text"]);
    if text.trim().is_empty() { return Err(crate::i18n::tr("请填写字幕正文").into()); }
    let count = if let Some(at) = cut {
        if at <= start(cue) || at >= end(cue) { return Err(crate::i18n::tr("请将播放头移到字幕中间").into()); }
        2
    } else {
        text.lines().map(|line| line.chars().count().div_ceil(limit)).max().unwrap_or(0)
    };
    if count <= 1 { return Ok(vec![cue.clone()]); }
    if count as i64 > frames { return Err(crate::i18n::tr("字幕帧数不足，请增加每句字数或延长字幕").into()); }
    let mut parts = vec![String::new(); count];
    for line in text.split('\n') {
        let chars: Vec<_> = line.chars().collect();
        let mut from = 0;
        for (i, part) in parts.iter_mut().enumerate() {
            let left = count - i;
            let rest = chars.len() - from;
            let take = if left == 1 { rest } else if rest < left { rest.min(1) }
            else {
                let target = cut.map_or_else(|| rest.div_ceil(left), |at|
                    (rest as f64 * (at - start(cue)) as f64 / frames as f64).round() as usize);
                let min = rest.saturating_sub(limit.saturating_mul(left - 1)).max(1);
                let max = limit.min(rest - (left - 1));
                let target = target.clamp(min, max);
                let radius = (target / 3).max(1);
                (target.saturating_sub(radius).max(min)..=(target + radius).min(max))
                    .filter(|&n| chars[from + n].is_whitespace() || "，。！？、；：,.!?;:".contains(chars[from + n - 1]))
                    .min_by_key(|&n| n.abs_diff(target)).unwrap_or(target)
            };
            let segment: String = chars[from..from + take].iter().collect();
            from += take;
            if !segment.trim().is_empty() {
                if !part.is_empty() { part.push('\n'); }
                part.push_str(segment.trim());
            }
        }
    }
    let mut at = start(cue);
    parts.into_iter().enumerate().map(|(i, text)| {
        if text.is_empty() { return Err(crate::i18n::tr("拆分后有空字幕，请调整正文或字数").into()); }
        let out = if i + 1 == count { end(cue) } else {
            cut.unwrap_or_else(|| start(cue) + ((i + 1) as i128 * frames as i128 / count as i128) as i64)
        };
        let mut part = cue.clone();
        if i > 0 { part["id"] = json!(uid()); }
        replace_caption_text(&mut part, text);
        part["start"] = json!(at);
        part["duration"] = json!(out - at);
        at = out;
        Ok(part)
    }).collect()
}

fn merge_caption(cue: &mut Value, next: &Value) {
    let mut lines: Vec<_> = label(&cue["text"]).split('\n').map(str::to_owned).collect();
    for (i, line) in label(&next["text"]).split('\n').enumerate() {
        if let Some(current) = lines.get_mut(i) {
            if current.ends_with(|c: char| c.is_ascii_alphanumeric()) && line.starts_with(|c: char| c.is_ascii_alphanumeric()) {
                current.push(' ');
            }
            current.push_str(line);
        } else { lines.push(line.to_owned()); }
    }
    let first = start(cue).min(start(next));
    cue["duration"] = json!(end(cue).max(end(next)) - first);
    cue["start"] = json!(first);
    replace_caption_text(cue, lines.join("\n"));
}

fn shift_all(cues: &mut [Value], delta: i64) -> Result<(), String> {
    for cue in cues {
        let at = start(cue) + delta;
        if at < 0 { return Err(crate::i18n::tr("整体前移超出视频起点").into()); }
        cue["start"] = json!(at);
    }
    Ok(())
}

impl CreationPanel {
    fn caption_tools(&self, scope: &str, prefix: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let clipboard = format!("{scope}/style");
        let mut fills = vec![(crate::i18n::tr("移到播放头"), Fill::Move), (crate::i18n::tr("入点对齐播放头"), Fill::In), (crate::i18n::tr("出点对齐播放头"), Fill::Out)];
        fills.push((crate::i18n::tr("金色累计高亮"), Fill::Highlight("#FFD45C")));
        fills.push((crate::i18n::tr("关闭高亮"), Fill::Highlight("")));
        let seq = self.sequence();
        if let Some(track) = seq.and_then(|seq| subject(seq, &self.video.track)) {
            let local = self.video.cursor - start(track);
            if let Some(clip) = clip_at(track, self.video.cursor) {
                fills.push((crate::i18n::tr("对齐片段"), Fill::Fit(start(clip), duration(clip))));
            } else if contains(track, self.video.cursor) && let Some(shot) = shot_at(track, local) {
                let out = rows(&track["shots"]).iter().map(start).filter(|&n| n > local).min()
                    .unwrap_or(duration(track)).min(duration(track));
                fills.push((crate::i18n::tr("对齐镜头"), Fill::Fit(start(track) + start(shot), out - start(shot))));
            }
        }
        if self.form[&clipboard].is_object() { fills.push((crate::i18n::tr("粘贴样式"), Fill::Style(self.form[&clipboard].clone()))); }
        let fill_button = |title: &str, fill: Fill, window: &mut Window, cx: &mut Context<Self>| {
            let prefix = prefix.to_owned();
            style::action(format!("{prefix}/{title}"), title.to_owned(), self.ready(), self.wire.scope().epoch,
                self.palette, window, cx).px_2().text_size(type_px(15.)).on_click(cx.listener(move |this, _, window, cx| {
                if !this.ready() { return; }
                match fill.fields(this.video.cursor, |field| this.value(&format!("{prefix}/{field}"), cx)) {
                    Ok(changes) => {
                        this.video.stop();
                        this.error = None;
                        for (field, value) in changes {
                            this.fields[&format!("{prefix}/{field}")].update(cx, |input, cx| input.set_value(value, window, cx));
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.stop_propagation();
                cx.notify();
            }))
        };
        let mut tools = style::actions().gap_1();
        for (title, fill) in fills { tools = tools.child(fill_button(title, fill, window, cx)); }
        for (all, title) in [(false, crate::i18n::tr("复制样式")), (true, crate::i18n::tr("应用样式到全部字幕"))] {
            if all && seq.is_none_or(|seq| rows(&seq["captions"]).is_empty()) { continue; }
            let prefix = prefix.to_owned();
            let clipboard = clipboard.clone();
            tools = tools.child(self.action(format!("{prefix}/{title}"), title, window, cx, move |this, cx| {
                match caption_style(|field| this.value(&format!("{prefix}/{field}"), cx)) {
                    Ok(style) if all => this.video_edit(cx, |seq| {
                        for cue in list(seq, "captions") { apply_style(cue, &style); }
                        Ok(())
                    }),
                    Ok(style) => { this.form[&clipboard] = style; this.error = None; }
                    Err(error) => this.error = Some(error),
                }
            }).px_2().text_size(type_px(15.)));
        }
        let key = format!("{scope}/templates");
        let templates = rows(&self.form[&key]);
        let expanded = !templates.is_empty();
        tools = tools.child(self.action(format!("{prefix}/templates"), crate::i18n::tr("样式模板"), window, cx, move |this, _| {
            this.form[&key] = if expanded { Value::Null } else {
                caption_templates(this.sequence().unwrap(), &this.data["project"]["sequences"])
            };
        }).selected(expanded).px_2().text_size(type_px(15.)));
        if !expanded { return tools; }
        let mut choices = style::actions().gap_1();
        for item in templates {
            choices = choices.child(fill_button(label(&item[0]), Fill::Style(item[1].clone()), window, cx));
        }
        div().flex().flex_col().gap_1().child(tools).child(choices)
    }

    fn caption_text_draft(&self, scope: &str, cue: &Value, cx: &App) -> Option<String> {
        let key = format!("{scope}/{}/text", id(cue));
        let saved = label(&cue["text"]);
        if self.video.originals.get(&key)?.as_str() != saved { return None; }
        self.bodies.get(&key)?;
        let draft = caption_text(saved, |field| self.value(&format!("{scope}/{}/{field}", id(cue)), cx));
        (draft != saved).then_some(draft)
    }

    fn caption_transcription(&mut self, scope: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let model = format!("{scope}/model");
        let language = format!("{scope}/language");
        let voice = format!("{scope}/voice");
        let cloud = format!("{scope}/remote");
        let remote = self.form[&cloud] == true;
        let mode = format!("{scope}/overwrite");
        let replace = self.form[&mode] == true;
        let mut actions = style::actions();
        for (overwrite, title) in [(false, crate::i18n::tr("追加字幕")), (true, crate::i18n::tr("覆盖全部字幕"))] {
            let key = mode.clone();
            actions = actions.child(self.action(format!("{key}/{overwrite}"), title, window, cx, move |this, _| {
                this.form[&key] = json!(overwrite);
            }).selected(replace == overwrite));
        }
        let title = if replace { crate::i18n::tr("转写并覆盖全部字幕") } else { crate::i18n::tr("转写并追加字幕") };
        div().flex().flex_col().gap_2()
            .child(self.field(&model, crate::i18n::tr("留空使用语音设置，或指定本机 Whisper 模型绝对路径"), "", window, cx))
            .child(self.action(format!("{scope}/cloud"), crate::i18n::tr("允许向兼容接口发送音频或文字（可能收费）"), window, cx, move |this, _| {
                this.form[&cloud] = json!(!remote);
            }).selected(remote))
            .child(self.field(&language, crate::i18n::tr("语言代码（留空沿用语音设置，auto 自动识别）"), "", window, cx))
            .child(actions.child(self.action(format!("{scope}/submit/{replace}"), title, window, cx, move |this, cx| {
                let model = this.value(&model, cx);
                let language = this.value(&language, cx);
                if !model.trim().is_empty() && !std::path::Path::new(model.trim()).is_absolute() {
                    this.error = Some(crate::i18n::tr("请填写本机 Whisper 模型的绝对路径").into());
                    return;
                }
                let mut args = json!({"sequenceId":this.video.sequence, "model":model.trim(), "replace":replace, "remote":remote && model.trim().is_empty()});
                if !language.trim().is_empty() { args["language"] = json!(language.trim()); }
                this.form[&mode] = Value::Null;
                this.send("captions.transcribe", args, cx);
            })))
            .child(self.body_field(&voice, crate::i18n::tr("配音文本"), "", window, cx))
            .child(self.action(format!("{scope}/synthesize"), crate::i18n::tr("合成配音并加入视频素材库"), window, cx, move |this, cx| {
                let text = this.value(&voice, cx);
                if text.trim().is_empty() { this.error = Some(crate::i18n::tr("请填写配音文本").into()); return; }
                this.send("captions.synthesize", json!({"sequenceId":this.video.sequence,"text":text,"remote":remote}), cx);
            }))
    }

    fn caption_batch(&mut self, scope: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let from = format!("{scope}/find");
        let to = format!("{scope}/replace");
        let delta = format!("{scope}/delta");
        let search_group = scope.to_owned();
        let replace = style::actions().items_end()
            .child(self.body_field(&from, crate::i18n::tr("查找 · 含当前草稿"), "", window, cx).min_w(px(175.)).flex_1())
            .child(self.body_field(&to, crate::i18n::tr("替换为"), "", window, cx).min_w(px(175.)).flex_1())
            .child(self.action(format!("{scope}/replace-all"), crate::i18n::tr("全部替换"), window, cx, move |this, cx| {
                let from = this.value(&from, cx);
                let to = this.value(&to, cx);
                if from.is_empty() { this.error = Some(crate::i18n::tr("请填写查找内容").into()); return; }
                let Some(mut seq) = this.sequence().cloned() else { return };
                let result = edit_texts(list(&mut seq, "captions"), |cue| {
                    let draft = this.caption_text_draft(&search_group, cue, cx);
                    let text = draft.as_deref().unwrap_or_else(|| label(&cue["text"]));
                    text.contains(&from).then(|| text.replace(&from, &to))
                });
                match result {
                    Ok(()) => this.video_save(seq, cx),
                    Err(error) => this.error = Some(error),
                }
            }));
        // Switching rows keeps each textarea. Commit their text in one revision, leaving pending timing and style alone.
        let group = scope.to_owned();
        let save = self.action(format!("{scope}/save-texts"), crate::i18n::tr("保存逐条修改的正文"), window, cx, move |this, cx| {
            let Some(mut seq) = this.sequence().cloned() else { return };
            let result = edit_texts(list(&mut seq, "captions"), |cue| this.caption_text_draft(&group, cue, cx));
            match result {
                Ok(()) => this.video_save(seq, cx),
                Err(error) => this.error = Some(error),
            }
        });
        let shift = style::actions().items_end().child(save)
            .child(self.field(&delta, crate::i18n::tr("整体偏移（帧）· 负数提前"), "+1", window, cx).w(px(218.)))
            .child(self.action(format!("{scope}/shift"), crate::i18n::tr("平移全部字幕"), window, cx, move |this, cx| {
                match this.value(&delta, cx).trim().parse::<i64>() {
                    Ok(delta) => this.video_edit(cx, |seq| shift_all(list(seq, "captions"), delta)),
                    Err(_) => this.error = Some(crate::i18n::tr("请填写整数帧数").into()),
                }
            }));
        let limit = format!("{scope}/limit");
        let group = scope.to_owned();
        let split = style::actions().items_end()
            .child(self.field(&limit, crate::i18n::tr("每句字数（每行）"), "18", window, cx).w(px(168.)))
            .child(self.action(format!("{scope}/segment"), crate::i18n::tr("全部断句并保存"), window, cx, move |this, cx| {
                let Some(limit) = this.value(&limit, cx).trim().parse::<usize>().ok().filter(|n| *n > 0) else {
                    this.error = Some(crate::i18n::tr("每句字数请填正整数").into()); return;
                };
                let Some(mut seq) = this.sequence().cloned() else { return };
                let cues = list(&mut seq, "captions");
                let mut result = Vec::new();
                for (i, cue) in cues.iter_mut().enumerate() {
                    if let Some(text) = this.caption_text_draft(&group, cue, cx) { replace_caption_text(cue, text); }
                    match segment_caption(cue, None, limit) {
                        Ok(parts) => result.extend(parts),
                        Err(error) => { this.error = Some(crate::tr_format!("第 {} 条字幕：{}", "Caption {}: {}", i + 1, error)); return; }
                    }
                }
                if result.len() == cues.len() { this.error = Some(crate::i18n::tr("没有超过字数的字幕").into()); return; }
                result.sort_by_key(start);
                *cues = result;
                this.video_save(seq, cx);
            }));
        div().flex().flex_col().gap_2().child(replace).child(shift).child(split)
    }

    fn caption_editor(&mut self, scope: &str, cue: &Value, saved: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let key = id(cue).to_owned();
        let prefix = format!("{scope}/{key}");
        let mut editor = div().flex().flex_col().gap_2().w(px(460.)).flex_grow(2.).min_w_0();
        let mut params = style::actions();
        for (field, title) in [("text", crate::i18n::tr("字幕原文")), ("start", crate::i18n::tr("起帧")), ("duration", crate::i18n::tr("时长（帧）")),
            ("size", crate::i18n::tr("字号 px · 自动")), ("color", crate::i18n::tr("颜色 #RRGGBB")),
            ("highlightColor", crate::i18n::tr("累计高亮 #RRGGBB"))] {
            let name = format!("{prefix}/{field}");
            let initial = field_text(&cue[field]);
            if self.video.originals.get(&name) != Some(&initial) {
                self.fields.remove(&name);
                self.bodies.remove(&name);
                if field == "text" { self.bodies.remove(&format!("{prefix}/translation")); }
                self.video.originals.insert(name.clone(), initial.clone());
            }
            if field == "text" {
                let (original, translation) = initial.split_once('\n').unwrap_or((&initial, ""));
                editor = editor.child(self.body_field(&name, title, original, window, cx))
                    .child(self.body_field(&format!("{prefix}/translation"), crate::i18n::tr("译文或续行（可选）"), translation, window, cx));
            } else {
                let width = if field == "highlightColor" { 192. } else { 128. };
                params = params.child(self.field(&name, title, &initial, window, cx).w(px(width)).flex_grow(1.));
            }
        }
        let mut tools = self.caption_tools(scope, &prefix, window, cx);
        if saved && cue["highlightColor"].is_string() {
            // Seek the program monitor itself so the preview uses the actual output width and word timing.
            let mut preview = style::actions().gap_1();
            for (title, at) in [(crate::i18n::tr("预览首帧"), start(cue)),
                (crate::i18n::tr("预览中间帧"), start(cue) + duration(cue) / 2),
                (crate::i18n::tr("预览末帧"), end(cue) - 1)] {
                preview = preview.child(self.action(format!("{prefix}/{title}"), title, window, cx,
                    move |this, _| this.timeline_seek(at)).px_2().text_size(type_px(15.)));
            }
            tools = div().flex().flex_col().gap_1().child(tools).child(preview);
        }
        let mut actions = style::actions();
        for (op, title) in [("save", crate::i18n::tr("保存字幕")), ("split", crate::i18n::tr("在播放头拆分")),
            ("merge", crate::i18n::tr("合并下一条"))] {
            if !saved && op != "save" { continue; }
            let cue = cue.clone();
            let group = scope.to_owned();
            let prefix = prefix.clone();
            actions = actions.child(self.action(format!("{prefix}/{op}"), title, window, cx, move |this, cx| {
                let mut updated = match edited_caption(cue.clone(), |field| this.value(&format!("{prefix}/{field}"), cx)) {
                    Ok(updated) => updated,
                    Err(error) => { this.error = Some(error); return; }
                };
                let Some(mut seq) = this.sequence().cloned() else { return };
                let cues = list(&mut seq, "captions");
                let index = if saved {
                    let Some(index) = cues.iter().position(|c| id(c) == id(&updated)) else {
                        this.error = Some(crate::i18n::tr("字幕已移除").into()); return;
                    };
                    if op == "merge" {
                        let Some(next) = cues.get_mut(index + 1) else {
                            this.error = Some(crate::i18n::tr("已是最后一条字幕").into()); return;
                        };
                        if let Some(text) = this.caption_text_draft(&group, next, cx) { replace_caption_text(next, text); }
                        merge_caption(&mut updated, next);
                        cues.remove(index + 1);
                    }
                    index
                } else { cues.len() };
                let parts = if op == "split" {
                    match segment_caption(&updated, Some(this.video.cursor), usize::MAX) {
                        Ok(parts) => parts,
                        Err(error) => { this.error = Some(error); return; }
                    }
                } else {
                    this.timeline_seek(start(&updated));
                    vec![updated]
                };
                cues.splice(index..index + usize::from(saved), parts);
                cues.sort_by_key(start);
                this.video_save(seq, cx);
            }));
        }
        let scope = scope.to_owned();
        let remove = self.action(format!("caption-remove-{key}"), if saved { crate::i18n::tr("删除字幕") } else { crate::i18n::tr("取消新增") }, window, cx,
            move |this, cx| {
                if saved {
                    this.video_edit(cx, |seq| { list(seq, "captions").retain(|c| id(c) != key); Ok(()) });
                } else { this.form[&scope] = Value::Null; }
            });
        editor.child(params).child(tools).child(actions.child(remove))
    }

    pub(super) fn captions(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let scope = format!("caption:{}", json!([self.video.project, id(seq)]));
        let file = format!("{scope}/file");
        let cues = rows(&seq["captions"]);
        let length = seconds_to_frames(seq, 2.).max(1);
        let draft = scope.clone();
        let mut bar = style::actions().items_end()
            .child(self.action(format!("{scope}/new"), crate::i18n::tr("＋ 在播放头加字幕"), window, cx, move |this, _| {
                this.video.stop();
                this.form[&draft] = json!({"id":uid(), "start":this.video.cursor, "duration":length, "text":""});
            }))
            .child(self.field(&file, crate::i18n::tr("字幕路径 · .srt / .vtt"), "", window, cx).min_w(px(190.)).flex_1());
        for (op, title) in [("captions.import", crate::i18n::tr("导入并替换字幕")), ("captions.export", crate::i18n::tr("导出字幕"))] {
            let file = file.clone();
            bar = bar.child(self.action(format!("{scope}/{op}"), title, window, cx, move |this, cx| {
                this.send(op, json!({"sequenceId":this.video.sequence, "file":this.value(&file, cx)}), cx);
            }));
        }
        let transcription = format!("{scope}/transcription");
        let open = self.form[&transcription] == true;
        let toggle = transcription.clone();
        bar = bar.child(self.action(format!("{scope}/toggle-transcription"), crate::i18n::tr("语音转写与配音"), window, cx, move |this, _| {
            this.form[&toggle] = json!(!open);
            this.form[&format!("{toggle}/overwrite")] = Value::Null;
            this.form[&format!("{toggle}/remote")] = Value::Null;
        }).selected(open));
        let batch = format!("{scope}/batch");
        let expanded = !cues.is_empty() && self.form[&batch] == true;
        if !cues.is_empty() {
            bar = bar.child(self.action(format!("{scope}/toggle-batch"), if expanded { crate::i18n::tr("收起批量编辑") } else { crate::i18n::tr("批量编辑") },
                window, cx, move |this, _| this.form[&batch] = json!(!expanded)).selected(expanded));
        }
        let mut panel = pane(self.palette, cx).child(bar);
        let transcription = open.then(|| (0, self.caption_transcription(&transcription, window, cx)));
        panel = panel.children(motion::drawer("caption-transcription", transcription, self.palette, window, cx));
        let batch = expanded.then(|| (0, self.caption_batch(&scope, window, cx)));
        panel = panel.children(motion::drawer("caption-batch", batch, self.palette, window, cx));
        let choice = self.form[&scope].clone();
        if cues.is_empty() && !choice["start"].is_number() { return panel; }
        let mut content = div().w_full().min_w_0().flex().flex_wrap().gap_2();
        let saved = find(&seq["captions"], id(&choice));
        if !cues.is_empty() {
            let owner = cx.weak_entity();
            let group = scope.clone();
            let band = crate::controls::RowBand::new(cues.len(), 40., 4., move |visible, _, window, cx| {
                owner.update(cx, |view, cx| {
                    let Some(seq) = view.sequence() else { return Vec::new() };
                    let cues = rows(&seq["captions"]);
                    let seconds = |n: i64| (n as f64 * frame(&seq["fpsDen"]) as f64 * 1000. / frame(&seq["fps"]) as f64).round() / 1000.;
                    visible.map(|i| {
                        let cue = &cues[i];
                        let at = start(cue);
                        let key = id(cue).to_owned();
                        let active = key == id(&view.form[&group]);
                        let draft = view.caption_text_draft(&group, cue, cx);
                        let text = draft.as_deref().unwrap_or_else(|| label(&cue["text"]));
                        let title = format!("{}{:.3}–{:.3} s · {}", if draft.is_some() { "* " } else { "" },
                            seconds(at), seconds(end(cue)), text.replace('\n', " "));
                        let group = group.clone();
                        view.action(format!("{group}/{key}"), &title, window, cx, move |this, _| {
                            this.timeline_seek(at);
                            this.form[&group] = json!({"id":key});
                        }).selected(active).when(active, |b| b.text_color(rgb(view.palette.selection_ink())))
                            .when(contains(cue, view.video.cursor), |b| b.underline())
                            .w_full().justify_start().truncate().text_size(type_px(15.)).into_any_element()
                    }).collect()
                }).unwrap_or_default()
            });
            content = content.child(div().id(format!("{scope}/list")).flex().flex_col().w(px(290.)).flex_grow(1.)
                .min_w_0().h(px((cues.len().min(5) * 44 - 4) as f32)).smooth_y(window, cx, None).child(band));
        }
        if let Some(cue) = saved {
            // A successful save promotes the draft. Failed saves keep its original inputs.
            if choice["start"].is_number() { self.form[&scope] = json!({"id":id(cue)}); }
            content = content.child(self.caption_editor(&scope, cue, true, window, cx));
        } else if choice["start"].is_number() {
            content = content.child(self.caption_editor(&scope, &choice, false, window, cx));
        }
        panel.child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_keeps_words_until_text_or_segmentation_changes() {
        let cue = json!({"id":"a", "start":1, "duration":10, "text":"你好", "words":[{"at":1,"text":"你好"}]});
        let edit = |text: &str, ink: &str| edited_caption(cue.clone(), |key| match key {
            "text" => text.to_owned(), "highlightColor" => ink.to_owned(), _ => field_text(&cue[key]),
        });
        let styled = edit("你好", "#ffD45C").unwrap();
        assert_eq!(styled["words"], cue["words"]);
        assert!(edit("你好", "#fff").is_err());
        let changed = edit("再见", "#ffD45C").unwrap();
        assert_eq!(changed["text"], "再见");
        assert!(changed.get("words").is_none());
        let parts = segment_caption(&styled, Some(6), usize::MAX).unwrap();
        assert!(parts.iter().all(|c| c.get("words").is_none() && c["highlightColor"] == "#ffD45C"));
        let mut merged = styled;
        merge_caption(&mut merged, &changed);
        assert_eq!(merged["text"], "你好再见");
        assert!(merged.get("words").is_none());
        apply_style(&mut merged, &json!({}));
        assert!(merged.get("highlightColor").is_none());
    }

    #[test]
    fn bilingual_split_and_merge_preserve_timing_and_style() {
        let cue = json!({"id":"a", "start":7, "duration":11, "size":32, "text":"你好，世界\nHello world"});
        let parts = segment_caption(&cue, Some(12), usize::MAX).unwrap();
        assert_eq!(parts[0]["text"], "你好，\nHello");
        assert_eq!(end(&parts[0]), 12);
        assert_eq!(start(&parts[1]), 12);
        assert_ne!(id(&parts[0]), id(&parts[1]));
        assert_eq!(parts[1]["size"], 32);
        let mut merged = parts[0].clone();
        merge_caption(&mut merged, &parts[1]);
        assert_eq!(merged, cue);
        assert!(segment_caption(&cue, Some(18), usize::MAX).is_err());
    }

    #[test]
    fn segmentation_keeps_exclusive_end_and_positive_frames() {
        let cue = json!({"id":"a", "start":4, "duration":7, "text":"一二三四五六七八"});
        let parts = segment_caption(&cue, None, 3).unwrap();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|c| duration(c) > 0 && label(&c["text"]).chars().count() <= 3));
        assert!(parts.windows(2).all(|w| end(&w[0]) == start(&w[1])));
        assert_eq!(end(&parts[2]), end(&cue));
        assert!(segment_caption(&cue, None, 1).is_err());
    }

    #[test]
    fn align_uses_the_edited_range_and_an_exclusive_out_point() {
        let input = |key: &str| if key == "start" { "8".to_owned() } else { "12".to_owned() };
        for (fill, expected) in [(Fill::Move, ["14", "12"]), (Fill::In, ["14", "6"]),
            (Fill::Out, ["8", "6"]), (Fill::Fit(27, 2), ["27", "2"])] {
            assert_eq!(fill.fields(14, input).unwrap().into_iter().map(|(_, v)| v).collect::<Vec<_>>(), expected);
        }
        assert!(Fill::In.fields(20, input).is_err());
        assert!(Fill::Out.fields(8, input).is_err());
    }

    #[test]
    fn templates_use_sequence_pixels_and_reuse_distinct_project_styles_without_copying_content() {
        let seq = json!({"width":1080, "height":1920, "captions":[{"text":"默认"}, {"size":42}]});
        let cue = json!({"id":"a", "start":3, "duration":9, "text":"你好\nHello", "color":"#112233"});
        let templates = caption_templates(&seq, &json!([seq, {"captions":[cue, cue]}]));
        assert_eq!(templates[1][1], json!({"size":42}));
        assert_eq!(rows(&templates).len(), 5);
        assert_eq!(templates[4][1], json!({"color":"#112233"}));
        let fields = Fill::Style(templates[4][1].clone()).fields(0, |_| unreachable!()).unwrap();
        assert_eq!(fields, [("size", String::new()), ("color", "#112233".to_owned()), ("highlightColor", String::new())]);
    }

    #[test]
    fn batch_keeps_identity_spacing_and_multiline_text_when_reusing_auto_size() {
        let mut cues = [json!({"id":"a","start":2,"duration":3,"size":32,"text":"早\n安"}),
            json!({"id":"b","start":9,"duration":4,"text":"早早"})];
        edit_texts(&mut cues, |cue| Some(label(&cue["text"]).replace('早', "晚"))).unwrap();
        let style = caption_style(|key| if key == "color" { "#112233".to_owned() } else { String::new() }).unwrap();
        for cue in &mut cues { apply_style(cue, &style); }
        shift_all(&mut cues, -2).unwrap();
        assert_eq!(cues, [json!({"id":"a","start":0,"duration":3,"color":"#112233","text":"晚\n安"}),
            json!({"id":"b","start":7,"duration":4,"color":"#112233","text":"晚晚"})]);
        assert!(shift_all(&mut cues, -1).is_err());
    }
}
