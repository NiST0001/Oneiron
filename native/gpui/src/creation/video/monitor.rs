//! Playback and scrubbing share the current composition. A cached movie is optional.
use super::*;
use crate::controls::StatusHint;
use gpui::{Bounds, DevicePixels, ObjectFit, StyledImage, canvas, fill, img, point, retain_all, size};
use std::path::Path;

mod controls;
mod range;
mod source;
#[cfg(test)]
mod tests;
mod transform;
mod transport;

pub(super) use controls::Controls;
pub(super) use range::{Interval, Mark};
use source::Mode;
pub(super) use source::Quality;

fn program_resolution(seq: &Value) -> gpui::Size<DevicePixels> {
    size(DevicePixels::from(seq["width"].as_u64().unwrap_or(1)),
        DevicePixels::from(seq["height"].as_u64().unwrap_or(1)))
}

fn guides(seq: &Value, safe: bool, thirds: bool) -> impl IntoElement + use<> {
    let resolution = program_resolution(seq);
    canvas(|_, _, _| (), move |screen, _, window, _| {
        let picture = ObjectFit::Contain.get_bounds(screen, resolution);
        let (w, h) = (picture.size.width, picture.size.height);
        // Draw both strokes over the fitted program only, leaving letterboxing clear.
        for (width, ink) in [(3., gpui::rgba(0x00000066)), (1., gpui::rgba(0xffffffbb))] {
            if safe {
                for scale in [0.9, 0.8] {
                    let area = Bounds::centered_at(picture.center(), size(w * scale, h * scale));
                    window.paint_quad(fill(area, gpui::transparent_black()).border_widths(px(width)).border_color(ink));
                }
            }
            if thirds {
                let line = px(width);
                for ratio in [1. / 3., 2. / 3.] {
                    let x = picture.origin + point(w * ratio - line * 0.5, px(0.));
                    let y = picture.origin + point(px(0.), h * ratio - line * 0.5);
                    window.paint_quad(fill(Bounds::new(x, size(line, h)), ink));
                    window.paint_quad(fill(Bounds::new(y, size(w, line)), ink));
                }
            }
        }
    }).absolute().inset_0().size_full()
}

fn generating_at(seq: &Value, key: &str, frame: i64) -> bool {
    generation(seq, key).is_some_and(|(lane, clip)| {
        let flag = if audio(lane) { "muted" } else { "hidden" };
        lane[flag] != true && clip[flag] != true && contains(clip, frame)
    })
}

impl CreationPanel {
    pub(super) fn toggle_monitor(&mut self, cx: &mut Context<Self>) {
        if self.video.playback.playing() { self.video.playback.pause(); cx.notify(); return; }
        if self.properties_pending() { self.flush_properties(cx); }
        let Some((first, repeat)) = self.playback_start() else {
            self.error = Some(crate::i18n::tr("时间线为空，请先添加片段。").into());
            return;
        };
        let resumed = first == self.video.cursor && !self.saving_properties()
            && self.video.movie(&self.data, self.form["useProxies"] == true).is_some()
            && self.video.playback.resume_matching(first, repeat);
        if !resumed && repeat.is_some_and(|range| range.first == range.last) { self.timeline_seek(first); return; }
        if self.video.cursor != first { self.timeline_seek(first); }
        self.video.playing = None;
        self.video.preview_revision = None;
        self.error = None;
        if resumed { cx.notify(); return; }
        self.video.playback.start(first, repeat);
        // Start the recipe read on the click itself. The render path also handles
        // seeks and a preview channel that was occupied at the time of the click.
        self.request_monitor_source(cx);
    }

    pub(super) fn toggle_storyboard(&mut self, cx: &mut Context<Self>) {
        if self.video.playing.take().is_some() { return; }
        let Some((first, repeat)) = self.playback_start() else { return };
        self.timeline_seek(first);
        self.video.playback.stop();
        if repeat.is_some_and(|range| range.first == range.last) { return; }
        self.video.playing = Some((cx.background_executor().now(), first));
    }

    pub(super) fn advance_storyboard(&mut self, seq: &Value, window: &mut Window, cx: &App) {
        let Some((from, first)) = self.video.playing else { return };
        let elapsed = cx.background_executor().now().saturating_duration_since(from).as_secs_f64();
        let at = first + (elapsed * fps(seq)).floor() as i64;
        let length = extent(seq);
        if let Some(range) = self.loop_interval(length) {
            self.video.cursor = range.wrap(at);
        } else {
            let last = (length - 1).max(0);
            self.video.cursor = at.min(last);
            if at >= last { self.video.playing = None; return; }
        }
        window.request_animation_frame();
    }

    fn storyboard_asset(&self, seq: &Value) -> Option<&Value> {
        let at = self.video.cursor;
        let selected = owner(seq, &self.video.track);
        let key = selected.and_then(|t| preview_asset(t, at))
            .or_else(|| rows(&seq["tracks"]).iter().find_map(|t| preview_asset(t, at)))?;
        find(&self.data["project"]["assets"], key)
    }

