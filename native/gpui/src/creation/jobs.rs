//! Generation history and submission UI shared by images, video and nodes.
use super::*;
use super::images::{Look, looks, media_title, toggle};
use oneiron_native_dev::row_band::RowBand;

pub(super) mod confirmation;
pub(super) mod redraft;
mod history;
#[cfg(test)]
mod tests;

pub(super) fn is_job_result(job: &Value, asset: &Value) -> bool {
    if job["outputIds"].is_array() { rows(&job["outputIds"]).contains(&asset["id"]) }
    else if job["outputId"].is_string() { asset["id"] == job["outputId"] }
    else { asset["jobId"] == job["id"] }
}

pub(super) fn focused_job<'a>(project: &'a Value, selected: &str) -> Option<&'a Value> {
    rows(&project["jobs"]).iter().find(|job| job["id"] == selected)
}

// A draft, local attachment or interrupted submit alone is no CLI receipt.
fn jimeng_submitted(job: &Value) -> bool {
    job["input"]["provider"] == providers::JIMENG
        && job["remote"]["threadId"].is_string() && job["remote"]["runId"].is_string()
}

fn prompt_title(job: &Value) -> &'static str {
    if jimeng_submitted(job) {
        if job["input"]["prompt"] == "" { crate::i18n::tr("即梦 CLI · 未传 --prompt") } else { crate::i18n::tr("实际提交的提示词 · --prompt") }
    } else if job["input"]["mode"] == "tts" { crate::i18n::tr("台词") }
    else if job["status"] == "draft" { crate::i18n::tr("待提交的提示词") }
    else { crate::i18n::tr("任务提示词") }
}

fn original_reference<'a>(job: &'a Value, index: usize, id: &Value, current: Option<&'a Value>) -> Option<&'a Value> {
    if let Some(list) = job["references"].as_array() {
        return list.get(index).filter(|a| &a["id"] == id).or_else(|| list.iter().find(|a| &a["id"] == id));
    }
    if job["status"] == "draft" && job["remote"]["draftVersion"].is_null() { current } else { None }
}

// An asset ID survives relinking. Never substitute a later version for a historical reference.
fn reference_thumbnail<'a>(original: &'a Value, current: Option<&'a Value>, draft: bool) -> Option<&'a str> {
    let current = current?;
    if current["path"] != original["path"] { return None; }
    if original["updatedAt"].is_number() && current["updatedAt"] != original["updatedAt"] { return None; }
    if draft || original["updatedAt"].is_number() { current["thumbnail"].as_str() }
    else { original["thumbnail"].as_str() }
}

fn mode_title(mode: &str) -> &str {
    match mode {
        "t2i" => crate::i18n::tr("文生图"), "i2i" => crate::i18n::tr("参考图编辑"), "t2v" => crate::i18n::tr("文生视频"), "i2v" => crate::i18n::tr("首帧 / 首尾帧"), "m2v" => crate::i18n::tr("多模态参考视频"),
        "references" => crate::i18n::tr("多帧参考"), "animatic" => crate::i18n::tr("分镜预演"),
        "music" => crate::i18n::tr("配乐"), "tts" => crate::i18n::tr("配音"), "sfx" => crate::i18n::tr("音效草案"), other => other,
    }
}

pub(super) fn requested(job: &Value) -> String {
    let input = &job["input"];
    let mode = job["remote"]["mode"].as_str().unwrap_or_else(|| {
        let refs = !rows(&input["assetIds"]).is_empty();
        match label(&input["kind"]) {
            "image" => if refs { "i2i" } else { "t2i" },
            "video" => if refs { "m2v" } else { "t2v" },
            _ => label(&input["mode"]),
        }
    });
    let service = providers::title(label(&input["provider"]));
    let mut parts = vec![service.to_owned()];
    if !mode.is_empty() { parts.push(mode_title(mode).to_owned()); }
    if input["kind"] == "audio" {
        if matches!(label(&input["provider"]), "elevenlabs" | "elevenlabs-cli") { parts.push(label(&input["model"]).to_owned()); }
        else if let Some(n) = input["duration"].as_f64() { parts.push(crate::tr_format!("本地编排 {n} 秒", "Local arrangement {n} s")); }
        if let Some(voice) = input["voice"].as_str() { parts.push(crate::tr_format!("音色 {voice}", "Voice {voice}")); }
    } else {
        if let Some(model) = job["remote"]["model"].as_str().or(input["model"].as_str()) {
            let name = match job["remote"]["requestedModel"].as_str() {
                Some(alias) if alias != model => format!("{alias} → {model}"),
                _ => model.to_owned(),
            };
            parts.push(crate::tr_format!("请求模型 {name}", "Requested model {name}"));
        }
        for key in ["size", "quality", "ratio", "resolution", "effort"] {
            if let Some(value) = input[key].as_str() { parts.push(format!("{} {value}", providers::option_name(key))); }
        }
        if let Some(options) = input["options"].as_object() {
            for (key, value) in options {
                parts.push(format!("{} {}", providers::option_name(key), providers::option_caption(label(value))));
            }
        }
        if let Some(count) = job["remote"]["count"].as_str() { parts.push(crate::tr_format!("原件 {count} 份", "{count} originals")); }
        if let Some(value) = input["seed"].as_i64() { parts.push(crate::tr_format!("种子 {value}", "Seed {value}")); }
        if let Some(value) = input["generateAudio"].as_bool() { parts.push(if value { crate::i18n::tr("同步音频") } else { crate::i18n::tr("静音") }.into()); }
        if let Some(n) = input["duration"].as_f64() { parts.push(crate::tr_format!("请求时长 {n} 秒", "Requested duration {n} s")); }
        else if input["kind"] != "image" { parts.push(crate::i18n::tr("未指定请求时长").into()); }
    }
    parts.join(" · ")
}

