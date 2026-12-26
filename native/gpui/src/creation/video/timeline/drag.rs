//! Pointer capture, asset placement and the shared preview/commit projection.
use super::*;
use crate::controls::slider::{SliderInput, capture_pointer};
use gpui::canvas;

#[cfg(test)]
mod tests;

// Keep display and image-drop hit testing on the same AI row split.
// The two drop gestures share one face. Only the pointer position distinguishes them.
fn drop_split(height: f32) -> f32 { (height * 28. / LANE).round().max(24.) }

impl AssetDrag {
    fn new(source: &Value) -> Self {
        let version_track = ai(source).then(|| id(source).to_owned());
        let key = if ai(source) { label(&source["selectedId"]) } else { id(source) };
        Self { key: key.to_owned(), version_track }
    }

    fn conversion(&self, target: &str, at: i64) -> Option<Value> {
        Some(command(self.version_track.as_deref()?, "version.convert",
            json!({"assetId":self.key, "targetTrackId":target, "start":at})))
    }
}

fn placement(track: &Value, asset: &str, raw: i64, snapped: i64, upper: bool) -> Option<(i64, Placement)> {
    if track["locked"] == true || track["linkedTrackId"].is_string() { return None; }
    if asset == "image" && let Some(g) = generation_at(track, raw) {
        return placement(g, asset, raw, snapped, upper);
    }
    if kind(track) == "aiVideo" && asset == "image" {
        let at = if contains(track, snapped) { snapped } else { raw };
        return contains(track, at).then_some((at, if upper { Placement::CutFrame } else { Placement::Frame }));
    }
    (lane_kind(kind(track)) == lane_kind(asset) && !ai(track)).then_some((snapped, Placement::Clip))
}

fn marker_time(group: &str, m: &Value) -> i64 {
    if group == "shots" { start(m) } else { frame(&m["at"]) }
}

mod marquee;

pub(super) fn key_times(block: &Value) -> impl Iterator<Item = i64> + '_ {
    let origin = animation_origin(block).round() as i64;
    let animation = block["animation"].as_object().into_iter().flat_map(|a| a.values());
    let effects = rows(&block["effects"]).iter().map(|e| &e["keys"]);
    let keys = animation.chain(effects).flat_map(rows).map(move |k| frame(&k["at"]) - origin);
    let speed = rows(&block["speedKeys"]).iter().map(|k| frame(&k["at"]));
    keys.chain(speed).filter(move |at| (0..duration(block)).contains(at))
}

pub(super) fn snap_points(seq: &Value) -> Vec<i64> {
    gesture_points(seq, &[], None, Vec::new())
}

// Collect stationary anchors once, before the press moves the playhead. Excluding
// objects (not frame numbers) keeps coincident anchors on other lanes available.
fn gesture_points(seq: &Value, moving: &[String], mark: Option<(&str, &str)>, mut points: Vec<i64>) -> Vec<i64> {
    let links: BTreeSet<_> = clips::members(seq, moving).filter_map(|(_, c)| clips::link(c)).collect();
    let ids: BTreeSet<_> = moving.iter().map(String::as_str).collect();
    points.push(0);
    points.extend(rows(&seq["markers"]).iter().map(|m| frame(&m["at"])));
    for part in rows(&seq["captions"]).iter().chain(rows(&seq["compositions"])) {
        points.extend([start(part), end(part)]);
        points.extend(rows(&part["cuts"]).iter().map(|cut| start(part) + frame(&cut["at"])));
    }
    for lane in rows(&seq["tracks"]) {
        for block in blocks(lane).chain(ai(lane).then_some(lane)) {
            if ids.contains(id(block)) || clips::link(block).is_some_and(|k| links.contains(k)) { continue; }
            let base = start(block);
            points.extend([base, end(block)]);
            for group in ["shots", "frames", "cues"] {
                for m in rows(&block[group]) {
                    if mark == Some((group, id(m))) { continue; }
                    let at = marker_time(group, m);
                    if at >= duration(block) { continue; }
                    points.push(base + at);
                    if duration(m) > 0 { points.push(base + (at + duration(m)).min(duration(block))); }
                }
            }
            points.extend(key_times(block).map(|at| base + at));
        }
    }
    points.sort_unstable();
    points.dedup();
    points
}

