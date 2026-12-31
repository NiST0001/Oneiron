use super::*;
use crate::controls::{StatusHint, orbit::{Camera, Orbit, OrbitHost, slot}, primary_activation};
use gpui::{MouseButton, MouseMoveEvent, Point, Pixels, canvas, point};
use std::collections::{BTreeSet, HashMap};

#[path = "graph/edge.rs"]
mod edge;
#[cfg(test)]
#[path = "graph/tests.rs"]
mod tests;
use edge::Edge;

#[derive(Default)]
pub(in crate::bots) struct Network {
    camera: Camera,
    inside: bool,
    portraits: Option<gpui::WeakEntity<BotPanel>>,
}

impl Network {
    pub(in crate::bots) fn cancel(&mut self) {
        self.camera.cancel();
        self.inside = false;
    }

    pub(in crate::bots) fn reset(&mut self) {
        self.cancel();
        self.camera.fit();
    }
}

impl OrbitHost for BotPanel {
    fn camera(&self) -> &Camera { &self.network.camera }
    fn camera_mut(&mut self) -> &mut Camera { &mut self.network.camera }
}

fn endpoints(link: &Value) -> (&str, &str) {
    (label(&link["from"]), label(&link["to"]))
}

fn describe(link: &Value, name: &impl Fn(&str) -> String) -> String {
    let (from, to) = endpoints(link);
    let state = match label(&link["status"]) {
        "proposed" => tr("意向"), "reported" => tr("转述"), "confirmed" => tr("已确认"), _ => tr("已结束"),
    };
    let mut text = format!("{} → {} · {} · {state}", name(from), name(to), label(&link["label"]));
    for (key, title) in [("familiarity", "熟悉程度"), ("trust", "信任"), ("feeling", "情感倾向")] {
        if let Some(value) = link[key].as_str() { text.push_str(&format!("\n{}: {value}", tr(title))); }
    }
    text
}

fn members<'a>(people: &'a [Value], links: &'a [Value], selected: &'a str) -> Vec<&'a str> {
    let all = selected.is_empty();
    let center = if all { "self" } else { selected };
    let mut peers = BTreeSet::new();
    for link in links {
        let (a,b) = endpoints(link);
        peers.extend([a,b]);
    }
    peers.remove(center);
    let mut ids = vec![center];
    for person in people {
        let id = label(&person["id"]);
        if peers.remove(id) || (all && id != center) { ids.push(id); }
    }
    ids.extend(peers);
    ids
}

impl BotPanel {
    pub(crate) fn bind_portraits(&mut self, bots: &Entity<Self>, cx: &mut Context<Self>) {
        self.network.portraits = Some(bots.downgrade());
        cx.observe(bots, |panel, _, cx| {
            if panel.form["page"]["person"].is_string() { cx.notify(); }
        }).detach();
    }

