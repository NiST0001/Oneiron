//! The same measured rectangle drives the sharp pixel face and its finite emitter.
//! Light outside the cells comes exclusively from the glass renderer.
use crate::{controls::content_glass, theme::Role::Running};
use gpui::{Bounds, Pixels, Rgba, Window, point, px, rgb, size};
use oneiron_raytrace_lab::ui_material::UiLight;
use oneiron_ui::effects::motion::bump;
use std::f32::consts::TAU;

pub(super) const WIDTH: f32 = 340.;
pub(super) const HEIGHT: f32 = 50.;
const TRACK: f32 = 300.;

// A short cluster followed by a few strays. Keep each pair's launch point in
// track coordinates so old sparks fly on when the value jumps or the head turns.
const DELAYS: [f32; 6] = [0., 0.07, 0.17, 0.35, 0.54, 0.78];
#[derive(Default)]
pub(super) struct Spray([Option<(u8, Nozzle)>; DELAYS.len()]);

#[derive(Clone, Copy)]
struct Nozzle { x: f32, rise: f32, kick: f32 }

impl Spray {
    fn fire(&mut self, beat: f32, rounds: f32, tip: Nozzle, span: f32, height: f32,
        mut emit: impl FnMut(f32, f32, f32, f32)) {
        for (i, slot) in self.0.iter_mut().enumerate() {
            let tick = (beat - DELAYS[i]).rem_euclid(rounds);
            let round = tick as u8;
            let from = match *slot {
                Some((old, from)) if old == round => from,
                _ => { *slot = Some((round, tip)); tip }
            };
            for side in [-1., 1.] {
                let seed = (round as f32 * 0.414214 + i as f32 * 0.618034 + side * 0.19).rem_euclid(1.);
                let age = tick.fract() / (0.68 + 0.32 * seed);
                if age >= 1. { continue; }
                // Hot, fast launch from the two corners; cool and slow in flight.
                let distance = age * (2. - age);
                let room = if from.kick < 0. { from.x } else { 1. - from.x };
                let reach = (18. + 34. * seed).min((room + 0.06) * span);
                let spread = 0.45 + 0.55 * (seed * 2.7).fract();
                let x = from.x * span + from.kick * reach * distance;
                let y = from.rise + (height * 0.5 - 1. - from.rise) * spread * distance;
                let gain = (age * 12.).min(1.) * (1. - age * age);
                emit(x, side * y, age, gain);
            }
        }
    }
}

// Resolve the endpoint before converting to layout precision. An exact boundary
// (e.g. 30% of 50 cells) must not emit a sliver in the next slot.
fn cells(progress: Option<f64>, count: usize) -> impl Iterator<Item = f32> {
    let end = (progress.unwrap_or_default() * count as f64) as f32;
    (0..count).map(move |i| (end - i as f32).clamp(0., 1.))
}

