//! The overview follows edit ranges, independently of ruler zoom and cursor motion.
use super::{Geometry, Lane, Marker, Rc};
use std::cell::Ref;

type Lanes = Rc<Vec<Rc<Lane>>>;
type Key = (f32, f32, i64);

pub(in crate::creation::video::timeline) struct Overview {
    key: Key,
    lanes: Lanes,
    edges: [Vec<i32>; 2],
    // Logical left, width and opacity for video and audio respectively.
    pub bars: [Vec<(f32, f32, f32)>; 2],
    pub flags: Vec<(f32, u32)>,
}

impl Geometry {
    pub(in crate::creation::video::timeline) fn overview(&self, width: f32, dpi: f32, length: i64) -> Ref<'_, Overview> {
        let key = (width, dpi, length);
        let mut cache = self.overview.borrow_mut();
        if cache.as_ref().is_none_or(|o| o.key != key) {
            *cache = Some(Overview::new(key, &self.markers));
        }
        cache.as_mut().unwrap().update(&self.lanes);
        drop(cache);
        Ref::map(self.overview.borrow(), |o| o.as_ref().unwrap())
    }
}

impl Overview {
    fn new(key: Key, markers: &[Marker]) -> Self {
        let (width, dpi, length) = key;
        let pixels = width * dpi;
        let columns = pixels.ceil() as usize;
        // Markers are sorted. Opaque flags in the same column keep the last painted color.
        let mut flags = Vec::new();
        let mut previous = None;
        for (at, color, ..) in markers {
            let x = *at as f64 * pixels as f64 / length as f64;
            let left = (x.round() as usize).min(columns.saturating_sub(1));
            if previous == Some(left) { flags.pop(); }
            flags.push((left as f32 / dpi, *color));
            previous = Some(left);
        }
        Self { key, flags, lanes: Default::default(), bars: Default::default(),
            edges: [(); 2].map(|_| vec![0; columns + 1]) }
    }

    // Update difference counts only for changed rows, including inserted or removed lanes.
    fn update(&mut self, lanes: &Lanes) {
        if Rc::ptr_eq(&self.lanes, lanes) { return; }
        let (width, dpi, length) = self.key;
        let x = |frame: i64| frame as f64 * (width * dpi) as f64 / length as f64;
        let mut dirty = [false; 2];
        for i in 0..self.lanes.len().max(lanes.len()) {
            let (old, new) = (self.lanes.get(i), lanes.get(i));
            if let (Some(a), Some(b)) = (old, new) && Rc::ptr_eq(a, b) { continue; }
            for (row, delta) in [(old, -1), (new, 1)] {
                let Some(row) = row else { continue };
                let band = row.sound as usize;
                dirty[band] = true;
                let edges = &mut self.edges[band];
                let columns = edges.len() - 1;
                for &(first, end, _) in row.groups.iter().flatten() {
                    let left = x(first);
                    let width = (x(end - first) - dpi as f64).max(dpi as f64);
                    edges[(left.round() as usize).min(columns.saturating_sub(1))] += delta;
                    edges[((left + width).round() as usize).min(columns)] -= delta;
                }
            }
        }
        self.lanes = lanes.clone();
        for (band, changed) in dirty.into_iter().enumerate() {
            if !changed { continue; }
            let spans = &mut self.bars[band];
            spans.clear();
            let (mut start, mut depth) = (0, 0);
            for (end, &change) in self.edges[band].iter().enumerate() {
                if change == 0 { continue; }
                if depth > 0 {
                    spans.push((start as f32 / dpi, (end - start) as f32 / dpi, 1. - 0.44_f32.powi(depth)));
                }
                depth += change;
                start = end;
            }
        }
    }
}

#[test]
fn dense_clips_merge_by_lane_and_keep_stacked_opacity() {
    let mut clips = vec![(0, 1, 1); 500];
    clips.extend([(10, 11, 11), (20, 21, 21)]);
    let video = Rc::new(Lane { sound: false, groups: [clips, vec![]], length: 21 });
    let audio = Rc::new(Lane { sound: true, groups: [vec![(0, 30, 30)], vec![]], length: 30 });
    let mut overview = Overview::new((10., 1., 100), &[]);
    overview.update(&Rc::new(vec![video.clone(), audio.clone()]));
    assert_eq!(overview.bars[0], [(0., 1., 1.), (1., 2., 0.56)]);
    assert_eq!(overview.bars[1], [(0., 2., 0.56)]);
    overview.update(&Rc::new(vec![audio.clone()]));
    assert!(overview.bars[0].is_empty());
    assert_eq!(overview.bars[1], [(0., 2., 0.56)]);
    overview.update(&Rc::new(vec![video, audio]));
    assert_eq!(overview.bars[0], [(0., 1., 1.), (1., 2., 0.56)]);
}

#[test]
fn marker_columns_follow_device_pixels_and_keep_last_color() {
    let markers = [0, 1, 4, 99].map(|at| (at, at as u32, String::new(), String::new()));
    assert_eq!(Overview::new((10., 1., 100), &markers).flags, [(0., 4), (9., 99)]);
    assert_eq!(Overview::new((10., 2., 100), &markers).flags, [(0., 1), (0.5, 4), (9.5, 99)]);
}
