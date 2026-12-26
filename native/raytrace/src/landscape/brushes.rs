//! Brushes for the editable prints. All coordinates refer to the same 1100 × 620 stage.
use super::*;

fn cubic([a, b, c, d]: [Point; 4], t: f32) -> Point {
    let u = 1. - t;
    let at = |x, y, z, w| {
        (u * u * u * x as f32 + 3. * u * u * t * y as f32 + 3. * u * t * t * z as f32 + t * t * t * w as f32).round()
            as i32
    };
    (at(a.0, b.0, c.0, d.0), at(a.1, b.1, c.1, d.1))
}

impl Canvas {
    pub(super) fn curve(&mut self, path: [Point; 4], w: i32, ink: Ink) {
        let mut prev = path[0];
        for i in 1..=128 {
            let next = cubic(path, i as f32 / 128.);
            self.line(prev, next, w, ink);
            prev = next;
        }
    }

    pub(super) fn oval(&mut self, (x, y): Point, rx: i32, ry: i32, w: i32, ink: Ink) {
        let span = |a: i32, b: i32, v: i32| {
            if b <= v.abs() || a <= 0 {
                return 0;
            }
            (a as f32 * (1. - (v as f32 / b as f32).powi(2)).sqrt()).round() as i32
        };
        for v in (-ry).max(-y)..ry.min(H - y) {
            let outer = span(rx, ry, v);
            let inner = if w == 0 { 0 } else { span(rx - w, ry - w, v) };
            self.rect(x - outer, y + v, outer - inner, 1, ink);
            self.rect(x + inner, y + v, outer - inner, 1, ink);
        }
    }

    /// Cluster ink before scatter and motion. Give the brightest stroke half
    /// the weight to keep thin rims, and take its material ID verbatim.
    pub(super) fn pixelate(&mut self, size: i32, step: i32) {
        let rank = |[s, f, g, m]: [u8; 4]| (m != 0, u16::from(s) + u16::from(f), g);
        for y in (0..H).step_by(size as usize) {
            let bottom = (y + size).min(H);
            for x in (0..W).step_by(size as usize) {
                let right = (x + size).min(W);
                let area = (right - x) * (bottom - y);
                let mut cell = [0; 4];
                let mut total = [0; 3];
                for row in y..bottom {
                    for &ink in &self.pixels[idx(x, row)..idx(right, row)] {
                        if rank(ink) > rank(cell) {
                            cell = ink;
                        }
                        for (sum, c) in total.iter_mut().zip(ink) {
                            *sum += i32::from(c);
                        }
                    }
                }
                if cell == [0; 4] {
                    continue;
                }
                for (channel, sum) in cell.iter_mut().zip(total) {
                    let value = (i32::from(*channel) * area + sum + area) / (2 * area);
                    *channel = byte((value + step / 2) / step * step);
                }
                for row in y..bottom {
                    self.pixels[idx(x, row)..idx(right, row)].fill(cell);
                }
            }
        }
    }

    /// A tapered shaft of light with grain on the mosaic grid.
    pub(super) fn beam(
        &mut self,
        (x, y): Point,
        (u, v): Point,
        a: i32,
        b: i32,
        [silver, light, _]: Ink,
        grain: f32,
    ) {
        for row in y.max(0)..v.min(H) {
            let t = (row - y) as f32 / (v - y) as f32;
            let centre = x as f32 + t * (u - x) as f32;
            let radius = a as f32 + t * (b - a) as f32;
            for col in ((centre - radius) as i32).max(0)..((centre + radius) as i32).min(W) {
                let d = (col as f32 - centre) / radius;
                let texture = 0.88 + self.dice(col / 4, row / 4, 24) as f32 * 0.01;
                let f = (1. - d * d).max(0.).powi(2) * (1. - t) * (1. + (texture - 1.) * grain);
                let p = &mut self.pixels[idx(col, row)];
                p[0] = p[0].saturating_add((f * silver as f32) as u8);
                p[2] = p[2].saturating_add((f * light as f32) as u8);
            }
        }
    }

