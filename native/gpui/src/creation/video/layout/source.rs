//! Preview the selected original without changing the program transport or clip selection.
use super::*;
use gpui::{ObjectFit, StyledImage, img};

pub(super) const MIN_WIDTH: f32 = 268.;

pub(super) fn width(room: f32) -> f32 { (room * 0.5).min(room - MIN_MONITOR) }

#[derive(Default)]
struct Source {
    player: ResultPlayer,
    error: Option<String>,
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
        match kind(asset) {
            "image" => well = well.child(img(path).size_full().object_fit(ObjectFit::Contain)
                .with_fallback(|| div().child(crate::i18n::tr("原图读取失败")).into_any_element())),
            "audio" | "video" => {
                // The visit owns both the decoder and its atlas. Hiding the panel, changing
                // sequences or replacing the original drops the visit through GPUI.
                let key = format!("video-source-{:?}", (&self.video.project, &self.video.sequence, id(asset), &path, &asset["updatedAt"]));
                let active = self.enabled && self.wire.scope().active;
                let visit = window.use_keyed_state(key, cx, |_, _| {
                    let mut source = Source::default();
                    if active && kind(asset) == "video" && asset["thumbnail"].is_null() { source.player.seek_still(0); }
                    source
                });
                let (picture, playing) = window.with_id("video-source-display", |window| visit.update(cx, |source, cx| {
                    if !active { source.player.stop(); }
                    let frame = source.player.result_frame(asset, &path, &mut source.error, window, cx);
                    error = source.error.clone();
                    (frame, source.player.playing())
                }));
                let audio = kind(asset) == "audio";
                let title = if !playing { crate::i18n::tr("播放") } else if audio { crate::i18n::tr("停止") } else { crate::i18n::tr("暂停") };
                let visit = visit.downgrade();
                header = header.child(self.action("video-source-play", title, window, cx, move |_, cx| {
                    let _ = visit.update(cx, |source, _| {
                        source.error = None;
                        if audio { source.player.toggle_result(); }
                        else if playing { source.player.pause(); }
                        else if !source.player.resume_matching(0, None) { source.player.start(0, None); }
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
        panel.child(header).child(well).child(studio::caption(error.as_deref().unwrap_or(&detail), p).truncate())
    }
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