pub(super) fn preview_cost(plan: &Value, service: &str) -> String {
    confirmation::cost(plan).unwrap_or_else(|| crate::tr_format!("确认后将向 {service} 提交，可能立即计费。", "Confirm to submit to {service}. Charges may apply immediately."))
}

pub(super) fn job_page(job: &Value) -> CreationPage {
    if job["nodeId"].is_string() || job["canvasId"].is_string() { CreationPage::Nodes }
    else if job["input"]["sequenceId"].is_string() || job["input"]["kind"] != "image" { CreationPage::Video }
    else { CreationPage::Images }
}

fn job_clip_title(project: &Value, job: &Value) -> String {
    let input = &job["input"];
    let saved = label(&job["clipName"]).trim();
    let Some(sequence) = input["sequenceId"].as_str() else { return String::new() };
    let seq = studio::find(&project["sequences"], sequence);
    let video = seq.map_or("", |s| label(&s["name"]));
    let current = seq.and_then(|s| video::generation(s, label(&input["trackId"])))
        .map_or("", |(_, c)| label(&c["name"]).trim());
    let name = match (current, saved) {
        ("", old) => old.to_owned(),
        (now, old) if !old.is_empty() && now != old => crate::tr_format!("{now}（创建时：{old}）", "{now} (original: {old})"),
        (now, _) => now.to_owned(),
    };
    if video.is_empty() || name.is_empty() { name } else { format!("{video} / {name}") }
}

fn history_matches(job: &Value, title: &str, query: &str) -> bool {
    let input = &job["input"];
    let remote = &job["remote"];
    let fields = [title, label(&input["prompt"]), label(&input["model"]), label(&remote["requestedModel"]),
        label(&input["provider"]), providers::title(label(&input["provider"])), label(&job["id"]),
        label(&remote["taskId"]), label(&remote["threadId"]), label(&remote["runId"])];
    query.split_whitespace().all(|word| fields.iter().any(|s| s.to_lowercase().contains(word)))
}

// A single confirmation batch always addresses one billing channel.
fn stage(job: &Value) -> &'static str {
    let provider = label(&job["input"]["provider"]);
    match label(&job["status"]) {
        "done" | "failed" => "history",
        _ if !matches!(provider, "local" | "elevenlabs" | "elevenlabs-cli") && providers::visual(provider).is_none() => "legacy",
        "draft" | "preview" => providers::visual(provider).unwrap_or("local"),
        "submitted" | "unknown" if matches!(provider, "elevenlabs" | "elevenlabs-cli") => "manual-audio",
        "submitted" if job["remote"]["ready"] == "true" => "retrieve",
        "submitted" | "unknown" => "query",
        _ => "history",
    }
}

impl CreationPanel {
    pub(super) fn jobs_visible(&self) -> bool {
        self.form["jobsOpen"] == true || self.page == CreationPage::Images
            && focused_job(&self.data["project"], &self.selected).is_some()
    }

    pub(super) fn show_jobs(&mut self, open: bool) {
        self.image_desk.cancel();
        self.picker.retire();
        if matches!(self.page, CreationPage::Video | CreationPage::Nodes) {
            if open { self.video.stop(); self.board.cancel(); }
        } else if self.page == CreationPage::Images && let Some(job) = focused_job(&self.data["project"], &self.selected) {
            let result = self.gallery_images().find(|(_, a)| is_job_result(job, a))
                .map(|(_, a)| label(&a["id"]).to_owned());
            self.selected = result.unwrap_or_default();
        }
        if !open && self.page == CreationPage::Images { self.form["catalogRead"] = Value::Null; }
        self.form["nodeJob"] = Value::Null;
        self.form["deleteHistory"] = Value::Null;
        self.form["jobsOpen"] = json!(open);
        if !open { self.form["taskCenter"] = Value::Null; }
        self.scroll.set_offset(Default::default());
    }