    pub(super) fn relationship_graph(&self, directory: &Value, selected: &str, name: &impl Fn(&str) -> String,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let contrast = p == NativePalette::Contrast;
        let links = rows(&directory["links"]);
        let ids = members(rows(&directory["people"]), links, selected);
        let (orbit, mut positions) = Orbit::rings(ids.len() - 1);
        let camera = self.camera();
        let scale = camera.scale(orbit);
        let rect = camera.bounds.get();
        let origin = rect.center() + camera.pan;
        for pos in &mut positions { *pos = *pos * scale; }
        let index: HashMap<_,_> = ids.iter().enumerate().map(|(i,id)| (*id,i)).collect();
        let pairs: BTreeSet<_> = links.iter().map(endpoints).collect();
        let mut adjacent = vec![Vec::new(); ids.len()];
        let mut edges = Vec::new();
        for (i, link) in links.iter().enumerate() {
            let (a,b) = endpoints(link);
            let (from,to) = (index[a], index[b]);
            adjacent[from].push(i);
            adjacent[to].push(i);
            edges.push(Edge::new(from, to, &positions, scale, pairs.contains(&(b,a)), label(&link["status"])));
        }
        let mouse = window.mouse_position();
        let at = mouse - origin;
        let hover = self.network.inside && self.enabled && self.wire.scope().active && !camera.dragging()
            && window.is_window_active() && rect.contains(&mouse);
        let node = hover.then(|| positions.iter().enumerate().position(|(i,pos)| {
            let d = at - *pos;
            let r = if i == 0 { 36. } else { 22. };
            d.x.abs() <= px(52. * scale) && d.y >= px(-(r + if pos.y < px(0.) { 21. } else { 0. }) * scale)
                && d.y <= px((r + if pos.y >= px(0.) { 21. } else { 0. }) * scale)
        })).flatten();
        let hit = if hover && node.is_none() { edge::nearest(&edges, at) } else { None };
        let mut bright = vec![false; ids.len()];
        if let Some(i) = node { bright[i] = true; }
        for (i, edge) in edges.iter_mut().enumerate() {
            let active = hit == Some(i) || node.is_some_and(|n| n == edge.from || n == edge.to);
            if active { bright[edge.from] = true; bright[edge.to] = true; }
            let key = format!("bond-{:?}", endpoints(&links[i]));
            edge.lift = style::selection_gain(key.into(), active, p, window, cx);
        }
        let focus = style::selection_gain("star-focus".into(), node.is_some() || hit.is_some(), p, window, cx);
        let pan = camera.pan;
        let sky = canvas(|_,_,_| (), move |bounds, _, window, _| {
            for edge in &edges { edge.paint(bounds.center() + pan, focus, p, window); }
        }).absolute().inset_0().size_full();
        let mut surface = self.orbit_surface(orbit, cx).flex_none().h(px(510.)).child(sky)
            .on_hover(cx.listener(|panel, inside: &bool, _, cx| {
                panel.network.inside = *inside;
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|_, _: &MouseMoveEvent, _, cx| cx.notify()));
        let source = self.network.portraits.as_ref().and_then(|w| w.upgrade());
        let user = PersonalProfile::current(cx);
        for (i, &id) in ids.iter().enumerate() {
            let pos = positions[i] + pan;
            if pos.x.abs() > rect.size.width * 0.5 + px(52. * scale)
                || pos.y.abs() > rect.size.height * 0.5 + px(60. * scale) { continue; }
            let title = name(id);
            let image = if id == "user" { user.image.clone() } else {
                let bot = if id == "self" { Some(label(&self.selected["botId"])) } else { id.strip_prefix("bot:") };
                bot.and_then(|key| source.as_ref()?.read(cx).avatars.get(key).cloned())
            };
            let key = ElementId::from(format!("star-{id}"));
            let r = if i == 0 { 36. } else { 22. };
            let above = positions[i].y < px(0.);
            let show = i == 0 || scale >= 0.5 || node == Some(i);
            let gain = style::selection_gain((key.clone(), "focus").into(), bright[i], p, window, cx);
            let mut hint = format!("{title} · {id}");
            for &j in adjacent[i].iter().take(3) {
                hint.push_str(&format!("\n{}", describe(&links[j], name)));
            }
            let face = self.badge(&title, image.as_ref(), (2. * r - 3.) * scale, false);
            let enabled = self.action_ready();
            let target = id.to_owned();
            let button = style::action((key.clone(), "open"), "", enabled, self.wire.scope().epoch, p, window, cx)
                .size(px(2. * r * scale)).min_w_0().min_h_0().rounded_full().flex_none().p_0().gap_0()
                .child(face).accessibility_label(hint.clone()).with_images();
            let star = slot(pos, -r - if above && show { 21. } else { 0. }, scale).id(key)
                .when(above, |d| d.flex_col_reverse())
                .when(!contrast, |d| d.opacity(1. - 0.65 * focus * (1. - gain)))
                .child(button)
                .when(show, |d| d.child(div().max_w_full().truncate().flex_none().h(px(21. * scale))
                    .text_size(px((16. * scale).max(11.))).line_height(px(21. * scale))
                    .text_color(style::hover_ink(p, if i == 0 { p.selection_ink() } else { p.colors().text }, gain))
                    .child(title)))
                .when(enabled, |d| d.cursor_pointer())
                .on_mouse_down(MouseButton::Left, |_,_,cx| cx.stop_propagation())
                .on_click(cx.listener(move |panel, event, _, cx| {
                    if enabled && panel.action_ready() && primary_activation(event) {
                        panel.open_person(&target, cx);
                        cx.stop_propagation();
                    }
                }))
                .tooltip(move |_,cx| cx.new(|_| StatusHint(hint.clone().into(), contrast)).into());
            surface = surface.child(star);
        }
        if let Some(i) = hit {
            let hint = cx.new(|_| StatusHint(describe(&links[i], name).into(), contrast));
            surface = surface.child(gpui::deferred(gpui::anchored().position(mouse + point(px(14.),px(16.)))
                .snap_to_window().child(hint)));
        }
        let controls = style::actions().child(div().flex_1().min_w_0().truncate().child(name(ids[0])))
            .child(self.action("person-out", "−", window, cx, move |p,_| p.camera_mut().step(orbit, 0.8)).accessibility_label(tr("缩小")))
            .child(self.action("person-fit", "⊙", window, cx, |p,_| p.camera_mut().fit()).accessibility_label(tr("适应视图")))
            .child(self.action("person-in", "+", window, cx, move |p,_| p.camera_mut().step(orbit, 1.25)).accessibility_label(tr("放大")));
        style::settings_card(tr("社会关系网络"), "", p, cx).child(controls).child(surface)
            .when(self.facts["mind"]["network"] != true, |d| d.child(tr("关系更新已暂停")))
            .when(links.is_empty(), |d| d.child(style::settings_hint(tr("暂无关系记录"), p)))
    }
}
