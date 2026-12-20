//! An editor anchored to the selected card. Connections follow node IDs.
use super::*;
use gpui::AnyElement;
use style::PickerChoice;

const ASSET: &str = "node-asset";
const SOURCE: &str = "node-source";
const SERVICE: &str = "node-service";
const MODEL: &str = "node-model";
type Choice = PickerChoice<(String, String)>;

fn choice(key: &str, title: impl Into<String>, detail: impl Into<String>) -> Choice {
    Choice { label: title.into(), value: (key.to_owned(), detail.into()) }
}

impl CreationPanel {
    fn node_picker(&self, layer: Option<&studio::Surface>, name: &'static str, title: &str, choices: Vec<Choice>, window: &mut Window, cx: &mut Context<Self>,
        select: impl Fn(&mut Self, String, &mut Context<Self>) + 'static) -> AnyElement {
        let focus = window.use_keyed_state(format!("{name}-focus"), cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone();
        let key = self.selected.clone();
        let search = match name {
            SERVICE => None,
            MODEL => Some(crate::i18n::tr("搜索名称、ID、家族或规格")),
            _ => Some(crate::i18n::tr("搜索名称或编号")),
        };
        self.picker.render_on(layer, style::PickerView {
            id: name, kind: name, title: title.to_owned(), choices: choices.into(), enabled: self.ready(), focus: &focus,
            palette: self.palette, group: |(_, details)| (!details.is_empty()).then_some(details),
        }, search, None, move |this: &mut Self| {
            (this.page == CreationPage::Nodes && this.ready() && this.selected == key).then_some(&mut this.picker)
        }, |_| {}, move |this, (value, _), cx| {
            this.picker.retire();
            select(this, value, cx);
            cx.notify();
        }, window, cx)
    }

    fn node_output(&self, node: &Value, layer: Option<&studio::Surface>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let assets = &self.data["project"]["assets"];
        let mut choices = Vec::new();
        if self.picker.is_open(ASSET) {
            choices.push(choice("", crate::i18n::tr("自动 · 最新创作结果"), crate::i18n::tr("随节点任务更新")));
            for (i, asset) in self.page_assets().rev().filter(|(_, a)| kind(a) == kind(node)) {
                let info = if let Some(duration) = asset["duration"].as_f64() { crate::tr_format!("{duration:.2} 秒", "{duration:.2} s") }
                    else if asset["width"].is_number() { format!("{}×{}", asset["width"], asset["height"]) } else { String::new() };
                choices.push(choice(id(asset), format!("#{} · {}", i + 1, label(&asset["name"])), format!("{info}  {}", label(&asset["folder"]))));
            }
        }
        let output = label(&self.data["nodeOutputs"][id(node)]);
        let pinned = node["assetId"].is_string();
        let name = if pinned { crate::i18n::tr("固定") } else { crate::i18n::tr("自动") };
        let title = find(assets, output).map(|a| crate::tr_format!("输出 · {name} · {}", "Output · {name} · {}", label(&a["name"])))
            .unwrap_or_else(|| crate::i18n::tr("输出 · 选素材").into());
        let picker = self.node_picker(layer, ASSET, &title, choices, window, cx, |this, asset, cx| {
            this.node_edit(Some(json!({"op":"set", "id":this.selected, "assetId":asset})), cx);
        });
        let Some(asset) = find(assets, output) else { return picker };
        self.asset_source(div().id("node-output-drag").child(picker), asset, cx).into_any_element()
    }

    fn node_connections(&self, node: &Value, layer: Option<&studio::Surface>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let nodes = self.node_list();
        let inputs = rows(&node["inputs"]);
        let mut body = div().flex_none().min_w_0().flex().flex_col().gap_1();
        let mut choices = Vec::new();
        if self.picker.is_open(SOURCE) {
            for (i, n) in nodes.clone().enumerate() {
                if n == node || inputs.contains(&n["id"]) || kind(node) == "image" && kind(n) != "image"
                    || kind(node) == "audio" && kind(n) == "image" { continue; }
                let asset = find(&self.data["project"]["assets"], label(&self.data["nodeOutputs"][id(n)]));
                let details = asset.map_or_else(|| label(&n["prompt"]), |a| label(&a["name"]));
                choices.push(choice(id(n), title(n, i), details.lines().next().unwrap_or(crate::i18n::tr("尚无输出"))));
            }
        }
        let add = self.node_picker(layer, SOURCE, &crate::tr_format!("连接节点 · {}", "Connect node · {}", inputs.len()), choices, window, cx, |this, from, cx| {
            this.node_edit(Some(json!({"op":"connect", "id":this.selected, "from":from})), cx);
        });
        let mut row = style::actions().gap_1().child(add)
            .child(div().flex_1().min_w(px(128.)).child(self.node_output(node, layer, window, cx)));
        if node["assetId"].is_string() && (kind(node) != "audio" || inputs.is_empty()) {
            row = row.child(self.action_on(layer, "node-unpin", crate::i18n::tr("切回创作"), window, cx, |this, cx| {
                this.node_edit(Some(json!({"op":"set", "id":this.selected, "assetId":""})), cx);
            }));
        }
        row = row.child(self.action_on(layer, "node-remove", crate::i18n::tr("删除节点"), window, cx, Self::remove_node).px_2().text_size(type_px(14.)));
        body = body.child(row);
        for (i, source) in inputs.iter().enumerate() {
            let Some((index, n)) = nodes.clone().enumerate().find(|(_, n)| n["id"] == *source) else { continue };
            let from = id(n).to_owned();
            let asset = find(&self.data["project"]["assets"], label(&self.data["nodeOutputs"][&from]));
            let name = asset.map_or(crate::i18n::tr("尚无输出"), |a| label(&a["name"]));
            let tag = format!("{}. {} · {name}", i + 1, title(n, index));
            let unlink = self.action_on(layer, format!("node-unlink-{from}"), crate::i18n::tr("断开"), window, cx, move |this, cx| {
                this.node_edit(Some(json!({"op":"disconnect", "id":this.selected, "from":from})), cx);
            }).h(px(27.)).flex_none().px_2().text_size(type_px(14.));
            let caption = studio::caption(&tag, p).flex_1().truncate();
            let caption = if let Some(a) = asset {
                self.linked(self.asset_source(caption.id(("node-ref", i)).underline(), a, cx), crate::creation::links::asset_link(a), cx).into_any_element()
            } else { caption.into_any_element() };
            body = body.child(div().flex().items_center().gap_1().child(caption).child(unlink));
        }
        body
    }

    fn node_model(&self, node: &Value, layer: Option<&studio::Surface>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = &node["settings"];
        let p = self.palette;
        let video = kind(node) == "video";
        let media = if video { "video" } else { "image" };
        let cache = providers::model_cache(media);
        let services = providers::services(media);
        let provider = services.iter().find(|(key, _)| state["provider"] == *key).map(|s| s.0);
        let choices = services.iter().map(|&(key, name)| choice(key, crate::i18n::tr(name), "")).collect();
        let service = self.node_picker(layer, SERVICE, provider.map_or(crate::i18n::tr("选择平台"), providers::title), choices, window, cx, move |this, key, cx| {
            if provider != Some(key.as_str()) { this.node_settings(cx, |s| *s = json!({"provider":key})); }
        });
        let Some(provider) = provider else { return style::actions().child(service); };
        let target = self.selected.clone();
        let generate = style::action_on(layer, "node-generate", crate::i18n::tr("生成"), self.ready(), self.wire.scope().epoch, p, window, cx);
        let generate = studio::accent(generate, p, window, cx).h(px(32.)).px_3().flex_none().text_size(type_px(16.))
            .accessibility_label(crate::i18n::tr("生成当前节点，可能立即扣费"))
            .on_click(cx.listener(move |this, event, window, cx| {
                if crate::controls::primary_activation(event) && this.ready() && this.selected == target && !this.settings_composing(window, cx) {
                    this.picker.retire();
                    this.board.pending_generation = Some(target.clone());
                    this.flush_properties(cx);
                    cx.stop_propagation();
                }
            }));
        let header = style::actions().gap_1().child(service);
        let mut body = div().flex().flex_col().flex_none().min_w_0().gap_1();
        let catalog = &self.data[cache][provider];
        if catalog.is_null() && self.ready() && !self.hover.models.busy() {
            let target = self.selected.clone();
            cx.defer_in(window, move |this, _, cx| {
                if this.page == CreationPage::Nodes && this.ready() && !this.jobs_visible() && this.selected == target
                    && this.data[cache][provider].is_null() && !this.hover.models.busy()
                    && find(&this.data["project"]["nodes"], &target).is_some_and(|n| n["settings"]["provider"] == provider && !n["assetId"].is_string()) {
                    this.request_models(provider, media, cx);
                }
            });
        }
        let refresh = self.action_on(layer, "node-model-refresh", "↻", window, cx, move |this, cx| {
            this.picker.retire();
            this.data[cache][provider] = Value::Null;
            this.request_models(provider, media, cx);
        }).h(px(28.)).w(px(28.)).px_0().accessibility_label(crate::i18n::tr("刷新模型"));
        let mut choices = Vec::new();
        if self.picker.is_open(MODEL) {
            for (i, spec) in rows(&catalog["models"]).iter().enumerate() {
                if providers::output_kind(spec) != media { continue; }
                choices.push(choice(&i.to_string(), video::model_title(spec),
                    format!("{}  {}", label(&spec["family"]), video::model_details(spec))));
            }
        }
        let spec = self.selected_spec(state, media, window, cx);
        if let Some(error) = catalog["details"][label(&state["model"])].as_str() { body = body.child(studio::caption(error, p)); }
        let title = spec["name"].as_str().or(state["model"].as_str()).unwrap_or(crate::i18n::tr("选择模型"));
        let picker = self.node_picker(layer, MODEL, title, choices, window, cx, move |this, key, cx| {
            let Ok(i) = key.parse::<usize>() else { return };
            let spec = this.data[cache][provider]["models"][i].clone();
            if spec.is_object() {
                this.node_settings(cx, |s| {
                    if s["model"] != spec["model"] { *s = json!({"provider":provider,"model":spec["model"],"modelSpec":spec}); }
                });
            }
        });
        body = body.child(header.child(div().min_w(px(100.)).flex_1().child(picker)).child(refresh)
            .child(generate));
        if let Some(error) = catalog["error"].as_str() { body = body.child(studio::caption(error, p)); }
        if !spec.is_object() { return body; }
        let mut options = state.clone();
        options["director"] = json!({"assetIds":rows(&node["inputs"]).iter().map(|s| &self.data["nodeOutputs"][label(s)]).collect::<Vec<_>>()});
        let seconds = state["duration"].as_u64().map(|v| v.to_string()).unwrap_or_default();
        body.child(self.model_options(spec, &options, &seconds, layer, window, cx))
    }

    fn audio_controls(&self, node: &Value, layer: Option<&studio::Surface>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let count = rows(&node["inputs"]).len();
        let mut actions = style::actions();
        if count > 0 {
            let single = if count == 1 { crate::i18n::tr("提取音频") } else { crate::i18n::tr("混音") };
            for (join, title) in [(false, single), (true, crate::i18n::tr("按顺序拼接"))] {
                if count == 1 && join { continue; }
                actions = actions.child(self.action_on(layer, format!("node-render-{join}"), title, window, cx, move |this, cx| {
                    this.send("nodes.audio", json!({"nodeId":this.selected,"join":join}), cx);
                }));
            }
            return actions.child(studio::caption(crate::i18n::tr("本机合成 WAV，视频取第一路声音。"), self.palette));
        }
        for (mode, title) in [("music", crate::i18n::tr("配乐")), ("tts", crate::i18n::tr("配音")), ("sfx", crate::i18n::tr("音效"))] {
            let button = self.action_on(layer, format!("node-{mode}"), title, window, cx, move |this, cx| {
                this.node_settings(cx, |s| s["mode"] = json!(mode));
            });
            actions = actions.child(studio::active(button, node["settings"]["mode"] == mode, self.palette, window, cx));
        }
        actions.child(self.action_on(layer, "node-arrange", crate::i18n::tr("创建本地编排"), window, cx, |this, cx| {
            this.board.pending_generation = Some(this.selected.clone());
            this.flush_properties(cx);
        })).child(studio::caption(crate::i18n::tr("在生成任务中关联录好的音频，或连接有声素材直接合成。"), self.palette))
    }

    pub(super) fn node_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        let p = self.palette;
        let selected = self.node_list().enumerate().find(|(_, n)| id(n) == self.selected && label(&n["folderId"]) == self.board.folder);
        let offset = motion::switch("node-editor", selected.map_or(0, |(i, _)| i + 1), motion::timing(165, p, window, cx), window, cx);
        let (index, node) = selected?;
        let card = self.board.editor_anchor(node)?;
        let area = self.board.rect.get().size;
        let edge = px(10.);
        let width = (area.width - edge * 2.).clamp(px(1.), px(800.));
        let left = (card.center().x - width * 0.5).clamp(edge, (area.width - edge - width).max(edge));
        let above = card.top() - edge * 2.;
        let below = area.height - card.bottom() - edge * 2.;
        let minimum = editor_height(area.height);
        let flip = below < minimum && above > below;
        let room = if flip { above } else { below };
        let limit = room.clamp(minimum, px(520.));
        let inset = area.height - edge - room.max(limit) + px(6. * offset.abs());

        // The open picker owns the foreground glass.
        let nested = !self.enabled || self.mention.is_some() || [ASSET, SOURCE, SERVICE, MODEL].into_iter().any(|id| self.picker.is_open(id));
        let (pane, option) = if nested { studio::floating_shell("node-editor", p, None) }
            else { studio::floating("node-editor", p, window, cx) };
        let layer = option.as_ref();
        let pane = pane.absolute().left(left).w(width).max_h(limit).p(px(10.)).gap_1()
            .when_else(flip, |d| d.bottom(inset), |d| d.top(inset))
            .opacity(1. - 0.4 * offset.abs()).role(gpui::Role::Group).aria_label(title(node, index))
            .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, window, cx| {
                if !nested && e.keystroke.key == "escape" && !e.prefer_character_input && !this.settings_composing(window, cx) {
                    this.select_node("");
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        let audio = kind(node) == "audio";
        let pinned = node["assetId"].is_string();
        let mut form = video::pane_scroll("node-properties", window, cx, Some(&self.board.editor_scroll)).flex_initial().gap_1();
        if !pinned && (!audio || rows(&node["inputs"]).is_empty()) {
            let key = format!("node:{}", id(node));
            let text = self.board.drafts.get(id(node)).map_or_else(|| label(&node["prompt"]), String::as_str).to_owned();
            form = form.child(self.body_input(&key, &text, window, cx));
        }
        let node = self.node_list().nth(index)?;
        let settings = &node["settings"];
        let catalog = &self.data[providers::model_cache(kind(node))][label(&settings["provider"])];
        let detail = &catalog["details"][label(&settings["model"])];
        let spec = if detail.is_object() { detail } else {
            rows(&catalog["models"]).iter().find(|s| s["model"] == settings["model"]).unwrap_or(&settings["modelSpec"])
        };
        let negative = !pinned && !audio && rows(&spec["textOptions"]).iter().any(|f| f == "negative_prompt");
        if !pinned && !audio && (spec["seedRange"].is_array()
            || (settings["provider"] == providers::JIMENG && kind(node) == "video")) {
            let key = format!("node-seed:{}:{}:{}", id(node), label(&settings["provider"]), label(&settings["model"]));
            let seed = settings["seed"].as_i64().map(|v| v.to_string()).unwrap_or_default();
            let input = self.line_input(&key, &seed, window, cx);
            let save = self.action_on(layer, "node-apply-seed", crate::i18n::tr("应用随机种子"), window, cx, move |this, cx| {
                let value = this.value(&key, cx);
                let seed = if value.trim().is_empty() { Value::Null }
                    else if let Ok(n) = value.trim().parse::<i64>() { json!(n) }
                    else { this.error = Some(crate::i18n::tr("随机种子请填整数").to_owned()); cx.notify(); return; };
                this.node_settings(cx, |s| s["seed"] = seed);
            });
            form = form.child(div().flex().items_center().gap_1().child(div().flex_1().min_w_0().child(input)).child(save));
        }
        if negative {
            let node = self.node_list().nth(index)?;
            let settings = &node["settings"];
            let key = format!("node-negative:{}:{}", id(node), label(&settings["model"]));
            let text = label(&settings["options"]["negative_prompt"]).to_owned();
            let input = self.field(&key, providers::option_name("negative_prompt"), &text, window, cx);
            let save = self.action_on(layer, "node-apply-negative", crate::i18n::tr("应用"), window, cx, move |this, cx| {
                let value = this.value(&key, cx);
                this.node_settings(cx, |s| {
                    if value.trim().is_empty() {
                        if let Some(options) = s["options"].as_object_mut() { options.remove("negative_prompt"); }
                    } else { s["options"]["negative_prompt"] = json!(value); }
                });
            });
            form = form.child(div().flex().items_end().gap_1().child(div().flex_1().min_w_0().child(input)).child(save));
        }
        let node = self.node_list().nth(index)?;
        if audio && (!pinned || !rows(&node["inputs"]).is_empty()) {
            form = form.child(self.audio_controls(node, layer, window, cx).flex_none());
        } else if !audio && !pinned {
            form = form.child(self.node_model(node, layer, window, cx));
        }
        let connections = self.node_connections(node, layer, window, cx);
        let title = crate::tr_format!("连接与输出 · {} 路输入", "Connections and output · {} inputs", rows(&node["inputs"]).len());
        form = form.child(self.section_on(layer, "node-links", &title, pinned, connections, window, cx));
        let mut results = style::actions().flex_none().child(self.project_button("node-history-open", crate::i18n::tr("节点历史"), &option,
            window, cx, Self::open_node_history).h(px(32.)).px_3().text_size(type_px(16.)));
        if let Some(job) = rows(&self.data["project"]["jobs"]).iter().rev().find(|j| j["nodeId"] == node["id"]) {
            let status = match label(&job["status"]) {
                "done" => crate::i18n::tr("已入库"), "failed" => crate::i18n::tr("生成失败"), "submitted" => crate::i18n::tr("已提交"), "unknown" => crate::i18n::tr("待核对"),
                "draft" => crate::i18n::tr("待关联本机音频"), _ => crate::i18n::tr("查看任务"),
            };
            let job_id = job["id"].clone();
            results = results.child(self.action_on(layer, "node-result", &crate::tr_format!("最近任务 · {status}  ›", "Latest task · {status}  ›"), window, cx, move |this, _| {
                this.show_jobs(true);
                this.form["nodeJob"] = job_id.clone();
            }).flex_none());
        }
        Some(pane.child(form.child(results)))
    }
}