pub(super) fn measure(rect: Bounds<Pixels>, progress: Option<f64>, phase: Option<f32>, contrast: bool,
    spray: &mut Spray, window: &Window) -> Vec<(Bounds<Pixels>, Rgba)> {
    let clip = rect.intersect(&window.content_mask().bounds);
    let frame = content_glass::light_frame(window).filter(|_| !contrast);
    let mut frame = frame.as_ref().map(|f| f.borrow_mut());
    let viewport = window.viewport_size();
    let viewport = [viewport.width.into(), viewport.height.into()];
    let span = rect.size.width.as_f32() * (TRACK / WIDTH);
    let count = (span / 6.).round().max(1.) as usize;
    let pitch = span / count as f32;
    let width = window.pixel_snap(px(pitch * 0.68));
    let center = window.pixel_snap_point(rect.center());
    let left = center.x - px(span * 0.5);
    let mut ink = Vec::with_capacity(count + 2 * DELAYS.len() + if progress.is_none() { 12 } else { 1 });
    let white = rgb(0xffffff);
    let color = Running.linear();
    let face = rgb(Running.rgb());
    let mut pixel = |b: Bounds<Pixels>, heat: f32, power: f32, opacity: f32| {
        let b = b.intersect(&clip);
        if b.is_empty() { return None; }
        let alpha = if let Some(frame) = &mut frame {
            let edge = |x: Pixels| [x.into(), b.top().into(), b.bottom().into()];
            let id = (1 << 42) + frame.lights.len() as u64;
            let rgb = color.map(|c| c + (1. - c) * heat * heat);
            frame.lights.extend(UiLight::film_band(id, edge(b.left()), edge(b.right()), viewport, rgb, power * opacity));
            // Leave the directly visible lamp under the crisp tint. With lighting
            // off, the face alone still carries the same measured value.
            0.84 * opacity
        } else { opacity };
        let surface = if contrast { white } else { face.blend(white.opacity(heat)).opacity(alpha) };
        Some((b, surface))
    };

    let angle = phase.unwrap_or(0.);
    let rounds = if progress.is_some() { 12. } else { 20. };
    let beat = angle / TAU * rounds;
    let impact = if phase.is_some() { (beat.fract() * 16.).min(1.) * (1. - beat.fract()).powi(3) } else { 0. };
    let sweep = (2. * angle / TAU).fract() * 1.4 - 0.2;
    let (swing, velocity) = (2. * angle).sin_cos();
    let cursor = (0.5 + 0.5 * swing) * (count - 1) as f32;
    let turn = swing.powi(8);
    let mut nozzle = None;
    for (i, lit) in cells(progress, count).enumerate() {
        let u = (i as f32 + 0.5) / count as f32;
        let start = window.pixel_snap(left + px(u * span) - width * 0.5);
        let block = |x, w, h: f32| {
            let height = window.pixel_snap(px(h.min(rect.size.height.as_f32())));
            Bounds::new(point(x, window.pixel_snap(center.y - height * 0.5)), size(w, height))
        };
        let source = |b: Bounds<Pixels>, kick| Nozzle {
            x: (b.center().x - left) / px(span), rise: b.size.height.as_f32() * 0.5 - 0.5, kick,
        };
        let (head, tail) = if progress.is_none() && !contrast {
            // Compress the wake at a turn, then kick the sparks back inwards.
            let d = i as f32 - cursor;
            (bump(d, 1.65), bump(d, 3.8 + 6.8 * (-velocity * d.signum()).max(0.)))
        } else { (0., 0.) };
        let wake = 0.18 * head + 0.82 * tail;
        if lit < 1. {
            let base = if contrast { white } else { rgb(0xa5b3c6).opacity(0.56 * (1. - wake)) };
            ink.push((block(start + width * lit, width * (1. - lit), 2.), base));
        }
        if let Some(value) = progress && lit > 0. {
            let tip = bump((value as f32 - u).max(0.), 0.09);
            let sheen = bump(u - sweep, 0.16);
            let heat = 0.12 * u + 0.42 * sheen;
            let cell = block(start, width * lit, if contrast { 6. } else { 6. + sheen + (3. + 2. * impact) * tip });
            nozzle = Some(source(cell, -1.));
            ink.extend(pixel(cell, heat.max((0.66 + 0.22 * impact) * tip), 0.012 + 0.007 * sheen + 0.011 * tip, 1.));
        } else if wake > 0. {
            let cell = block(start, width, 2. + 4. * tail + (4. + 3. * turn) * head);
            if i == cursor.round() as usize { nozzle = Some(source(cell, -0.32 * velocity - swing.powi(7))); }
            ink.extend(pixel(cell, (0.44 + 0.22 * turn) * head, 0.021 + 0.009 * head, wake));
        }
    }
    if phase.is_some() && let Some(tip) = nozzle && rect.size.height > px(2. * tip.rise + 4.) {
        spray.fire(beat, rounds, tip, span, rect.size.height.as_f32(), |x, y, age, gain| {
            let h = if age < 0.67 { 2. } else { 1. };
            let w = if age < 0.26 { 3. } else { h };
            let pos = point(left + px(x - w * 0.5), center.y + px(y - h * 0.5));
            let spark = Bounds::new(window.pixel_snap_point(pos), size(px(w), px(h)));
            ink.extend(pixel(spark, 0.86 * (1. - age).powi(2), 0.068, gain));
        });
    } else { *spray = Spray::default(); }
    ink
}

#[test]
fn impact_splits_at_the_tip_and_launched_pairs_keep_their_direction() {
    let mut spray = Spray::default();
    let mut sample = |beat, x, kick| {
        let mut points = Vec::new();
        spray.fire(beat, 12., Nozzle { x, rise: 4., kick }, TRACK, HEIGHT, |x, y, _, gain| {
            assert!((0.0..=1.0).contains(&gain));
            points.push((x, y));
        });
        points
    };
    let start = sample(0., 0.5, -1.);
    assert_eq!(&start[..2], &[(150., -4.), (150., 4.)]);
    let hit = sample(0.04, 0.5, -1.);
    assert!(hit.len() >= 6 && hit.iter().all(|&(x, y)| x < 150. && y.abs() > 4.));
    let turn = sample(0.12, 0.8, 1.);
    assert!(turn[0].0 < hit[0].0 && turn[0].1 < hit[0].1);
    assert!(turn[1].0 < hit[1].0 && turn[1].1 > hit[1].1);
    assert!(turn[2].0 > 240. && turn[2].1 < -4.);
    assert!(turn[3].0 > 240. && turn[3].1 > 4.);
}

#[test]
fn only_measured_progress_fills_the_track_at_any_density() {
    assert_eq!(cells(Some(0.30), 50).filter(|&lit| lit > 0.).count(), 15);
    for count in [1, 9, 27, 50] {
        for progress in [None, Some(0.), Some(0.435), Some(1.)] {
            let mut total = 0.;
            for (i, lit) in cells(progress, count).enumerate() {
                assert!((0.0..=1.0).contains(&lit));
                if lit > 0. { assert_eq!(total, i as f32); }
                total += lit;
            }
            assert!((total as f64 / count as f64 - progress.unwrap_or(0.)).abs() < 0.00001);
        }
    }
}