// Clip-local handles use the same marker capture as storyboard points. Their key
// identifies a media clip and their values are saved with its inspector fields.
impl Target {
    pub(super) fn clip_handle(&self) -> bool {
        matches!(self, Self::Mark("fadeIn" | "fadeOut" | "volume", _))
    }
}

pub(super) fn fade_length(c: &Value, field: &str) -> i64 {
    let trimmed = if field == "fadeIn" { "fadeInElapsed" } else { "fadeOutTail" };
    (frame(&c[field]) - frame(&c[trimmed])).clamp(0, duration(c))
}

pub(super) fn volume_travel(height: f32) -> f32 { height - 20. }

pub(super) fn volume_scale(c: &Value) -> f64 { c["volume"].as_f64().unwrap_or(1.).max(2.) }

fn snap_shift(points: &[i64], at: i64, px_per_frame: f64) -> Option<i64> {
    let index = points.partition_point(|&n| n < at);
    points[index.saturating_sub(1)..(index + 1).min(points.len())].iter().map(|&n| n - at)
        .min_by_key(|d| d.abs()).filter(|d| d.abs() as f64 * px_per_frame <= 8.)
}

type Projection = Result<(Rc<Value>, Vec<Value>, i64), String>;

// Target, selection, snap points and source revision are fixed for one gesture.
pub(super) struct Preview {
    delta: i64,
    destination: Option<Destination>,
    track: String,
    pointer: Pointer,
    scale: bool,
    result: Projection,
}

impl Drag {
    fn land(&mut self, seq: &Value, ui: &VideoState, point: Point<Pixels>) -> bool {
        let Some(view) = &ui.lanes else { return false };
        let Some(source) = owner(seq, &ui.track) else { return false };
        if let Some(index) = view.insertion(point, self.origin_y) {
            match &mut self.destination {
                Some(Destination::Insert { index: at, .. }) => *at = index,
                _ => self.destination = Some(Destination::Insert {
                    index, lane: new_track(lane_kind(kind(source)), 0, 0),
                }),
            }
            return true;
        }
        let Some(row) = view.at(point).and_then(|i| rows(&seq["tracks"]).get(i)) else { return false };
        if audio(source) != audio(row) || row["locked"] == true { return false; }
        self.destination = (id(source) != id(row)).then(|| Destination::Lane(id(row).to_owned()));
        true
    }

    fn projection(&self, original: &Value, ui: &VideoState) -> Preview {
        if let Some(cached) = self.preview.take() && cached.delta == self.delta && cached.destination == self.destination
            && cached.track == ui.track && cached.pointer == ui.desk.pointer && cached.scale == ui.scale {
            return cached;
        }
        let result = self.project(original, ui).map(|(seq, edits, cursor)| (Rc::new(seq), edits, cursor));
        Preview { delta: self.delta, destination: self.destination.clone(), track: ui.track.clone(),
            pointer: ui.desk.pointer, scale: ui.scale, result }
    }

    pub(in crate::creation::video) fn preview(&self, original: &Value, ui: &VideoState) -> Option<Rc<Value>> {
        if (self.delta == 0 && self.destination.is_none()) || matches!(self.target, Target::Seek | Target::Marquee { .. } | Target::Asset(_)) { return None; }
        let preview = self.projection(original, ui);
        let seq = preview.result.as_ref().ok().map(|(seq, _, _)| seq.clone());
        self.preview.set(Some(preview));
        seq
    }

