use super::*;

fn sweep(seq: &Value, scale: f64, mut ids: Vec<String>, lanes: impl Iterator<Item = (usize, Bounds<Pixels>, f32)>) -> Vec<String> {
    let mut groups = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for (i, local, height) in lanes {
        let lane = &seq["tracks"][i];
        if lane["locked"] == true || lane["linkedTrackId"].is_string() { continue; }
        for block in blocks(lane) {
            if block_bounds(block, scale, height).intersects(&local) {
                ids.push(id(block).to_owned());
                if let Some(group) = block["groupId"].as_str() { groups.insert(group); }
            }
        }
    }
    if !groups.is_empty() {
        ids.extend(rows(&seq["tracks"]).iter().flat_map(blocks)
            .filter(|c| c["groupId"].as_str().is_some_and(|g| groups.contains(g)))
            .map(|c| id(c).to_owned()));
    }
    ids.retain(|key| seen.insert(key.clone()));
    ids
}

#[test]
fn sweep_keeps_prior_picks_and_expands_groups_across_lanes_once() {
    let seq = json!({"tracks":[
        {"clips":[{"id":"a","start":10,"duration":10,"groupId":"set"},{"id":"b","start":30,"duration":8}]},
        {"generations":[{"id":"g","start":15,"duration":12}]},
        {"locked":true,"clips":[{"id":"locked","start":12,"duration":12}]},
        {"clips":[{"id":"mate","start":75,"duration":5,"groupId":"set"}]}
    ]});
    let rect = Bounds::from_corners(point(px(30.), px(4.)), point(px(60.), px(25.)));
    let ids = sweep(&seq, 2., vec!["prior".into(), "a".into()], (0..3).map(|i| (i, rect, LANE)));
    assert_eq!(ids, ["prior", "a", "g", "mate"]);
}

impl CreationPanel {
    pub(in crate::creation::video::timeline) fn blank_press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(seq) = self.clip_sequence() else { return };
        let Some(view) = &self.video.lanes else { return };
        let track = view.at(event.position).map(|i| id(&seq["tracks"][i])).unwrap_or_default().to_owned();
        let target = if self.video.desk.pointer == Pointer::Select {
            Target::Marquee { origin: event.position, area: None, track: track.clone(), additive: event.modifiers.shift }
        } else { Target::Seek };
        window.prevent_default();
        self.begin_drag(&track, target, event, cx);
    }

    pub(super) fn update_marquee(&mut self, mut drag: Drag, pointer: Point<Pixels>, release: bool) {
        let Target::Marquee { origin, area, track, additive } = &mut drag.target else { return };
        let Some(seq) = self.clip_sequence() else { return };
        let Some(view) = &self.video.lanes else { return };
        let scale = self.video.pixels_per_second() / fps(seq);
        let delta = pointer - *origin;
        if area.is_some() || delta.x.abs().max(delta.y.abs()) >= px(4.) {
            let rect = Bounds::from_corners(
                point(origin.x.min(pointer.x), origin.y.min(pointer.y)),
                point(origin.x.max(pointer.x) + px(1.), origin.y.max(pointer.y) + px(1.)),
            ).intersect(&view.clip);
            *area = Some(Bounds::new(rect.origin - view.grid.bounds(0).origin, rect.size));
            let base = if *additive { self.selected_clip_ids(seq) } else { vec![] };
            drag.ids = sweep(seq, scale, base, view.visible.clone().filter_map(|i| {
                let row = view.grid.bounds(i);
                row.intersects(&rect).then(|| (i, Bounds::new(rect.origin - row.origin, rect.size), row.size.height.as_f32()))
            }));
            if release { self.form[CLIPS]["ids"] = json!(drag.ids); }
        } else if release {
            let cursor = drag.anchor + snap_shift(&drag.points, drag.anchor, scale).unwrap_or(0);
            if *additive { self.form[CLIPS]["ids"] = json!(self.selected_clip_ids(seq)); }
            else { self.clear_clip_selection(); }
            if !track.is_empty() { self.video.track = track.clone(); }
            self.video.seek(cursor);
        }
        if !release { self.video.drag = Some(drag); }
    }
}
