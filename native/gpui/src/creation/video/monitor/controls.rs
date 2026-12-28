//! Program toolbar and its range and preview drawers.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::creation::video) enum Controls { Range, Preview }

fn compact(button: style::Projected<Button>) -> style::Projected<Button> {
    button.px_1().h(px(32.)).text_size(type_px(15.))
}

impl CreationPanel {
    pub(super) fn monitor_controls(&self, length: i64, sound_enabled: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let expanded = self.video.desk.monitor;
        // Equal side slots keep the play button on the picture's centre line with or without sound.
        let side = || style::actions().gap_1().w(px(86.)).flex_grow(1.).min_w_0();
        let muted = self.video.playback.muted;
        let sound = side().when(sound_enabled, |d| {
            let mute = self.action("video-monitor-mute", if muted { crate::i18n::tr("取消静音") } else { crate::i18n::tr("静音") },
                window, cx, |this, _| this.video.playback.toggle_mute());
            d.child(studio::active(compact(mute), muted, p, window, cx))
        });
        let mut options = side().justify_end();
        for (key, title, tool) in [("range", crate::i18n::tr("区间"), Controls::Range), ("preview", crate::i18n::tr("预览"), Controls::Preview)] {
            let open = expanded == Some(tool);
            let button = self.action(format!("video-monitor-{key}-tools"), title, window, cx, move |this, _| {
                this.video.desk.monitor = (!open).then_some(tool);
            });
            options = options.child(studio::active(compact(button), open, p, window, cx));
        }
        style::actions().w_full().gap_1().flex_none().justify_center()
            .child(sound).child(self.shuttle(length, window, cx)).child(options)
    }

    pub(super) fn monitor_options(&self, seq: &Value, length: i64, window: &mut Window, cx: &mut Context<Self>) -> Option<(usize, Div)> {
        let tool = self.video.desk.monitor?;
        let body = match tool {
            Controls::Range => self.range_controls(length, window, cx),
            Controls::Preview => self.preview_controls(seq, window, cx),
        };
        Some((tool as usize, body))
    }

    fn range_controls(&self, length: i64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let marks = self.monitor_marks();
        let looping = marks["loop"] == true;
        let range = Interval::read(marks, length);
        let mut region = style::actions().justify_center().gap_1();
        for (key, title, mark) in [("in", crate::i18n::tr("入点 I"), Mark::In), ("out", crate::i18n::tr("出点 O"), Mark::Out),
            ("loop", crate::i18n::tr("循环"), Mark::Loop), ("clear", crate::i18n::tr("清除"), Mark::Clear)] {
            region = region.child(compact(self.action(format!("video-range-{key}"), title, window, cx,
                move |this, cx| this.set_mark(mark, cx)).selected(matches!(mark, Mark::Loop) && looping)));
        }
        for (key, title, at) in [("in", crate::i18n::tr("到入点"), range.first), ("out", crate::i18n::tr("到出点"), range.last)] {
            region = region.child(compact(self.action(format!("video-jump-{key}"), title, window, cx,
                move |this, _| this.timeline_seek(at))));
        }
        let span = crate::tr_format!("{} {}–{} 帧", "{} frames {}–{}", if looping { crate::i18n::tr("循环") } else { crate::i18n::tr("入出点") }, range.first, range.last);
        div().flex().flex_col().items_center().gap_1()
            .child(region.flex_none()).child(studio::caption(&span, p))
    }

