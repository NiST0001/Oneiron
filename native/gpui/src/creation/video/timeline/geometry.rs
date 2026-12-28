use super::*;
use std::{cell::RefCell, rc::Weak};

mod overview;

type Marker = (i64, u32, String, String);
pub(in crate::creation::video) type GeometryCache = RefCell<Option<Rc<Geometry>>>;

// Shared by the original sequence, drag projections and the pending drop. Never hold
// a strong sequence reference here: projection_reset recycles released JSON buffers.
struct Shared {
    assets: BTreeMap<String, usize>,
    waves: waveform::Waves,
    composition_end: i64,
}

pub(in crate::creation::video) struct Geometry {
    source: Weak<Value>,
    changed: Option<Vec<usize>>,
    palette: (bool, u32),
    shared: Rc<Shared>,
    pub(in crate::creation::video) length: i64,
    pub(super) markers: Rc<Vec<Marker>>,
    overview: Rc<RefCell<Option<overview::Overview>>>,
    lanes: Rc<Vec<Rc<Lane>>>,
}

struct Lane {
    sound: bool,
    groups: [Vec<(i64, i64, i64)>; 2], // start, end, furthest end so far
    length: i64,
}

impl Lane {
    fn project(track: &Value, prior: Option<&Rc<Self>>) -> Rc<Self> {
        let sound = audio(track);
        let groups = ["clips", "generations"].map(|key| rows(&track[key]));
        let empty = groups.iter().all(|items| items.is_empty());
        if let Some(old) = prior && old.sound == sound && (!empty || old.length == end(track))
            && groups.iter().zip(&old.groups).all(|(items, cached)| items.len() == cached.len()
                && items.iter().zip(cached).all(|(item, &(at, to, _))| start(item) == at && duration(item) == to - at)) {
            return old.clone();
        }
        let mut length = if empty { end(track) } else { 0 };
        let groups = groups.map(|items| {
            let mut far = 0;
            let ranges = items.iter().map(|item| {
                let at = start(item);
                let to = at + duration(item);
                far = far.max(to);
                (at, to, far)
            }).collect();
            length = length.max(far);
            ranges
        });
        Rc::new(Self { sound, groups, length })
    }
}

impl Geometry {
    pub(super) fn visible(&self, row: usize, group: usize, scale: f64, clip: Bounds<Pixels>) -> Range<usize> {
        let items = &self.lanes[row].groups[group];
        let stop = items.partition_point(|&(at, ..)| x_at(at, scale) < clip.right().as_f32());
        // End times can overlap. Keep any crossing block and the minimum two-pixel face.
        let first = items[..stop].partition_point(|&(_, _, far)| x_at(far, scale) + 2. <= clip.left().as_f32());
        first..stop
    }

    pub(super) fn asset(&self, key: &str) -> Option<usize> { self.shared.assets.get(key).copied() }
    pub(super) fn waves(&self) -> &waveform::Waves { &self.shared.waves }
}

impl CreationPanel {
    pub(in crate::creation) fn invalidate_video_previews(&mut self) {
        if let Some(g) = self.video.geometry.get_mut() { g.waves().borrow_mut().clear(); }
    }

    pub(in crate::creation::video) fn geometry(&self, seq: &Rc<Value>) -> Rc<Geometry> {
        let contrast = self.palette == NativePalette::Contrast;
        let accent = if contrast { crate::theme::WHITE } else { self.palette.colors().accent };
        let palette = (contrast, accent);
        // In-clip handles edit volume, fades and storyboard data, never lane ranges.
        let seq = if self.video.drag.as_ref().is_some_and(|d| matches!(d.target, Target::Mark(..))) {
            self.pending_drop().or_else(|| self.video.snapshot.as_ref().map(|s| &s.sequence)).unwrap_or(seq)
        } else { seq };
        let mut cache = self.video.geometry.borrow_mut();
        let prior = cache.as_ref();
        let same = prior.is_some_and(|g| g.source.as_ptr() == Rc::as_ptr(seq));
        let styled = prior.filter(|g| g.palette == palette);
        if same && let Some(g) = styled { return g.clone(); }
        let shared = prior.map(|g| g.shared.clone()).unwrap_or_else(|| Rc::new(Shared {
            assets: rows(&self.data["project"]["assets"]).iter().enumerate().map(|(i, a)| (id(a).to_owned(), i)).collect(),
            waves: Default::default(),
            composition_end: rows(&seq["compositions"]).iter().map(end).max().unwrap_or_default(),
        }));
        let changed = if self.video.snapshot.as_ref().is_some_and(|s| Rc::ptr_eq(&s.sequence, seq)) {
            Some(Vec::new())
        } else { self.video.drag.as_ref().and_then(|drag| drag.changed_lanes(seq)) };
        let lanes = if let Some(g) = prior && same {
            g.lanes.clone()
        } else {
            Rc::new(rows(&seq["tracks"]).iter().enumerate().map(|(i, t)| {
                // Revisit both the old and new destination when crossing lanes.
                if let Some(g) = prior && let (Some(old), Some(new)) = (&g.changed, &changed)
                    && !old.contains(&i) && !new.contains(&i) {
                    return g.lanes[i].clone();
                }
                Lane::project(t, prior.and_then(|g| g.lanes.get(i)))
            }).collect())
        };
        let markers = styled.map(|g| g.markers.clone()).unwrap_or_else(|| {
            let mut markers: Vec<_> = rows(&seq["markers"]).iter().map(|m| {
                let color = if contrast { accent } else { crate::theme::label_rgb(label(&m["color"])).unwrap_or(accent) };
                (frame(&m["at"]), color, id(m).to_owned(), label(&m["name"]).to_owned())
            }).collect();
            markers.sort_by_key(|m| m.0);
            Rc::new(markers)
        });
        let geometry = Rc::new(Geometry {
            length: lanes.iter().fold(shared.composition_end, |length, lane| length.max(lane.length)),
            source: Rc::downgrade(seq), changed, palette, shared, markers, lanes,
            overview: styled.map(|g| g.overview.clone()).unwrap_or_default(),
        });
        *cache = Some(geometry.clone());
        geometry
    }
}

