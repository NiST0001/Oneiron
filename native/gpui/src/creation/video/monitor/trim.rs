//! A trim compares source pictures, independently of the program playhead.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
struct EndPoint {
    original: original::Original,
    pending: Option<(i64, Instant)>,
}

fn boundaries(original: &Value, first: i64, length: i64) -> [i64; 2] {
    let spans = speed_spans(original, duration(original));
    [first, first + length - 1].map(|at| spans[SpeedSpan::index_at(&spans, at as f64)].picture(at))
}

impl CreationPanel {
    pub(super) fn trim_pair(&self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let (key, _) = self.video.drag.as_ref()?.trimming()?;
        let lane = subject(seq, &self.video.track)?;
        let clip = find(&lane["clips"], key)?;
        let (original, first) = self.trim_clock(id(lane), clip)?;
        let asset = find(&self.data["project"]["assets"], label(&clip["assetId"]))?;
        if kind(asset) != "video" { return None; }
        let path = self.original_path(asset)?;
        let rate = asset["fps"].as_f64().unwrap_or(30.);
        let mut pair = div().flex().w_full().min_h_0().flex_1().gap_1();
        let endpoints = boundaries(original, first, duration(clip));
        for (side, at) in ["I", "O"].into_iter().zip(endpoints) {
            let target = (at as f64 * rate / fps(seq)).floor() as i64;
            let identity = format!("trim-{side}-{key}-{:?}", (&path, &asset["updatedAt"]));
            let state = window.use_keyed_state(identity, cx, |_, _| EndPoint::default());
            let body = state.update(cx, |state, cx| {
                let mut well = studio::media_well().min_h_0().min_w_0().flex_1();
                if state.pending.is_none_or(|(old, _)| old != target) {
                    state.pending = Some((target, Instant::now()));
                }
                if state.pending.unwrap().1.elapsed() < Duration::from_millis(110) {
                    window.request_animation_frame();
                } else {
                    if state.original.still != Some(target) { state.original.seek(target); }
                    if let Some(image) = state.original.picture(asset, &path, window, cx) {
                        well = well.child(image.element());
                    }
                }
                well.child(studio::caption(&format!("{side} · {at}"), self.palette).absolute().bottom_0())
            });
            pair = pair.child(body);
        }
        Some(pair)
    }
}

#[test]
fn trimmed_endpoints_use_signed_source_time() {
    let reverse = json!({"duration":4,"offset":2.5,"speed":-1});
    assert_eq!(boundaries(&reverse, 0, 4), [6, 3]);
    assert_eq!(boundaries(&reverse, 0, 2), [6, 5]);
    assert_eq!(boundaries(&reverse, -1, 5), [7, 3]);
    let turn = json!({"duration":6,"offset":1.5,"speed":-0.5,"speedKeys":[{"at":3,"speed":2}]});
    assert_eq!(boundaries(&turn, 4, 2), [3, 5]);
    assert_eq!(boundaries(&turn, 0, 3), [2, 1]);
    assert_eq!(boundaries(&turn, 0, 7), [2, 7]);
}
