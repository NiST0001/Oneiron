//! A small cluster of stars, painted directly over the studio glass.
use crate::controls::ember;
use gpui::{Bounds, Pixels, Window, fill, point, px, rgb, size};
use std::f32::consts::TAU;

pub(super) const WIDTH: f32 = 340.;
pub(super) const HEIGHT: f32 = 100.;
const IVORY: u32 = 0xfffade;
const GOLD: u32 = 0xffb046;

// Both ends fade to zero so each grain can wrap independently.
fn grain(index: usize, phase: f32) -> (f32, f32, f32) {
    let i = index as f32;
    let u = (i * 0.618034 + phase / TAU).fract();
    let side = if index % 2 == 0 { -1. } else { 1. };
    let x = side * (16. + 148. * (1. - u));
    let lane = 2. * (i * 0.34729).fract() - 1.;
    let y = (lane * 31. + 14. * (x * 0.048 + 2. * phase).sin()) * (1. - u).powf(0.64);
    let gain = (0.5 - 0.5 * (TAU * u).cos()) * (0.36 + 0.64 * (i * 0.417).fract());
    (x, y, gain)
}

pub(super) fn paint(rect: Bounds<Pixels>, phase: f32, contrast: bool, window: &mut Window) {
    let scale = (rect.size.width.as_f32() / WIDTH).min(rect.size.height.as_f32() / HEIGHT);
    let area = |x: f32, y: f32, w: f32, h: f32| {
        let center = rect.center() + point(px(x * scale), px(y * scale));
        Bounds::centered_at(center, size(px(w * scale), px(h * scale)))
    };
    let white = rgb(IVORY);
    if !contrast {
        for index in 0..(132. * scale).round() as usize {
            let (x, y, gain) = grain(index, phase);
            let i = index as f32;
            let side = window.pixel_snap(px((1. + 3. * (i * 0.19).fract().powi(2)) * scale)).max(px(1.));
            let center = rect.center() + point(px(x * scale), px(y * scale));
            let ink = rgb(GOLD).blend(white.opacity((i * 0.618034).fract())).opacity(gain);
            if index % 7 == 0 { ember::glow(window, area(x, y, 10., 10.), 8. * scale, gain * 0.78); }
            window.paint_quad(fill(Bounds::centered_at(center, size(side, side)), ink));
        }
        ember::glow(window, area(0., 0., 114., 5.), 12. * scale, 0.61);
    }
    let (sin, cos) = (2. * phase).sin_cos();
    for (x, y, r) in [(0., 0., 34. + 3. * cos), (31., -25., 11. + 2. * sin), (-32., 19., 8. + 2. * cos)] {
        if !contrast {
            for (span, blur, power) in [(2., 0.82, 0.32), (0.85, 0.32, 0.85), (0.4, 0.155, 1.)] {
                ember::glow(window, area(x, y, r * span, r * span), 2. * blur * r * scale, power);
            }
        }
        // Share row edges after snapping, even when a node is zoomed out.
        let rows = (r * scale * 0.5).round().max(1.) as i32;
        let pitch = r / (rows as f32 + 0.5);
        for row in -rows..=rows {
            let u = row.abs() as f32 * pitch / r;
            let span = (1.62 * r * (1. - u.sqrt()).powi(2)).max(pitch);
            let ink = if contrast { rgb(0xffffff) } else { white.blend(rgb(GOLD).opacity(u)).opacity(1. - u.powi(4)) };
            window.paint_quad(fill(area(x, y + row as f32 * pitch, span, pitch), ink));
        }
    }
}

#[test]
fn grains_fade_before_wrapping_and_stay_inside_the_canvas() {
    assert_eq!(grain(0, 0.).2, 0.);
    assert_eq!(grain(0, TAU).2, 0.);
    for i in 0..132 {
        for step in 0..32 {
            let (x, y, gain) = grain(i, TAU * step as f32 / 32.);
            assert!(x.abs() < WIDTH * 0.5 && y.abs() < HEIGHT * 0.5);
            assert!((0.0..=1.0).contains(&gain));
        }
    }
}
