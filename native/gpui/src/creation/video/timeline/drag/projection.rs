//! The frame shown during a drag and the edits submitted on release share one projection.
use super::*;

pub(in crate::creation::video::timeline) struct Preview {
    delta: i64,
    destination: Option<Destination>,
    track: String,
    pointer: Pointer,
    scale: bool,
    pub(super) result: Result<(Rc<Value>, Vec<Value>, i64), String>,
    // The previous RowBand may still own its frame. Keep the destination with each buffer.
    spare: Option<(Rc<Value>, Option<Destination>)>,
    affected: Option<Affected>,
}

enum Affected {
    Move { plan: clips::MovePlan, source: usize, at: i64 },
    Trim(Vec<usize>),
}

impl Affected {
    fn lanes(&self) -> &[usize] {
        match self { Self::Move { plan, .. } => &plan.lanes, Self::Trim(lanes) => lanes }
    }
}

// Rewind in place while the original stable sort order survives. A crossing or a
// lane change needs the original row again, even if the next starts happen to tie.
fn rewind_move(lane: &mut Value, source: &Value) -> bool {
    for group in ["clips", "generations"] {
        let old = rows(&source[group]);
        let items = lane.get_mut(group).and_then(Value::as_array_mut).map(Vec::as_mut_slice).unwrap_or_default();
        if items.len() != old.len() { return false; }
        for (block, prior) in items.iter_mut().zip(old) {
            if id(block) != id(prior) { return false; }
            if block["start"] != prior["start"] { block["start"] = prior["start"].clone(); }
        }
    }
    true
}

impl Drag {
    pub(in crate::creation::video::timeline) fn projected_delta(&self) -> Option<i64> {
        if self.delta == 0 { return None; }
        let preview = self.preview.take()?;
        let delta = preview.result.as_ref().ok().and_then(|(_, _, cursor)| {
            let Target::Block { edge, .. } = self.target else { return None };
            match edge {
                Edge::Body => {
                    let Affected::Move { at, .. } = preview.affected.as_ref()? else { return None };
                    Some(cursor - at)
                }
                // The tail cursor is the last included frame; the guide marks the cut after it.
                Edge::Head | Edge::Tail => Some(cursor + i64::from(edge == Edge::Tail) - self.edges.first()?),
            }
        });
        self.preview.set(Some(preview));
        delta.filter(|d| *d != 0)
    }

    // Only projections with stable lane indices can skip comparing untouched lanes.
    pub(in crate::creation::video::timeline) fn changed_lanes(&self, seq: &Rc<Value>) -> Option<Vec<usize>> {
        let preview = self.preview.take()?;
        let changed = (|| {
            let (frame, ..) = preview.result.as_ref().ok()?;
            if !Rc::ptr_eq(seq, frame) { return None; }
            let mut lanes = preview.affected.as_ref()?.lanes().to_vec();
            match &preview.destination {
                Some(Destination::Insert { .. }) => return None,
                Some(Destination::Lane(key)) => lanes.push(rows(&seq["tracks"]).iter().position(|t| id(t) == key)?),
                None => {}
            }
            Some(lanes)
        })();
        self.preview.set(Some(preview));
        changed
    }

