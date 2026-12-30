//! Orbit positions are shared by the hit slots and the measured canvas.
mod camera;
pub(crate) use camera::{Camera, OrbitHost};
use gpui::{Div, Pixels, Point, div, point, prelude::*, px};
use std::f32::consts::TAU;

// In world space a slot includes the portrait and both lines of text.
#[derive(Clone, Copy)]
pub(crate) struct Orbit {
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

    /// Fill inner rings first. Six more slots per ring keep the chord at least
    /// one slot diagonal long. The outer orbit supplies the camera's fit.
    pub fn rings(count: usize) -> (Self, Vec<Point<Pixels>>) {
        let mut orbit = Self::new(count.min(10));
        let mut points = Vec::with_capacity(count + 1);
        points.push(Point::default());
        if count <= 10 {
            points.extend((0..count).map(|i| orbit.position(i)));
        } else {
            let mut left = count;
            let mut ring = 1;
            while left > 0 {
                let n = left.min(6 * ring);
                orbit = Self { count: n, radius: 138. * ring as f32 };
                points.extend((0..n).map(|i| orbit.position(i)));
                left -= n;
                ring += 1;
            }
        }
        (orbit, points)
    }

    pub fn position(self, i: usize) -> Point<Pixels> {
        let angle = TAU * i as f32 / self.count as f32;
        point(px(self.radius * angle.sin()), px(-self.radius * angle.cos()))
    }

    pub fn fit(self, area: gpui::Size<Pixels>) -> f32 {
        (area.width.min(area.height).as_f32().max(1.) / (2. * (self.radius + 64.))).min(1.5)
    }
}

pub(crate) fn slot(pos: Point<Pixels>, offset: f32, scale: f32) -> Div {
    div().absolute().left(gpui::relative(0.5)).top(gpui::relative(0.5))
        .ml(pos.x - px(52. * scale)).mt(pos.y + px(offset * scale)).w(px(104. * scale))
        .flex().flex_col().items_center()
}

#[test]
fn slots_clear_the_core_and_each_other_and_fit_the_view() {
    use gpui::size;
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
