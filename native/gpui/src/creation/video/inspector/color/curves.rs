//! Grade pads and numeric fields edit the same inspector inputs.
use super::*;
use crate::i18n::tr;

pub(super) const CHANNELS: &[(&str, &str)] = &[("r", "红"), ("g", "绿"), ("b", "蓝")];

pub(super) fn channel(field: &str) -> bool {
    CHANNELS.iter().any(|&(key, _)| key == field)
}

fn bin(x: f64) -> i32 { (x * 255.) as i32 }

pub(super) fn points(text: &str) -> Option<Vec<[f64; 2]>> {
    if text.trim().is_empty() { return Some(vec![[0., 0.], [1., 1.]]); }
    let points = vertices(text).ok()?;
    (points.len() >= 2 && points.windows(2).all(|p| bin(p[0][0]) < bin(p[1][0]))).then_some(points)
}

pub(super) fn edit(text: &str, stroke: &mut Stroke, x: f64, y: f64) -> Option<String> {
    let mut points = points(text)?;
    // FFmpeg addresses the curve by 8-bit input index. Never cross a neighbour.
    let output = ((1. - y) * 100_000.).round() / 100_000.;
    match *stroke {
        Stroke::RemovePoint(i) if points.len() > 2 => { points.remove(i); }
        Stroke::Curve(None) => {
            let i = points.partition_point(|p| bin(p[0]) < bin(x));
            if let Some(p) = points.get_mut(i).filter(|p| bin(p[0]) == bin(x)) {
                p[1] = output;
            } else { points.insert(i, [x, output]); }
            *stroke = Stroke::Curve(Some(i));
        }
        Stroke::Curve(Some(i)) => {
            let lo = if i == 0 { 0 } else { bin(points[i - 1][0]) + 1 };
            let hi = points.get(i + 1).map_or(255, |p| bin(p[0]) - 1);
            let index = bin(x).clamp(lo, hi);
            points[i] = [if index == bin(x) { x } else { index as f64 / 255. }, output];
        }
        _ => return None,
    }
    Some(points.iter().map(|[x, y]| format!("{x}/{y}")).collect::<Vec<_>>().join(" "))
}

pub(super) fn paint_curve(bounds: Bounds<Pixels>, text: &str, ink: u32, window: &mut Window) {
    let position = |[x, y]: [f64; 2]| screen(bounds, [x, 1. - y]);
    let mut grid = PathBuilder::stroke(px(1.));
    for t in [0.25, 0.5, 0.75] {
        grid.move_to(position([0., t]));
        grid.line_to(position([1., t]));
        grid.move_to(position([t, 0.]));
        grid.line_to(position([t, 1.]));
    }
    grid.move_to(position([0., 0.]));
    grid.line_to(position([1., 1.]));
    if let Ok(path) = grid.build() { window.paint_path(path, rgb(0x464646)); }
    let Some(points) = points(text) else { return };
    let mut path = PathBuilder::stroke(px(2.));
    path.move_to(position(points[0]));
    for &p in &points[1..] { path.line_to(position(p)); }
    if let Ok(path) = path.build() { window.paint_path(path, rgb(ink)); }
    for p in points { handle(window, position(p), ink); }
}

pub(super) fn paint_hue(bounds: Bounds<Pixels>, text: &str, window: &mut Window) {
    let colors = [0x00ffff, 0x0000ff, 0xff00ff, 0xff0000, 0xffff00, 0x00ff00, 0x00ffff];
    let step = bounds.size.width / 6.;
    for (i, pair) in colors.windows(2).enumerate() {
        let start = point(bounds.left() + step * i as f32, bounds.center().y - px(3.));
        window.paint_quad(fill(Bounds::new(start, size(step, px(6.))), linear_gradient(90.,
            linear_color_stop(rgb(pair[0]), 0.), linear_color_stop(rgb(pair[1]), 1.))));
    }
    let hue = effects::number("hue", text).unwrap_or_default().clamp(-180., 180.);
    handle(window, screen(bounds, [0.5 + hue / 360., 0.5]), 0);
}

