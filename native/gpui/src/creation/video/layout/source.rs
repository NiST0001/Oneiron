//! Preview the selected original without changing the program transport or clip selection.
use super::*;
use monitor::{Interval, original::Original};
use gpui::{ObjectFit, StyledImage, img};

pub(super) const MIN_WIDTH: f32 = 268.;

pub(super) fn width(room: f32) -> f32 { (room * 0.5).min(room - MIN_MONITOR) }

#[derive(Default)]
struct Source {
    original: Original,
    suspended: bool,
    first: i64,
    last: Option<i64>,
}

impl Source {
    fn range(&self) -> Option<Interval> {
        self.last.map(|last| Interval { first: self.first, last })
    }

    fn position(&self, rate: f64, end: i64) -> i64 {
        self.original.still.unwrap_or_else(|| (self.original.player.result_pts * rate).round() as i64).clamp(0, end - 1)
    }

    fn set_active(&mut self, active: bool, video: bool, rate: f64, end: i64) {
        let suspend = !active;
        if self.suspended == suspend { return; }
        self.suspended = suspend;
        if suspend {
            if video && (self.original.player.playing() || self.original.player.surface(0).is_some()) {
                self.original.still = Some(self.position(rate, end));
            }
            self.original.player.stop();
        } else if let Some(at) = self.original.still {
            self.original.seek(at);
        }
    }

    fn play(&mut self) {
        let range = self.range();
        let at = self.original.still.filter(|&at| at >= self.first && self.last.is_none_or(|last| at <= last));
        if !at.is_some_and(|at| self.original.player.resume_matching(at, range)) {
            self.start(at.unwrap_or(self.first), range);
        }
    }

    fn start(&mut self, at: i64, range: Option<Interval>) {
        self.original.still = Some(at);
        self.original.player.start(at, range);
    }

    fn pause(&mut self, rate: f64, end: i64) {
        if let Some(at) = self.original.still {
            // Pausing an unprimed play visit would leave the old picture on screen.
            self.original.seek(at);
        } else {
            self.original.still = Some(self.position(rate, end));
            self.original.player.pause();
        }
    }

    fn adjust(&mut self, key: &str, rate: f64, end: i64) {
        let at = self.position(rate, end);
        let old = self.range();
        match key {
            "in" => {
                self.first = at;
                self.last = self.last.filter(|&last| last >= at);
            }
            "out" => {
                self.last = Some(at);
                self.first = self.first.min(at);
            }
            "reset" => { self.first = 0; self.last = None; return self.original.seek(0); }
            _ => return self.original.seek((at + if key == "prev" { -1 } else { 1 }).clamp(0, end - 1)),
        }
        // The decoder captures the loop at launch. Apply changed marks immediately.
        let range = self.range();
        if old != range && self.original.player.playing() { self.start(at, range); }
    }
}

