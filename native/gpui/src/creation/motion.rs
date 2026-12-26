//! Short, frame-driven transitions for the live editor. Only the destination owns input.
use super::*;
use gpui::{Bounds, Pixels, point, size};
use gpui_base::motion::{Interpolate, Presence, Transition, transition};
#[cfg(test)]
pub(super) use crate::controls::TestForeground;
pub(super) use crate::controls::motion_timing as timing;

pub(super) fn asset_ink(key: &ElementId, selected: bool, p: NativePalette, window: &mut Window, cx: &mut App) -> gpui::Rgba {
    let policy = timing(if selected { 160 } else { 85 }, p, window, cx);
    let gain = transition((key.clone(), "asset-ink"), if selected { 1_f32 } else { 0. }, policy, window, cx);
    rgb(p.colors().text).blend(rgb(p.selection_ink()).opacity(gain))
}

pub(super) fn tone(mut button: style::Projected<Button>, selected: bool, [idle, active]: [u32; 2], p: NativePalette,
    window: &mut Window, cx: &mut App) -> style::Projected<Button> {
    let key = button.interactivity().element_id.clone().unwrap();
    let lift = style::displayed_lift(key.clone(), window, cx);
    let gain = transition((key, "active"), if selected { 1_f32 } else { 0. }, timing(160, p, window, cx), window, cx);
    let ink = style::hover_ink(p, idle, lift).blend(style::hover_ink(p, active, lift).opacity(gain));
    button.selected(selected).text_color(ink)
}

#[derive(Clone, Copy, PartialEq)]
struct Page { order: usize, offset: f32 }

impl Interpolate for Page {
    fn interpolate(&self, next: &Self, t: f32) -> Self {
        // A reversal or third destination continues from the current displacement.
        let start = if self.order == next.order || self.offset != 0. { self.offset }
            else if next.order > self.order { 1. } else { -1. };
        Self { order: next.order, offset: start * (1. - t) }
    }
}

pub(super) fn switch(key: &'static str, order: usize, policy: Transition, window: &mut Window, cx: &mut App) -> f32 {
    transition(key, Page { order, offset: 0. }, policy, window, cx).offset
}

pub(super) fn page(key: &'static str, order: usize, body: Div, p: NativePalette, window: &mut Window, cx: &mut App) -> Div {
    let offset = switch(key, order, timing(185, p, window, cx), window, cx);
    body.when(offset != 0., |d| d.relative().top(px(8. * offset)).opacity(1. - 0.4 * offset.abs()))
}

// Keep navigation local to the content pane. Scroll handles, editors and
// input ownership stay on the live destination throughout the transition.
#[derive(Clone, PartialEq)]
struct Route {
    id: String,
    depth: usize,
    mode: String,
    x: f32,
    y: f32,
}

impl Interpolate for Route {
    fn interpolate(&self, next: &Self, t: f32) -> Self {
        let (x, y) = if self.x != 0. || self.y != 0. { (self.x, self.y) }
            else if self.depth != next.depth { (if next.depth > self.depth { 26. } else { -22. }, 0.) }
            else if self.id != next.id { (10., 3.) }
            else if self.mode != next.mode { (0., 7.) }
            else { (0., 0.) };
        Self { x: x * (1. - t), y: y * (1. - t), ..next.clone() }
    }
}

pub(super) fn navigate<D: Styled>(key: &'static str, id: &str, depth: usize, mode: String, body: D,
    p: NativePalette, window: &mut Window, cx: &mut App) -> D {
    let target = Route { id: id.into(), depth, mode, x: 0., y: 0. };
    let pose = transition(key, target, timing(245, p, window, cx).ease(|t| 1. - (1. - t).powi(4)), window, cx);
    if pose.x == 0. && pose.y == 0. { return body; }
    let opacity = 1. - (pose.x.abs() * 0.014 + pose.y.abs() * 0.036).min(0.38);
    body.relative().left(px(pose.x)).top(px(pose.y)).opacity(opacity)
}

impl CreationPanel {
    pub(super) fn folder_motion<D: Styled>(&self, key: &'static str, folder: &str, mode: String, body: D,
        window: &mut Window, cx: &mut App) -> D {
        let depth = if folder.is_empty() { 0 } else if folder == "folder:" { 1 }
            else { label(&self.data["assetDirectories"][folder]).split('/').count().max(2) };
        navigate(key, folder, depth, mode, body, self.palette, window, cx)
    }

    pub(super) fn library_motion(&self, area: Div, window: &mut Window, cx: &mut App) -> Div {
        let folder = self.form["assetFolder"].as_str().or(self.form["assetGroup"].as_str()).unwrap_or("");
        let mode = format!("{}:{}:{}", self.flat_library(), self.form["assetKind"], self.form["assetTag"]);
        self.folder_motion("library-navigation", folder, mode, area, window, cx)
    }
}

#[derive(Default)]
pub(super) struct Variants {
    pub id: Option<String>,
    pub amount: f32,
    pub open: bool,
}