    pub(super) fn bubbles(&mut self, (x, y): Point, w: i32, h: i32, count: i32, radius: i32) {
        for i in 0..count {
            let a = x + self.dice(i, x, w);
            let b = y + self.dice(y + i, x + i, h);
            let r = 1 + self.dice(a, b, radius);
            let power = 44 + self.dice(b, a, 121);
            if r > 1 {
                self.oval((a, b), r, r, 1, lit(95, power / 2));
            }
            self.rect(a - r / 2, b - r + 1, 1 + r / 3, 1, lit(152, power));
            if r > 2 {
                self.rect(a + 1, b + r - 1, 1, 1, lit(143, 68));
            }
        }
    }

    /// Rails and lamps reflected in broken ribbons on a wet floor.
    pub(super) fn gleam(&mut self, (x, y): Point, rx: i32, ry: i32, light: i32) {
        self.pool((x, y), rx * 2, ry * 2, 7, light / 3);
        for v in -ry..ry {
            let spread = 1. - (v as f32 / ry as f32).powi(2);
            for i in 0..4 {
                let a = self.dice(y + v, x + i, 2 * rx) - rx;
                let f = 1. - (a as f32 / rx as f32).abs();
                let power = (self.dice(x + v, i + a, light + 1) as f32 * spread * (0.25 + f)) as i32;
                let w = 1 + self.dice(i + x, v, rx / 2 + 1);
                if power > 9 {
                    self.rect(x + a - w / 2, y + v, w, 1, lit(23 + power / 2, power));
                }
            }
        }
    }

    pub(super) fn gear(&mut self, (x, y): Point, r: i32, teeth: i32, tone: i32) {
        let rim = (r / 6).max(2);
        let pitch = (TAU * r as f32 / teeth as f32) as i32;
        let at = |a: f32, radial: i32, tangent: i32| {
            let (s, c) = a.sin_cos();
            (
                x + (c * radial as f32 - s * tangent as f32).round() as i32,
                y + (s * radial as f32 + c * tangent as f32).round() as i32,
            )
        };
        for i in 0..8 {
            let a = TAU * i as f32 / 8.;
            self.line((x, y), at(a, r - rim / 2, 0), rim * 2 / 3, grey(tone));
            self.line(at(a, r / 5, -rim / 3), at(a, r - rim, -rim / 3), 1, grey(tone + 12));
        }
        for i in 0..teeth {
            let a = TAU * i as f32 / teeth as f32;
            let lit_side = (1. - a.sin()) * 0.5;
            let h = r + rim / 2;
            let pts = [
                at(a, r - rim / 2, -pitch / 4),
                at(a, h, -pitch / 5),
                at(a, h, pitch / 5),
                at(a, r - rim / 2, pitch / 4),
            ];
            self.poly(&pts, grey(tone + 3));
            self.path(&pts[..3], (r / 58).max(1), lit(tone + 13, (lit_side * 61.) as i32));
            self.line(pts[1], pts[2], 1, lit(tone + 19, (lit_side.powi(4) * 119.) as i32));
        }
        self.oval((x, y), r, r, rim, grey(tone));
        for (d, k) in [(0, lit(tone + 14, 10)), (3, grey(tone - 4)), (rim - 1, grey(tone + 9))] {
            self.oval((x, y), r - d, r - d, 1, k);
        }
        self.oval((x, y), r / 4, r / 4, 0, grey(tone + 7));
        self.oval((x, y), r / 5, r / 5, 0, grey(tone - 4));
        self.oval((x, y), r / 9, r / 9, 2, lit(tone + 18, 13));
        for i in 0..teeth {
            let p = at(TAU * i as f32 / teeth as f32, r - rim / 2, 0);
            self.rect(p.0, p.1, 2, 2, grey(tone + 18));
            let a = TAU * i as f32 / teeth as f32;
            let bevel = ((0.5 - 0.5 * a.sin()).powi(4) * 54.) as i32;
            self.line(at(a, r - 1, -pitch / 2), at(a, r - 1, pitch / 2), 1, lit(tone + 14, bevel));
        }
    }

