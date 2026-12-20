//! Image drafts, generation clips and nodes share the catalog values and conflict rules.
use super::*;

pub(in crate::creation) fn option_name(key: &str) -> &str {
    match key {
        "ratio" => crate::i18n::tr("画面比例"), "resolution" => crate::i18n::tr("分辨率"), "quality" => crate::i18n::tr("质量"), "size" => crate::i18n::tr("尺寸"), "effort" => crate::i18n::tr("推理档位"),
        "duration" => crate::i18n::tr("时长"), "generateAudio" => crate::i18n::tr("同步音频"),
        "background" => crate::i18n::tr("背景"), "output_format" => crate::i18n::tr("输出格式"), "speed" => crate::i18n::tr("生成速度"), "thinking_level" => crate::i18n::tr("思考等级"),
        "dynamic_range" => crate::i18n::tr("动态范围"), "prompt_extend" => crate::i18n::tr("扩写提示"), "keep_original_sound" | "keepOriginalSound" => crate::i18n::tr("保留原声"),
        "steps" | "num_inference_steps" => crate::i18n::tr("采样步数"),
        "cfg" | "guidance" | "guidance_scale" => crate::i18n::tr("引导强度"),
        "sampler_name" => crate::i18n::tr("采样器"), "scheduler" => crate::i18n::tr("调度器"),
        "denoise" => crate::i18n::tr("降噪强度"), "watermark" => crate::i18n::tr("水印"),
        "transition" => crate::i18n::tr("生成变体"), "codec" => crate::i18n::tr("视频编码"),
        "multi_shot" => crate::i18n::tr("多镜头"), "off_peak" => crate::i18n::tr("闲时生成"),
        "schedule_mode" => crate::i18n::tr("额度模式"), "output_quality" => crate::i18n::tr("输出质量"),
        "go_fast" => crate::i18n::tr("加速"), "megapixels" => crate::i18n::tr("百万像素"),
        "negative_prompt" => crate::i18n::tr("负面提示词"), "prompt_enhance" => crate::i18n::tr("提示词增强"),
        "output_compression" => crate::i18n::tr("压缩质量"), "frame_count" => crate::i18n::tr("帧数"),
        "frame_duration_ms" => crate::i18n::tr("每帧毫秒数"),
        "prompt_optimizer" => crate::i18n::tr("提示优化"), "detail_level" => crate::i18n::tr("细节等级"),
        "mode" => crate::i18n::tr("模式"), "sample_count" | "num_images" | "num_outputs" | "n" | "imageCount" | "image_count" => crate::i18n::tr("请求张数"), "prompt_priority" => crate::i18n::tr("提示优化"), "shot_type" => crate::i18n::tr("镜头结构"),
        "draft" => crate::i18n::tr("480p 付费草稿"), other => other,
    }
}

pub(in crate::creation) fn option_caption(value: &str) -> &str {
    match value {
        "true" => crate::i18n::tr("开"), "false" => crate::i18n::tr("关"), "transparent" => crate::i18n::tr("透明"), "opaque" => crate::i18n::tr("不透明"),
        "adaptive" => crate::i18n::tr("自适应"), "auto" => crate::i18n::tr("自动"), "draft" => crate::i18n::tr("草图"), "fast" => crate::i18n::tr("快速"), "turbo" => crate::i18n::tr("极速"),
        "standard" => crate::i18n::tr("标准"), "hd" => crate::i18n::tr("高清"), "min" => crate::i18n::tr("最低"), "low" => crate::i18n::tr("低"), "medium" => crate::i18n::tr("中"),
        "single" => crate::i18n::tr("单镜头"), "multi" => crate::i18n::tr("多镜头"),
        "high" => crate::i18n::tr("高"), "xhigh" => crate::i18n::tr("超高"), "max" => crate::i18n::tr("最高"), other => other,
    }
}

pub(in crate::creation) fn accepts_video(spec: &Value) -> bool {
    let types = &spec["references"]["types"];
    if types.is_array() { return rows(types).iter().any(|v| v["mediaType"] == "video"); }
    matches!(label(&spec["mode"]), "m2v" | "video")
}