    pub(super) fn video_monitor(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.advance_shuttle(seq, window, cx);
        self.apply_quality(seq);
        if !self.video.switcher.is_empty() && find(&seq["compositions"], &self.video.switcher).is_none() {
            self.video.switcher.clear();
        }
        let movie = if self.saving_properties() { None } else { self.video.movie(&self.data, self.form["useProxies"] == true) };
        if movie.is_none() && self.video.playback.needs_source() && !self.hover.wire.busy() {
            cx.defer_in(window, |this, _, cx| this.request_monitor_source(cx));
        }
        let has_audio = movie.is_some_and(|m| m["hasAudio"] == true);
        let live = movie.is_some_and(|m| m["live"].is_object());
        if let Some(shuttle) = &mut self.video.shuttle {
            let mut error = None;
            shuttle.update(&mut self.video.playback, movie, seq, &mut error, window, cx);
            if let Some(error) = error {
                self.video.shuttle = None;
                self.video.playback.stop();
                self.error = Some(error);
            }
        } else {
            self.video.playback.update(movie, seq, &mut self.video.cursor, &mut self.error, window, cx);
        }
        let angle = self.program_angle(seq);
        let image = self.video.playback.surface(angle).or_else(|| self.video.shuttle.as_ref()?.previous(angle));
        let frame = self.video.cursor;
        let rate = fps(seq);
        let length = extent(seq);
        let marked = self.marked_interval(length);
        let preview = self.video.preview_file(&self.data);
        let p = self.palette;
        let mut screen = studio::media_well().min_h_0().flex_1();
        if self.video.quality.mode == Mode::Auto { screen = screen.child(self.video.quality.measure(seq)); }
        let showing_movie = image.is_some();
        // The decoder and mix above keep advancing underneath the visual placeholder.
        let dots = self.clip_generation(id(seq), |key| generating_at(seq, key, frame), cx);
        let cover = if dots.is_some() { None } else {
            self.positioned_cover(seq, showing_movie || preview.is_some(), window, cx)
        };
        let show_guides = dots.is_none() && length > 0;
        if let Some(dots) = dots {
            screen = screen.bg(gpui::transparent_black()).child(dots);
        } else if let Some(image) = image {
            screen = screen.child(image.element());
        } else if let Some(path) = preview {
            // GPUI decodes local paths on its background executor. Scope the cache to
            // this still so changing frames or leaving the page releases its atlas image.
            screen = screen.image_cache(retain_all(format!("video-monitor-{path}")))
                .child(img(Path::new(path)).absolute().inset_0().size_full().object_fit(ObjectFit::Contain)
                    .with_fallback(|| div().child(crate::i18n::tr("预览图读取失败")).into_any_element()));
        } else if cover.is_none() && let Some(asset) = self.storyboard_asset(seq) {
            let path = label(&asset["thumbnail"]);
            screen = if path.is_empty() { screen.child(label(&asset["name"]).to_owned()) }
                else { screen.child(img(Path::new(path)).absolute().inset_0().size_full().object_fit(ObjectFit::Contain)) };
        } else if cover.is_none() && length == 0 {
            screen = screen.gap_3().bg(rgb(p.colors().background))
                .child(studio::media_mark(true, p))
                .child(studio::caption(crate::i18n::tr("从素材栏插入片段，或在时间线添加轨道"), p));
        }
        let mut placement = None;
        if let Some((cover, hint)) = cover {
            screen = screen.child(cover);
            placement = hint;
        }
        let player = &self.video.playback;
        if show_guides && (player.safe_areas || player.thirds) {
            screen = screen.child(guides(seq, player.safe_areas, player.thirds));
        }
        let muted = player.muted;
        let sound_enabled = self.video.shuttle.is_none() && (movie.is_none() || has_audio);
        let controls = self.monitor_controls(length, sound_enabled, window, cx);
        let caption = placement.unwrap_or_else(|| if let Some(shuttle) = &self.video.shuttle {
            format!("{:+}× · {}", shuttle.speed, crate::i18n::tr("已静音"))
        } else if showing_movie {
            let source = if !self.video.switcher.is_empty() { crate::i18n::tr("多机位切台") } else if live { crate::i18n::tr("直接合成") } else { crate::i18n::tr("预渲染") };
            let sound = if !has_audio { crate::i18n::tr("无音轨") } else if muted { crate::i18n::tr("已静音") } else { crate::i18n::tr("含混音") };
            format!("{source} · {sound}")
        } else if preview.is_some() { crate::i18n::tr("精确预览").into() }
        else if self.video.playing.is_some() { crate::i18n::tr("静音分镜预演").into() }
        else if length == 0 { String::new() } else { crate::i18n::tr("分镜 · 视频封面").into() });
        let spec = if player.show_stats && showing_movie {
            let (actual, dropped) = player.statistics();
            let actual = actual.map_or_else(|| "—".to_owned(), |v| format!("{v:.1}"));
            crate::tr_format!("{actual} / {rate:.2} fps · 掉帧 {dropped}", "{actual} / {rate:.2} fps · Dropped {dropped}")
        } else { format!("{} × {}  ·  {rate:.3} fps", seq["width"], seq["height"]) };
        let head = div().w_full().flex().flex_none().gap_2().items_center()
            .child(studio::heading(crate::i18n::tr("节目")).text_size(type_px(16.)).line_height(px(21.)).flex_none())
            .child(studio::caption(&caption, p).flex_1().truncate())
            .child(studio::caption(&spec, p).truncate());
        let panel = pane(p, cx).items_center().gap_1().p(px(9.))
            .child(head).child(screen)
            .child(self.program_time(seq, length, marked, window, cx))
            .child(controls);
        let extra = self.monitor_options(seq, length, window, cx);
        panel.children(motion::drawer("monitor-options", extra, p, window, cx))
    }
}