    pub(super) fn chain(&mut self, (x, y): Point, end: i32, size: i32) {
        for v in (y..end).step_by((size * 4) as usize) {
            self.oval((x, v), size, size * 3 / 2, (size / 2).max(1), grey(9));
            self.rect(x - size / 3, v + size, size * 2 / 3 + 1, 2 * size, grey(10));
            self.rect(x + size - 1, v - size / 2, 1, size, lit(33, 21));
        }
    }

    pub(super) fn pipe(&mut self, points: &[Point], w: i32) {
        for (width, k) in [(w + 4, grey(6)), (w, lit(29, 9)), (w - 2, grey(15)), (w / 2, grey(9))] {
            if width > 0 {
                self.path(points, width, k);
            }
        }
        for pair in points.windows(2) {
            let [(x, y), (u, v)] = [pair[0], pair[1]];
            let n = (x - u).abs().max((y - v).abs());
            for i in (12..n).step_by((3 * w + 45) as usize) {
                let a = interpolate(x, u, i, n);
                let b = interpolate(y, v, i, n);
                let (dx, dy) = if (x - u).abs() < (y - v).abs() { (w / 2 + 4, 5) } else { (5, w / 2 + 4) };
                self.rect(a - dx, b - dy, dx * 2, dy * 2, grey(6));
                self.rect(a - dx, b - dy, dx * 2, 2, lit(28, 14));
                self.rect(a + dx - 2, b - dy, 2, dy * 2, lit(34, 16));
                self.rect(a - dx + 3, b - dy + 3, 2, 2, grey(42));
            }
        }
    }

    pub(super) fn lantern(&mut self, (x, y): Point, r: i32) {
        let iron = grey(9);
        self.pool((x, y), r * 5, r * 6, 12, 52);
        self.oval((x, y - r * 2), r / 4 + 1, r / 3 + 1, 1, lit(62, 39));
        self.poly(&[(x - r, y - r), (x - r / 3, y - r * 2), (x + r / 3, y - r * 2), (x + r, y - r)], iron);
        self.rect(x - r, y - r, 2 * r, 2 * r, lit(113, 109));
        self.rect(x - r + 2, y - r + 1, 2 * r - 4, r / 2, lit(54, 61));
        self.poly(&[(x - r / 2, y), (x, y - r + 2), (x + r / 2, y), (x, y + r - 2)], lit(203, 158));
        for dx in [-r, r] {
            self.rect(x + dx, y - r, 1 + r / 10, r * 2, grey(23));
        }
        self.pool((x, y), r * 3, r * 4, 6, 81);
        for v in [y - r, y + r, y + r + 5] {
            self.rect(x - r - 2, v - 1, r * 2 + 5, 4, iron);
            self.rect(x - r - 2, v - 1, r * 2 + 5, 1, lit(61, 48));
        }
    }

    /// A pleated silk membrane between two Bezier curves.
    pub(super) fn veil(&mut self, upper: [Point; 4], lower: [Point; 4], [s, f, _]: Ink) {
        const BANDS: i32 = 40;
        const STEPS: usize = 64;
        let rib = |j| {
            std::array::from_fn(|k| {
                let (a, b) = (upper[k], lower[k]);
                (interpolate(a.0, b.0, j, BANDS), interpolate(a.1, b.1, j, BANDS))
            })
        };
        // Each fold covers the remaining fabric, so rounding never opens a gap at a bend.
        let mut strip = [(0, 0); 2 * (STEPS + 1)];
        for (i, p) in strip.iter_mut().rev().take(STEPS + 1).enumerate() {
            *p = cubic(lower, i as f32 / STEPS as f32);
        }
        for j in 0..BANDS {
            let path = rib(j);
            for (i, p) in strip[..=STEPS].iter_mut().enumerate() {
                *p = cubic(path, i as f32 / STEPS as f32);
            }
            let q = (j as f32 + 0.5) / BANDS as f32;
            let fold = 0.5 + 0.5 * (q * 26. + 1.3).cos();
            let rim = (1. - q).powi(6) + 0.7 * q.powi(8);
            let stone = f32::from(s) * (0.64 + 0.30 * fold + 0.48 * rim);
            let fire = f32::from(f) * (0.13 + 0.19 * fold + 0.86 * rim);
            self.poly(&strip, lit(stone as i32, fire as i32));
        }
        for (j, shine) in [(0, 1.62), (4, 0.91), (8, 0.88), (17, 0.70), (27, 0.64), (37, 0.83), (BANDS, 1.22)] {
            self.curve(rib(j), 1, lit((f32::from(s) * shine) as i32, (f32::from(f) * shine) as i32));
        }
    }

