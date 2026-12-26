use super::*;
use std::num::NonZeroU32;

// Only reusable format settings live here. The video owns the path, marks and audio track.
#[derive(Clone)]
pub(super) struct ExportFormat {
    pub(super) codec: &'static str,
    pub(super) color: Option<String>,
    output: Option<[NonZeroU32; 4]>,
    bitrate: Option<NonZeroU32>,
}

impl CreationPanel {
    pub(super) fn export_parameters(&self, key: &str, codec: &'static str, cx: &App) -> Result<ExportFormat, String> {
        ExportFormat::parse(codec, &self.form[key], |field| self.value(&format!("{key}{field}"), cx))
    }
}

impl ExportFormat {
    fn parse(codec: &'static str, form: &Value, read: impl Fn(&str) -> String) -> Result<Self, String> {
        let positive = |text: &str, title| text.trim().parse::<NonZeroU32>().map_err(|_| {
            let title = crate::i18n::tr(title);
            crate::tr_format!("{title}请填写正整数", "{title}: enter a positive integer")
        });
        let output = if codec == "wav" { None } else {
            let mut values = [NonZeroU32::MIN; 4];
            for (value, (field, title)) in values.iter_mut().zip(OUTPUT) {
                *value = positive(&read(field), title)?;
            }
            Some(values)
        };
        let bitrate = if supports_bitrate(codec) {
            let text = read("bitrateKbps");
            (!text.trim().is_empty()).then(|| positive(&text, "码率")).transpose()?
        } else { None };
        let color = supports_color(codec).then(|| form["colorSpace"].as_str().unwrap_or("default").to_owned());
        Ok(Self { codec, color, output, bitrate })
    }

    // None restores automatic bitrate when applying a preset, and is omitted on the wire.
    pub(super) fn numbers(&self) -> impl Iterator<Item = (&'static str, Option<NonZeroU32>)> {
        OUTPUT.into_iter().zip(self.output.into_iter().flatten())
            .map(|((field, _), n)| (field, Some(n)))
            .chain(supports_bitrate(self.codec).then_some(("bitrateKbps", self.bitrate)))
    }

    pub(super) fn parameters(&self) -> Value {
        let mut args = json!({"codec": self.codec});
        if let Some(color) = &self.color { args["colorSpace"] = json!(color); }
        for (field, value) in self.numbers() {
            if let Some(n) = value { args[field] = json!(n); }
        }
        args
    }

    fn estimated_kbps(&self, seq: &Value) -> f64 {
        let Some(output) = self.output else { return frame(&seq["sampleRate"]) as f64 * 24. * 2. / 1000.; };
        if let Some(rate) = self.bitrate { return rate.get() as f64; }
        let [width, height, num, den] = output.map(|n| n.get() as f64);
        // Reference rates for variable-size outputs; the encoder keeps its own defaults.
        width * height * num / den / 1000. * match self.codec {
            "prores_ks" => 2.36, "prores_4444" => 5.3,
            "png_sequence" => 16., "gif" => 4., "webp" => 0.8, "libx265" => 0.08, _ => 0.13,
        }
    }

    pub(super) fn size_hint(&self, seq: &Value, frames: i64) -> String {
        let seconds = frames as f64 / fps(seq);
        let kbps = self.estimated_kbps(seq);
        let mb = seconds * kbps / 8000.;
        let size = if mb >= 1000. { format!("{:.2} GB", mb / 1000.) }
            else if mb < 1. { format!("{:.0} KB", mb * 1000.) } else { format!("{mb:.1} MB") };
        if self.codec == "wav" {
            crate::tr_format!("预计大小约 {size} · {seconds:.2} 秒", "Estimated size: {size} · {seconds:.2} s")
        } else if !supports_color(self.codec) {
            crate::tr_format!("预计大小约 {size} · 按 {kbps:.0} kbps 估算", "Estimated size: {size} at {kbps:.0} kbps")
        } else {
            crate::tr_format!("画面预计大小约 {size} · 按 {kbps:.0} kbps 估算，音频另计",
                "Estimated video size: {size} at {kbps:.0} kbps, excluding audio")
        }
    }
}

#[cfg(test)]
#[test]
fn estimate_preset_and_wire_share_visible_positive_numbers() {
    let form = json!({"colorSpace":"bt709", "audioTrackId":"a", "file":"other", "portion":true});
    let parse = |codec, rate: &str| ExportFormat::parse(codec, &form, |field| match field {
        "width" | "height" => "100", "fps" => "30", "fpsDen" => "1", "bitrateKbps" => rate, _ => unreachable!(),
    }.to_owned());
    let manual = parse("libx264", " 8000 ").unwrap();
    assert_eq!(manual.estimated_kbps(&form), 8000.);
    assert_eq!(manual.parameters(), json!({"codec":"libx264", "width":100, "height":100, "fps":30,
        "fpsDen":1, "colorSpace":"bt709", "bitrateKbps":8000}));
    let auto = parse("libx264", " ").unwrap();
    assert_eq!(auto.numbers().last(), Some(("bitrateKbps", None)));
    assert!(auto.parameters().get("bitrateKbps").is_none());
    assert_eq!(auto.estimated_kbps(&form), 39.);
    assert!(parse("libx264", "0").is_err());
    assert!(ExportFormat::parse("gif", &form, |_| "0".into()).is_err());
    assert_eq!(parse("png_sequence", "invalid").unwrap().parameters(),
        json!({"codec":"png_sequence", "width":100, "height":100, "fps":30, "fpsDen":1}));
    let wav = ExportFormat::parse("wav", &form, |_| unreachable!()).unwrap();
    assert_eq!(wav.parameters(), json!({"codec":"wav"}));
    assert_eq!(wav.estimated_kbps(&json!({"sampleRate":48000})), 2304.);
}