impl CreationPanel {
    pub(super) fn source_monitor(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let panel = pane(p, cx).min_h_0().overflow_hidden();
        let mut header = style::actions().gap_1().child(studio::heading(crate::i18n::tr("源监视器")));
        let Some(asset) = find(&self.data["project"]["assets"], &self.video.asset) else {
            return panel.child(header).child(studio::caption(crate::i18n::tr("从素材栏选择视频、图片或音频"), p));
        };
        let Some(path) = self.original_path(asset) else {
            return panel.child(header).child(studio::caption(crate::i18n::tr("素材缺失"), p));
        };
        let mut well = studio::media_well().min_h_0().flex_1();
        let mut detail = label(&asset["name"]).to_owned();
        if let Some(seconds) = asset["duration"].as_f64() { detail = format!("{seconds:.2} s · {detail}"); }
        let mut error = None;
        let mut trim=None;
        match kind(asset) {
            "image" => well = well.child(img(path).size_full().object_fit(ObjectFit::Contain)
                .with_fallback(|| div().child(crate::i18n::tr("原图读取失败")).into_any_element())),
            "audio" | "video" => {
                // The visit owns both the decoder and its atlas. Hiding the panel, changing
                // sequences or replacing the original drops the visit through GPUI.
                let key = format!("video-source-{:?}", (&self.video.project, &self.video.sequence, id(asset), &path, &asset["updatedAt"]));
                let active = self.enabled && self.wire.scope().active;
                let audio = kind(asset) == "audio";
                let src_rate = asset["fps"].as_f64().unwrap_or(30.);
                let end = (asset["duration"].as_f64().unwrap_or(0.) * src_rate).round().max(1.) as i64;
                let visit = window.use_keyed_state(key, cx, |_, _| {
                    let mut source = Source::default();
                    if !audio && asset["thumbnail"].is_null() { source.original.seek(0); }
                    source
                });
                let (picture, playing) = window.with_id("video-source-display", |window| visit.update(cx, |source, cx| {
                    source.set_active(active, !audio, src_rate, end);
                    let original = &mut source.original;
                    let frame = original.picture(asset, &path, window, cx);
                    error = original.error.clone();
                    (frame, original.player.playing())
                }));
                let title = if !playing { crate::i18n::tr("播放") } else if audio { crate::i18n::tr("停止") } else { crate::i18n::tr("暂停") };
                if !audio && let Some(seq)=self.sequence() {
                    let source=visit.read(cx);
                    let frame = source.position(src_rate, end);
                    let first=source.first;
                    let last=source.last.unwrap_or(end-1);
                    let mut bar=style::actions().gap_1();
                    for (key,title) in [("prev","‹"),("next","›"),("in","I"),("out","O"),("reset","↺")] {
                        let weak=visit.downgrade();
                        bar=bar.child(self.action(format!("source-{key}"),title,window,cx,move|_,cx|{
                            let _ = weak.update(cx, |source, _| source.adjust(key, src_rate, end));
                        }).px_1().text_size(type_px(15.)));
                    }
                    if let Some(lane) = owner(seq, &self.video.track).filter(|t| kind(t) == "video" && t["locked"] != true) {
                        let track = id(lane).to_owned();
                        let asset_id = id(asset).to_owned();
                        bar=bar.child(self.action("source-insert",&crate::tr_format!("插入选段","Insert range"),window,cx,move|this,cx|{
                            let Some(seq) = this.sequence() else { return; };
                            let Some(lane) = find(&seq["tracks"], &track) else { return; };
                            let Some(asset) = find(&this.data["project"]["assets"], &asset_id) else { return; };
                            let ratio = fps(seq) / src_rate;
                            let total = asset_length(seq, asset);
                            let offset = ((first as f64 * ratio).round() as i64).min(total - 1);
                            let span = (((last + 1) as f64 * ratio).round() as i64).min(total);
                            let duration = (span - offset).max(1);
                            let start = insertion_time(lane, this.video.cursor, duration);
                            this.timeline_batch(vec![command(&track,"clip.add",json!({"assetId":asset_id,"start":start,"offset":offset,"duration":duration}))],cx);
                        }).px_1().text_size(type_px(15.)));
                    }
                    detail=format!("{frame} · {first}–{last} · {detail}");
                    trim=Some(bar);
                }
                let visit = visit.downgrade();
                header = header.child(self.action("video-source-play", title, window, cx, move |_, cx| {
                    let _ = visit.update(cx, |source, _| {
                        source.original.error = None;
                        if audio { source.original.player.toggle_result(); }
                        else if source.original.player.playing() { source.pause(src_rate, end); }
                        else { source.play(); }
                    });
                }));
                if let Some(frame) = picture { well = well.child(frame.element()); }
                else if audio { well = well.child(assets::waveform(rows(&asset["waveform"]), p.colors().text, 64.)); }
                else if let Some(poster) = asset["thumbnail"].as_str() {
                    well = well.child(img(std::path::Path::new(poster)).size_full().object_fit(ObjectFit::Contain));
                }
            }
            _ => return panel.child(header).child(studio::caption(&detail, p)),
        }
        panel.child(header).child(well).children(trim).child(studio::caption(error.as_deref().unwrap_or(&detail), p).truncate())
    }
}