    /// Local coordinates follow the spine from the lips to the caudal fin.
    /// Staggered scallops catch the rim independently of the body shading.
    pub(super) fn koi(&mut self, (x, y): Point, grain: f32) {
        for j in -216..58 {
            for i in -22..296 {
                let along = 0.886 * i as f32 - 0.464 * j as f32;
                let t = along / 298.;
                if !(0.0..1.).contains(&t) {
                    continue;
                }
                let arch = (t * TAU * 0.5).sin();
                let across = 0.464 * i as f32 + 0.886 * j as f32 + arch * 23.;
                let radius = (arch.sqrt() * (78. - 64. * t) + 15. * t.powi(6)) * (1. + 0.12 * (t * TAU).sin());
                let v = across / radius;
                if v.abs() >= 1. {
                    continue;
                }
                let edge = (1. - v.abs()) * radius;
                let row = across / 10.;
                let q = row.fract().abs() - 0.5;
                let scallop = (along / 12. + 0.5 * row.floor() + 1.52 * q * q).rem_euclid(1.);
                let scale = if t > 0.24 && t < 0.87 && scallop > 0.87 { 9 + self.dice(i / 8, j / 8, 48) } else { 0 };
                let flash = if self.dice(i, j, 79) < 3 && v < -0.32 { (87. * grain) as i32 } else { 0 };
                let rim = (1. - edge / 11.).max(0.).powi(2);
                let fire = 14. + (1. - v) * 7. + v * v * 44. + rim * 89. + (1. - t * 4.).max(0.) * 46.;
                let s = 37. + v.abs() * 17. + rim * 51. + t.powi(5) * 28.;
                self.rect(x + i, y + j, 1, 1, lit(s as i32 + flash, fire as i32 + scale + flash));
            }
        }
        self.curve([(x + 49, y - 65), (x + 79, y - 56), (x + 98, y - 23), (x + 66, y + 2)], 2, lit(80, 84));
        self.curve([(x + 44, y - 58), (x + 72, y - 52), (x + 84, y - 24), (x + 66, y - 4)], 1, lit(82, 55));
        self.curve([(x - 2, y), (x + 3, y - 1), (x + 17, y + 3), (x + 23, y + 10)], 2, lit(161, 147));
        self.curve([(x, y + 2), (x + 5, y + 5), (x + 12, y + 9), (x + 17, y + 9)], 1, lit(165, 139));
        let eye = (x + 39, y - 10);
        for (r, k) in [(9, lit(137, 103)), (8, lit(52, 42)), (7, grey(12)), (6, lit(39, 10)), (5, grey(6))] {
            self.oval(eye, r, r, 0, k);
        }
        self.rect(eye.0 - 3, eye.1 - 4, 2, 2, lit(189, 70));
        self.rect(eye.0 + 2, eye.1 + 3, 2, 1, lit(110, 80));
    }
}

#[test]
fn long_veil_keeps_continuous_coverage_between_the_edges() {
    let mut canvas = Canvas::new(619, DECK);
    let upper = [(60, 100), (360, 130), (660, 160), (960, 190)];
    canvas.veil(upper, upper.map(|(x, y)| (x, y + 150)), lit(86, 97));
    assert!((60..960).all(|x| canvas.pixels[idx(x, 220)][3] == DECK));
}
