//! Orbit positions are shared by the hit slots and the measured canvas.
use super::*;
use gpui::{Bounds, PathBuilder, Rgba};
use std::f32::consts::TAU;

pub(super) const CENTER: (f32, f32) = (0.5, 0.5);

pub(super) fn position(i: usize, count: usize) -> (f32, f32) {
    let angle = TAU * i as f32 / count as f32;
    let x = if count == 6 && i % 3 != 0 { 0.337 * angle.sin().signum() } else { 0.337 * angle.sin() };
    (CENTER.0 + x, CENTER.1 - 0.34 * angle.cos())
}

pub(super) struct Ray {
    pub color: Rgba,
    pub incoming: bool,
    pub lift: f32,
}

pub(super) fn backdrop(rays: Vec<Ray>, palette: NativePalette) -> impl IntoElement {
    let accent = rgb(palette.selection_ink());
    let high = palette == NativePalette::Contrast;
    canvas(|_, _, _| (), move |b, _, window, _| {
        let at = |(x, y)| b.origin + point(b.size.width * x, b.size.height * y);
        let center = at(CENTER);
        let dot = |window: &mut Window, pt, r, color| {
            let d = px(r * 2.);
            window.paint_quad(fill(Bounds::centered_at(pt, size(d, d)), color).corner_radii(px(r)));
        };
        if !high {
            // Broken orbits leave the labels clear. Fixed phases avoid idle repaints.
            let mut ticks = PathBuilder::stroke(px(1.));
            for i in 0..96 {
                let angle = TAU * i as f32 / 96.;
                let v = point(px(angle.sin()), px(angle.cos()));
                let major = i % 8 == 0;
                ticks.move_to(center + v * 44.);
                ticks.line_to(center + v * if major { 50. } else { 45.5 });
            }
            if let Ok(path) = ticks.build() { window.paint_path(path, accent.opacity(0.58)); }
            for i in 0..84 {
                let angle = TAU * (i as f32 + 0.5) / 84.;
                let pt = at((CENTER.0 + 0.337 * angle.sin(), CENTER.1 - 0.34 * angle.cos()));
                dot(window, pt, if i % 7 == 0 { 1.6 } else { 0.8 }, rgb(palette.colors().text).opacity(0.32));
            }
        }
        for (i, ray) in rays.iter().enumerate() {
            let end = at(position(i, rays.len()));
            let delta = end - center;
            let length = delta.x.as_f32().hypot(delta.y.as_f32());
            if length <= 76. { continue; }
            let unit = delta * (1. / length);
            let start = center + unit * 49.;
            let stop = end - unit * 26.;
            let mid = start + (stop - start) * 0.5;
            let along = unit * if ray.incoming { -1. } else { 1. };
            let cross = point(-along.y, along.x);
            let mut line = PathBuilder::stroke(px(1.1 + ray.lift));
            line.move_to(start);
            line.line_to(stop);
            line.move_to(mid - along * 2. + cross * 3.);
            line.line_to(mid + along * 2.);
            line.line_to(mid - along * 2. - cross * 3.);
            if let Ok(path) = line.build() {
                window.paint_path(path, ray.color.opacity(if high { 1. } else { 0.56 + 0.44 * ray.lift }));
            }
            dot(window, start, 2. + ray.lift, ray.color);
        }
    }).absolute().inset_0().size_full()
}

#[test]
fn labels_clear_the_core_and_each_other_at_minimum_width() {
    for count in 1..=PAGE {
        for i in 0..count {
            let (x, y) = position(i, count);
            assert!((x - CENTER.0).abs() * 280. >= 80. || (y - CENTER.1).abs() * 400. >= 110.);
            for j in 0..i {
                let (a, b) = position(j, count);
                assert!((x - a).abs() >= 0.32 || (y - b).abs() * 400. >= 84.);
            }
        }
    }
}