    fn preview_controls(&self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let forced = p == NativePalette::Contrast;
        let frame = self.video.cursor;
        let mut composite = style::actions().gap_1()
            .child(compact(self.action("video-capture", crate::i18n::tr("取帧入库"), window, cx, |this, cx| {
                this.capture_program_frame(false, cx);
            })))
            .child(compact(self.action("video-monitor-preview", crate::i18n::tr("精确预览"), window, cx, Self::preview_playhead))
                .tooltip(move |_, cx| cx.new(|_| StatusHint(
                    crate::i18n::tr("按已保存版本在本机合成当前帧。长视频靠后的画面首次预览较慢。").into(), forced)).into()))
            .child(compact(self.action("video-prerender", crate::i18n::tr("预渲染"), window, cx, Self::prerender))
                .tooltip(move |_, cx| cx.new(|_| StatusHint(
                    crate::i18n::tr("在本机合成完整视频。完成后拖动播放头可静音寻帧，原件和导出尺寸保持。").into(), forced)).into()));
        if owner(seq, &self.video.track).is_some_and(|t| t["locked"] != true)
            && subject(seq, &self.video.track).is_some_and(|g| kind(g) == "aiVideo" && contains(g, frame)) {
            composite = composite.child(compact(self.action("video-capture-mark", crate::i18n::tr("取帧作参考"), window, cx, |this, cx| {
                this.capture_program_frame(true, cx);
            })));
        } else {
            composite = composite.child(compact(style::action("video-capture-mark", crate::i18n::tr("取帧作参考"),
                false, self.wire.scope().epoch, p, window, cx)));
        }
        composite=composite.child(compact(self.open_output(window,cx)))
            .child(compact(self.action("video-dock",&crate::tr_format!("自由布局","Free layout"),window,cx,|this,_|{
                this.video.floating=!this.video.floating;
                this.video.desk.enable_dock();
                this.video.dock.cancel();
            }))).child(compact(self.action("video-dock-reset",&crate::tr_format!("重置布局","Reset layout"),window,cx,|this,_|this.video.dock.reset())));
        let player = &self.video.playback;
        for (key, title, selected) in [
            ("stats", crate::i18n::tr("播放统计"), player.show_stats),
            ("safe", crate::i18n::tr("安全框"), player.safe_areas),
            ("thirds", crate::i18n::tr("三分线"), player.thirds),
        ] {
            let button = self.action(format!("video-monitor-{key}"), title, window, cx, move |this, _| {
                let player = &mut this.video.playback;
                match key {
                    "stats" => player.show_stats = !selected,
                    "safe" => player.safe_areas = !selected,
                    _ => player.thirds = !selected,
                }
            });
            composite = composite.child(studio::active(compact(button), selected, p, window, cx));
        }
        for (key, title, active) in [("skim",crate::tr_format!("悬停浏览","Skim"),self.video.assist.skim),
            ("follow",crate::tr_format!("居中跟随","Follow"),self.video.assist.follow)] {
            let button=self.action(format!("monitor-{key}"),&title,window,cx,move|this,_|{
                if key=="skim" { this.video.assist.skim=!active; } else { this.video.assist.follow=!active; }
            });
            composite=composite.child(studio::active(compact(button),active,p,window,cx));
        }
        composite = composite.child(studio::caption(crate::i18n::tr("分辨率"), p));
        for (key, title, mode) in [
            ("auto", crate::i18n::tr("自适应"), Mode::Auto), ("480", "480", Mode::Limit(480)),
            ("960", "960", Mode::Limit(960)), ("1920", "1920", Mode::Limit(1920)),
            ("original", crate::i18n::tr("原片"), Mode::Original),
        ] {
            let button = self.action(format!("video-quality-{key}"), title, window, cx,
                move |this, _| this.video.quality.mode = mode);
            composite = composite.child(studio::active(compact(button), self.video.quality.mode == mode, p, window, cx));
        }
        if self.video.switcher.is_empty() {
            let gpu = self.action("video-quality-vulkan", crate::i18n::tr("Vulkan 多轨合成"), window, cx,
                |this, _| this.video.gpu_composite = !this.video.gpu_composite);
            composite = composite.child(studio::active(compact(gpu), self.video.gpu_composite, p, window, cx));
        }
        let toggle = if self.video.playing.is_some() { crate::i18n::tr("暂停分镜") } else { crate::i18n::tr("分镜预演") };
        composite.child(compact(self.action("video-play", toggle, window, cx, Self::toggle_storyboard)))
    }
}