#[cfg(test)]
#[test]
fn moves_share_static_data_but_reproject_lanes_and_reset_on_revision() {
    let mut panel = CreationPanel::new(Default::default());
    panel.data["project"] = json!({"id":"p", "revision":1, "assets":[{"id":"music"}],
        "sequences":[{"id":"s", "compositions":[{"duration":15}], "tracks":[
            {"id":"a", "kind":"audio", "clips":[{"id":"c", "start":0, "duration":10}]},
            {"id":"b", "kind":"audio", "clips":[]}, {"id":"v", "kind":"video", "duration":12}
        ]}]});
    panel.sync_video_position();
    let seq = panel.video_snapshot().unwrap();
    let base = panel.geometry(&seq);
    assert_eq!(base.length, 15);
    let mut projected = (*seq).clone();
    projected["tracks"][0]["clips"] = json!([]);
    projected["tracks"][1]["clips"] = json!([{"id":"c", "start":12, "duration":10}]);
    let projected = Rc::new(projected);
    let moved = panel.geometry(&projected);
    assert!(Rc::ptr_eq(&base.shared, &moved.shared));
    assert!(Rc::ptr_eq(&base.lanes[2], &moved.lanes[2]));
    assert_eq!(moved.length, extent(&projected));
    assert_eq!(base.overview(22., 1., 22).bars[1], [(0., 9., 0.56)]);
    assert_eq!(moved.overview(22., 1., 22).bars[1], [(12., 9., 0.56)]);
    assert_eq!(base.overview(22., 1., 22).bars[1], [(0., 9., 0.56)]);
    assert!(Rc::try_unwrap(projected).is_ok());
    panel.data["project"]["revision"] = json!(2);
    panel.data["project"]["assets"] = json!([]);
    let next = panel.video_snapshot().unwrap();
    assert!(panel.geometry(&next).asset("music").is_none());
}

#[test]
fn playback_extent_follows_the_displayed_sequence_and_reuses_cursor_only_frames() {
    let mut panel = CreationPanel::new(Default::default());
    panel.data["project"] = json!({"id":"p", "revision":1, "sequences":[{
        "id":"s", "compositions":[{"duration":20}], "tracks":[
            {"id":"empty", "duration":24},
            {"id":"v", "clips":[{"start":4,"duration":5}], "generations":[{"start":12,"duration":18}]}
        ]
    }]});
    panel.sync_video_position();
    let seq = panel.video_snapshot().unwrap();
    let base = panel.geometry(&seq);
    assert_eq!(base.length, 30);
    panel.video.cursor = 29;
    assert!(Rc::ptr_eq(&base, &panel.geometry(&seq)));
    let mut trim = (*seq).clone();
    trim["tracks"][1]["generations"][0]["duration"] = json!(6);
    let trim = Rc::new(trim);
    assert_eq!(panel.geometry(&trim).length, 24);
    assert_eq!(panel.geometry(&seq).length, extent(&seq));
}

#[test]
fn earlier_overlapping_clip_stays_in_view() {
    let lane = Lane::project(&json!({"clips":[{"start":0,"duration":80},{"start":4,"duration":2},{"start":100,"duration":8}]}), None);
    assert_eq!(lane.groups[0], [(0,80,80),(4,6,80),(100,108,108)]);
}
