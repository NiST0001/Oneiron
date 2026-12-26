//! Position keys use the clip's source clock. Sample the union of both axes;
//! a trim changes the visible interval, never the outgoing ease of a segment.
use super::*;
use gpui::PathBuilder;

fn time(key: &Value) -> i64 { frame(&key["at"]) }

pub(super) fn set_key(keys: &mut [Value], at: i64, value: f64) {
    if let Some(key) = keys.iter_mut().rev().find(|k| time(k) == at) {
        key["value"] = json!(value);
    }
}

fn segment(keys: &[Value], at: f64) -> (Option<&Value>, Option<&Value>) {
    let split = keys.partition_point(|k| time(k) as f64 <= at);
    (keys[..split].last(), keys.get(split))
}

pub(super) struct Motion {
    pub(super) current: Pose,
    lines: Vec<Vec<Pose>>,
    handles: Vec<(i64, Pose)>,
    cursor: f64,
}

impl Motion {
    pub(super) fn read(clip: &Value, cursor: i64, base: Pose, drag: Option<&Drag>) -> Option<Self> {
        if !base.keyed_x && !base.keyed_y { return None; }
        let mut axes = ["x", "y"].map(|name| rows(&clip["animation"][name]).to_vec());
        let mut pose = base;
        if let Some(drag) = drag {
            if let Adjustment::Key(at) = drag.mode {
                set_key(&mut axes[0], at, drag.preview.x);
                set_key(&mut axes[1], at, drag.preview.y);
            } else { pose = drag.preview; }
        }
        for axis in &mut axes { axis.sort_by_key(time); }
        let first = animation_origin(clip);
        let last = first + (duration(clip) - 1) as f64;
        let cursor = first + (cursor - start(clip)) as f64;
        let position = |at: f64| {
            let [x, y] = axes.each_ref().map(|keys| {
                let (a, b) = segment(keys, at);
                interpolate(a, b, at)
            });
            Pose { x: x.unwrap_or(pose.x), y: y.unwrap_or(pose.y), ..pose }
        };
        let mut times = axes.iter().flatten().map(time)
            .filter(|&at| (first..=last).contains(&(at as f64))).collect::<Vec<_>>();
        times.sort_unstable();
        times.dedup();
        let mut handles = Vec::new();
        let mut lines = Vec::new();
        let mut line = vec![position(first)];
        let mut from = first;
        for key in times.into_iter().map(Some).chain([None]) {
            let to = key.map_or(last, |n| n as f64);
            let target = position(to);
            if to > from {
                let segments = axes.each_ref().map(|keys| segment(keys, from));
                let curved = segments.iter().any(|(a, b)| b.is_some() && a.is_some_and(|k| matches!(label(&k["ease"]), "smooth" | "bezier")));
                let steps = if curved { 32 } else { 1 };
                for i in 1..steps { line.push(position(from + (to - from) * i as f64 / steps as f64)); }
                // End held axes at the old value. A jump has no traversed line.
                let mut end = target;
                for ((a, b), coord) in segments.into_iter().zip([&mut end.x, &mut end.y]) {
                    if let (Some(a), Some(b)) = (a, b) && a["ease"] == "hold" && time(b) as f64 == to {
                        *coord = a["value"].as_f64().unwrap_or(*coord);
                    }
                }
                line.push(end);
                if end != target {
                    lines.push(line);
                    line = vec![target];
                }
            }
            if let Some(at) = key {
                let [x, y] = axes.each_ref().map(|keys| segment(keys, to).0.is_some_and(|k| time(k) == at));
                // Only edit keys present at this time. Leave the interpolated axis intact.
                handles.push((at, Pose { keyed_x: x, keyed_y: y, ..target }));
            }
            from = to;
        }
        lines.push(line);
        Some(Self { current: position(cursor), lines, handles, cursor })
    }

