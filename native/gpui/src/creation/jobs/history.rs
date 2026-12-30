use super::*;

struct JobList<'a> {
    assets: BTreeMap<&'a str, &'a Value>,
    entities: Vec<Look<'a>>,
    attachments: BTreeMap<String, Div>,
    focused: bool,
}

impl CreationPanel {
    fn history_grid(&self, jobs: &[&Value], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let keys: Vec<_> = jobs.iter().map(|job| studio::id(job).to_owned()).collect();
        RowBand::squares(keys.len(), 224., 12., move |visible, grid, window, cx| {
            owner.update(cx, |view, cx| {
                let project = &view.data["project"];
                let nav = keyboard::Grid::new("job-keys", keys.len(), grid, &view.scroll, &mut view.keys);
                visible.map(|i| nav.cell(i, window, cx, |focus, _, window, cx| {
                    let Some(job) = studio::find(&project["jobs"], &keys[i]) else { return div().into_any_element() };
                    let side = grid.bounds(i).size.width.as_f32();
                    view.history_tile(job, side, focus, window, cx)
                })).collect()
            }).unwrap_or_default()
        })
    }

    fn history_tile(&self, job: &Value, side: f32, focus: &gpui::FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.palette;
        let project = &self.data["project"];
        let input = &job["input"];
        let kind = label(&input["kind"]);
        let clip = job_clip_title(project, job);
        let title = if clip.is_empty() { label(&input["prompt"]).trim().lines().next().unwrap_or(media_title(kind)) } else { &clip };
        let failed = job["status"] == "failed";
        let status = if failed { crate::i18n::tr("失败") } else if job["remote"]["delivery"] == "manual" { crate::i18n::tr("已关联") } else { crate::i18n::tr("已完成") };
        let meta = format!("{} · {} · {status}", providers::title(label(&input["provider"])), media_title(kind));
        let output = job["outputId"].as_str().and_then(|id| studio::find(&project["assets"], id))
            .or_else(|| rows(&project["assets"]).iter().find(|a| is_job_result(job, a)));
        let height = (side - 76.).max(1.);
        let mut preview = studio::media_well().h(px(height));
        if let Some(path) = output.and_then(|a| a["thumbnail"].as_str()).filter(|s| !s.is_empty()) {
            preview = preview.child(self.thumb(path, (side - 16.).max(1.), height));
        } else if kind == "audio" {
            let samples = output.map_or(&[][..], |a| rows(&a["waveform"]));
            preview = if samples.is_empty() { preview.child("♪") }
                else { preview.child(assets::waveform(samples, p.selection_ink(), height * 0.65)) };
        } else {
            preview = preview.child(studio::media_mark(kind == "video", p));
        }
        let key = job["id"].clone();
        let id = ElementId::from(format!("history-tile-{key}"));
        let button = style::selection_card(Button::new(id.clone()).track_focus(focus).disabled(!self.ready()).cursor_pointer()
            .focus_visible(|s| s.underline()).accessibility_label(format!("{title} · {meta}")), false, p)
            .overflow_hidden().p(px(8.)).child(preview)
            .child(div().w_full().truncate().text_size(type_px(16.)).child(title.to_owned()))
            .child(studio::caption(&meta, p).w_full().truncate().when(failed, |d| d.text_color(rgb(p.colors().accent))));
        let button = button.when_some(output, |button, asset| self.asset_source(button, asset, cx));
        style::selection_feedback(button, id, self.wire.scope().epoch, self.ready(), 15., p, window, cx)
            .on_click(cx.listener(move |this, event, _, cx| {
                if !this.ready() || !crate::controls::primary_activation(event) { return; }
                this.show_jobs(true);
                this.form["nodeJob"] = key.clone();
                cx.stop_propagation();
                cx.notify();
            })).with_images().into_any_element()
    }