impl Variants {
    pub fn sample(key: &'static str, target: Option<&str>, p: NativePalette, window: &mut Window, cx: &mut App) -> Self {
        let previous = window.use_keyed_state(key, cx, |_, _| None::<String>);
        let open = target.is_some();
        let Some(id) = target.or(previous.read(cx).as_deref()).map(str::to_owned) else { return Self::default() };
        let sample = Presence::new(format!("{key}-{id}"), open)
            .transition(timing(if open { 165 } else { 115 }, p, window, cx)).sample(window, cx);
        let id = sample.should_render().then_some(id);
        if *previous.read(cx) != id { previous.update(cx, |last, _| *last = id.clone()); }
        Self { id, amount: sample.progress, open }
    }
}

pub(super) fn drawer(key: &'static str, body: Option<(usize, Div)>, p: NativePalette,
    window: &mut Window, cx: &mut App) -> Option<Div> {
    let open = body.is_some();
    let amount = transition((key, "fold"), if open { 1_f32 } else { 0. },
        timing(if open { 165 } else { 115 }, p, window, cx), window, cx);
    if !open && amount == 0. { return None; }
    let height = window.use_keyed_state((ElementId::from(key), "height"), cx, |_, _| Rc::new(Cell::new(px(0.))));
    let height = height.read(cx).clone();
    let body = body.map(|(order, d)| page(key, order, d, p, window, cx)
        .when(amount < 1., |d| d.relative().top(px(-6. * (1. - amount)))));
    Some(crate::controls::appearance::reveal(height, amount, body).flex_none())
}

// Offset the actual anchor rather than painting a displaced copy. Glass,
// outside clicks and keyboard focus all follow the same surface.
pub(super) fn popup(mut body: gpui::Stateful<Div>, mut origin: gpui::Point<Pixels>, p: NativePalette,
    window: &mut Window, cx: &mut App) -> gpui::AnyElement {
    let key = body.interactivity().element_id.clone().unwrap();
    let progress = Presence::new(key, true).transition(timing(170, p, window, cx)).sample(window, cx).progress;
    origin.y += px(10. * (1. - progress));
    gpui::deferred(gpui::anchored().position(origin).snap_to_window()
        .child(body.opacity(0.6 + 0.4 * progress))).into_any_element()
}

#[test]
fn directory_motion_tracks_depth_and_retargets_from_the_displayed_pose() {
    let root = Route { id: "root".into(), depth: 1, mode: String::new(), x: 0., y: 0. };
    let sub = Route { id: "sub".into(), depth: 2, ..root.clone() };
    let pose = root.interpolate(&sub, 0.4);
    assert!(pose.x > 0. && sub.interpolate(&root, 0.).x < 0.);
    assert_eq!(pose.interpolate(&root, 0.).x, pose.x);
    assert_eq!(pose.interpolate(&root, 1.).x, 0.);
    assert!(root.interpolate(&Route { mode: "flat".into(), ..root.clone() }, 0.).y > 0.);
}

#[test]
fn switching_direction_reuses_the_current_pose_and_settles() {
    let page = |order| Page { order, offset: 0. };
    let (edit, captions, export) = (page(0), page(1), page(7));
    let start = edit.interpolate(&captions, 0.);
    assert_eq!(start.offset, 1.);
    assert_eq!(captions.interpolate(&edit, 0.).offset, -1.);
    let midway = edit.interpolate(&captions, 0.6);
    assert_eq!(midway.interpolate(&edit, 0.).offset, midway.offset);
    assert_eq!(midway.interpolate(&export, 0.).offset, midway.offset);
    assert_eq!(midway.interpolate(&export, 1.).offset, 0.);
    assert_eq!(edit.interpolate(&edit, 0.).offset, 0.);
}

/// Measure the active button in prepaint; the stroke follows its local position,
/// not the containing page's scroll or motion. Wrapping to another line snaps.
#[derive(Default)]
pub(super) struct Marker(Rc<Cell<Option<Bounds<Pixels>>>>);

impl Marker {
    pub(super) fn anchor(&self) -> impl IntoElement + use<> {
        let target = self.0.clone();
        gpui::canvas(move |bounds, _, _| target.set(Some(bounds)), |_, _, _, _| ())
            .absolute().inset_0().size_full()
    }

    pub(super) fn stroke(self, p: NativePalette) -> impl IntoElement {
        gpui::canvas(move |group, window, cx| {
            let button = self.0.get()?;
            let y = button.bottom() - group.top() - px(4.);
            let width = (button.size.width * 0.42).min(px(36.));
            let target = Bounds::new(point(button.center().x - group.left() - width * 0.5, y), size(width, px(2.)));
            let key = ElementId::from(("video-tool-marker", y.as_f32().round() as usize));
            let mut mark = transition(key, target, timing(205, p, window, cx), window, cx);
            mark.origin += group.origin;
            Some(mark)
        }, move |_, mark, window, _| {
            if let Some(mark) = mark {
                window.paint_quad(gpui::fill(mark, rgb(p.selection_ink())).corner_radii(px(1.)));
            }
        }).absolute().inset_0().size_full()
    }
}
