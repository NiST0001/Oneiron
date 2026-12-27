//! The ruler, lanes and pointer all share one measured, horizontally scrolling origin.
use super::*;
use crate::controls::{RowBand, RowGrid};
use gpui::{Bounds, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, point};
use std::ops::Range;

mod assist;
pub(super) use assist::Assist;
mod clips;
mod drag;
mod geometry;
pub(super) use geometry::GeometryCache;
mod lanes;
mod menu;
pub(super) use menu::Menu;
mod ripple;
mod ruler;
mod shortcuts;
mod timecode;
pub(super) use timecode::Clock;
mod viewport;
use viewport::Zoom;
mod waveform;
use clips::{Action as ClipAction, CLIPS};
use drag::snap_points;

const RULER: f32 = 48.;
pub(super) const LANE: f32 = 64.;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Controls { Tracks, Generate, Seek, Drag, Markers }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Pointer {
    #[default] Select,
    Cut,
    Ripple,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge { Head, Body, Tail }

#[derive(Clone)]
enum Target {
    Seek,
    Marquee { origin: Point<Pixels>, area: Option<Bounds<Pixels>>, track: String, additive: bool },
    Block { clip: Option<String>, edge: Edge },
    Mark(&'static str, String),
    Asset(AssetDrag),
}

#[derive(Clone)]
struct AssetDrag {
    key: String,
    version_track: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Placement { Clip, Frame, CutFrame }

#[derive(Clone, PartialEq)]
enum Destination {
    Lane(String),
    Insert { index: usize, lane: Value },
}

impl Destination {
    fn key(&self) -> &str {
        match self { Self::Lane(key) => key, Self::Insert { lane, .. } => id(lane) }
    }
}

pub(super) struct Drag {
    target: Target,
    anchor: i64,
    origin_y: Pixels,
    delta: i64,
    destination: Option<Destination>,
    trim: drag::TrimLimit,
    snap: bool,
    scale_key: bool,
    points: Vec<i64>,
    edges: Vec<i64>,
    ids: Vec<String>,
    pub(super) revision: Value,
    preview: Cell<Option<drag::Preview>>,
}

#[cfg(test)]
fn edge_drag(clip: Option<&str>, edge: Edge, delta: i64) -> Drag {
    Drag { target: Target::Block { clip: clip.map(str::to_owned), edge }, anchor: 0, origin_y: px(0.), delta, destination: None, trim: Default::default(),
        snap: true, scale_key: false, points: vec![], edges: vec![], ids: vec![], preview: Cell::default(), revision: json!(1) }
}

// Keep the same snapped grid and ancestor clip for layout, drag feedback and release.
pub(super) struct LaneViewport {
    visible: Range<usize>,
    grid: RowGrid,
    clip: Bounds<Pixels>,
}

impl LaneViewport {
    fn at(&self, position: Point<Pixels>) -> Option<usize> {
        if !self.clip.contains(&position) { return None; }
        self.visible.clone().find(|&i| self.grid.bounds(i).contains(&position))
    }

    // Hit-test the original grid even while the monitor shows the projected lane.
    // A horizontal drag along a seam must not create a track.
    fn insertion(&self, point: Point<Pixels>, origin_y: Pixels) -> Option<usize> {
        if self.visible.is_empty() || (point.y - origin_y).abs() < px(8.)
            || point.x < self.clip.left() || point.x >= self.clip.right() { return None; }
        let height = self.grid.bounds(0).size.height;
        if point.y < self.clip.top() - height || point.y > self.clip.bottom() + height { return None; }
        if point.y <= self.clip.top() { return Some(self.visible.start); }
        if point.y >= self.clip.bottom().min(self.grid.bounds(self.visible.end).top()) { return Some(self.visible.end); }
        (self.visible.start..=self.visible.end).find(|&i| (self.grid.bounds(i).top() - point.y).abs() <= px(8.))
    }
}

#[test]
fn clip_titles_prefer_the_cut_over_the_source_file() {
    let lane = json!({"kind":"video"});
    let asset = json!({"name":"原片.mp4"});
    assert_eq!(clip_name(&json!({"name":"桥上"}), Some(&asset), &lane), "桥上");
    assert_eq!(clip_name(&json!({"name":"  "}), Some(&asset), &lane), "原片.mp4");
    assert_eq!(clip_name(&json!({"kind":"aiAudio","name":"独白"}), Some(&asset), &lane), "独白");
}

fn clip_name<'a>(block: &'a Value, asset: Option<&'a Value>, lane: &'a Value) -> &'a str {
    let name = label(&block["name"]).trim();
    if !name.is_empty() { return name; }
    asset.map(|a| label(&a["name"])).unwrap_or_else(|| track_name(kind(if ai(block) { block } else { lane })))
}

// Round once to GPUI pixels, using the same frame scale for all lane geometry.
fn x_at(frame: i64, scale: f64) -> f32 { (frame as f64 * scale) as f32 }

fn block_bounds(block: &Value, scale: f64, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x_at(start(block), scale)), px(3.)),
        gpui::size(px(x_at(duration(block), scale).max(2.)), px(height - 7.)))
}

