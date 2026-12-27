//! Orbit positions are shared by the hit slots and the measured canvas.
use super::*;
use gpui::{Bounds, PathBuilder, Rgba};
use std::f32::consts::TAU;

// In world space a slot includes the portrait and both lines of text.
#[derive(Clone, Copy)]
pub(super) struct Orbit {
    count: usize,
    pub radius: f32,
}

impl Orbit {
    pub fn new(count: usize) -> Self {
        // The chord between neighbours must clear the full slot diagonal.
        let radius = if count == 0 { 0. } else {
            (69. / (std::f32::consts::PI / count.max(2) as f32).sin()).max(124.)
        };
        Self { count, radius }
    }

    pub fn position(self, i: usize) -> Point<Pixels> {
        let angle = TAU * i as f32 / self.count as f32;
        point(px(self.radius * angle.sin()), px(-self.radius * angle.cos()))
    }

    pub fn fit(self, area: gpui::Size<Pixels>) -> f32 {
        (area.width.min(area.height).as_f32().max(1.) / (2. * (self.radius + 64.))).min(1.5)
    }
}

pub(super) struct Ray {
    pub offset: Point<Pixels>,
    pub color: Rgba,
    pub incoming: bool,
    pub lift: f32,
}

pub(super) fn backdrop(rays: Vec<Ray>, palette: NativePalette, pan: Point<Pixels>, scale: f32, radius: f32) -> impl IntoElement {
    let accent = rgb(palette.selection_ink());
    let high = palette == NativePalette::Contrast;
    canvas(|_, _, _| (), move |b, _, window, _| {
        let center = b.center() + pan;
        let dot = |window: &mut Window, pt, r, color| {
            let d = px(r * 2.);
            window.paint_quad(fill(Bounds::centered_at(pt, size(d, d)), color).corner_radii(px(r)));
        };
        if !high && scale > 0.25 {
            // Broken orbits leave the labels clear. Fixed phases avoid idle repaints.
            let mut ticks = PathBuilder::stroke(px(1.));
            for i in 0..96 {
                let angle = TAU * i as f32 / 96.;
                let v = point(px(angle.sin()), px(angle.cos())) * scale;
                let major = i % 8 == 0;
                ticks.move_to(center + v * 44.);
                ticks.line_to(center + v * if major { 50. } else { 45.5 });
            }
            if let Ok(path) = ticks.build() { window.paint_path(path, accent.opacity(0.58)); }
            for i in 0..84 {
                let angle = TAU * (i as f32 + 0.5) / 84.;
                let pt = center + point(px(angle.sin()), px(-angle.cos())) * (radius * scale);
                dot(window, pt, if i % 7 == 0 { 1.6 } else { 0.8 }, rgb(palette.colors().text).opacity(0.32));
            }
        }
        for ray in &rays {
            let delta = ray.offset;
            let end = center + delta;
            let length = delta.x.as_f32().hypot(delta.y.as_f32());
            if length < 1. { continue; }
            let unit = delta * (1. / length);
            let start = center + unit * (49. * scale);
            let stop = end - unit * (26. * scale);
            let mid = start + (stop - start) * 0.72;
            let along = unit * scale.clamp(0.35, 1.5) * if ray.incoming { -1. } else { 1. };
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
            dot(window, start, (2. + ray.lift) * scale.min(1.), ray.color);
        }
    }).absolute().inset_0().size_full()
}

#[test]
fn slots_clear_the_core_and_each_other_and_fit_the_view() {
    for count in (1..=16).chain([37, 100, 500]) {
        let orbit = Orbit::new(count);
        let scale = orbit.fit(size(px(280.), px(400.)));
        for i in 0..count {
            let pos = orbit.position(i);
            assert!(pos.x.as_f32().hypot(pos.y.as_f32()) >= 120.);
            assert!((pos.x.abs() + px(52.)) * scale <= px(140.));
            assert!((pos.y.abs() + px(59.)) * scale <= px(200.));
            for j in 0..i {
                let d = pos - orbit.position(j);
                assert!(d.x.abs() >= px(104.) || d.y.abs() >= px(82.));
            }
        }
    }
}
