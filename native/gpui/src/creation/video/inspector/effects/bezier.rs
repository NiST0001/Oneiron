//! Normalized outgoing easing. The control points and the numeric field share one draft.
use super::*;
use gpui::{Bounds, DispatchPhase, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, Pixels, Point, canvas};

type Handles = [f64; 4];
const DEFAULT: Handles = [0.42, 0., 0.58, 1.];
pub(super) const PRESETS: &[(&str, &str, Option<Handles>)] = &[
    ("hold", "保持", None), ("linear", "线性", None), ("smooth", "平滑", None),
    ("bezier", "缓入", Some([0.42, 0., 1., 1.])), ("bezier", "缓出", Some([0., 0., 0.58, 1.])),
    ("bezier", "缓入缓出", Some(DEFAULT)), ("bezier", "回弹", Some([0.34, 1.56, 0.64, 1.])),
];

pub(super) fn handles(key: &Value) -> Handles {
    match rows(&key["curve"]) {
        [a, b, c, d] => [a, b, c, d].map(|v| v.as_f64().unwrap_or_default()),
        _ => DEFAULT,
    }
}

fn parse(text: &str) -> Result<Handles, String> {
    let error = crate::i18n::tr("请按 X1 Y1 X2 Y2 输入，X 范围 0–1");
    let mut parts = text.split_whitespace();
    let mut p = [0.; 4];
    for v in &mut p {
        *v = parts.next().and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).ok_or(error)?;
    }
    if parts.next().is_some() || ![p[0], p[2]].iter().all(|x| (0.0..=1.).contains(x)) { return Err(error.into()); }
    Ok(p)
}

fn text([a, b, c, d]: Handles) -> String { format!("{a} {b} {c} {d}") }

pub(super) fn apply(key: &mut Value, raw: &str) -> Result<(), String> {
    let p = parse(raw)?;
    if handles(key) != p { key["curve"] = json!(p); }
    Ok(())
}

fn cubic(a: f64, b: f64, t: f64) -> f64 {
    let s = 1. - t;
    t * (3. * s * (s * a + t * b) + t * t)
}

pub(in crate::creation::video) fn weight(key: &Value, u: f64) -> f64 {
    if key["ease"] != "bezier" { return curve_weight(label(&key["ease"]), u); }
    if u <= 0. || u >= 1. { return u.clamp(0., 1.); }
    let [x1, y1, x2, y2] = handles(key);
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..52 {
        let t = (lo + hi) * 0.5;
        let x = cubic(x1, x2, t);
        if x == u { return cubic(y1, y2, t); }
        if x < u { lo = t; } else { hi = t; }
    }
    cubic(y1, y2, (lo + hi) * 0.5)
}

// Keep a stable vertical scale throughout a gesture, including overshooting curves.
#[derive(Clone, Copy)]
struct Pad { bounds: Bounds<Pixels>, low: f64, high: f64 }
impl Pad {
    fn at(self, x: f64, y: f64) -> Point<Pixels> {
        color::screen(self.bounds, [x, (self.high - y) / (self.high - self.low)])
    }

    fn paint(self, [a, b, c, d]: Handles, ink: u32, window: &mut Window) {
        let mut guides = PathBuilder::stroke(px(1.));
        for y in [0., 1.] {
            guides.move_to(self.at(0., y));
            guides.line_to(self.at(1., y));
        }
        for (end, x, y) in [(0., a, b), (1., c, d)] {
            guides.move_to(self.at(end, end));
            guides.line_to(self.at(x, y));
        }
        if let Ok(path) = guides.build() { window.paint_path(path, rgb(0xffffff)); }
        let mut line = PathBuilder::stroke(px(2.));
        line.move_to(self.at(0., 0.));
        for i in 1..=80 {
            let t = i as f64 / 80.;
            line.line_to(self.at(cubic(a, c, t), cubic(b, d, t)));
        }
        if let Ok(path) = line.build() { window.paint_path(path, rgb(ink)); }
        color::handle(window, self.at(a, b), ink);
        color::handle(window, self.at(c, d), ink);
    }
}

impl CreationPanel {
    pub(super) fn bezier_pad(&mut self, key: &str, current: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = handles(current);
        let editor = self.live_field(key, crate::i18n::tr("贝塞尔 · X1 Y1 X2 Y2"), &text(p), window, cx);
        let input = self.fields[key].clone();
        let drag = window.use_keyed_state(format!("bezier-{:?}", input.entity_id()), cx, |_, _| Cell::new(None::<usize>));
        let press = drag.clone();
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let measured = bounds.clone();
        let enabled = self.ready();
        let ink = self.palette.colors().accent;
        let pad = move |bounds| Pad { bounds, low: (-0.75_f64).min(p[1]).min(p[3]), high: 1.75_f64.max(p[1]).max(p[3]) };
        let chart = div().relative().w_full().h(px(124.)).flex_none()
            .when(enabled, |d| d.cursor(gpui::CursorStyle::Crosshair).on_mouse_down(MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    if !this.ready() { return; }
                    let chart = pad(bounds.get());
                    let distance = |i: usize| {
                        let delta = chart.at(p[i], p[i + 1]) - e.position;
                        delta.x.as_f32().hypot(delta.y.as_f32())
                    };
                    let i = if distance(0) <= distance(2) { 0 } else { 2 };
                    if distance(i) > 12. { return; }
                    press.read(cx).set(Some(i));
                    window.prevent_default();
                    cx.stop_propagation();
                })))
            .child(canvas(move |b, _, _| measured.set(b), move |b, _, window, cx| {
                let chart = pad(b);
                chart.paint(p, ink, window);
                if !enabled { drag.read(cx).set(None); return; }
                let motion = drag.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture { return; }
                    let Some(i) = motion.read(cx).get() else { return };
                    if e.pressed_button != Some(MouseButton::Left) { motion.read(cx).set(None); return; }
                    let mut points = p;
                    let unit = |x: f32| x.clamp(0., 1.) as f64;
                    let round = |v: f64| (v * 1000.).round() / 1000.;
                    points[i] = round(unit((e.position.x - b.left()) / b.size.width));
                    points[i + 1] = round(chart.high - (chart.high - chart.low) * unit((e.position.y - b.top()) / b.size.height));
                    input.update(cx, |field, cx| {
                        field.set_value(text(points), window, cx);
                        cx.emit(gpui_base::input::InputEvent::Change);
                    });
                    window.refresh();
                });
                let release = drag.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left { release.read(cx).set(None); }
                });
                window.on_mouse_event(move |_: &MouseExitEvent, _, _, cx| drag.read(cx).set(None));
            }).absolute().inset_0().size_full());
        div().flex().flex_col().flex_none().p_2().gap_2().child(chart).child(editor)
    }
}