    // Derive the preview and the single undo step from the same range.
    pub(super) fn project(&self, original: &Value, ui: &VideoState) -> Result<(Value, Vec<Value>, i64), String> {
        let mut seq = original.clone();
        let track = subject_mut(&mut seq, &ui.track).ok_or(crate::i18n::tr("请选择轨道"))?;
        if let Target::Block { clip, edge: Edge::Body } = &self.target {
            let block = match clip {
                Some(key) => find(&track["clips"], key).ok_or(crate::i18n::tr("请选择片段"))?,
                None => track,
            };
            let at = start(block);
            let first = self.edges.iter().copied().min().unwrap_or(at);
            let delta = clips::aligned_delta(original, &self.ids, self.delta.max(-first), first, false);
            let to = self.destination.as_ref().map(Destination::key);
            let mut edits = Vec::new();
            if let Some(Destination::Insert { index, lane }) = &self.destination {
                list(&mut seq, "tracks").insert(*index, lane.clone());
                edits.push(json!({"op":"track.add","args":{"id":id(lane),"kind":kind(lane),"index":index}}));
            }
            clips::move_preview(&mut seq, &self.ids, delta, to)?;
            edits.push(clips::edit("clips.move", &self.ids, Some(delta), to));
            return Ok((seq, edits, at + delta));
        }
        let shift = |n: i64| (n + self.delta).max(0);
        let (op, args, cursor) = match &self.target {
            Target::Seek | Target::Marquee { .. } | Target::Asset(_) => unreachable!(),
            Target::Block { clip: Some(key), edge } => {
                let c = find(&track["clips"], key).ok_or(crate::i18n::tr("请选择片段"))?;
                let (mut at, mut length) = (start(c), duration(c));
                let ripple = ui.desk.pointer == Pointer::Ripple;
                let image = self.still || kind(track) == "image";
                let retimed = c["speed"].is_number() || !rows(&c["speedKeys"]).is_empty();
                let offset = c["offset"].as_f64().unwrap_or_default();
                match edge {
                    Edge::Body => unreachable!(),
                    Edge::Tail => length = shift(length).max(1),
                    Edge::Head => {
                        let room = if ripple { self.delta.abs() } else { at };
                        let room = if image || retimed { room } else { room.min(offset.floor() as i64) };
                        let delta = self.delta.clamp(-room, length - 1);
                        at += delta;
                        length -= delta;
                    }
                }
                let mut args = json!({"id":key,"start":at,"duration":length});
                // Let retimeRange own the exact source phase and any turns across the cut.
                let delta = at - start(c);
                let preview_offset = if retimed { None } else if let Some(n) = c["offset"].as_i64() {
                    args["offset"] = json!(if image { 0 } else { n + delta });
                    Some(args["offset"].clone())
                } else { Some(json!(if image { 0. } else { offset + delta as f64 })) };
                if ripple { at = start(c); }
                set_range(&mut seq, &ui.track, Some(key), at, length, preview_offset)?;
                let cursor = if *edge == Edge::Tail { at + length - 1 } else { at };
                if ripple {
                    let edits = ripple::trim(original, &mut seq, &ui.track, key, *edge, args)?;
                    return Ok((seq, edits, cursor));
                }
                ("clip.trim", args, cursor)
            }
            Target::Block { clip: None, edge } => {
                let edit = {
                    let head = *edge == Edge::Head;
                    let raw = if head { (duration(track) - self.delta).clamp(1, end(track)) }
                        else { shift(duration(track)).max(1) };
                    let length = if self.snap { snap_track_duration(original, track, raw) } else { snap_duration(original, raw) };
                    let scale = ui.scale || self.scale_key;
                    resize_track(track, length, scale, head)?;
                    let mut args = json!({"duration":length,"scale":scale,"snap":false});
                    if head { args["head"] = json!(true); }
                    ("track.resize", args, if head { start(track) } else { end(track) - 1 })
                };
                if kind(track) == "aiVideo" {
                    let (at, length) = (start(track), duration(track));
                    set_range(&mut seq, &ui.track, None, at, length, None)?;
                }
                edit
            }
            Target::Mark(field, key) if self.target.clip_handle() => {
                let c = list(track, "clips").iter_mut().find(|c| id(c) == key.as_str())
                    .ok_or(crate::i18n::tr("请选择片段"))?;
                if *field == "volume" {
                    let old = c["volume"].as_f64().unwrap_or(1.);
                    let value = ((old * 100.).round() + self.delta as f64).clamp(0., volume_scale(c) * 100.) / 100.;
                    if value != old { c["volume"] = json!(value); }
                } else {
                    let head = *field == "fadeIn";
                    let old = fade_length(c, field);
                    let value = (old + if head { self.delta } else { -self.delta }).clamp(0, duration(c));
                    if value != old {
                        c[*field] = json!(value);
                        c.as_object_mut().unwrap().remove(if head { "fadeInElapsed" } else { "fadeOutTail" });
                    }
                }
                return Ok((seq, vec![], ui.cursor));
            }
            Target::Mark(group, key) => {
                let (op, pos) = match *group {
                    "shots" => ("shot.set", "start"), "frames" => ("frame.set", "at"), _ => ("cue.set", "at"),
                };
                let last = duration(track) - 1;
                let marks = list(track, group);
                let Some(index) = marks.iter().position(|m| id(m) == key.as_str()) else { return Err(crate::i18n::tr("标记已移除").into()) };
                let new = shift(frame(&marks[index][pos])).min(last);
                if *group != "cues" && marks.iter().any(|m| id(m) != key.as_str() && frame(&m[pos]) == new) {
                    return Err(crate::i18n::tr("该帧已有标记").into());
                }
                marks[index][pos] = json!(new);
                marks.sort_by_key(|m| frame(&m[pos]));
                (op, json!({"id":key,(pos):new}), start(track) + new)
            }
        };
        Ok((seq, vec![command(&ui.track, op, args)], cursor))
    }
}

