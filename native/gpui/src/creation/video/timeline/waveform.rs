//! Source envelopes, before mixing. Match the signed, piecewise clock in creation/retime.ts.
use super::*;
use crate::creation::assets::waveform_canvas;
use std::{cell::{OnceCell, RefCell}, collections::VecDeque};

// creation/media.ts uses duration / WAVE_BINS even when a shorter stream ends early.
const WAVE_BINS: f64 = 256.;

pub(super) type Waves = RefCell<BTreeMap<String, Wave>>;

pub(super) struct Wave {
    asset: String,
    length: i64,
    timing: [Value; 4],
    envelope: Rc<Envelope>,
}

// Movement and trim apertures leave the source clock intact. AI resizes and
// release of a live trim can change that clock within the same revision.
fn cached_wave(waves: &Waves, key: &str, asset: &Value, timing: &Value, length: i64, rate: f64) -> Option<Rc<Envelope>> {
    let fields = ["stream", "offset", "speed", "speedKeys"].map(|k| &timing[k]);
    let mut waves = waves.borrow_mut();
    if let Some(wave) = waves.get(key) && wave.asset == id(asset) && wave.length == length
        && wave.timing.each_ref() == fields {
        return Some(wave.envelope.clone());
    }
    // A preview rebuild may supply the first samples without changing the revision.
    let envelope = Rc::new(Envelope::new(asset, timing, length, rate)?);
    waves.insert(key.to_owned(), Wave { asset: id(asset).to_owned(), length,
        timing: fields.map(Value::clone), envelope: envelope.clone() });
    Some(envelope)
}

struct Envelope {
    spans: Vec<SpeedSpan>,
    peaks: Vec<f64>,
    bins_per_frame: f64,
    columns: RefCell<Columns>,
}

// Keep the overlapping visible columns when panning. Canvas calls in increasing
// order, so the first request tells us which end of the strip to recycle.
#[derive(Default)]
struct Columns {
    aperture: (usize, i64, i64),
    first: usize,
    // Outer None is an unsampled column; an empty source range is cached too.
    values: VecDeque<Option<Option<f64>>>,
}

impl Columns {
    fn sample(&mut self, aperture: (usize, i64, i64), first: usize, i: usize,
        peak: impl FnOnce() -> Option<f64>) -> Option<f64> {
        if i == first {
            let shift = first.abs_diff(self.first);
            if self.aperture != aperture || shift >= self.values.len() {
                self.values.clear();
            } else if first < self.first {
                self.values.truncate(self.values.len() - shift);
                for _ in 0..shift { self.values.push_front(None); }
            } else {
                self.values.drain(..shift);
            }
            self.aperture = aperture;
            self.first = first;
        }
        let index = i - first;
        if index == self.values.len() { self.values.push_back(None); }
        *self.values[index].get_or_insert_with(peak)
    }
}

impl Envelope {
    fn new(asset: &Value, timing: &Value, length: i64, rate: f64) -> Option<Self> {
        let stream = frame(&timing["stream"]) as usize;
        let samples = rows(&asset["waveforms"][stream]);
        // Older projects only recorded the first stream.
        let samples = if stream == 0 && samples.is_empty() { rows(&asset["waveform"]) } else { samples };
        let seconds = asset["duration"].as_f64()?;
        if samples.is_empty() || seconds <= 0. { return None; }
        // Compact max tree: leaves retain exact source bins, even for a short stream.
        let mut peaks = vec![f64::NEG_INFINITY; samples.len() * 2];
        for (leaf, sample) in peaks[samples.len()..].iter_mut().zip(samples) {
            if let Some(value) = sample.as_f64() { *leaf = value; }
        }
        for i in (1..samples.len()).rev() { peaks[i] = peaks[2 * i].max(peaks[2 * i + 1]); }
        Some(Self { spans: speed_spans(timing, length), peaks, columns: Default::default(),
            bins_per_frame: WAVE_BINS / (seconds * rate) })
    }

    fn range_peak(&self, lo: usize, hi: usize) -> f64 {
        let n = self.peaks.len() / 2;
        let (mut left, mut right) = (n + lo.min(n), n + hi.min(n));
        let mut peak = f64::NEG_INFINITY;
        while left < right {
            if left & 1 == 1 { peak = peak.max(self.peaks[left]); left += 1; }
            if right & 1 == 1 { right -= 1; peak = peak.max(self.peaks[right]); }
            left /= 2;
            right /= 2;
        }
        peak
    }

    // A single visible column can cross several speed changes. Keep every peak in the
    // traversed ranges, and leave missing media blank rather than repeating the last bin.
    fn peak(&self, mut from: f64, end: f64) -> Option<f64> {
        let first = SpeedSpan::index_at(&self.spans, from);
        let mut peak = f64::NEG_INFINITY;
        for i in first..self.spans.len() {
            let span = &self.spans[i];
            let to = self.spans.get(i + 1).map_or(end, |next| next.at.min(end));
            let bin = |at: f64| {
                let n = span.source_at(at) * self.bins_per_frame;
                if (n - n.round()).abs() <= 1e-9 { n.round() } else { n }
            };
            let (a, b) = (bin(from), bin(to));
            peak = peak.max(self.range_peak(a.min(b).floor() as usize, a.max(b).ceil() as usize));
            if to == end { break; }
            from = to;
        }
        peak.is_finite().then_some(peak)
    }
}