    // Selection, links and source revision stay fixed throughout the gesture. Ripple edits
    // can reach arbitrary downstream groups, so keep their full projection path.
    pub(super) fn source_lane<'a>(&mut self, seq: &'a Value, track: &str) -> Option<&'a Value> {
        if let Some(cached) = self.preview.get_mut() && cached.track == track
            && let Some(Affected::Move { source, .. }) = &cached.affected {
            return rows(&seq["tracks"]).get(*source);
        }
        owner(seq, track)
    }

    fn affected_lanes(&self, original: &Value, ui: &VideoState) -> Option<Affected> {
        let Target::Block { clip, edge } = &self.target else { return None };
        let tracks = rows(&original["tracks"]);
        if *edge == Edge::Body {
            let source = tracks.iter().position(|t| owns(t, &ui.track))?;
            let lane = &tracks[source];
            let block = match clip {
                Some(key) => find(&lane["clips"], key)?,
                None => find(&lane["generations"], &ui.track).unwrap_or(lane),
            };
            return Some(Affected::Move { plan: clips::MovePlan::new(original, &self.ids), source, at: start(block) });
        }
        if ui.desk.pointer == Pointer::Ripple { return None; }
        let track = subject(original, &ui.track)?;
        let link = match clip {
            Some(key) => find(&track["clips"], key)?["link"].as_str(),
            None => (kind(track) == "aiVideo").then_some(ui.track.as_str()),
        };
        Some(Affected::Trim(tracks.iter().enumerate().filter_map(|(i, t)| {
            (owns(t, &ui.track) || link.is_some_and(|l| rows(&t["clips"]).iter().any(|c| c["link"] == l))).then_some(i)
        }).collect()))
    }

    fn projection_reset(&self, original: &Value, seq: &mut Value, affected: &[usize], previous: Option<Destination>) {
        let source = rows(&original["tracks"]);
        let tracks = list(seq, "tracks");
        let destination = match previous {
            Some(Destination::Insert { index, .. }) => { tracks.remove(index); None }
            Some(Destination::Lane(key)) => source.iter().position(|t| id(t) == key),
            None => None,
        };
        for &i in affected {
            let lane = &mut tracks[i];
            // Media trims overwrite ranges absolutely. AI trims also rewrite nested markers.
            let reusable = match self.target {
                Target::Block { edge: Edge::Body, .. } => rewind_move(lane, &source[i]),
                Target::Block { clip: Some(_), .. } => blocks(lane).map(id).eq(blocks(&source[i]).map(id)),
                _ => false,
            };
            if !reusable { *lane = source[i].clone(); }
        }
        if let Some(i) = destination && affected.binary_search(&i).is_err() {
            tracks[i] = source[i].clone();
        }
    }

    pub(super) fn projection(&self, original: &Value, ui: &VideoState) -> Preview {
        let mut spare = None;
        let mut reuse = None;
        let cached = self.preview.take().filter(|p| p.track == ui.track && p.pointer == ui.desk.pointer && p.scale == ui.scale);
        let affected = if let Some(cached) = cached {
            if cached.delta == self.delta && cached.destination == self.destination { return cached; }
            if let Some(lanes) = &cached.affected && let Ok((frame, _, _)) = cached.result {
                let released = match Rc::try_unwrap(frame) {
                    Ok(seq) => Some((seq, cached.destination)),
                    Err(frame) => {
                        spare = Some((frame, cached.destination));
                        cached.spare.and_then(|(frame, to)| Some((Rc::try_unwrap(frame).ok()?, to)))
                    }
                };
                if let Some((mut seq, to)) = released {
                    self.projection_reset(original, &mut seq, lanes.lanes(), to);
                    reuse = Some(seq);
                }
            }
            cached.affected
        } else { self.affected_lanes(original, ui) };
        let result = self.project_from(original, ui, reuse.unwrap_or_else(|| original.clone()), affected.as_ref())
            .map(|(seq, edits, cursor)| (Rc::new(seq), edits, cursor));
        Preview { delta: self.delta, destination: self.destination.clone(), track: ui.track.clone(),
            pointer: ui.desk.pointer, scale: ui.scale, result, spare, affected }
    }

    pub(in crate::creation::video) fn preview(&self, original: &Value, ui: &VideoState) -> Option<Rc<Value>> {
        if (self.delta == 0 && self.destination.is_none()) || matches!(self.target, Target::Seek | Target::Marquee { .. } | Target::Asset(_)) { return None; }
        let preview = self.projection(original, ui);
        let seq = preview.result.as_ref().ok().map(|(seq, _, _)| seq.clone());
        self.preview.set(Some(preview));
        seq
    }

    #[cfg(test)]
    pub(in crate::creation::video::timeline) fn project(&self, original: &Value, ui: &VideoState) -> Result<(Value, Vec<Value>, i64), String> {
        self.project_from(original, ui, original.clone(), self.affected_lanes(original, ui).as_ref())
    }

    fn project_from(&self, original: &Value, ui: &VideoState, mut seq: Value, affected: Option<&Affected>) -> Result<(Value, Vec<Value>, i64), String> {
        let Some(Affected::Move { plan, at, .. }) = affected else {
            if matches!(self.target, Target::Block { edge: Edge::Body, .. }) { return Err(crate::i18n::tr("请选择片段").into()); }
            return self.project_detail(original, ui, seq);
        };
        let delta = plan.aligned_delta(original, self.delta, false);
        let to = self.destination.as_ref().map(Destination::key);
        let mut edits = Vec::new();
        if let Some(Destination::Insert { index, lane }) = &self.destination {
            // Keep source indices stable until all linked blocks have moved.
            list(&mut seq, "tracks").push(lane.clone());
            edits.push(json!({"op":"track.add","args":{"id":id(lane),"kind":kind(lane),"index":index}}));
        }
        clips::apply_move(&mut seq, plan, delta, to)?;
        if let Some(Destination::Insert { index, .. }) = &self.destination {
            list(&mut seq, "tracks")[*index..].rotate_right(1);
        }
        edits.push(clips::edit("clips.move", &self.ids, Some(delta), to));
        Ok((seq, edits, at + delta))
    }
}
