//! Shared selectors for the image editor and generation clips. Only the CLI catalog goes online.
use super::*;

mod options;
pub(super) use options::{accepts_video, option_caption, option_name, reset_video_model};

pub(super) const JIMENG: &str = "jimeng-novel";
pub(super) const KLING: &str = "kling";
pub(super) const EVO: &str = "evolink";
pub(super) const VISUAL: &[(&str, &str)] = &[
    (JIMENG, "即梦 CLI"), (KLING, "可灵 CLI"), (EVO, "EvoLink"), ("comfyui", "ComfyUI"),
    ("vidu", "Vidu CLI"), ("fal", "fal"), ("replicate", "Replicate"), ("runway", "Runway"),
    ("minimax", "海螺"), ("wan", "通义万相"), ("pixverse", "PixVerse"),
    ("minimax-cli", "海螺 CLI"), ("wan-cli", "万相 · 百炼 CLI"), ("pixverse-cli", "PixVerse CLI"),
    ("fal-cli", "fal CLI"), ("replicate-cli", "Replicate CLI"), ("evolink-cli", "EvoLink CLI"), ("comfyui-cli", "ComfyUI CLI"),
];

pub(super) fn services(kind: &str) -> Vec<(&'static str, &'static str)> {
    VISUAL.iter().copied().filter(|(id, _)| match *id {
        "fal" | "replicate" | "fal-cli" | "replicate-cli" => kind == "image",
        "runway" | "minimax" | "wan" | "pixverse" => kind == "video",
        _ => true,
    }).collect()
}

pub(super) fn title(key: &str) -> &str {
    match key {
        "elevenlabs" => "ElevenLabs", "elevenlabs-cli" => "ElevenLabs CLI", "local" => crate::i18n::tr("本地编排"), "dreamina" => crate::i18n::tr("旧版即梦画布"),
        _ => VISUAL.iter().find(|(id, _)| *id == key).map_or(key, |(_, title)| crate::i18n::tr(title)),
    }
}

pub(super) fn clip(t: &Value) -> &'static str {
    if t["kind"] == "aiAudio" { "local" } else { visual(label(&t["provider"])).unwrap_or(JIMENG) }
}

pub(super) fn has_details(provider: &str) -> bool {
    matches!(provider, JIMENG | "fal-cli" | "replicate-cli" | "evolink-cli")
}

pub(super) fn visual(key: &str) -> Option<&'static str> {
    VISUAL.iter().find(|(id, _)| *id == key).map(|s| s.0)
}

// The reference type can differ from the output: i2v belongs in the video editor.
pub(super) fn output_kind(spec: &Value) -> &str {
    match label(&spec["mode"]) {
        "t2i" | "i2i" => "image",
        "t2v" | "i2v" | "m2v" => "video",
        mode => mode,
    }
}

pub(super) fn model_cache(kind: &str) -> &'static str {
    if kind == "video" { "videoModels" } else { "imageModels" }
}