impl CreationPanel {
    pub(super) fn grade_curves(&mut self, scope: &str, settings: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let field = CHANNELS.iter().find(|(key, _)| self.form[scope]["channel"] == *key).map_or("curve", |t| t.0);
        let mut tabs = style::actions().gap_1();
        for &(key, title) in [("curve", "总曲线")].iter().chain(CHANNELS) {
            let owner = scope.to_owned();
            tabs = tabs.child(self.action(format!("{scope}channel-{key}"), tr(title), window, cx,
                move |this, _| this.form[&owner]["channel"] = json!(key))
                .px_2().selected(field == key).when(field == key, |b| b.underline()));
        }
        let color = match field { "r" => 0xff6464, "g" => 0x63e890, "b" => 0x649bff, _ => 0xffffff };
        let key = format!("{scope}grade/{field}");
        let editor = self.live_field(&key, tr("曲线 · 输入/输出"), &initial(settings, field), window, cx);
        let plot = self.picture_pad(div().w_full().h(px(132.)).bg(rgb(0x191919)), Pad::Curve(color),
            self.fields[&key].clone(), window, cx);
        let hue_key = format!("{scope}grade/hue");
        let hue = self.live_field(&hue_key, tr("色相 · −180° 至 180°"), &initial(settings, "hue"), window, cx);
        let strip = self.picture_pad(div().w_full().h(px(24.)), Pad::Hue, self.fields[&hue_key].clone(), window, cx);
        let mut presets = style::actions().gap_1();
        for (name, title, value) in [("reset", "线性", ""), ("lift", "提亮", "0/0 0.5/0.64 1/1"),
            ("dark", "压暗", "0/0 0.5/0.36 1/1"), ("contrast", "S 曲线", "0/0 0.25/0.17 0.75/0.83 1/1")] {
            let owner = scope.to_owned();
            let input = key.clone();
            presets = presets.child(self.property_action(format!("{key}-{name}"), tr(title), window, cx, move |this, _| {
                this.fields.remove(&input);
                set_parameter(&mut this.form[&owner]["grade"], field, (!value.is_empty()).then(|| json!(value)));
            }).px_1());
        }
        let mut angles = style::actions().gap_1();
        for (angle, title) in [(-30, "−30°"), (0, "0°"), (30, "+30°"), (180, "180°")] {
            let owner = scope.to_owned();
            let input = hue_key.clone();
            angles = angles.child(self.property_action(format!("{hue_key}-{angle}"), title, window, cx, move |this, _| {
                this.fields.remove(&input);
                this.form[&owner]["grade"]["hue"] = json!(angle);
            }).px_1());
        }
        div().flex().flex_col().gap_1().flex_none().child(tabs)
            .child(div().p(px(6.)).child(plot)).child(presets).child(editor)
            .child(hint(tr("点按添加控制点，拖动调整，右键删点。预设只修改当前曲线。"), self.palette))
            .child(hue).child(div().px(px(6.)).child(strip)).child(angles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_pad_inserts_in_order_and_drags_within_adjacent_bins() {
        let mut stroke = Stroke::Curve(None);
        let text = edit("", &mut stroke, 0.5, 0.3).unwrap();
        assert_eq!(text, "0/0 0.5/0.7 1/1");
        let text = edit(&text, &mut stroke, 1., 0.).unwrap();
        assert!(parameter("r", &text).is_ok());
        assert_eq!(edit(&text, &mut Stroke::RemovePoint(1), 0., 0.).unwrap(), "0/0 1/1");
    }

    #[test]
    fn channel_edits_keep_other_channels_and_survive_bypass() {
        let mut clip = json!({"grade":{"rgbCurves":{"r":"0/0 1/1","b":"0/0 1/0.9"}}});
        let mut state = json!({"source":clip, "grade":clip["grade"]});
        state["grade"]["enabled"] = json!(false);
        apply_color(&mut clip, &state, |_, field| match field {
            "g" => Some("0/0 1/0.8".into()), "r" => Some(String::new()), "hue" => Some("-180".into()), _ => None,
        }).unwrap();
        assert_eq!(clip["grade"], json!({"enabled":false,"hue":-180.0,"rgbCurves":{"g":"0/0 1/0.8","b":"0/0 1/0.9"}}));
        assert!(parameter("hue", "180.1").is_err());
        assert!(parameter("b", "0/0 0.001/1").is_err());
    }
}