impl CreationPanel {
    fn begin_drag(&mut self, t: &str, target: Target, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if !self.ready() { return; }
        let Some(seq) = self.clip_sequence() else { return };
        let anchor = self.video.time_at(event.position.x, fps(seq)).max(0);
        let mut cursor = anchor;
        let track = subject(seq, t);
        let locked = owner(seq, t).is_some_and(|track| track["locked"] == true || track["linkedTrackId"].is_string());
        let marquee = matches!(target, Target::Marquee { .. });
        let mut target = if locked && !marquee { Target::Seek } else { target };
        let snap = self.video.snap && !event.modifiers.alt;
        let scale_key = event.modifiers.control || event.modifiers.platform;
        let cut = !marquee && !t.is_empty() && !locked && !target.clip_handle() && (event.modifiers.shift || (!scale_key && self.video.desk.pointer == Pointer::Cut
            && matches!(target, Target::Block { edge: Edge::Body, .. })));
        let mut edges = Vec::new();
        let mut ids = Vec::new();
        let mut toggle = false;
        let mut still = false;
        let handle = target.clip_handle();
        if let Some(t) = track {
            match &mut target {
                Target::Mark(field, key) if handle => {
                    let Some(c) = find(&t["clips"], key) else { return };
                    cursor = anchor.clamp(start(c), end(c) - 1);
                    ids.push(key.clone());
                    match *field {
                        "fadeIn" => edges.push(start(c) + fade_length(c, field)),
                        "fadeOut" => edges.push(end(c) - fade_length(c, field)),
                        _ => (),
                    }
                }
                Target::Mark(group, key) => {
                    if let Some(mark) = find(&t[*group], key) {
                        cursor = start(t) + marker_time(group, mark);
                        edges.push(cursor);
                    }
                }
                Target::Block { clip, edge } => {
                    let block = clip.as_deref().and_then(|key| find(&t["clips"], key)).unwrap_or(t);
                    cursor = cursor.min(end(block) - 1).max(start(block));
                    still = self.is_still(t, block);
                    let key = id(block);
                    toggle = !event.modifiers.shift && scale_key;
                    if !toggle && clip.is_some() && *edge == Edge::Body && self.video.desk.pointer == Pointer::Ripple && !self.generated_sound(block) {
                        *edge = if cursor - start(block) < end(block) - cursor { Edge::Head } else { Edge::Tail };
                    }
                    ids = self.selected_clip_ids(seq);
                    if toggle {
                        if let Some(i) = ids.iter().position(|k| k == key) { ids.remove(i); }
                        else { ids.push(key.to_owned()); }
                    } else if *edge == Edge::Body {
                        ids = clips::pick(seq, block, ids);
                    } else {
                        ids = vec![key.to_owned()];
                    }
                    if !toggle && ids.len() > 1 && *edge == Edge::Body {
                        for (_, c) in clips::members(seq, &ids) { edges.extend([start(c), end(c)]); }
                    } else {
                        if *edge != Edge::Tail { edges.push(start(block)); }
                        if *edge != Edge::Head { edges.push(end(block)); }
                    }
                }
                Target::Seek | Target::Marquee { .. } | Target::Asset(_) => ()
            }
        }
        let points = if snap && !cut && !toggle && !matches!(target, Target::Mark("volume", _)) {
            let mut extra = Vec::new();
            if !marquee && !matches!(target, Target::Seek) { extra.push(self.video.cursor); }
            if let Some(range) = self.marked_interval(extent(seq)) { extra.extend([range.first, range.last + 1]); }
            let mark = match &target { Target::Mark(group, key) => Some((*group, key.as_str())), _ => None };
            gesture_points(seq, if handle { &[] } else { &ids }, mark, extra)
        } else { vec![] };
        if matches!(target, Target::Seek) {
            cursor += snap_shift(&points, anchor, self.video.pixels_per_second() / fps(seq)).unwrap_or(0);
        }
        if !marquee && let Some(t) = track {
            self.video.track = id(t).to_owned();
            self.form[CLIPS]["ids"] = if cut || (!handle && !matches!(target, Target::Block { .. })) {
                Value::Null
            } else { json!(ids) };
        }
        if !marquee && !matches!(target, Target::Asset(_)) { self.video.seek(cursor); }
        if cut {
            self.cut_at_cursor(None, true, cx);
        } else if !toggle {
            self.video.drag = Some(Drag { target, anchor, origin_y: event.position.y, delta: 0, destination: None, still, snap, scale_key, points, edges, ids, preview: Cell::default(), revision: self.data["project"]["revision"].clone() });
        }
        if !t.is_empty() { cx.stop_propagation(); }
        cx.notify();
    }

