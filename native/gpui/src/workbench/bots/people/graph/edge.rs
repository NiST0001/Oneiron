use super::*;
use gpui::PathBuilder;

type Pos = Point<Pixels>;

pub(super) struct Edge {
    pub from: usize,
    pub to: usize,
    pub lift: f32,
    start: Pos,
    unit: Pos,
    length: f32,
    confirmed: bool,
    ended: bool,
}

fn length(p: Pos) -> f32 { p.x.as_f32().hypot(p.y.as_f32()) }

impl Edge {
    pub fn new(from: usize, to: usize, points: &[Pos], scale: f32, reciprocal: bool, status: &str) -> Self {
        let delta = points[to] - points[from];
        let distance = length(delta);
        let unit = delta * distance.max(1.).recip();
        let radius = |index| if index == 0 { 39. * scale } else { 25. * scale };
        let gap = if reciprocal { (7. * scale).min(7.) } else { 0. };
        let start = points[from] + unit * radius(from) + point(-unit.y, unit.x) * gap;
        Self { from, to, lift: 0., start, unit, length: distance - radius(from) - radius(to),
            confirmed: status == "confirmed", ended: status == "ended" }
    }

    fn distance(&self, at: Pos) -> f32 {
        let d = at - self.start;
        let t = d.x.as_f32() * self.unit.x.as_f32() + d.y.as_f32() * self.unit.y.as_f32();
        length(d - self.unit * t.min(self.length).max(0.))
    }

    pub fn paint(&self, origin: Pos, focus: f32, p: NativePalette, window: &mut Window) {
        if self.length < 1. { return; }
        let color = if p == NativePalette::Contrast { rgb(p.colors().text) } else {
            let tone = if self.confirmed { p.selection_ink() } else { p.colors().text };
            let base = if self.ended { 0.28 } else { 0.65 };
            rgb(tone).opacity(base * (1. - focus * 0.76) * (1. - self.lift) + self.lift)
        };
        let mut line = PathBuilder::stroke(px(1.25 + 1.45 * self.lift));
        let at = |t| origin + self.start + self.unit * t;
        let mut t = 0.;
        let dash = if self.ended { 2. } else { 7. };
        while t < self.length {
            line.move_to(at(t));
            line.line_to(at(if self.confirmed { self.length } else { (t + dash).min(self.length) }));
            if self.confirmed { break; }
            t += dash + 5.;
        }
        let tip = at(self.length * 0.76);
        let side = point(-self.unit.y, self.unit.x) * 4.;
        line.move_to(tip - self.unit * 7. + side);
        line.line_to(tip);
        line.line_to(tip - self.unit * 7. - side);
        if let Ok(path) = line.build() { window.paint_path(path, color); }
    }
}

pub(super) fn nearest(edges: &[Edge], at: Pos) -> Option<usize> {
    edges.iter().enumerate().map(|(i,e)| (i, e.distance(at))).filter(|(_,d)| *d < 6.)
        .min_by(|a,b| a.1.total_cmp(&b.1)).map(|(i,_)| i)
}