impl CreationPanel {
    fn model_kind(&self) -> Option<&'static str> {
        match self.page {
            CreationPage::Images => Some("image"),
            CreationPage::Video => Some("video"),
            _ => None,
        }
    }

    pub(super) fn catalog(&self, provider: &str) -> Option<impl Iterator<Item = &Value>> {
        let kind = self.model_kind()?;
        let catalog = &self.data[model_cache(kind)][provider];
        (catalog["provider"] == provider && catalog["kind"] == kind).then(||
            rows(&catalog["models"]).iter().filter(move |spec| output_kind(spec) == kind))
    }

    fn family(&self, kind: &str, provider: &str) -> &str {
        let current = label(&self.form["modelFamily"][kind]);
        let Some(mut models) = self.catalog(provider) else { return "" };
        if !current.is_empty() && models.any(|s| s["family"] == current) { return current; }
        let selected = &self.form["image"][provider]["model"];
        if selected.is_string() && let Some(spec) = self.catalog(provider).and_then(|mut it| it.find(|s| s["model"] == *selected)) {
            return label(&spec["family"]);
        }
        self.catalog(provider).and_then(|mut it| it.next()).map_or("", |s| label(&s["family"]))
    }

    pub(super) fn family_catalog(&self, provider: &str) -> Option<impl Iterator<Item = &Value>> {
        let family = self.family(self.model_kind()?, provider);
        Some(self.catalog(provider)?.filter(move |s| !matches!(provider, EVO | "evolink-cli") || s["family"] == family))
    }

    // Recompute demand after an in-flight read for the latest selection.
    fn image_query(&self) -> Option<(&'static str, Option<String>)> {
        if self.page != CreationPage::Images || !self.ready() || self.jobs_visible() || self.hover.models.busy() { return None; }
        let provider = visual(label(&self.form["provider"]))?;
        let read = &self.form["catalogRead"];
        if read["provider"] != provider { return Some((provider, None)); }
        let model = self.form["image"][provider]["model"].as_str()?;
        if !has_details(provider) || read["model"] == model { return None; }
        let spec = self.catalog(provider)?.find(|s| s["model"] == model);
        if spec.is_some_and(|s| ["ratios", "resolutions", "efforts"].iter().all(|key| s[*key].is_array())) { return None; }
        Some((provider, Some(model.to_owned())))
    }

    pub(super) fn sync_image_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form["catalogRead"].is_object() && self.form["catalogRead"]["provider"] != self.form["provider"] {
            self.form["catalogRead"] = Value::Null;
        }
        if self.image_query().is_some() {
            cx.defer_in(window, |this, _, cx| {
                if let Some((provider, model)) = this.image_query() {
                    this.request_catalog(provider, "image", model, cx);
                }
            });
        }
    }

    pub(super) fn service_picker(&self, kind: &str, current: &'static str, window: &mut Window, cx: &mut Context<Self>,
        choose: impl Fn(&mut Self, String, &mut Context<Self>) + 'static) -> gpui::AnyElement {
        let name = |key: &str| {
            let title = title(key);
            if title.ends_with("CLI") { title.to_owned() } else { format!("{title} API") }
        };
        let choices = services(kind).into_iter().map(|(key, _)| style::PickerChoice {
            value: key.to_owned(), label: format!("{}{}", if key == current { "✓  " } else { "" }, name(key)),
        }).collect();
        self.studio_picker("creation-service", &name(current), choices, window, cx, move |this, key, cx| {
            if key != current { choose(this, key, cx); }
        })
    }

    pub(super) fn family_bar(&self, provider: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let kind = self.model_kind()?;
        let mut families = Vec::new();
        for name in self.catalog(provider)?.filter_map(|s| s["family"].as_str()) {
            if !families.contains(&name) { families.push(name); }
        }
        if families.len() < 2 { return None; }
        let choices = families.into_iter().map(|name| style::PickerChoice {
            value: name.to_owned(), label: name.to_owned(),
        }).collect();
        let picker = self.studio_picker("creation-model-family", self.family(kind, provider), choices, window, cx,
            move |this, name, _| this.form["modelFamily"][kind] = json!(name));
        Some(style::actions().child(crate::i18n::tr("筛选家族")).child(picker))
    }
}

#[cfg(test)]
#[test]
fn cli_services_and_details_follow_output_kind() {
    for provider in ["wan-cli", "minimax-cli", "pixverse-cli", "vidu"] {
        for kind in ["image", "video"] { assert!(services(kind).iter().any(|s| s.0 == provider)); }
    }
    for provider in ["fal-cli", "replicate-cli"] {
        assert!(has_details(provider));
        assert!(services("image").iter().any(|s| s.0 == provider));
        assert!(!services("video").iter().any(|s| s.0 == provider));
    }
    assert!(!services("image").iter().any(|s| s.0 == "wan"));
}

#[cfg(test)]
#[test]
fn catalog_follows_the_page_and_filters_by_output_not_reference_type() {
    let mut panel = CreationPanel::new(Default::default());
    panel.page = CreationPage::Images;
    panel.data["imageModels"][EVO] = json!({"provider":EVO, "kind":"image", "models":[
        {"mode":"image"}, {"mode":"i2v"}, {"mode":"t2v"}, {"mode":"m2v"}, {"mode":"audio"}
    ]});
    let modes = |p: &CreationPanel| p.catalog(EVO).unwrap().map(|m| m["mode"].clone()).collect::<Vec<_>>();
    assert_eq!(modes(&panel), [json!("image")]);
    panel.page = CreationPage::Video;
    assert!(panel.catalog(EVO).is_none());
    panel.data["videoModels"][EVO] = panel.data["imageModels"][EVO].take();
    panel.data["videoModels"][EVO]["kind"] = json!("video");
    assert_eq!(modes(&panel), [json!("i2v"), json!("t2v"), json!("m2v")]);
    assert!(panel.catalog(JIMENG).is_none());
    panel.data["videoModels"][EVO]["models"] = json!([
        {"mode":"i2v","family":"Kling"}, {"mode":"m2v","family":"Wan"}, {"mode":"image","family":"Wan"}
    ]);
    panel.form["modelFamily"]["video"] = json!("Wan");
    let wan = panel.family_catalog(EVO).unwrap().collect::<Vec<_>>();
    assert_eq!(wan.len(), 1);
    assert_eq!(wan[0]["mode"], "m2v");
    panel.page = CreationPage::Images;
    assert!(panel.catalog(EVO).is_none());
}