    pub(in crate::creation::video) fn video_asset_source<E: Styled + InteractiveElement>(&self, handle: E, source: &Value, cx: &mut Context<Self>) -> E {
        if !self.ready() { return handle; }
        let asset = AssetDrag::new(source);
        handle.cursor_pointer().on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
            if !this.ready() { return; }
            if let Some(owner) = asset.version_track.as_deref() {
                if this.sequence().is_some_and(|s| rows(&s["tracks"]).iter().any(|t|
                    t["locked"] == true && rows(&t["clips"]).iter().any(|c| c["link"] == owner))) { return; }
            } else {
                window.prevent_default();
                this.video.asset = asset.key.clone();
            }
            this.begin_drag("", Target::Asset(asset.clone()), event, cx);
        }))
    }

    pub(super) fn asset_drop(&self, seq: &Value, position: Point<Pixels>) -> Option<(usize, i64, Placement)> {
        let drag = self.video.drag.as_ref()?;
        let Target::Asset(source) = &drag.target else { return None };
        let lanes = self.video.lanes.as_ref()?;
        let index = lanes.at(position)?;
        let row = lanes.grid.bounds(index);
        let upper = position.y - row.top() < px(drop_split(row.size.height.as_f32()));
        let track = rows(&seq["tracks"]).get(index)?;
        let asset = find(&self.data["project"]["assets"], &source.key)?;
        let raw = self.video.time_at(position.x, fps(seq)).max(0);
        let scale = self.video.pixels_per_second() / fps(seq);
        let snapped = raw + snap_shift(&drag.points, raw, scale).unwrap_or(0);
        let (mut at, action) = placement(track, kind(asset), raw, snapped, upper)?;
        if action == Placement::Clip && source.version_track.is_none() {
            at = insertion_time(track, at, asset_length(seq, asset));
        }
        Some((index, at, action))
    }

    fn release_asset(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(drag) = &self.video.drag else { return false };
        let Target::Asset(asset) = &drag.target else { return false };
        let asset = asset.clone();
        let landing = self.sequence().and_then(|seq| {
            let (index, at, action) = self.asset_drop(seq, position)?;
            let lane = &seq["tracks"][index];
            let target = if action == Placement::Clip { lane } else { generation_at(lane, at)? };
            Some((id(target).to_owned(), at, action))
        });
        let current = self.ready() && self.data["project"]["revision"] == drag.revision;
        // A release back on the version button still belongs to its normal selection click.
        let allow_click = current && landing.is_none() && (asset.version_track.is_some() || cx.has_active_drag());
        self.video.drag = None;
        if current && let Some((track, at, action)) = landing {
            self.video.track = track;
            self.video.seek(at);
            match action {
                Placement::Clip => {
                    if let Some(edit) = asset.conversion(&self.video.track, at) {
                        self.form[CLIPS]["ids"] = Value::Null;
                        self.timeline_batch(vec![edit], cx);
                    } else { self.place_asset(cx); }
                }
                Placement::Frame | Placement::CutFrame => self.cut_at_cursor(Some(&asset.key), action == Placement::CutFrame, cx),
            }
        }
        cx.notify();
        !allow_click
    }

    fn drag_input(&mut self, input: SliderInput, pointer: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if matches!(input, SliderInput::Release(_)) && self.release_asset(pointer, cx) { return true; }
        let Some(mut drag) = self.video.drag.take() else { return false };
        if !self.ready() || self.page != CreationPage::Video || self.data["project"]["revision"] != drag.revision {
            return false;
        }
        if matches!(drag.target, Target::Asset(_)) && input != SliderInput::Cancel {
            self.video.drag = Some(drag);
            cx.notify();
            return true;
        }
        let Some(seq) = self.clip_sequence() else { return false };
        let x = match input {
            SliderInput::Preview(x) | SliderInput::Release(x) => x,
            SliderInput::Cancel => { cx.notify(); return true; }
        };
        if matches!(drag.target, Target::Marquee { .. }) {
            self.update_marquee(drag, pointer, matches!(input, SliderInput::Release(_)));
            cx.notify();
            return true;
        }
        if matches!(drag.target, Target::Block { edge: Edge::Body, .. }) && !drag.land(seq, &self.video, pointer) {
            drag.delta = 0;
            drag.destination = None;
            if matches!(input, SliderInput::Preview(_)) { self.video.drag = Some(drag); }
            cx.notify();
            return true;
        }
        let position = self.video.time_at(x, fps(seq));
        let scale = self.video.pixels_per_second() / fps(seq);
        drag.delta = position - drag.anchor;
        if matches!(drag.target, Target::Seek) {
            self.video.seek(position + snap_shift(&drag.points, position, scale).unwrap_or(0));
        } else {
            if let Target::Mark("volume", key) = &drag.target {
                let Some(c) = subject(seq, &self.video.track).and_then(|t| find(&t["clips"], key)) else { return false };
                let travel = volume_travel(self.video.desk.lane_height() - 7.);
                drag.delta = (((drag.origin_y - pointer.y).as_f32() / travel) as f64 * 100. * volume_scale(c)).round() as i64;
            } else if drag.delta != 0 && !matches!(drag.target, Target::Block { clip: None, edge: Edge::Head | Edge::Tail }) {
                drag.delta += drag.edges.iter().filter_map(|at| snap_shift(&drag.points, at + drag.delta, scale))
                    .min_by_key(|d| d.abs()).unwrap_or(0);
            }
            if matches!(input, SliderInput::Release(_)) && drag.delta == 0 && drag.destination.is_none() && drag.ids.len() > 1
                && let Target::Block { clip, .. } = &drag.target {
                // Collapse temporary multi-selection, retaining the saved group.
                let key = clip.as_deref().unwrap_or(&self.video.track);
                if let Some(block) = owner(seq, &self.video.track).and_then(|t| blocks(t).find(|c| id(c) == key)) {
                    self.form[CLIPS]["ids"] = json!(clips::pick(seq, block, vec![]));
                }
            } else if matches!(input, SliderInput::Release(_)) && (drag.delta != 0 || drag.destination.is_some()) {
                match drag.projection(seq, &self.video).result {
                    Ok((preview, edits, cursor)) if *preview != *seq => {
                        // A generation owns its selection across lanes; media uses the destination lane.
                        if let Some(to) = &drag.destination && matches!(drag.target, Target::Block { clip: Some(_), .. }) {
                            self.video.track = to.key().to_owned();
                        }
                        self.video.seek(cursor);
                        if drag.target.clip_handle() {
                            self.video_save(Rc::unwrap_or_clone(preview), cx);
                        } else {
                            self.timeline_batch(edits, cx);
                            self.video.pending_drop = Some(preview);
                        }
                    }
                    Ok(_) => (),
                    Err(error) => self.error = Some(error),
                }
            }
        }
        if matches!(input, SliderInput::Preview(_)) { self.video.drag = Some(drag); }
        cx.notify();
        true
    }

    pub(super) fn time_grab(&self, area: Div, key: &str, target: Target, cx: &mut Context<Self>) -> Div {
        let key = key.to_owned();
        area.on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            window.prevent_default();
            let pick = if target.clip_handle() && (e.modifiers.shift || e.modifiers.control || e.modifiers.platform)
                && let Target::Mark(_, clip) = &target {
                Target::Block { clip: Some(clip.clone()), edge: Edge::Body }
            } else { target.clone() };
            this.begin_drag(&key, pick, e, cx);
        }))
    }

    pub(in crate::creation::video) fn video_gestures(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        canvas(|_, _, _| (), move |_, _, window, _| {
            capture_pointer(window, move |input, pointer, cx| {
                weak.update(cx, |view, cx| {
                    if view.video.desk.resize(input, pointer.y) || view.scrub_program(input) {
                        cx.notify();
                        true
                    } else { view.drag_input(input, pointer, cx) }
                }).unwrap_or(false)
            });
        }).absolute().inset_0()
    }
}