pub(in crate::creation) fn reset_video_model(track: &mut Value) {
    let fields = track.as_object_mut().unwrap();
    for key in ["model", "modelSpec", "resolution", "ratio", "options", "seed", "generateAudio"] { fields.remove(key); }
}

fn selected<'a>(state: &'a Value, key: &str) -> &'a str {
    state["options"][key].as_str().unwrap_or_else(|| label(&state[key]))
}

fn reference_counts(state: &Value, assets: &[Value]) -> (usize, usize) {
    let mut ids = std::collections::BTreeSet::new();
    let animatic = state["mode"] == "animatic";
    let director = &state["director"];
    if animatic {
        ids.extend(rows(&director["animaticAssetIds"]).iter().filter_map(Value::as_str));
    } else {
        let marks = std::iter::once(director).chain(rows(&state["shots"])).chain(rows(&state["frames"]));
        for mark in marks {
            ids.extend(rows(&mark["assetIds"]).iter().filter_map(Value::as_str));
            if mark["submit"] == true && let Some(id) = mark["assetId"].as_str() { ids.insert(id); }
        }
    }
    let mut counts = (0, usize::from(animatic));
    for asset in assets.iter().filter(|a| ids.contains(label(&a["id"]))) {
        if asset["kind"] == "image" { counts.0 += 1; }
        if asset["kind"] == "video" { counts.1 += 1; }
    }
    counts
}

fn compatible(spec: &Value, state: &Value, key: &str, value: &str, facts: &[(&str, &str)]) -> bool {
    let other = |name: &str| facts.iter().find(|(k, _)| *k == name).map_or_else(|| selected(state, name), |(_, v)| *v);
    !rows(&spec["conflicts"]).iter().any(|rule| {
        (rule[0] == key && rule[1] == value && rule[3] == other(label(&rule[2])))
            || (rule[2] == key && rule[3] == value && rule[1] == other(label(&rule[0])))
    })
}

#[cfg(test)]
#[test]
fn choices_follow_the_clip_and_mutually_exclusive_fields() {
    let mut track = json!({"kind":"aiVideo","duration":240,"provider":EVO,"model":"wan3.0-text-to-video",
        "modelSpec":{"ratios":["16:9"]},"seed":0,"generateAudio":false,"resolution":"720p","ratio":"16:9",
        "options":{"output_format":"mov"}});
    reset_video_model(&mut track);
    assert_eq!(track, json!({"kind":"aiVideo","duration":240,"provider":EVO}));
    let spec = json!({"conflicts":[["speed","draft","quality","hd"]]});
    assert!(!compatible(&spec, &json!({"quality":"hd"}), "speed", "draft", &[]));
    assert!(!compatible(&spec, &json!({"options":{"speed":"draft"}}), "quality", "hd", &[]));
    assert!(compatible(&spec, &json!({}), "quality", "hd", &[]));
    assert_eq!(reference_counts(&json!({"mode":"animatic"}), &[]), (0, 1));
    assert!(!accepts_video(&json!({"mode":"m2v","references":{"types":[{"mediaType":"image"}]}})));
}

// A clip owns its length and audio switch. Nodes expose both as catalog choices.
fn groups(spec: &Value, node: bool) -> impl Iterator<Item = (&str, &[Value], bool)> {
    const AUDIO: &[Value] = &[Value::Bool(true), Value::Bool(false)];
    let standard = [("ratio", "ratios"), ("resolution", "resolutions"), ("quality", "qualities"),
        ("size", "sizes"), ("effort", "efforts")];
    let extra = spec["options"].as_object().into_iter().flat_map(|map| map.iter());
    let timed = node && output_kind(spec) == "video";
    standard.into_iter().map(|(k, list)| (k, rows(&spec[list]), false))
        .chain(timed.then(|| ("duration", rows(&spec["durations"]), false)))
        .chain((timed && spec["generateAudio"] == true).then_some(("generateAudio", AUDIO, false)))
        .chain(extra.map(|(key, values)| (key.as_str(), rows(values), true)))
        .filter(|(_, values, _)| !values.is_empty())
}

fn caption(key: &str, value: &Value) -> String {
    if key == "duration" { crate::tr_format!("{value} 秒", "{value} s") }
    else if let Some(b) = value.as_bool() { option_caption(if b { "true" } else { "false" }).into() }
    else { option_caption(label(value)).into() }
}