    pub(in crate::creation) fn jobs_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let attachments = self.attachment_controls(window, cx);
        let search = self.search_input("job-history-search", crate::i18n::tr("搜索片段、提示词、模型或任务编号"), window, cx);
        let query = search.read(cx).value().trim().to_lowercase();
        let project = &self.data["project"];
        let center = self.form["taskCenter"] == true;
        let selected = self.form["nodeJob"].as_str().unwrap_or(if center { "" } else { &self.selected });
        let mut jobs: Vec<_> = if center { rows(&project["jobs"]).iter().collect() } else { self.module_jobs().collect() };
        let focus = jobs.iter().copied().find(|j| j["id"] == selected);
        if let Some(job) = focus { jobs = vec![job]; }
        let p = self.palette;
        let back = if center { crate::i18n::tr("返回") } else { match self.page {
            CreationPage::Video => crate::i18n::tr("← 返回剪辑"), CreationPage::Nodes => crate::i18n::tr("← 返回节点"), _ => crate::i18n::tr("← 返回图像创作"),
        }};
        let mut inbox = div().w_full().min_w_0().max_w(px(1040.)).self_center().flex().flex_col().gap_4()
            .child(style::actions().justify_between().child(studio::heading(&if center { crate::tr_format!("工程任务", "Project tasks") } else { match self.page {
                CreationPage::Video => crate::i18n::tr("视频任务"), CreationPage::Nodes => crate::i18n::tr("节点任务"), _ => crate::i18n::tr("图像任务"),
            }.to_owned() }))
                .child(self.action("creation-jobs-back", back, window, cx, |this, _| this.show_jobs(false))));
        if center {
            inbox = inbox.children(self.center_activity(window, cx));
            if focus.is_none() {
                let mut filters = style::actions();
                for (key, title, page) in [("",crate::i18n::tr("全部"),None), ("images",crate::i18n::tr("图像"),Some(CreationPage::Images)),
                    ("video",crate::i18n::tr("视频"),Some(CreationPage::Video)), ("nodes",crate::i18n::tr("节点"),Some(CreationPage::Nodes))] {
                    let active = label(&self.form["taskScope"]) == key;
                    filters = filters.child(self.action(format!("center-{key}"),title,window,cx,
                        move |this,_| this.form["taskScope"] = json!(key)).selected(active));
                    if active && let Some(page) = page { jobs.retain(|j| job_page(j) == page); }
                }
                inbox = inbox.child(filters);
            }
        }
        if focus.is_some() {
            inbox = inbox.child(style::actions()
                .child(self.action("creation-jobs-all", crate::i18n::tr("返回任务列表"), window, cx, |this, _| {
                    this.show_jobs(true);
                })));
        }
        if jobs.is_empty() {
            return inbox.child(style::settings_surface(p, cx).items_center().py_6()
                .child(studio::caption(crate::i18n::tr("当前模块还没有生成任务。"), p))).child(self.provider_controls(window, cx));
        }
        let mut list = std::cell::LazyCell::new(|| JobList {
            assets: rows(&project["assets"]).iter().map(|a| (label(&a["id"]), a)).collect(),
            entities: looks(project),
            attachments,
            focused: focus.is_some(),
        });
        for (step, title, detail) in [
            ("query", crate::i18n::tr("进行中与待核对"), ""),
            (providers::JIMENG, crate::i18n::tr("即梦 CLI · 待提交生成"), crate::i18n::tr("通过本机 CLI 发送描述和所列原件，可能立即消耗账号积分。请确认素材已获授权。无预报价。")),
            (providers::KLING, crate::i18n::tr("可灵 CLI · 待提交生成"), crate::i18n::tr("通过本机 CLI 发送描述和所列原件，可能立即消耗账号积分。请确认素材已获授权。无预报价。")),
            (providers::EVO, crate::i18n::tr("EvoLink · 待提交生成"), crate::i18n::tr("将原件上传至 EvoLink 文件服务，按所选 API 模型付费生成。参考素材可能另计费，无预报价。")),
        ].into_iter().chain(providers::VISUAL.iter().filter_map(|&(id, name)| match id {
            providers::JIMENG | providers::KLING | providers::EVO => None,
            "comfyui" | "comfyui-cli" => Some((id, name, "运行已配置的 ComfyUI 工作流，发送描述与所选参考图。")),
            _ => Some((id, name, "将描述和所选原件交给该服务生成，可能立即扣费。")),
        })).chain([
            ("retrieve", crate::i18n::tr("原件已就绪"), crate::i18n::tr("取回原图或视频并保存到本工程。已另选版本的片段保留当前选择。")),
            ("manual-audio", "ElevenLabs · 核对音频", "请核对账号记录，已取得音频时可手动关联。"),
            ("local", crate::i18n::tr("本地声音草案"), crate::i18n::tr("可关联本机音频，加入素材库和片段版本。")),
            ("legacy", crate::i18n::tr("旧版生成记录"), crate::i18n::tr("原任务留档，生成服务已停用。")),
            ("history", crate::i18n::tr("任务记录"), ""),
        ]) {
            let mut group: Vec<_> = jobs.iter().copied().filter(|j| stage(j) == step).collect();
            if group.is_empty() { continue; }
            let heading = format!("{title} · {}", group.len());
            let failed = group.iter().filter(|job| job["status"] == "failed").count();
            let title = if failed > 0 { crate::tr_format!("{heading} · {failed} 失败", "{heading} · {failed} failed") } else { heading };
            let (section, open) = if focus.is_some() {
                (div().flex().flex_col().child(studio::heading(&title)), true)
            } else {
                self.section_header(None, step, &title, !matches!(step, "history" | "legacy"), window, cx)
            };
            if !open {
                inbox = inbox.child(section.children(motion::drawer(step, None, p, window, cx)));
                continue;
            }
            let mut card = style::settings_surface(p, cx).gap_3()
                .when(!detail.is_empty(), |d| d.child(studio::caption(detail, p)));
            let history = step == "history" && focus.is_none();
            let cards = self.form["historyList"] != true;
            if history {
                let total = group.len();
                let mut bar = style::actions().child(style::input(&search, p, cx).text_size(type_px(18.)).flex_1().min_w_0());
                if !query.is_empty() {
                    group.retain(|job| history_matches(job, &job_clip_title(project, job), &query));
                    let field = search.clone();
                    bar = bar.child(studio::caption(&format!("{} / {total}", group.len()), p))
                        .child(style::action("clear-history-search", crate::i18n::tr("清空"), self.enabled, self.wire.scope().epoch, p, window, cx).text_size(type_px(16.))
                            .on_click(cx.listener(move |_, _, window, cx| field.update(cx, |s, cx| s.set_value("", window, cx)))));
                }
                for (list, title) in [(false, crate::i18n::tr("卡片")), (true, crate::i18n::tr("列表"))] {
                    let button = self.action(format!("history-layout-{list}"), title, window, cx, move |this, _| {
                        this.form["historyList"] = json!(list);
                        this.form["deleteHistory"] = Value::Null;
                    });
                    bar = bar.child(studio::active(button, cards != list, p, window, cx));
                }
                card = card.child(bar);
                if group.is_empty() { card = card.child(studio::caption(crate::i18n::tr("没有匹配的任务记录"), p)); }
            }
            group.sort_by_key(|j| std::cmp::Reverse(j["createdAt"].as_u64()));
            if history && cards && !group.is_empty() {
                card = card.child(self.history_grid(&group, cx));
                inbox = inbox.child(section.children(motion::drawer(step, Some((1, card)), p, window, cx)));
                continue;
            }
            let batch = !center && !matches!(step, "history" | "legacy" | "manual-audio") && group.len() > 1;
            let picks = rows(&self.form["jobBatch"][step]);
            let chosen = if batch { confirmation::selection(&group, picks) } else { Vec::new() };
            if batch {
                let all = chosen.len() == group.len();
                let ids: Vec<_> = group.iter().map(|j| j["id"].clone()).collect();
                card = card.child(style::actions().child(self.action(format!("creation-batch-all-{step}"),
                    if all { crate::i18n::tr("取消全选") } else { crate::i18n::tr("全选本组") }, window, cx, move |this, _| {
                        this.form["jobBatch"][step] = if all { json!([]) } else { json!(ids) };
                    })).child(crate::tr_format!("已选 {} / {} 项", "Selected {} / {}", chosen.len(), group.len())));
            }
            for &job in &group {
                card = card.child(self.job_row(job, step, batch.then_some(picks), &mut list, window, cx));
                if center && group.len() > 1 && step != "history" {
                    let key = job["id"].clone();
                    card = card.child(self.action(format!("center-detail-{key}"), &crate::tr_format!("单独处理", "Open task"), window, cx,
                        move |this, _| this.form["nodeJob"] = key.clone()));
                }
            }
            let chosen = if batch { &chosen } else { &group };
            if (!center || chosen.len() == 1) && !chosen.is_empty() && !matches!(step, "history" | "legacy" | "manual-audio") {
                if batch { card = card.child(confirmation::summary(step, chosen)); }
                card = card.child(self.job_actions(step, chosen, window, cx));
            }
            inbox = inbox.child(section.children(motion::drawer(step, Some((0, card)), p, window, cx)));
        }
        inbox.child(self.provider_controls(window, cx))
    }

    fn job_row(&self, job: &Value, step: &'static str, picks: Option<&[Value]>,
        list: &mut JobList<'_>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let project = &self.data["project"];
        let p = self.palette;
        let focused = list.focused;
        let assets = &list.assets;
        let entities = &list.entities;
        let batch = picks.is_some();
        let picks = picks.unwrap_or_default();
        let id = job["id"].clone();
        let input = &job["input"];
        let kind = media_title(label(&input["kind"]));
        let state = match label(&job["status"]) {
            "draft" => crate::i18n::tr("草案"), "quoted" => crate::i18n::tr("已报价"), "unknown" => crate::i18n::tr("结果未知"),
            "submitted" if step == "retrieve" => crate::i18n::tr("资源已就绪"),
            "submitted" if job["error"].is_string() => crate::i18n::tr("待核对"),
            "submitted" => crate::i18n::tr("生成中"),
            "done" if job["remote"]["delivery"] == "manual" => crate::i18n::tr("已手动关联原件"),
            "done" => crate::i18n::tr("已完成"), "failed" => crate::i18n::tr("失败"), v => v,
        };
        let required = focused || (providers::visual(step).is_some()
            && (!batch || picks.contains(&id)));
        let expanded = required || self.form["jobDetail"] == id;
        let mut header = style::actions().w_full().py_2();
        if let Some(path) = job["outputId"].as_str().and_then(|key| assets.get(key)).and_then(|a| a["thumbnail"].as_str()) {
            header = header.child(self.thumb(path, 84., 64.));
        }
        let clip_title = job_clip_title(project, job);
        let prompt = label(&input["prompt"]).trim();
        let service = providers::title(label(&input["provider"]));
        let running = progress::running(job);
        let ink = p.colors();
        let color = if job["status"] == "done" && job["error"].is_null() { ink.muted } else { ink.accent };
        header = header.child(div().flex_1().min_w_0().flex().flex_col().gap_1()
            .when(!clip_title.is_empty(), |d| d.child(studio::heading(&clip_title).truncate()))
            .when(!expanded, |d| d.child(div().text_size(type_px(19.)).truncate()
                .child(prompt.lines().next().unwrap_or(kind).to_owned())))
            .child(style::actions()
                .when(!running, |d| d.child(studio::caption(state, p).text_color(rgb(color))))
                .child(studio::caption(&format!("{service} · {kind}"), p)))
            .when(running, |d| d.child(studio::caption(&progress::job_status(job), p).text_color(rgb(color))))
            .when(!expanded, |d| d.children(job["error"].as_str().map(|err| studio::caption(err, p).truncate()))));
        if !required {
            let key = id.clone();
            header = header.child(self.action(format!("job-detail-{id}"), if expanded { crate::i18n::tr("收起") } else { crate::i18n::tr("详情") },
                window, cx, move |this, _| this.form["jobDetail"] = if expanded { Value::Null } else { key.clone() }));
        }
        if batch {
            let selected = picks.contains(&id);
            let key = id.clone();
            header = header.child(self.action(format!("creation-batch-{step}-{id}"),
                if selected { crate::i18n::tr("✓ 已选") } else { crate::i18n::tr("选择此项") }, window, cx,
                move |this, _| toggle(&mut this.form["jobBatch"][step], &key)).selected(selected));
        }
        if matches!(job["status"].as_str(), Some("done" | "failed")) {
            let args = json!({"id":id, "revision":project["revision"]});
            let confirming = self.form["deleteHistory"] == args;
            let title = if !confirming { crate::i18n::tr("删除记录…") } else if job["nodeId"].is_string() && job["status"] == "done" {
                crate::i18n::tr("确认删除记录及全部输出文件")
            } else { crate::i18n::tr("确认删除记录") };
            header = header.child(self.action(format!("job-delete-{id}"), title, window, cx, move |this, cx| {
                if confirming {
                    this.form["deleteHistory"] = Value::Null;
                    this.send("history.delete", args.clone(), cx);
                } else { this.form["deleteHistory"] = args.clone(); }
            }));
            if confirming {
                header = header.child(self.action(format!("job-keep-{id}"), crate::i18n::tr("取消"), window, cx,
                    |this, _| this.form["deleteHistory"] = Value::Null));
            }
        }
        if !expanded { return header; }
        let mut item = div().min_w_0().flex().flex_col().gap_2().child(header)
            .child(self.job_submission(job, assets, entities, cx))
            .child(studio::heading(crate::i18n::tr("生成参数与来源")))
            .child(studio::caption(&format!("{} · {}", confirmation::origin(job), requested(job)), p));
        if let Some(sheet) = input["cueSheet"].as_str() {
            item = item.child(creation_hint(&crate::tr_format!("本地时间表（仅供编排）\n{sheet}", "Local schedule (planning only)\n{sheet}"), p));
        }
        let seq = input["sequenceId"].as_str().and_then(|key| rows(&project["sequences"]).iter().find(|s| s["id"] == key));
        let key = label(&input["trackId"]);
        let target = seq.and_then(|s| video::generation(s, key));
        let track = target.map(|(_, block)| block);
        if let Some(sequence) = input["sequenceId"].as_str().filter(|_| clip_title.is_empty()) {
            let name = seq.and_then(|s| s["name"].as_str()).unwrap_or(sequence);
            let lane = track.and_then(|t| t["name"].as_str()).unwrap_or_else(|| label(&input["trackId"]));
            item = item.child(format!("{name} / {lane}"));
        }
        if input["sequenceId"].is_string() && input["kind"] == "video" {
            item = item.child(creation_hint(crate::i18n::tr("每个片段提交一项；切镜与关键帧时刻仅作文字引导。"), p));
        }
        if let Some(cost) = confirmation::cost(job) { item = item.child(cost); }
        let remote = &job["remote"];
        if let Some(task) = remote["taskId"].as_str() {
            item = item.child(crate::tr_format!("任务：{task}", "Task: {task}"));
        } else if let (Some(thread), Some(run)) = (remote["threadId"].as_str(), remote["runId"].as_str()) {
            item = item.child(crate::tr_format!("任务：{thread} / {run}", "Task: {thread} / {run}"));
        }
        if let Some(error) = job["error"].as_str() {
            item = item.child(error.replace("请取消原卡片，重新创建生成草案", "请在编辑器中重新选择模型和参数。"));
        }
        let output = if let Some(id) = job["outputId"].as_str() { assets.get(id).copied() }
            else if job["status"] == "done" { assets.values().copied().find(|a| is_job_result(job, a)) }
            else { None };
        if let Some(asset) = output {
            if focused && asset["kind"] == "image" {
                let thumbnail = asset["thumbnail"].as_str().map(std::path::Path::new);
                let preview = self.image_preview(asset, thumbnail, crate::i18n::tr("任务结果"), Some(268.), false).id(format!("result-preview-{id}"));
                item = item.child(self.asset_source(preview, asset, cx));
            }
            let result = div().id(format!("job-result-{id}")).child(crate::tr_format!("本地结果：{}", "Local result: {}", confirmation::original_details(asset)));
            item = item.child(self.asset_source(result, asset, cx));
            if let Some(note) = redraft::duration_difference(input, asset) {
                item = item.child(note);
            }
            if asset["kind"] == "audio" || asset["kind"] == "video" && track.is_some() {
                item = item.child(self.generation_review(job, asset, track, window, cx));
            }
        } else if focused && input["kind"] == "image" {
            item = item.child("此任务暂无本地图像结果。");
        }
        if step == "local" && input["kind"] == "audio" && rows(&input["assetIds"]).is_empty() {
            let options = &self.form["audioOptions"][label(&id)];
            let groups: &[(&str, &str, &[&str])] = match label(&input["mode"]) {
                "tts" => &[
                    ("model", "模型", &["eleven_multilingual_v2", "eleven_flash_v2_5", "eleven_turbo_v2_5", "eleven_v3"]),
                    ("stability", "稳定度", &["0", "0.5", "1"]),
                    ("similarity_boost", "相似度", &["0", "0.5", "0.75", "1"]),
                    ("speed", "语速", &["0.7", "0.85", "1", "1.1", "1.2"]),
                ],
                "sfx" => &[("loop", "循环", &["true", "false"]), ("prompt_influence", "提示词影响", &["0", "0.25", "0.5", "0.75", "1"])],
                _ => &[("force_instrumental", "纯音乐", &["true", "false"])],
            };
            for &(key, name, values) in groups {
                let mut line = div().flex().flex_wrap().items_center().gap_1().child(crate::i18n::tr(name));
                for &value in values {
                    let job = label(&id).to_owned();
                    let choice = providers::option_caption(value);
                    let active = options[key] == value;
                    let title = if active { format!("✓ {choice}") } else { choice.to_owned() };
                    line = line.child(self.action(format!("audio-{job}-{key}-{value}"), &title, window, cx, move |this, cx| {
                        let state = &mut this.form["audioOptions"][&job];
                        if active { state.as_object_mut().unwrap().remove(key); }
                        else { state[key] = json!(value); }
                        cx.notify();
                    }));
                }
                item = item.child(line);
            }
            for (service, title) in [("elevenlabs", "ElevenLabs API · 发送文字并付费生成音频"),
                ("elevenlabs-cli", "ElevenLabs CLI · 发送文字并付费生成音频")] {
                let request = json!({"ids":[id],"audioProvider":service,"audioOptions":options,"revision":project["revision"]});
                item = item.child(self.action(format!("{service}-{id}"), title, window, cx,
                    move |this, cx| this.send("generate.confirm", request.clone(), cx)));
            }
        }
        if let Some(controls) = list.attachments.remove(label(&id)) {
            item = item.child(controls);
        }
        if let Some(key) = job["nodeId"].as_str().filter(|id| studio::find(&project["nodes"], id).is_some()) {
            let key = key.to_owned();
            item = item.child(style::actions().child(self.action(format!("creation-view-node-{id}"), "定位到节点", window, cx,
                move |this, cx| this.locate_node(&key, cx))));
        } else if input["kind"] != "image" && input["provider"] != "dreamina"
            && matches!(job["status"].as_str(), Some("draft" | "done" | "failed")) {
            item = item.child(self.redraft_row(job, track, target.is_some_and(|(t,_)| t["locked"] == true), window, cx));
        }
        if input["kind"] == "image" && self.page == CreationPage::Images && self.form["taskCenter"] != true {
            let mut actions = self.reuse_image(job, "job", window, cx);
            if !focused {
                let job_id = label(&job["id"]).to_owned();
                actions = actions.child(self.action(format!("image-focus-{job_id}"), "查看此任务", window, cx,
                    move |this, _| {
                        this.selected = job_id.clone();
                        this.scroll.set_offset(Default::default());
                    }));
            }
            item = item.child(actions);
        }
        item
    }

    fn job_actions(&self, step: &str, jobs: &[&Value], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let title = match step {
            providers::JIMENG | providers::KLING => "确认提交并消耗积分",
            "comfyui" | "comfyui-cli" => "运行 ComfyUI 工作流",
            id if providers::visual(id).is_some() => "确认上传并付费生成", "retrieve" => "确认取回原件", _ => "核对原任务",
        };
        let ids: Vec<_> = jobs.iter().map(|j| &j["id"]).collect();
        let prefix = if jobs.len() > 1 { format!("合并 {} 项 · ", jobs.len()) } else { String::new() };
        let project = &self.data["project"];
        let args = json!({"ids":ids,"projectId":project["id"],"revision":project["revision"]});
        let mut actions = style::actions();
        let op = if step == "query" { "generate.status" } else { "generate.confirm" };
        for (operation, text) in [(op, title), ("generate.cancel", "取消本地草案")] {
            if matches!(step, "query" | "retrieve") && operation == "generate.cancel" { continue; }
            if step == "local" && operation != "generate.cancel" { continue; }
            let request = args.clone();
            actions = actions.child(self.action(format!("{step}-{operation}-{args}"), &format!("{prefix}{text}"),
                window, cx, move |this, cx| this.send(operation, request.clone(), cx)));
        }
        actions
    }
}
