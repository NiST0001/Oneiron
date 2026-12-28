//! Keep request collection next to the visible fields. Each service owns its image settings.
use super::*;

fn parameter(title: &'static str, control: impl IntoElement) -> Div {
    style::actions().child(div().w(px(68.)).flex_none().child(title))
        .child(div().min_w_0().w(px(224.)).flex_grow(1.).flex().flex_col().child(control))
}

impl CreationPanel {
    pub(super) fn image_input(&self, cx: &App) -> Value {
        let form = &self.form["image"];
        let provider = &self.form["provider"];
        let mut input = json!({"kind":"image", "provider":provider, "prompt":self.value("image.prompt", cx),
            "assetIds":rows(&form["assetIds"]), "entities":rows(&form["entities"])});
        let service = label(provider);
        let state = &form[service];
        for key in ["model", "ratio", "resolution", "effort", "quality", "size"] {
            let value = label(&state[key]).trim();
            if !value.is_empty() { input[key] = json!(value); }
        }
        if state["options"].is_object() { input["options"] = state["options"].clone(); }
        for field in rows(&state["spec"]["textOptions"]).iter().filter_map(Value::as_str) {
            let key = format!("image.{service}.{field}");
            if self.fields.contains_key(&key) {
                let value = self.value(&key, cx);
                if value.trim().is_empty() {
                    if let Some(map) = input["options"].as_object_mut() { map.remove(field); }
                } else { input["options"][field] = json!(value); }
            }
        }
        if state["spec"]["seedRange"].is_array() || service == providers::EVO {
            let key = &format!("image.{service}.seed");
            if self.fields.contains_key(key) {
                let seed = self.value(key, cx);
                let seed = seed.trim();
                if !seed.is_empty() { input["seed"] = seed.parse::<i64>().map_or_else(|_| json!(seed), |v| json!(v)); }
            } else if state["seed"].is_number() { input["seed"] = state["seed"].clone(); }
        }
        if state["spec"].is_object() && !matches!(service, providers::EVO | "evolink-cli") {
            input["modelSpec"] = state["spec"].clone();
        }
        input
    }

    fn choose_image_model(&mut self, provider: &str, spec: &Value) {
        let state = &mut self.form["image"][provider];
        if state["model"] == spec["model"] { return; }
        let prefix = format!("image.{provider}.");
        self.fields.retain(|key, _| !key.starts_with(&prefix));
        *state = json!({"model":spec["model"], "spec":spec});
        self.form["catalogRead"]["model"] = Value::Null;
        self.form["catalogRead"]["error"] = Value::Null;
    }