    pub(super) fn overlay(self, sequence: Size<DevicePixels>, state: Gesture, owner: WeakEntity<CreationPanel>, palette: NativePalette) -> AnyElement {
        let ink = if palette == NativePalette::Contrast { 0xffffff } else { palette.colors().accent };
        let Self { current, lines, handles, cursor } = self;
        canvas(move |bounds, window, _| {
            let film = Frame::fit(bounds, sequence);
            let visible = film.bounds.intersect(&window.content_mask().bounds);
            let hits = handles.into_iter().filter_map(|(at, pose)| {
                let center = film.center(pose);
                let area = Bounds::centered_at(center, size(px(16.), px(16.))).intersect(&visible);
                (!area.is_empty()).then(|| (at, pose, center, window.insert_hitbox(area, HitboxBehavior::Normal)))
            }).collect::<Vec<_>>();
            (film, hits)
        }, move |_, (film, hits), window, cx| {
            window.with_content_mask(Some(gpui::ContentMask { bounds: film.bounds }), |window| {
                for (width, color) in [(3., 0), (1.5, ink)] {
                    let mut path = PathBuilder::stroke(px(width));
                    for line in &lines {
                        if line.len() < 2 { continue; }
                        path.move_to(film.center(line[0]));
                        for &pose in &line[1..] { path.line_to(film.center(pose)); }
                    }
                    if let Ok(path) = path.build() { window.paint_path(path, rgb(color)); }
                }
                let marker = |window: &mut Window, center, radius, color| {
                    let side = px(radius * 2.);
                    window.paint_quad(fill(Bounds::centered_at(center, size(side, side)), rgb(color)).corner_radii(px(radius)));
                };
                for (_, _, center, hit) in &hits {
                    window.set_cursor_style(if state.read(cx).is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand }, hit);
                    marker(window, *center, 5.5, 0);
                    marker(window, *center, 4., ink);
                }
                marker(window, film.center(current), 3., 0);
                marker(window, film.center(current), 2., 0xffffff);
            });
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || e.button != MouseButton::Left || e.modifiers.shift || e.modifiers.control { return; }
                let nearest = hits.iter().filter(|(_, _, _, hit)| hit.bounds.contains(&e.position) && hit.is_hovered_at(e.position, window))
                    .min_by_key(|(at, _, center, _)| {
                        let d = *center - e.position;
                        (d.x.as_f32().hypot(d.y.as_f32()).to_bits(), (*at as f64 - cursor).abs().to_bits())
                    });
                if let Some((at, pose, _, _)) = nearest
                    && owner.update(cx, |view, cx| view.can_place(window) && !view.settings_composing(window, cx)).unwrap_or(false) {
                    begin(&state, film, *pose, Adjustment::Key(*at), e, window, cx);
                }
            });
        }).absolute().inset_0().size_full().into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimmed_path_uses_outgoing_bezier_and_skips_hold_jumps() {
        let mut clip = json!({"start":10, "offset":2.5, "animationShift":1.5, "duration":5,
            "animation":{"x":[{"at":8,"value":80},{"at":0,"value":0,"ease":"bezier","curve":[0.5,0,0.5,0]}],
                "y":[{"at":4,"value":3,"ease":"hold"},{"at":6,"value":20}]}});
        let path = Motion::read(&clip, 10, Pose::read(&clip, 10), None).unwrap();
        assert_eq!(path.current.x, 10.);
        assert_eq!(path.handles.iter().map(|h| h.0).collect::<Vec<_>>(), [4, 6, 8]);
        assert_eq!(path.lines[0].last().unwrap().y, 3.);
        assert_eq!(path.lines[1][0].y, 20.);
        let film = Frame::fit(Bounds::new(Point::default(), size(px(320.), px(180.))), size(DevicePixels(640), DevicePixels(360)));
        let (at, pose) = path.handles[0];
        let edited = film.shifted(pose, point(px(5.), px(2.)), Adjustment::Key(at));
        assert_eq!(edited.changes(pose).collect::<Vec<_>>(), [("y", 7.)]);
        set_key(list(&mut clip["animation"], "y"), at, edited.y);
        assert_eq!(clip["animation"]["y"][0], json!({"at":4,"value":7.,"ease":"hold"}));
    }
}