    pub(super) fn module_jobs(&self) -> impl Iterator<Item = &Value> {
        rows(&self.data["project"]["jobs"]).iter().filter(|j| job_page(j) == self.page
            && (self.page != CreationPage::Nodes || j["nodeId"] == self.selected))
    }

    pub(super) fn provider_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let services = &self.data["providers"];
        let mut controls = style::actions().child(self.action("creation-check-services", crate::i18n::tr("检查服务能力"), window, cx,
            |this, cx| this.send("providers", json!({}), cx)));
        if !services.is_object() { return controls; }
        controls = controls.child(self.action("creation-hide-services", crate::i18n::tr("收起结果"), window, cx,
            |this, _| this.data["providers"] = Value::Null));
        let card = style::settings_surface(p, cx).child(controls)
            .child(creation_hint(crate::i18n::tr("仅检查本机版本和配置。账号权限与可用额度以服务方为准。"), p));
        let mut card = card;
        for (id, name) in [(providers::JIMENG, crate::i18n::tr("即梦 CLI（外部工具）")), (providers::KLING, crate::i18n::tr("可灵 CLI（外部工具）"))] {
            let cli = &services[id];
            let status = cli["error"].as_str().map(str::to_owned).unwrap_or_else(|| format!("{id} {}", label(&cli["version"])));
            card = card.child(style::settings_row(name, &status, p));
        }
        let key = if services[providers::EVO]["configured"] == true { crate::i18n::tr("已配置 EVOLINK_API_KEY") }
            else { crate::i18n::tr("请设置 EVOLINK_API_KEY 并重启 Oneiron") };
        card = card.child(style::settings_row("EvoLink API", key, p));
        for id in providers::VISUAL.iter().map(|s| s.0).chain(["elevenlabs", "elevenlabs-cli"]) {
            if let Some(binary) = services[id]["binary"].as_str() {
                let status = if services[id]["available"] == true { format!("已找到 {binary}") } else { format!("未找到 {binary}") };
                card = card.child(style::settings_row(providers::title(id), &status, p));
                continue;
            }
            let Some(variable) = services[id]["variable"].as_str() else { continue; };
            let status = if services[id]["available"] == false { "未找到 vidu-cli".to_string() }
                else if services[id]["configured"] == true { format!("已配置 {variable}") }
                else { format!("请设置 {variable} 并重启 Oneiron") };
            card = card.child(style::settings_row(providers::title(id), &status, p));
        }
        card
    }

    pub(super) fn attachment_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> BTreeMap<String, Div> {
        let center = self.form["taskCenter"] == true;
        let ids: Vec<_> = rows(&self.data["project"]["jobs"]).iter().filter(|job| center ||
            job_page(job) == self.page && (self.page != CreationPage::Nodes || job["nodeId"] == self.selected)).filter(|job|
            matches!(stage(job), "local" | "retrieve" | "manual-audio") || (stage(job) == "query" && job["status"] == "unknown"))
            .map(|job| label(&job["id"]).to_owned()).collect();
        ids.into_iter().map(|id| {
            let key = format!("creation-original-{id}");
            let path = self.field(&key, crate::i18n::tr("本机原件的完整路径"), "", window, cx).flex_1().min_w(px(200.));
            let action = self.action(format!("creation-attach-{id}"), crate::i18n::tr("关联本机原件"), window, cx, {
                let id = id.clone();
                move |this, cx| {
                    let path = this.value(&key, cx);
                    this.send("generate.attach", json!({"id":id,"path":path}), cx);
                }
            });
            (id, style::actions().items_end().child(path).child(action))
        }).collect()
    }

    pub(super) fn preview_details(&self, plan: &Value, layer: Option<&studio::Surface>,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let project = &self.data["project"];
        let input = &plan["input"];
        let prompt = plan["submissionPrompt"].as_str().unwrap_or_else(|| label(&input["prompt"]));
        let description = div().whitespace_normal().child(self.reference_text("review-prompt".into(), prompt, cx));
        let mut body = div().w_full().min_w_0().flex_none().flex().flex_col().gap_2()
            .child(self.section_on(layer, "review-text", crate::i18n::tr("提交描述"), true, description, window, cx))
            .child(self.section_on(layer, "review-params", crate::i18n::tr("生成参数"), false,
                div().whitespace_normal().child(requested(plan)), window, cx));
        if !rows(&input["assetIds"]).is_empty() || !rows(&input["entities"]).is_empty() {
            let assets = rows(&project["assets"]).iter().map(|a| (label(&a["id"]), a)).collect();
            body = body.child(self.section_on(layer, "review-files", crate::i18n::tr("引用实体与原件"), false,
                self.job_references(plan, &assets, &looks(project), cx), window, cx));
        }
        body
    }

    pub(super) fn upload_summary(plan: &Value) -> String {
        let input = &plan["input"];
        let files = rows(&input["assetIds"]).len();
        let mut text = if files == 0 { crate::i18n::tr("无需上传原件").to_owned() }
            else { crate::tr_format!("上传 {files} 份原件（含元数据）", "Upload {files} originals including metadata") };
        if input["mode"] == "animatic" { text.push_str(crate::i18n::tr(" · 含无声分镜视频")); }
        let count = confirmation::image_count(input);
        if input["kind"] == "image" && count > 1 { text.push_str(&crate::tr_format!(" · 预计 {count} 张，可能按张计费", " · Estimated {count} images, may be charged per image")); }
        text
    }

    pub(super) fn job_submission(&self, job: &Value, assets: &BTreeMap<&str, &Value>, entities: &[Look<'_>], cx: &Context<Self>) -> Div {
        let text = label(&job["input"]["prompt"]);
        div().min_w_0().flex().flex_col().gap_2().whitespace_normal()
            .child(studio::heading(prompt_title(job)))
            .when(!text.is_empty(), |d| d.child(div().min_w_0().pl_2()
                .child(self.reference_text(format!("job-prompt-{}", job["id"]), text, cx))))
            .child(self.job_references(job, assets, entities, cx))
    }

    pub(super) fn job_references(&self, job: &Value, assets: &BTreeMap<&str, &Value>, entities: &[Look<'_>], cx: &Context<Self>) -> Div {
        let input = &job["input"];
        let mut body = div().min_w_0().flex().flex_col().gap_1();
        let cli = jimeng_submitted(job);
        let ids = rows(&input["assetIds"]);
        let submit = providers::visual(stage(job)).is_some();
        let title = if submit { crate::i18n::tr("将上传的原件（含元数据）") } else { crate::i18n::tr("参考原件") };
        let media = if input["mode"] == "animatic" { crate::i18n::tr("首项为分镜视频 · 共 ") } else { "" };
        if cli {
            body = body.child(studio::heading(&crate::tr_format!("实际提交的参考文件 · {media}{} 项", "Submitted reference files · {media}{}", ids.len())));
        } else if !ids.is_empty() || submit {
            body = body.child(crate::tr_format!("{title} · {media}{} 项", "{title} · {media}{} items", ids.len()));
        }
        for (index, id) in ids.iter().enumerate() {
            let mut line = style::actions().child(format!("{}.", index + 1));
            if index == 0 && input["mode"] == "animatic" && job["status"] == "preview" {
                body = body.child(line.child(crate::i18n::tr("无声分镜视频 · 确认生成时在本机合成 MP4")));
                continue;
            }
            let current = assets.get(label(id)).copied();
            if let Some(asset) = original_reference(job, index, id, current) {
                if cli && let Some(kind @ ("image" | "video" | "audio")) = asset["kind"].as_str() {
                    line = line.child(studio::caption(&format!("--{kind}"), self.palette).text_color(rgb(self.palette.selection_ink())));
                }
                if let Some(path) = reference_thumbnail(asset, current, job["status"] == "draft") {
                    line = line.child(self.thumb(path, 72., 52.));
                }
                line = line.child(div().min_w_0().flex_1().child(confirmation::original_details(asset)));
                if let Some(a) = current.filter(|a| a["path"] == asset["path"]
                    && (!asset["updatedAt"].is_number() || a["updatedAt"] == asset["updatedAt"])) {
                    body = body.child(self.linked(self.asset_source(line.id(format!("job-ref-{}-{index}", label(&job["id"]))), a, cx), links::asset_link(a), cx));
                    continue;
                }
                match current {
                    Some(a) if a["path"] != asset["path"] => line = line.child(crate::i18n::tr("已重新关联 · 复用时使用当前素材")),
                    None => line = line.child(crate::i18n::tr("原素材已移除")),
                    _ => {}
                }
            } else { line = line.child(crate::tr_format!("缺少原件快照 · {}", "Missing original snapshot · {}", label(id))); }
            body = body.child(line);
        }
        if !rows(&input["entities"]).is_empty() {
            body = body.child(studio::caption(crate::i18n::tr("工程实体 · 当前名称"), self.palette));
        }
        for reference in rows(&input["entities"]) {
            if let Some(look) = entities.iter().find(|look| &look.reference == reference) {
                body = body.child(self.linked(div().id(format!("cast-{}-{reference}", label(&job["id"])))
                    .underline().child(look.title.clone()),
                    links::look_link(&self.data["project"], look.entity, look.variant), cx));
            } else { body = body.child(crate::tr_format!("实体已移除 · {reference}", "Entity removed · {reference}")); }
        }
        body
    }

}
