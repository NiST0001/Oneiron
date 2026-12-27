//! Per-video dividers share pointer capture and keep their settings across reflows.
use super::*;
use crate::{controls::slider::SliderInput, workspace_dock::Axis};
use gpui::Pixels;
use gpui_base::motion::{Interpolate, transition};

mod source;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Preset { #[default] Standard, Dual, Tracks }

#[derive(Clone, Copy, Default)]
struct Arrangement {
    widths: [Option<f32>; 2],
    folded: [bool; 2],
    share: Option<f32>,
}

impl Preset {
    fn defaults(self) -> Arrangement {
        match self {
            Self::Standard => Arrangement::default(),
            Self::Dual => Arrangement { folded: [false, true], share: Some(0.7), ..Default::default() },
            Self::Tracks => Arrangement { folded: [true; 2], share: Some(0.25), ..Default::default() },
        }
    }
}

const MIN_SIDE: [f32; 2] = [194., 256.];
const MIN_MONITOR: f32 = 392.;
const DEFAULT_SIDE: [f32; 2] = [246., 308.];
const TRACK_SPARE: f32 = timeline::LANE * 0.5;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tool {
    #[default] Edit,
    Captions, Recording, Mix, Cameras, Scopes, Exchange, Export, History,
}

#[derive(Clone, Copy)]
struct Split { side: usize, width: f32, max: f32 }

impl Split {
    fn shifted(self, dx: f32) -> f32 {
        (self.width + if self.side == 0 { dx } else { -dx }).clamp(MIN_SIDE[self.side], self.max)
    }
}

#[derive(Clone, Copy)]
enum Divider {
    Side(Split),
    Timeline { above: f32, room: f32 },
}

impl Divider {
    fn shifted(self, delta: f32) -> f32 {
        match self {
            Self::Side(split) => split.shifted(delta),
            Self::Timeline { above, room } => ((above + delta) / room).clamp(0., 1.),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Heights {
    monitor: f32,
    pub(super) tracks: f32,
    pub(super) monitor_share: f32,
}

// Interpolate the two edges of the monitor together. A single clock keeps the
// remaining width above the monitor minimum, even on a fast change of tools.
#[derive(Clone, Copy, PartialEq)]
struct Frame {
    source: f32,
    left: f32,
    right: f32,
    heights: Heights,
}

impl Interpolate for Frame {
    fn interpolate(&self, next: &Self, t: f32) -> Self {
        let a = self.heights;
        let b = next.heights;
        Self {
            source: self.source.interpolate(&next.source, t),
            left: self.left.interpolate(&next.left, t),
            right: self.right.interpolate(&next.right, t),
            heights: Heights {
                monitor: a.monitor.interpolate(&b.monitor, t),
                tracks: a.tracks.interpolate(&b.tracks, t),
                monitor_share: a.monitor_share.interpolate(&b.monitor_share, t),
            },
        }
    }
}

// Each incoming side lays out at its final width from the first frame. Slide the
// entire sheet through its clip; labels, scroll ranges and hitboxes stay together.
fn shelf(width: f32, target: f32, panel: Option<Div>, offset: f32, left: bool) -> Div {
    div().relative().h_full().w(px(width)).min_w_0().flex_none().overflow_hidden()
        .children(panel.map(|d| d.absolute().top_0().w(px(target)).h_full()
            .left(px(if left { width - target } else { 22. * offset }))
            .opacity(1. - 0.55 * offset.abs())))
}

#[derive(Default)]
pub(super) struct Desk {
    pub(super) library: ScrollHandle,
    pub(super) tracks: ScrollHandle,
    pub(super) lane_zoom: i32,
    pub(super) pointer: timeline::Pointer,
    pub(super) active_row: Option<usize>,
    pub(super) tool: Tool,
    pub(super) monitor: Option<monitor::Controls>,
    pub(super) timeline: Option<timeline::Controls>,
    preset: Preset,
    layouts: [Option<Arrangement>; 3],
    widths: [Option<f32>; 2],
    folded: [bool; 2],
    large: bool,
    size: Rc<Cell<gpui::Size<Pixels>>>,
    // Normal and enlarged monitor layouts retain independent proportions.
    shares: [Option<f32>; 2],
    drag: Option<(Divider, Pixels, Option<f32>)>,
}

impl Desk {
    pub(super) fn enable_dock(&mut self) {
        self.folded=[false;2];
        self.tool=Tool::Edit;
        self.large=false;
    }

    fn select_layout(&mut self, preset: Preset) {
        self.cancel();
        if self.preset != preset {
            self.layouts[self.preset as usize] = Some(Arrangement {
                widths: self.widths, folded: self.folded, share: self.shares[0],
            });
            let saved = self.layouts[preset as usize].unwrap_or_else(|| preset.defaults());
            self.widths = saved.widths;
            self.folded = saved.folded;
            self.shares[0] = saved.share;
            self.preset = preset;
        }
        self.tool = Tool::Edit;
        self.large = false;
    }

    fn dual(&self) -> bool { self.preset == Preset::Dual && self.tool == Tool::Edit && !self.large }

    fn inline_source(&self, width: f32) -> bool { self.dual() && width >= MIN_MONITOR + source::MIN_WIDTH }

    pub(super) fn inspector_visible(&self) -> bool { self.tool == Tool::Edit && !self.large && !self.folded[1] }

    pub(super) fn reveal_inspector(&mut self, page: &ScrollHandle) {
        self.tool = Tool::Edit;
        self.large = false;
        self.folded[1] = false;
        if self.splits(self.size.get().width.as_f32())[1].is_none() { page.scroll_to_bottom(); }
        else { page.set_offset(Default::default()); }
    }

    // Reserve the monitor and each fitting side's minimum before distributing spare space.
    // Unfitted sides move below the timeline so they never separate it from the monitor.
    fn splits(&self, width: f32) -> [Option<Split>; 2] {
        let mut room = width - MIN_MONITOR;
        if self.inline_source(width) { room -= source::MIN_WIDTH; }
        let mut split = [None; 2];
        for (side, min) in MIN_SIDE.into_iter().enumerate() {
            let cost = min + Axis::X.strip_width();
            if !self.large && !self.folded[side] && room >= cost {
                room -= cost;
                split[side] = Some(Split { side, width: min, max: min });
            }
        }
        for s in split.iter_mut().flatten() {
            let extra = (self.widths[s.side].unwrap_or(DEFAULT_SIDE[s.side]) - s.width).min(room);
            s.width += extra;
            room -= extra;
        }
        for s in split.iter_mut().flatten() { s.max = s.width + room; }
        split
    }

    fn monitor_base(&self) -> f32 { if self.large { 360. } else { 268. } }

    // Leave room for the transport and any open range/preview controls.
    fn monitor_spare(&self) -> f32 { if self.monitor.is_some() { 0. } else { 64. } }

    pub(super) fn heights(&self) -> Heights {
        // Transfer height between the monitor and the lane viewport only. Keeping
        // their combined basis constant preserves wrapping and short-page scroll.
        let saved = self.shares[self.large as usize];
        let spare = self.monitor_spare();
        let shift = saved.map_or(0., |share| share * (spare + TRACK_SPARE) - spare);
        Heights {
            monitor: self.monitor_base() + shift,
            tracks: timeline::LANE + TRACK_SPARE - shift,
            monitor_share: saved.unwrap_or(if self.large { 5. / 6. } else { 1.55 / 2.55 }),
        }
    }

    fn divider(&self, side: Option<Split>) -> Divider {
        if let Some(split) = side { return Divider::Side(split); }
        let above = self.size.get().height.as_f32() - self.monitor_base() + self.monitor_spare();
        let below = self.tracks.bounds().size.height.as_f32() - timeline::LANE;
        Divider::Timeline { above, room: above + below }
    }

    fn setting(&mut self, divider: Divider) -> &mut Option<f32> {
        match divider {
            Divider::Side(split) => &mut self.widths[split.side],
            Divider::Timeline { .. } => &mut self.shares[self.large as usize],
        }
    }

    pub(super) fn cancel(&mut self) -> bool {
        let Some((divider, _, old)) = self.drag.take() else { return false };
        *self.setting(divider) = old;
        true
    }

    pub(super) fn resize(&mut self, input: SliderInput, y: Pixels) -> bool {
        let Some((divider, start, old)) = self.drag else { return false };
        match input {
            SliderInput::Cancel => return self.cancel(),
            SliderInput::Preview(x) | SliderInput::Release(x) => {
                let pos = match divider { Divider::Side(_) => x, Divider::Timeline { .. } => y };
                *self.setting(divider) = if pos == start { old } else { Some(divider.shifted((pos - start).as_f32())) };
                if matches!(input, SliderInput::Release(_)) { self.drag = None; }
            }
        }
        true
    }
}

impl CreationPanel {
    pub(super) fn timeline_divider(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.video_divider(None, window, cx)
    }

    fn video_divider(&self, split: Option<Split>, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        use studio::DividerInput::*;
        let (side, axis, title) = match split {
            Some(s) => (s.side, Axis::X, if s.side == 0 { crate::i18n::tr("左右调整素材栏宽度") } else { crate::i18n::tr("左右调整属性栏宽度") }),
            None => (2, Axis::Y, crate::i18n::tr("上下调整时间线高度，双击恢复自动布局")),
        };
        self.studio_divider(("video-divider", side).into(), axis, title, move |this, input| {
            let desk = &mut this.video.desk;
            let divider = desk.divider(split);
            match input {
                Grab { double: true, .. } => *desk.setting(divider) = None,
                Grab { at, .. } => desk.drag = Some((divider, at, *desk.setting(divider))),
                Step(delta) => *desk.setting(divider) = Some(divider.shifted(delta)),
            }
        }, window, cx)
    }

    pub(super) fn desk_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let desk = &self.video.desk;
        let large = desk.large;
        // Keep the tool tabs in the same place when the side toggles leave.
        let mut bar = style::actions().gap_1().w(px(354.)).max_w_full().justify_end();
        for (preset, title) in [(Preset::Standard, crate::i18n::tr("标准")), (Preset::Dual, crate::i18n::tr("双监看")),
            (Preset::Tracks, crate::i18n::tr("多轨"))] {
            let active = !self.video.floating && !large && desk.tool == Tool::Edit && desk.preset == preset;
            let button = self.action(("video-layout", preset as usize), title, window, cx,
                move |this, _| { this.video.floating=false; this.video.dock.cancel(); this.video.desk.select_layout(preset); })
                .px_2().text_size(type_px(15.)).on_any_mouse_down(|_, window, _| window.prevent_default());
            bar = bar.child(studio::active(button, active, self.palette, window, cx));
        }
        if !large && desk.tool == Tool::Edit && !self.video.floating {
            for (side, label) in [crate::i18n::tr("素材栏"), crate::i18n::tr("属性栏")].into_iter().enumerate() {
                let folded = desk.folded[side];
                let title = format!("{}{label}", if folded { crate::i18n::tr("展开") } else { crate::i18n::tr("收起") });
                let button = self.action(("video-fold", side), if side == 0 { crate::i18n::tr("素材") } else { crate::i18n::tr("属性") }, window, cx,
                    move |this, _| this.video.desk.folded[side] ^= true)
                    .accessibility_label(title).px_2().text_size(type_px(15.))
                    .on_any_mouse_down(|_, window, _| window.prevent_default());
                let ink = self.palette.colors();
                bar = bar.child(motion::tone(button, !folded, [ink.muted, ink.text], self.palette, window, cx)
                    .when(!folded, |b| b.underline()));
            }
        }
        let toggle = self.action("video-enlarge", if large { crate::i18n::tr("还原") } else { crate::i18n::tr("放大") }, window, cx,
            |this, _| this.video.desk.large = !this.video.desk.large)
            .accessibility_label(if large { crate::i18n::tr("还原节目监视器") } else { crate::i18n::tr("放大节目监视器") }).px_2().text_size(type_px(15.))
            .on_any_mouse_down(|_, window, _| window.prevent_default());
        bar.child(studio::active(toggle, large, self.palette, window, cx))
    }

    pub(super) fn video_desk(&mut self, seq: &Value, monitor: Div, inspector: Option<Div>, tool: Option<Div>, window: &mut Window,
        cx: &mut Context<Self>) -> (Div, Option<Div>, Heights) {
        let desk = &self.video.desk;
        if self.video.floating && !desk.large && desk.tool == Tool::Edit {
            use studio::dock::Pane;
            let panels = [
                (Pane::First, crate::i18n::tr("素材"), self.video_library(seq, window, cx)),
                (Pane::Second, crate::i18n::tr("节目"), monitor),
                (Pane::Third, crate::i18n::tr("属性"), inspector.unwrap_or_else(div)),
            ].map(|(pane, title, content)| {
                div().flex().flex_col().min_w_0().min_h_0()
                    .child(self.dock_title(pane, title, window, cx))
                    .child(content.flex_1().min_h_0())
            });
            let heights = desk.heights();
            return (self.dock_panels(panels, window, cx), None, heights);
        }
        let measured = desk.size.clone();
        let width = measured.get().width.as_f32();
        let width = if width > 0. { width } else { window.viewport_size().width.as_f32() - 24. };
        let [left, right] = if desk.tool == Tool::Edit { desk.splits(width) } else { [None; 2] };
        let measure = gpui::canvas(move |bounds, window, _| {
            if measured.replace(bounds.size).width != bounds.size.width { window.request_animation_frame(); }
        }, |_, _, _, _| ()).absolute().inset_0().size_full();
        let gutter = Axis::X.strip_width();
        let tool_width = (tool.is_some() && width >= MIN_MONITOR + 376.).then(|| (width * 0.46).min(760.));
        let left_width = left.map_or(0., |s| s.width + gutter);
        let right_width = right.map_or_else(|| tool_width.map_or(0., |w| w + 8.), |s| s.width + gutter);
        let target = Frame {
            source: if desk.inline_source(width) { source::width(width - left_width - right_width) } else { 0. },
            left: left_width,
            right: right_width,
            heights: desk.heights(),
        };

        // Resize, direct manipulation and switching videos must never chase a tween.
        let geometry = (Rc::as_ptr(&desk.size), width, window.viewport_size(), window.scale_factor());
        let layout = (desk.widths, desk.shares);
        let current = (geometry, desk.preset, layout);
        let last = window.use_keyed_state("video-desk-geometry", cx, |_, _| Cell::new(current));
        let (previous, preset, settings) = last.read(cx).replace(current);
        let immediate = previous != geometry || (preset == desk.preset && settings != layout) || !self.enabled || desk.drag.is_some()
            || self.video.drag.is_some() || self.video.scrub.is_some();
        let policy = motion::timing(if immediate { 0 } else { 235 }, self.palette, window, cx);
        let frame = transition("video-desk-frame", target, policy.clone(), window, cx);
        let offset = motion::switch("video-tool-page", desk.tool as usize, policy, window, cx);
        let mut below = Vec::new();
        let mut library = None;
        let mut controls = None;
        if desk.tool == Tool::Edit && !desk.large && !desk.folded[0] {
            let panel = self.video_library(seq, window, cx);
            if let Some(split) = left {
                library = Some(div().flex().child(panel.w(px(split.width)).h_full().flex_none())
                    .child(self.video_divider(Some(split), window, cx)));
            } else { below.push(panel); }
        }
        if let Some(panel) = inspector {
            if let Some(split) = right {
                controls = Some(div().flex().child(self.video_divider(Some(split), window, cx))
                    .child(panel.w(px(split.width)).h_full().flex_none()));
            } else { below.push(panel); }
        }
        if let Some(tool) = tool {
            if let Some(w) = tool_width {
                controls = Some(div().flex().justify_end().child(tool.w(px(w)).flex_none().h_full()));
            } else { below.push(tool); }
        }
        let source = if desk.dual() {
            let panel = self.source_monitor(window, cx);
            if target.source > 0. { Some(panel.pr_2()) } else { below.insert(0, panel); None }
        } else { None };
        let heights = frame.heights;
        let row = div().relative().w_full().min_w_0().flex().flex_shrink_0()
            .h(px(heights.monitor)).flex_grow(heights.monitor_share).child(measure)
            .child(shelf(frame.left, target.left, library, 0., true))
            .child(shelf(frame.source, target.source, source, 0., true))
            .child(monitor.flex_1().h_full())
            .child(shelf(frame.right, target.right, controls, offset, false));
        let rack = (!below.is_empty()).then(|| div().w_full().min_w_0().flex().flex_wrap().gap_2().flex_shrink_0()
            .children(below.into_iter().map(|panel| panel.w(px(276.)).h(px(320.)).flex_grow(1.)
                .relative().top(px(12. * offset.abs())).opacity(1. - 0.55 * offset.abs()))));
        (row, rack, heights)
    }

    pub(super) fn tool_tabs(&self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use Tool::*;
        let current = self.video.desk.tool;
        let mut modes = style::actions().relative().min_w_0().gap_1();
        let marker = motion::Marker::default();
        for (tool, title) in [(Edit, crate::i18n::tr("剪辑")), (Captions, crate::i18n::tr("字幕")), (Recording, crate::i18n::tr("录音")), (Mix, crate::i18n::tr("混音")),
            (Cameras, crate::i18n::tr("多机位")), (Scopes, crate::i18n::tr("示波与跟踪")), (Exchange, crate::i18n::tr("交换与发送")), (Export, crate::i18n::tr("导出成片")), (History,crate::i18n::tr("历史"))] {
            let count = match tool {
                Captions => rows(&seq["captions"]).len(),
                Cameras => rows(&seq["compositions"]).len(),
                _ => 0,
            };
            let name = if count > 0 { format!("{title} · {count}") } else { title.to_owned() };
            let button = self.action(("video-tool", tool as usize), &name, window, cx, move |this, cx| {
                let desk = &mut this.video.desk;
                desk.tool = if !desk.large && current == tool { Edit } else { tool };
                desk.large = false;
                if desk.tool==History { this.send("project.history",json!({}),cx); }
            }).px_2().text_size(type_px(15.)).h(px(30.));
            let selected = current == tool && !self.video.desk.large;
            let button = button.relative().when(selected, |b| b.child(marker.anchor()));
            modes = modes.child(studio::active(button, selected, self.palette, window, cx));
        }
        modes.when(self.palette != NativePalette::Contrast, |d| d.child(marker.stroke(self.palette)))
    }

    pub(super) fn tool_panel(&mut self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        use Tool::*;
        if self.video.desk.large { return None; }
        let current = self.video.desk.tool;
        let panel = match current {
            Edit => return None,
            Captions => self.captions(seq, window, cx),
            Recording => self.recording_controls(seq, window, cx),
            Mix => self.bus_controls(seq, window, cx),
            Cameras => self.composition_controls(seq, window, cx),
            Scopes => self.analysis_controls(seq, window, cx),
            Exchange => pane(self.palette, cx).child(self.exchange_controls(seq, window, cx))
                .child(self.transfer_row(json!({"sequenceIds":[id(seq)]}), window, cx)),
            Export => self.export_controls(seq, window, cx),
            History => self.video_history_panel(window,cx),
        };
        Some(div().min_w_0().min_h_0().flex().flex_col()
            .child(pane_scroll(("video-tool-scroll", current as usize), window, cx, None).w_full()
                .child(panel.flex_shrink_0().flex_grow(1.))))
    }
}

#[test]
fn tool_transition_shares_space_without_changing_tracks_or_losing_the_monitor() {
    let mut desk = Desk::default();
    let edit = Frame { source: 0., left: 262., right: 324., heights: desk.heights() };
    let captions = Frame { left: 0., right: 560., ..edit };
    let halfway = edit.interpolate(&captions, 0.5);
    assert_eq!((halfway.left, halfway.right), (131., 442.));
    assert_eq!(halfway.heights.tracks, edit.heights.tracks);
    assert_eq!(halfway.heights.monitor, edit.heights.monitor);
    assert!(halfway.interpolate(&edit, 0.) == halfway);
    desk.large = true;
    let large = Frame { source: 0., left: 0., right: 0., heights: desk.heights() };
    for step in 0..=10 {
        let frame = halfway.interpolate(&large, step as f32 / 10.);
        assert!(980. - frame.left - frame.right >= MIN_MONITOR);
        assert!((268.0..=360.).contains(&frame.heights.monitor));
        assert!(frame.heights.tracks >= timeline::LANE);
    }
}

#[cfg(test)]
#[test]
fn desk_restores_widths_after_drag_cancel_wrap_fold_and_monitor_zoom() {
    let mut desk = Desk::default();
    let [Some(left), Some(right)] = desk.splits(1100.) else { panic!() };
    assert_eq!(right.shifted(30.), right.width - 30.);
    desk.drag = Some((Divider::Side(left), px(30.), None));
    desk.resize(SliderInput::Preview(px(2000.)), px(0.));
    assert_eq!(desk.splits(1100.)[0].unwrap().width, left.max);
    desk.cancel();
    assert_eq!(desk.splits(1100.)[0].unwrap().width, left.width);
    desk.drag = Some((Divider::Side(left), px(30.), None));
    desk.resize(SliderInput::Release(px(70.)), px(0.));
    assert!(desk.splits(620.)[1].is_none());
    desk.folded[1] = true;
    desk.large = true;
    assert!(desk.splits(1100.).iter().all(Option::is_none));
    desk.large = false;
    assert!(!desk.inspector_visible());
    assert_eq!(desk.splits(1100.)[0].unwrap().width, left.width + 40.);
}

#[cfg(test)]
#[test]
fn switching_sequences_keeps_committed_layout_and_retires_the_divider_drag() {
    let mut panel = CreationPanel::new(Default::default());
    panel.data["project"] = json!({"id":"p", "sequences":[{"id":"a"}, {"id":"b"}]});
    panel.sync_video_position();
    let desk = &mut panel.video.desk;
    desk.widths[0] = Some(250.);
    desk.shares[0] = Some(0.25);
    desk.folded[1] = true;
    desk.drag = Some((Divider::Side(desk.splits(1100.)[0].unwrap()), px(30.), desk.widths[0]));
    desk.resize(SliderInput::Preview(px(100.)), px(0.));
    panel.selected = "b".into();
    panel.sync_video_position();
    assert!(panel.video.desk.inspector_visible());
    assert_eq!(panel.video.desk.shares[0], None);
    panel.video.desk.large = true;
    panel.selected = "a".into();
    panel.sync_video_position();
    let desk = &mut panel.video.desk;
    assert!(!desk.resize(SliderInput::Release(px(100.)), px(0.)));
    assert!(desk.folded[1] && !desk.large);
    assert_eq!(desk.widths[0], Some(250.));
    assert_eq!(desk.heights().monitor_share, 0.25);
}