impl CreationPanel {
    fn track_choices(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut add = style::actions().gap_1();
        for k in ["video", "audio"] {
            add = add.child(self.action(format!("video-add-{k}"), &format!("＋ {}", track_name(k)), window, cx,
                move |this, cx| this.add_track(k, cx)).px_2().text_size(type_px(15.)));
        }
        add
    }

    fn generation_choices(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut add = style::actions().gap_1();
        for &(mode, name) in [("aiVideo", crate::i18n::tr("视频分镜"))].iter().chain(inspector::AUDIO_MODES) {
            let name = crate::i18n::tr(name);
            add = add.child(self.action(format!("video-add-{mode}"), &format!("＋ {name}"), window, cx,
                move |this, cx| this.add_generation(mode, cx)).px_2().text_size(type_px(15.)));
        }
        add
    }

    pub(super) fn video_timeline(&mut self, seq: Rc<Value>, heights: layout::Heights, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        self.video.advance_timeline(&seq, window);
        let empty = rows(&seq["tracks"]).is_empty();
        let current = self.video.desk.timeline;
        let focus = window.use_keyed_state("video-timeline-keys", cx, |_, cx| cx.focus_handle().tab_stop(true)).read(cx).clone();
        let mut edit = style::actions().gap_1().child(studio::heading(crate::i18n::tr("时间线")).mr_2());
        for (tool, label, hint) in [
            (Pointer::Select, crate::i18n::tr("V 选择"), crate::i18n::tr("左右移时，上下换轨，拖到轨道边缘新建同类轨，拖两端裁减；Ctrl+单击加选")),
            (Pointer::Cut, crate::i18n::tr("C 裁减"), crate::i18n::tr("单击片段切分或切镜，拖两端裁减")),
            (Pointer::Ripple, crate::i18n::tr("X 波纹"), crate::i18n::tr("拖动普通片段的前半或后半，波纹裁减对应一端，后续片段同步移动")),
        ] {
            let focus = focus.clone();
            let button = self.action(("video-pointer", tool as usize), label, window, cx,
                move |this, _| this.video.desk.pointer = tool)
                .px_2().text_size(type_px(15.)).accessibility_label(format!("{label} · {hint}"))
                .tooltip(move |_, cx| cx.new(|_| crate::controls::StatusHint(hint.into(), p == NativePalette::Contrast)).into())
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.focus(&focus, cx);
                    window.prevent_default();
                });
            edit = edit.child(studio::active(button, self.video.desk.pointer == tool, p, window, cx));
        }
        for (tool, title) in [(Controls::Tracks, crate::i18n::tr("＋ 轨道")), (Controls::Generate, crate::i18n::tr("＋ 生成片段")), (Controls::Seek, crate::i18n::tr("片段与时间码定位")),
            (Controls::Markers, crate::i18n::tr("M 标记")), (Controls::Drag, crate::i18n::tr("拖动选项"))] {
            if tool == Controls::Tracks && empty { continue; }
            let open = current == Some(tool);
            let button = self.action(("timeline-tools", tool as usize), title, window, cx, move |this, _| {
                this.video.desk.timeline = (!open).then_some(tool);
            }).px_2().on_any_mouse_down(|_, window, _| window.prevent_default());
            edit = edit.child(studio::active(button, open, p, window, cx));
        }
        let mut tools = style::actions().gap_1();
        for (key, title, zoom) in [("-1", crate::i18n::tr("缩小"), Zoom::Step(-1)), ("1", crate::i18n::tr("放大"), Zoom::Step(1)),
            ("0", crate::i18n::tr("全片"), Zoom::Fit), ("frame", crate::i18n::tr("单帧"), Zoom::Frame)] {
            tools = tools.child(self.action(format!("video-zoom-{key}"), title, window, cx,
                move |this, _| this.timeline_zoom(zoom, None)).px_2());
        }
        for (dir, title) in [(-1, "←"), (0, crate::i18n::tr("播放头")), (1, "→")] {
            tools = tools.child(self.action(format!("video-pan-{dir}"), title, window, cx, move |this, _| {
                let width = this.video.timeline.bounds().size.width.as_f32();
                let x = if dir == 0 {
                    let rate = this.sequence().map(fps).unwrap_or(1.);
                    width * 0.5 - x_at(this.video.cursor, this.video.pixels_per_second() / rate)
                } else { this.video.timeline.offset().x.as_f32() - dir as f32 * width * 0.75 };
                this.video.pan(x);
            }).px_2());
        }
        let mut panel = pane(p, cx).flex_grow(1. - heights.monitor_share).flex_shrink_0()
            .child(style::actions().justify_between().child(edit).child(tools));
        if empty { panel = panel.child(self.track_choices(window, cx)); }
        let options = match current {
            Some(Controls::Tracks) if !empty => {
                let mut actions = self.track_choices(window, cx);
                if let Some(lane) = owner(&seq, &self.video.track) {
                    if lane["locked"] != true {
                        actions = actions.child(self.prop(lane, "name", crate::i18n::tr("轨道名称"), window, cx).w(px(144.)));
                    }
                    actions = actions.child(self.track_actions(lane, window, cx));
                }
                Some(actions)
            }
            Some(Controls::Generate) => Some(self.generation_choices(window, cx)),
            Some(Controls::Seek) => Some(self.timecode_controls(&seq, window, cx)),
            Some(Controls::Markers) => Some(self.marker_controls(&seq, window, cx)),
            Some(Controls::Drag) => Some(style::actions()
                .child(self.action("video-scale", if self.video.scale { crate::i18n::tr("AI 时长 · 等比缩放") } else { crate::i18n::tr("AI 时长 · 保留时点") }, window, cx,
                    |this, _| this.video.scale = !this.video.scale).selected(self.video.scale))
                .child(self.action("video-snap", if self.video.snap { crate::i18n::tr("✓ 吸附切点 · AI 模型时长") } else { crate::i18n::tr("素材逐帧 · AI 整秒") }, window, cx,
                    |this, _| this.video.snap = !this.video.snap).selected(self.video.snap))),
            _ => None,
        };
        let options = current.zip(options).map(|(tool, row)| (tool as usize, row));
        panel = panel.children(motion::drawer("timeline-options", options, p, window, cx));
        // Selection changes on pointer-down. Keep the grabbed lane under the pointer.
        let selection = self.clip_actions(&seq, window, cx);
        let menu = self.lane_menu(&seq, window, cx);
        panel.child(self.video_lanes(seq, focus, heights.tracks, cx)).child(selection).children(menu)
    }
}