impl CreationPanel {
    pub(in crate::creation) fn model_options(&self, spec: &Value, state: &Value, seconds: &str, layer: Option<&studio::Surface>,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut controls = div().flex().flex_col().gap_2().flex_none();
        let video = self.page == CreationPage::Video;
        let node = self.page == CreationPage::Nodes;
        let service = visual(label(&spec["provider"])).unwrap_or(JIMENG);
        let counts = if (video || node) && rows(&spec["conflicts"]).iter().any(|c| label(&c[2]).ends_with("Count")) {
            reference_counts(state, rows(&self.data["project"]["assets"]))
        } else { (0, 0) };
        let images = counts.0.to_string();
        let videos = counts.1.to_string();
        let facts = [("duration", seconds), ("imageCount", images.as_str()), ("videoCount", videos.as_str())];
        let update = ((video || node) && state["modelSpec"] != *spec).then(|| std::rc::Rc::new(spec.clone()));
        let mut chips = style::actions().gap_1();
        let mut details = None;
        for (index, (key, values, nested)) in groups(spec, node).enumerate() {
            let current = if nested { &state["options"][key] } else { &state[key] };
            let mut line = style::actions().gap_1();
            if node {
                let open = self.form["nodeOption"] == key;
                let field = key.to_owned();
                let mut text = option_name(key).to_owned();
                if !current.is_null() { text.push_str(&format!(" · {}", caption(key, current))); }
                text.push_str(if open { " ▴" } else { " ▾" });
                let chip = self.action_on(layer, format!("node-option-{key}"), &text, window, cx, move |this, _| {
                    this.form["nodeOption"] = if open { Value::Null } else { json!(field) };
                }).h(px(28.)).px(px(6.)).text_size(type_px(14.));
                chips = chips.child(studio::active(chip, open || !current.is_null(), self.palette, window, cx));
                if !open { continue; }
            } else { line = line.child(spec["labels"][key].as_str().unwrap_or_else(|| option_name(key)).to_owned()); }
            for value in values {
                let active = current == value;
                let raw = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                if !active && !compatible(spec, state, key, &raw, &facts) { continue; }
                let reset: Vec<_> = rows(&spec["conflicts"]).iter().filter(|r|
                    active && r[2] == key && r[3] == "" && r[1] == selected(state, label(&r[0])))
                    .map(|r| label(&r[0]).to_owned()).collect();
                let field = key.to_owned();
                let target = value.clone();
                let title = spec["labels"][format!("{key}:{raw}")].as_str().map(str::to_owned).unwrap_or_else(|| caption(key, value));
                let required = !nested && !node && !video && spec["defaults"][key].is_string();
                let update = update.clone();
                let button = self.action_on(layer, format!("option-{service}-{key}-{raw}"), &title, window, cx, move |this, cx| {
                    if active && required { return; }
                    let apply = |state: &mut Value| {
                        if let Some(spec) = &update { state["modelSpec"] = (**spec).clone(); }
                        if let Some(options) = state.get_mut("options").and_then(Value::as_object_mut) {
                            for key in &reset { options.remove(key); }
                        }
                        let slot = if nested { &mut state["options"] } else { state };
                        if active { if let Some(obj) = slot.as_object_mut() { obj.remove(&field); } }
                        else { slot[&field] = target.clone(); }
                    };
                    if video { this.track_edit(cx, |t| { apply(t); Ok(()) }); }
                    else if node { this.node_settings(cx, apply); }
                    else { apply(&mut this.form["image"][service]); }
                }).px_2().text_size(type_px(15.)).when(node, |b| b.h(px(28.)));
                line = line.child(studio::active(button, active, self.palette, window, cx));
            }
            if node { details = Some((index, line)); }
            else { controls = controls.child(line); }
        }
        if node {
            controls = controls.gap_1().child(chips)
                .children(motion::drawer("node-option-values", details, self.palette, window, cx));
        }
        if self.page == CreationPage::Images && groups(spec, false).next().is_some() {
            return self.section("image-options", crate::i18n::tr("生成参数"), true, controls, window, cx);
        }
        controls
    }
}