impl CreationPanel {
    pub(super) fn audio_waveform(&self, geometry: &geometry::Geometry, track: &Value, clip: Option<&Value>, asset: &Value,
        rate: f64, height: f32, color: u32) -> Option<impl IntoElement + use<>> {
        if !audio(track) { return None; }
        let block = clip.unwrap_or(track);
        let (timing, length, offset) = if let Some(c) = clip {
            let (source, offset) = self.trim_clock(id(track), c)?;
            (source, duration(source), offset)
        } else {
            (&track["resultTiming"], duration(track), 0)
        };
        let envelope = cached_wave(geometry.waves(), id(block), asset, timing, length, rate)?;
        let length = duration(block);
        let first = OnceCell::new();
        let wave_height = if clip.is_some() { height - 30. } else { height - 18. };
        Some(waveform_canvas(color, wave_height, None, move |i, count| {
            let first = *first.get_or_init(|| i);
            envelope.columns.borrow_mut().sample((count, offset, length), first, i, || {
                let at = |n: usize| offset as f64 + n as f64 * length as f64 / count as f64;
                envelope.peak(at(i), at(i + 1))
            })
        }))
    }
}

#[test]
fn missing_preview_recovers_and_only_matching_clocks_reuse_columns() {
    let cache = Waves::default();
    let mut asset = json!({"id":"a", "duration":32});
    let timing = json!({"speed":-1});
    assert!(cached_wave(&cache, "c", &asset, &timing, 2, 8.).is_none());
    asset["waveform"] = json!([0.1, 0.8]);
    let wave = cached_wave(&cache, "c", &asset, &timing, 2, 8.).unwrap();
    assert_eq!(wave.peak(0., 1.), Some(0.8));
    let moved = json!({"start":60, "speed":-1});
    assert!(Rc::ptr_eq(&wave, &cached_wave(&cache, "c", &asset, &moved, 2, 8.).unwrap()));
    let short = cached_wave(&cache, "c", &asset, &moved, 1, 8.).unwrap();
    assert_eq!(short.peak(0., 1.), Some(0.1));
    let offset = json!({"offset":1});
    assert_eq!(cached_wave(&cache, "c", &asset, &offset, 1, 8.).unwrap().peak(0., 1.), Some(0.8));
}

#[test]
fn peak_tree_matches_every_exact_interval_of_an_odd_stream() {
    let asset = json!({"duration":32, "waveform":[0.9, null, null, 0.1, 0.6, 0.0, 0.8]});
    let samples = rows(&asset["waveform"]);
    let wave = Envelope::new(&asset, &json!({}), 10, 8.).unwrap();
    for lo in 0..10 {
        for hi in lo..=10 {
            let exact = samples.iter().take(hi).skip(lo).filter_map(Value::as_f64).reduce(f64::max);
            assert_eq!(wave.peak(lo as f64, hi as f64), exact, "{lo}..{hi}");
        }
    }
}

#[test]
fn visible_strip_reuses_overlap_and_invalidates_on_zoom_or_trim() {
    let mut columns = Columns::default();
    let mut draw = |key, first| {
        let mut misses = 0;
        for i in first..first + 4 {
            let expected = (i % 2 == 0).then_some(i as f64);
            assert_eq!(columns.sample(key, first, i, || { misses += 1; expected }), expected);
        }
        misses
    };
    let key = (200, 0, 100);
    assert_eq!(draw(key, 60), 4);
    assert_eq!(draw(key, 60), 0);
    assert_eq!(draw(key, 61), 1);
    assert_eq!(draw(key, 59), 2);
    assert_eq!(draw(key, 0), 4);
    assert_eq!(draw((100, 0, 100), 0), 4);
    assert_eq!(draw((100, 1, 100), 0), 4);
    assert_eq!(draw((100, 1, 99), 0), 4);
}

#[cfg(test)]
#[test]
fn actual_peaks_follow_subframes_turns_and_live_trim_apertures() {
    // A 32 s container at 8 fps: the first audio stream ends after eight of its 256 bins.
    let asset = json!({"duration":32, "waveform":[0.1,0.2,0.8,0.4,0.5,0.6,0.7,0.0]});
    let timing = json!({"offset":1.5,"speed":-0.5,"speedKeys":[{"at":3,"speed":2}]});
    let wave = Envelope::new(&asset, &timing, 6, 8.).unwrap();
    assert_eq!(wave.peak(0., 1.), Some(0.8)); // 3 → 2.5
    assert_eq!(wave.peak(2., 3.), Some(0.2)); // 2 → 1.5
    assert_eq!(wave.peak(2., 4.), Some(0.8)); // 2 → 1.5 → 3.5
    assert_eq!(wave.peak(4., 5.), Some(0.6));
    assert_eq!(wave.peak(6., 6.25), Some(0.));
    assert_eq!(wave.peak(6.25, 7.), None);
    assert!(Envelope::new(&asset, &json!({"stream":1}), 8, 8.).is_none());
    assert!(Envelope::new(&json!({"duration":1}), &timing, 8, 8.).is_none());
}

#[cfg(test)]
#[test]
fn each_clip_uses_its_own_stream_even_after_a_gap() {
    let asset = json!({"duration":32, "waveform":[0.1], "waveforms":[[0.2], null, [0.0, 0.7]]});
    let wave = |timing: Value| Envelope::new(&asset, &timing, 2, 8.);
    assert_eq!(wave(json!({})).unwrap().peak(0., 1.), Some(0.2));
    assert!(wave(json!({"stream":1})).is_none());
    let linked = wave(json!({"stream":2, "link":"picture", "speed":-1})).unwrap();
    assert_eq!(linked.peak(0., 1.), Some(0.7));
    assert_eq!(linked.peak(1., 2.), Some(0.));
    assert!(wave(json!({"stream":3})).is_none());
}