    pub(super) fn image_parameters(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let provider = providers::visual(label(&self.form["provider"])).unwrap_or(providers::JIMENG);
        let service = self.service_picker("image", provider, window, cx, |this, key, _| this.form["provider"] = json!(key));
        let mut params = div().min_w_0().flex().flex_col().gap_3().child(studio::heading(crate::i18n::tr("平台与模型")))
            .child(parameter(crate::i18n::tr("平台"), service));
        if !matches!(provider, providers::EVO | "evolink-cli") && !self.form["image"][provider]["model"].is_string()
            && let Some(first) = self.catalog(provider).and_then(|mut models| models.next()).cloned() {
            self.choose_image_model(provider, &first);
        }
        // Reopening a job restores the request, without persisting the entire catalog.
        let state = &self.form["image"][provider];
        if state["model"].is_string() && state["spec"].is_null() {
            let spec = self.catalog(provider).into_iter().flatten().find(|s| s["model"] == state["model"]).cloned();
            if let Some(spec) = spec { self.form["image"][provider]["spec"] = spec; }
        }
        let state = &mut self.form["image"][provider];
        if provider == providers::JIMENG && let Some(defaults) = state["spec"]["defaults"].as_object().cloned() {
            for (key, value) in defaults {
                if state[&key].is_null() { state[&key] = value; }
            }
        }
        let options = self.form["image"][provider].clone();
        let current = label(&options["model"]);
        if let Some(error) = self.data["imageModels"][provider]["error"].as_str()
            .or_else(|| self.form["catalogRead"]["error"].as_str()) {
            params = params.child(studio::caption(error, p));
        }
        let mut catalog = div().flex().flex_col().gap_2();
        if matches!(provider, providers::EVO | "evolink-cli") { catalog = catalog.children(self.family_bar(provider, window, cx)); }
        if let Some(models) = self.family_catalog(provider) {
            let mut choices = style::actions();
            let mut any = false;
            for spec in models {
                any = true;
                let model = label(&spec["model"]);
                let name = spec["name"].as_str().unwrap_or(model);
                let choice = spec.clone();
                let button = self.action(format!("image-model-{provider}-{model}"), name, window, cx,
                    move |this, _| this.choose_image_model(provider, &choice));
                choices = choices.child(studio::active(button, current == model, p, window, cx));
            }
            catalog = if any { catalog.child(choices) } else { catalog.child(studio::caption(crate::i18n::tr("当前目录暂无图像模型。"), p)) };
        }
        let key = match provider { providers::EVO => "image-evo-models", providers::KLING => "image-kling-models", providers::JIMENG => "image-jimeng-models", _ => provider };
        params = params.child(self.section(key, crate::i18n::tr("选择模型"), current.is_empty(), catalog, window, cx));
        if !current.is_empty() { params = params.child(studio::caption(&crate::tr_format!("已选 {current}", "Selected {current}"), p)); }
        let spec = &options["spec"];
        if spec.is_object() {
            params = params.child(self.model_options(spec, &options, "", None, window, cx));
            if let Some(max) = spec["references"]["max"].as_u64() {
                let min = spec["references"]["min"].as_u64().unwrap_or(0);
                let notice = if max == 0 { crate::i18n::tr("仅文生图").to_owned() } else { crate::tr_format!("参考图 {min}–{max} 张", "{min}–{max} reference images") };
                params = params.child(studio::caption(&notice, p));
            }
            let count = confirmation::image_count(&options);
            if count > 1 {
                let note = if spec["family"] == "Midjourney" {
                    crate::tr_format!("预计 {count} 张，取回时一起入库", "Estimated {count} images, imported together")
                } else {
                    crate::tr_format!("请求 {count} 张，可能按张计费。实际张数以返回结果为准。", "Requesting {count} images. Per-image charges may apply. Returned quantity may vary.")
                };
                params = params.child(studio::caption(&note, p));
            }
        }
        for field in rows(&spec["textOptions"]).iter().filter_map(Value::as_str) {
            params = params.child(self.field(&format!("image.{provider}.{field}"), providers::option_name(field),
                label(&options["options"][field]), window, cx));
        }
        if spec["seedRange"].is_array() {
            let seed = options["seed"].as_i64().map(|v| v.to_string()).unwrap_or_default();
            let input = self.line_input(&format!("image.{provider}.seed"), &seed, window, cx);
            params = params.child(self.section("image-seed", crate::i18n::tr("随机种子"), !seed.is_empty(), input, window, cx));
        }
        self.sync_image_models(window, cx);
        params
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn entering_the_editor_refreshes_the_current_service_once_and_keeps_model_options_separate() {
    use providers::{EVO, JIMENG};
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let mut view = None;
        let win = cx.open_window_sync(Default::default(), |window, cx| {
            let panel = cx.new(|cx| {
                let mut p = CreationPanel::new(Default::default());
                p.bind(BusinessScope { target: None, epoch: 1, selection: 1, active: true }, cx);
                p.enabled = true;
                p.settings = json!({"installed":true,"enabled":true});
                p.data["project"] = json!({"id":"p","revision":7,"name":"海"});
                p
            });
            view = Some(panel.clone());
            cx.new(|cx| gpui_base::Root::new(panel, window, cx))
        }).unwrap();
        let panel = view.unwrap();
        let requests = Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = requests.clone();
        let _sub = cx.subscribe(&panel, move |_, r: &BusinessRequest, _| sink.borrow_mut().push(r.clone()));
        panel.update(cx, |p, cx| {
            p.mount_page(CreationPage::Images, false, cx);
            p.form["provider"] = json!(EVO);
        });
        let draw = |cx: &mut App| gpui::AnyWindowHandle::from(win).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        let take = |provider: &str, model: Option<&str>| {
            let req = requests.borrow_mut().pop().unwrap_or_else(|| panic!("missing {provider} {model:?}"));
            assert!(requests.borrow().is_empty());
            assert_eq!(req.params["operation"], "providers.models");
            let mut args = json!({"provider":provider,"kind":"image","projectId":"p","revision":7});
            if let Some(id) = model { args["model"] = json!(id); }
            assert_eq!(req.params["args"], args);
            req
        };
        let reply = |req: BusinessRequest, payload: Value, cx: &mut App| {
            panel.update(cx, |p, cx| p.receive(&Response { connection_epoch:1, id:req.ticket,
                ticket:req.ticket, method:req.method, result:Ok(json!({"payload":payload})) }, cx));
            draw(cx);
        };
        draw(cx);
        draw(cx);
        let first = take(EVO, None);
        assert!(panel.read(cx).ready());
        panel.update(cx, |p, _| p.form["provider"] = json!(JIMENG));
        draw(cx);
        assert!(requests.borrow().is_empty());
        reply(first, json!({"modelCatalog":{"kind":"image","provider":EVO,"models":[]}}), cx);
        let list = take(JIMENG, None);
        let catalog = json!({"modelCatalog":{"kind":"image","provider":JIMENG,"models":[
            {"mode":"image","model":"a"},{"mode":"image","model":"b"},{"mode":"video","model":"film"}]}});
        reply(list, catalog.clone(), cx);
        draw(cx);
        assert_eq!(panel.read(cx).image_input(cx)["model"], "a");
        assert!(panel.read(cx).fields.keys().all(|k| !k.starts_with("image.jimeng-novel.")));
        assert_eq!(panel.read(cx).catalog(JIMENG).unwrap().count(), 2);
        panel.update(cx, |p, _| p.choose_image_model(JIMENG, &catalog["modelCatalog"]["models"][1]));
        draw(cx);
        let spec = |id: &str| json!({"modelCatalog":{"kind":"image","provider":JIMENG,
            "models":[{"model":id,"provider":JIMENG,"mode":"image","ratios":["1:1"],"defaults":{"ratio":"1:1","resolution":"2K"},"resolutions":["1K","2K"]}]}});
        reply(take(JIMENG, Some("a")), spec("a"), cx);
        assert_eq!(panel.read(cx).image_input(cx)["model"], "b");
        reply(take(JIMENG, Some("b")), spec("b"), cx);
        assert_eq!(panel.read(cx).image_input(cx)["resolution"], "2K");
        panel.update(cx, |p, _| p.form["image"][JIMENG]["resolution"] = json!("1K"));
        draw(cx);
        assert_eq!(panel.read(cx).image_input(cx)["resolution"], "1K");
        let input = panel.read(cx).image_input(cx);
        assert_eq!(input["modelSpec"]["ratios"], json!(["1:1"]));
        assert_eq!(input["ratio"], "1:1");
        assert_eq!(panel.read(cx).catalog(JIMENG).unwrap().count(), 2);
        panel.update(cx, |p, cx| {
            p.mount_page(CreationPage::Assets, false, cx);
            p.mount_page(CreationPage::Images, false, cx);
        });
        draw(cx);
        reply(take(JIMENG, None), json!({"error":"账号未登录"}), cx);
        draw(cx);
        assert_eq!(panel.read(cx).data["imageModels"][JIMENG]["error"], "账号未登录");
        assert!(requests.borrow().is_empty());
        panel.update(cx, |p, cx| p.mount_page(CreationPage::Images, false, cx));
        draw(cx);
        reply(take(JIMENG, None), catalog, cx);
        reply(take(JIMENG, Some("b")), spec("b"), cx);
        assert_eq!(panel.read(cx).image_input(cx), input);
        assert!(requests.borrow().is_empty());
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}
