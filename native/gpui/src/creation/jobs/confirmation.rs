//! Project-wide confirmation uses the frozen jobs, never the current editor or track values.
use super::*;

pub(in crate::creation) fn origin(job: &Value) -> &str {
    match label(&job["origin"]) {
        "window" => crate::i18n::tr("本人"),
        "" => crate::i18n::tr("未记录"),
        actor => actor,
    }
}

pub(super) fn original_details(asset: &Value) -> String {
    let mut details = vec![media_title(label(&asset["kind"])).to_owned(), label(&asset["name"]).to_owned()];
    if let (Some(w), Some(h)) = (asset["width"].as_u64(), asset["height"].as_u64()) {
        details.push(format!("{w} × {h}"));
    }
    if let Some(seconds) = asset["duration"].as_f64() { details.push(crate::tr_format!("{seconds} 秒", "{seconds} s")); }
    if asset["kind"] == "video" && asset["audioStreams"].as_u64().is_some_and(|n| n > 0) {
        details.push(crate::i18n::tr("含音轨").into());
    }
    details.push(label(&asset["path"]).to_owned());
    details.join(" · ")
}

pub(super) fn cost(job: &Value) -> Option<String> {
    match stage(job) {
        providers::KLING => Some(crate::i18n::tr("费用未知 · 按可灵账号扣除灵感值").into()),
        providers::JIMENG => Some(crate::i18n::tr("费用未知 · 按即梦账号扣除积分").into()),
        providers::EVO => Some(crate::i18n::tr("费用未知 · 按 EvoLink API 计费").into()),
        "comfyui" | "comfyui-cli" => Some("由已配置的 ComfyUI 工作流执行".into()),
        id if providers::visual(id).is_some() => Some(format!("费用未知 · 按 {} 账号计费", providers::title(id))),
        _ => job["quote"].as_str().map(|s| crate::tr_format!("历史报价：{s}", "Previous quote: {s}")),
    }
}

pub(super) fn selection<'a>(group: &[&'a Value], picks: &[Value]) -> Vec<&'a Value> {
    group.iter().copied().filter(|job| picks.contains(&job["id"])).collect()
}

pub(in crate::creation) fn image_count(input: &Value) -> usize {
    let options = &input["options"];
    match label(&input["model"]) {
        "mj-v8.1" | "mj-v8.2" if options["speed"] == "draft" => 24,
        "mj-v7" | "mj-v8.1" | "mj-v8.2" => 4,
        _ => ["n", "imageCount", "image_count", "num_outputs", "num_images", "sample_count"].iter().find_map(|k| label(&options[*k]).parse().ok()).unwrap_or(1),
    }
}

pub(super) fn summary(step: &str, jobs: &[&Value]) -> String {
    let mut parts = vec![crate::tr_format!("合计 {} 项", "Total {} items", jobs.len())];
    if providers::visual(step).is_some() {
        let files: usize = jobs.iter().map(|job| rows(&job["input"]["assetIds"]).len()).sum();
        parts.push(crate::tr_format!("本步上传 {files} 份原件", "Upload {files} originals this step"));
        if step != providers::JIMENG {
            let count: usize = jobs.iter().map(|j| &j["input"]).filter(|i| i["kind"] == "image").map(image_count).sum();
            if count > 1 { parts.push(crate::tr_format!("预计图片共 {count} 张，部分模型按张计费", "Estimated {count} images. Some models charge per image.")); }
        }
        let mut seconds = 0.;
        let mut unspecified = 0;
        for job in jobs {
            let input = &job["input"];
            if input["kind"] != "video" { continue; }
            if let Some(n) = input["duration"].as_f64() { seconds += n; } else { unspecified += 1; }
        }
        if seconds > 0. { parts.push(crate::tr_format!("请求时长共 {seconds} 秒", "Total requested duration {seconds} s")); }
        if unspecified > 0 { parts.push(crate::tr_format!("{unspecified} 项时长由服务决定", "Duration set by service for {unspecified} items")); }
        if !matches!(step, "comfyui" | "comfyui-cli") { parts.push(crate::i18n::tr("合计费用未知").into()); }
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_counts_only_selected_originals_and_requested_video_seconds() {
        for key in ["num_outputs", "num_images", "sample_count"] {
            assert_eq!(image_count(&json!({"options":{(key):"3"}})), 3);
        }
        let film = json!({"id":"v", "status":"draft", "input":{"provider":"evolink","kind":"video","assetIds":["a","b"],
            "duration":15,"generateAudio":false}});
        let picture = json!({"id":"p","status":"draft","input":{"provider":"evolink","kind":"image","assetIds":["c"]}});
        let jobs = selection(&[&film, &picture], &[json!("v"), json!("gone")]);
        assert_eq!(jobs, [&film]);
        assert!(requested(&film).contains("静音"));
        assert_eq!(summary("evolink", &jobs), "合计 1 项 · 本步上传 2 份原件 · 请求时长共 15 秒 · 合计费用未知");
        assert_eq!(summary("retrieve", &jobs), "合计 1 项");
        let draft = json!({"input":{"kind":"image","model":"mj-v8.2","options":{"speed":"draft"}}});
        let batch = json!({"input":{"kind":"image","model":"gpt-image-2","options":{"n":"3"}}});
        assert!(summary("evolink", &[&film, &draft, &batch]).contains("图片共 27 张"));
    }
}