#[test]
fn source_keeps_unprimed_play_target_and_adopts_a_frame_queued_at_pause() {
    let mut source = Source::default();
    source.original.player.result_pts = 2. / 30.;
    source.original.seek(8);
    source.play();
    source.pause(30., 20);
    assert_eq!(source.original.player.requested_start(), Some(8));
    source.play();
    source.set_active(false, true, 30., 20);
    source.set_active(true, true, 30., 20);
    assert_eq!(source.original.player.requested_start(), Some(8));
    source.play();
    source.original.player.result_pts = 10. / 30.;
    source.original.delivered(30.);
    source.pause(30., 20);
    source.original.player.result_pts = 11. / 30.;
    source.original.delivered(30.);
    source.adjust("in", 30., 20);
    assert_eq!(source.first, 11);
    source.play();
    assert_eq!(source.original.player.requested_start(), Some(11));
}

#[test]
fn source_reopens_the_requested_still_or_last_played_frame_after_focus_returns() {
    let mut source = Source::default();
    source.original.seek(8);
    for expected in [8, 12] {
        source.set_active(false, true, 30., 20);
        assert_eq!(source.original.player.requested_start(), None);
        source.set_active(true, true, 30., 20);
        assert_eq!(source.original.player.requested_start(), Some(expected));
        assert!(!source.original.player.playing());
        source.play();
        source.original.player.result_pts = 12. / 30.;
        source.original.delivered(30.);
        source.set_active(true, true, 30., 20);
        assert!(source.original.player.playing());
    }
}

#[test]
fn source_play_uses_the_latest_step_and_stays_inside_the_marked_range() {
    let mut source = Source::default();
    source.original.seek(8);
    source.adjust("in", 30., 20);
    source.adjust("next", 30., 20);
    source.adjust("next", 30., 20);
    source.play();
    assert_eq!(source.original.player.requested_start(), Some(10));
    source.original.seek(7);
    source.play();
    assert_eq!(source.original.player.requested_start(), Some(8));
    source.original.seek(12);
    source.adjust("out", 30., 20);
    source.adjust("next", 30., 20);
    source.play();
    assert_eq!(source.original.player.requested_start(), Some(8));
    source.original.player.result_pts = 10. / 30.;
    source.original.delivered(30.);
    source.adjust("in", 30., 20);
    assert_eq!(source.range(), Some(Interval { first: 10, last: 12 }));
    assert_eq!(source.original.player.requested_start(), Some(10));
}

#[cfg(test)]
#[test]
fn dual_monitor_reserves_program_space_and_remembers_each_preset() {
    let mut desk = Desk::default();
    desk.widths[0] = Some(350.);
    desk.shares[0] = Some(0.4);
    desk.select_layout(Preset::Dual);
    assert!(!desk.inspector_visible());
    assert!(!desk.inline_source(MIN_WIDTH + MIN_MONITOR - 1.));
    for width in [MIN_WIDTH + MIN_MONITOR, 840., 1080., 1920.] {
        let sides: f32 = desk.splits(width).into_iter().flatten().map(|s| s.width + Axis::X.strip_width()).sum();
        let room = width - sides;
        let source = self::width(room);
        assert!(source >= MIN_WIDTH && room - source >= MIN_MONITOR);
    }
    desk.widths[0] = Some(300.);
    desk.shares[0] = Some(0.6);
    desk.select_layout(Preset::Tracks);
    assert_eq!(desk.folded, [true; 2]);
    desk.select_layout(Preset::Standard);
    assert_eq!((desk.widths[0], desk.shares[0]), (Some(350.), Some(0.4)));
    desk.select_layout(Preset::Dual);
    assert_eq!((desk.widths[0], desk.shares[0]), (Some(300.), Some(0.6)));
}
