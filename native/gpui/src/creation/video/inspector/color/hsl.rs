use super::*;
use crate::i18n::tr;

const RANGES: &[(&str, &str)] = &[
    ("reds", "红"), ("yellows", "黄"), ("greens", "绿"),
    ("cyans", "青"), ("blues", "蓝"), ("magentas", "洋红"),
];
const FIELDS: &[(&str, &str)] = &[("hue", "色相 °"), ("saturation", "饱和度"), ("lightness", "明度")];

fn clear(settings: &mut Value, range: &str) {
    if let Some(bands) = settings.get_mut("hsl").and_then(Value::as_array_mut) {
        bands.retain(|band| band["range"] != range);
        if bands.is_empty() { settings.as_object_mut().unwrap().remove("hsl"); }
    }
}

pub(super) fn collect(settings: &mut Value, read: impl Fn(&str, &str) -> Option<String>) -> Result<(), String> {
    for &(range, _) in RANGES {
        let index = rows(&settings["hsl"]).iter().position(|v| v["range"] == range);
        let original = index.map_or(&Value::Null, |i| &settings["hsl"][i]);
        let mut edited = None;
        for &(field, _) in FIELDS {
            let Some(value) = read("grade", &format!("hsl/{range}/{field}")) else { continue };
            let text = value.trim();
            if text == initial(original, field) { continue; }
            let n = if text.is_empty() { 0. } else { effects::number(field, text)? };
            let limit = if field == "hue" { 180. } else { 1. };
            if n.abs() > limit {
                return Err(tr("HSL 色相范围为 −180° 至 180°，饱和度与明度范围为 −1 至 1").into());
            }
            let band = edited.get_or_insert_with(|| if original.is_null() {
                json!({"range":range,"hue":0,"saturation":0,"lightness":0})
            } else { original.clone() });
            band[field] = json!(n);
        }
        let Some(band) = edited else { continue };
        if FIELDS.iter().all(|&(field, _)| band[field].as_f64() == Some(0.)) {
            clear(settings, range);
        } else if let Some(i) = index {
            settings["hsl"][i] = band;
        } else if let Some(bands) = settings["hsl"].as_array_mut() {
            bands.push(band);
        } else {
            settings["hsl"] = json!([band]);
        }
    }
    Ok(())
}

impl CreationPanel {
    pub(super) fn grade_hsl(&mut self, scope: &str, settings: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let range = RANGES.iter().find(|(key, _)| self.form[scope]["hslRange"] == *key).unwrap_or(&RANGES[0]).0;
        let mut tabs = style::actions().gap_1().items_center().child("HSL");
        for &(key, title) in RANGES {
            let owner = scope.to_owned();
            tabs = tabs.child(self.action(format!("{scope}hsl-{key}"), tr(title), window, cx,
                move |this, _| this.form[&owner]["hslRange"] = json!(key))
                .px_1().selected(range == key).when(range == key, |b| b.underline()));
        }
        let prefix = format!("{scope}grade/hsl/{range}/");
        let band = rows(&settings["hsl"]).iter().find(|v| v["range"] == range).unwrap_or(&Value::Null);
        let mut fields = style::actions().gap_1().flex_none();
        for &(field, title) in FIELDS {
            fields = fields.child(self.field(&format!("{prefix}{field}"), tr(title), &initial(band, field), window, cx)
                .w(px(90.)).flex_grow(1.));
        }
        let owner = scope.to_owned();
        tabs = tabs.child(self.property_action(format!("{prefix}reset"), tr("归零"), window, cx, move |this, _| {
            this.fields.retain(|key, _| !key.starts_with(&prefix));
            clear(&mut this.form[&owner]["grade"], range);
        }).px_1());
        div().flex().flex_col().gap_1().flex_none().child(tabs).child(fields)
            .child(hint(tr("HSL 色相范围为 −180° 至 180°，饱和度与明度范围为 −1 至 1"), self.palette))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_across_tabs_keep_other_bands_and_remove_neutral_settings() {
        let mut clip = json!({"grade":{"enabled":false,"hsl":[{"range":"reds","hue":90,"saturation":0,"lightness":0}]}});
        let state = json!({"source":clip, "grade":clip["grade"]});
        apply_color(&mut clip, &state, |_, field| match field {
            "hsl/reds/hue" => Some(String::new()), "hsl/blues/lightness" => Some("-0.4".into()),
            "hsl/cyans/saturation" => Some("1".into()), _ => None,
        }).unwrap();
        assert_eq!(clip["grade"], json!({"enabled":false,"hsl":[
            {"range":"cyans","hue":0,"saturation":1.0,"lightness":0},
            {"range":"blues","hue":0,"saturation":0,"lightness":-0.4}
        ]}));
        assert!(collect(&mut clip["grade"], |_, key| (key == "hsl/reds/hue").then(|| "181".into())).is_err());
    }
}
