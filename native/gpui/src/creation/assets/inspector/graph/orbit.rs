use super::*;
use gpui::{ObjectFit, StyledImage, img, Point, MouseButton, MouseDownEvent, PinchEvent, CursorStyle};
mod sky;

mod camera;
pub(in crate::creation::assets::inspector) use camera::Camera;

#[derive(Clone, Copy)]
enum Target { Original, Entity, Job, Page(CreationPage), Missing }

pub(in crate::creation::assets::inspector) struct Star {
    target: Target,
    incoming: bool,
    id: String,
    title: String,
    role: String,
    hint: String,
    thumbnail: String,
}

impl Star {
    fn new(target: Target, id: &str, title: &str, role: &str, hint: &str) -> Self {
        Self { target, incoming: false, id: id.into(), title: title.into(), role: role.into(), hint: hint.into(), thumbnail: String::new() }
    }
}

impl Index {
    pub(in crate::creation::assets::inspector) fn stars(&self, project: &Value, item: &Value, entity: bool) -> Vec<Star> {
        let id = studio::id(item);
        let mut stars = Vec::new();
        let original = |source: &str, role: &str, job: &Value| {
            let old = studio::find(&job["references"], source);
            let Some(asset) = self.asset(project, source) else {
                return Star::new(Target::Missing, source, old.map(file_name).unwrap_or(source), role, tr("素材缺失"));
            };
            let mut star = Star::new(Target::Original, source, file_name(asset), role, label(&asset["path"]));
            star.thumbnail = label(&asset["thumbnail"]).to_owned();
            if let Some(old) = old && (old["path"] != asset["path"] || old["updatedAt"] != asset["updatedAt"]) {
                star.hint.push_str(&crate::tr_format!("\n任务原件：{}", "\nJob original: {}", label(&old["path"])));
            }
            star
        };
        let edges = self.edges.get(id);
        if entity {
            for (other, edge, incoming) in entities::connections(project, item) {
                let mut star = Star::new(Target::Entity, studio::id(other), label(&other["name"]),
                    label(&edge["label"]), label(&edge["note"]));
                star.incoming = incoming;
                if let Some(image) = entities::featured_image(&project["assets"], other, entities::display_look(other)) {
                    star.thumbnail = label(&image["thumbnail"]).to_owned();
                }
                stars.push(star);
            }
            for look in entities::looks(item) {
                let base = if item["variantMode"].is_string() { look } else { item };
                let refs = rows(look.get("assetIds").unwrap_or(&base["assetIds"]));
                let cover = look.get("coverId").or_else(|| look.get("assetIds").is_none().then_some(&base["coverId"]));
                let mut seen = BTreeSet::new();
                for source in cover.into_iter().chain(refs).filter_map(Value::as_str).filter(|s| seen.insert(*s)) {
                    let mut reference = original(source, entities::look_name(item, look), &Value::Null);
                    reference.incoming = true;
                    stars.push(reference);
                }
            }
        } else {
            for place in references::placements(project, item) {
                stars.push(Star::new(Target::Page(place.page), place.object, &place.title, tr("引用"), &place.detail));
            }
        }
        let producers = edges.filter(|_| !entity).map(|e| e.produced_by.as_slice()).unwrap_or_default();
        let users = if entity { self.entity_jobs.get(id) } else { edges.map(|e| &e.used_by) };
        let users = users.map(Vec::as_slice).unwrap_or_default();
        for (n, &i) in producers.iter().chain(users.iter().filter(|i| producers.binary_search(i).is_err())).enumerate() {
            let job = &project["jobs"][i];
            let input = &job["input"];
            let model = job["remote"]["model"].as_str().or(input["model"].as_str()).unwrap_or_else(|| providers::title(label(&input["provider"])));
            let tag = format!("#{}", n + 1);
            let first = stars.len();
            stars.push(Star::new(Target::Job, studio::id(job), model, &format!("{} {tag}", tr("任务")), studio::id(job)));
            if n < producers.len() {
                let role = format!("{} {tag}", tr("上游参考"));
                let mut seen = BTreeSet::new();
                for source in inputs(job).filter(|&s| s != id && seen.insert(s)) { stars.push(original(source, &role, job)); }
                for reference in rows(&input["entities"]) {
                    let key = label(&reference["entityId"]);
                    let Some(e) = studio::find(&project["entities"], key) else { continue };
                    let mut title = label(&e["name"]).to_owned();
                    if let Some(v) = studio::find(&e["variants"], label(&reference["variantId"])) { title.push_str(&format!(" · {}", label(&v["name"]))); }
                    stars.push(Star::new(Target::Page(CreationPage::Entities), key, &title, &role, tr("实体")));
                }
                for star in &mut stars[first..] { star.incoming = true; }
            }
            if n >= producers.len() || users.binary_search(&i).is_ok() {
                for output in self.outputs[i].iter().filter(|s| *s != id) {
                    stars.push(original(output, &format!("{} {tag}", tr("结果")), job));
                }
            }
        }
        stars
    }
}

#[test]
fn orbit_entity_edges_keep_direction_labels_notes_and_portraits() {
    let project = json!({"id":"p","revision":1,"entities":[
        {"id":"a","name":"春","relations":[{"entityId":"b","label":"师徒","note":"山门"}]},
        {"id":"b","name":"夏","coverId":"pic","relations":[{"entityId":"a","label":"旧友"}]}],
        "assets":[{"id":"pic","kind":"image","thumbnail":"summer.png"}]});
    let mut index = Index::default();
    index.sync(&project);
    let stars = index.stars(&project, &project["entities"][0], true);
    assert_eq!(stars.len(), 2);
    assert_eq!((&*stars[0].role, &*stars[0].hint, &*stars[0].thumbnail), ("师徒", "山门", "summer.png"));
    assert!(!stars[0].incoming && stars[1].incoming);
    assert_eq!(stars[1].role, "旧友");
    let reverse = index.stars(&project, &project["entities"][1], true);
    assert!(reverse.iter().any(|s| s.incoming && s.role == "师徒" && s.id == "a"));
}

#[test]
fn orbit_keeps_references_and_job_outputs_distinct() {
    let project = json!({"id":"p","revision":1,"assets":[{"id":"a"},{"id":"b"}],
        "jobs":[{"id":"job","input":{"entities":[{"entityId":"e"}],"assetIds":["a"]},"outputIds":["b"]}]});
    let mut index = Index::default();
    index.sync(&project);
    let entity = json!({"id":"e","assetIds":["a"],"coverId":"a"});
    let stars = index.stars(&project, &entity, true);
    assert_eq!(stars.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "job", "b"]);
    assert!(stars[0].incoming && !stars[1].incoming && !stars[2].incoming);
    let stars = index.stars(&project, &project["assets"][1], false);
    assert!(stars.iter().all(|s| s.incoming));
    assert_eq!(stars.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["job", "a"]);
}

fn slot(pos: Point<Pixels>, offset: f32, scale: f32) -> Div {
    div().absolute().left(gpui::relative(0.5)).top(gpui::relative(0.5))
        .ml(pos.x - px(52. * scale)).mt(pos.y + px(offset * scale)).w(px(104. * scale))
        .flex().flex_col().items_center()
}

fn portrait(path: &str, side: f32, glyph: &str, color: gpui::Rgba) -> Div {
    let circle = div().size(px(side)).flex_none().rounded_full().overflow_hidden()
        .flex().items_center().justify_center().bg(color.opacity(0.13));
    if path.is_empty() {
        circle.text_color(color).text_size(px(side * 0.52)).child(glyph.to_owned())
    } else {
        circle.child(img(std::path::Path::new(path)).size_full().object_fit(ObjectFit::Cover))
    }
}

impl CreationPanel {
    pub(in crate::creation::assets::inspector) fn relation_graph(&self, item: &Value, entity: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = &self.asset_grid.inspector;
        let p = self.palette;
        let ink = rgb(p.selection_ink());
        let stars = state.index.orbit.as_deref().unwrap_or_default();
        let orbit = sky::Orbit::new(stars.len());
        let camera = &state.camera;
        let area = camera.bounds.get().size;
        let scale = camera.scale(orbit);
        let pan = camera.pan;
        let labels = scale >= 0.52;
        let mut rays = Vec::with_capacity(stars.len());
        let mut nodes = Vec::with_capacity(stars.len());
        let cover = if entity { entities::featured_image(&self.data["project"]["assets"], item, entities::display_look(item)) } else { Some(item) };
        let name = if entity { label(&item["name"]) } else { file_name(item) };
        let center = slot(pan, -37., scale).child(portrait(cover.map(|a| label(&a["thumbnail"])).unwrap_or_default(), 74. * scale, "✦", ink));
        for (i, star) in stars.iter().enumerate() {
            use crate::theme::Role;
            let glyph = match star.target {
                Target::Job => "✧", Target::Missing => "?", Target::Original => "◇",
                Target::Entity | Target::Page(CreationPage::Entities) => "♙", Target::Page(CreationPage::Video) => "▷",
                Target::Page(_) => "⌘",
            };
            let color = if p == NativePalette::Contrast { rgb(p.colors().text) }
                else if matches!(star.target, Target::Missing) { rgb(Role::Alert.rgb()) }
                else if star.incoming { rgb(Role::Blue.rgb()) } else { rgb(Role::Warm.rgb()) };
            let hint = format!("{} · {}\n{}", star.role, star.title, star.hint);
            let offset = orbit.position(i) * scale;
            let position = offset + pan;
            let mut ray = sky::Ray { offset, color, incoming: star.incoming, lift: 0. };
            if position.x.abs() > area.width * 0.5 + px(52. * scale)
                || position.y.abs() > area.height * 0.5 + px(59. * scale) {
                rays.push(ray);
                continue;
            }
            let index = i;
            let id = star.id.clone();
            let target = star.target;
            let key = gpui::ElementId::from(format!("orbit-{index}-{id}"));
            let enabled = self.ready() && !matches!(target, Target::Missing);
            let above = labels && offset.y < px(-1.);
            let node = slot(position, if above { -59. } else { -22. }, scale).id(key.clone())
                .when(above, |d| d.flex_col_reverse());
            let (node, lift) = style::feedback(node, key.clone(), self.wire.scope().epoch, enabled, p, window, cx);
            ray.lift = lift;
            rays.push(ray);
            let button = style::action((key, "open"), "", enabled, self.wire.scope().epoch, p, window, cx)
                .size(px(44. * scale)).min_w_0().min_h_0().flex_none().p_0().gap_0().child(portrait(&star.thumbnail, 40. * scale, glyph, color))
                .accessibility_label(hint.clone());
            let node = node.child(button).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(move |this, event, _, cx| {
                if !enabled || !primary_activation(event) { return; }
                match target {
                    Target::Entity => {
                        this.locate_library_item(&id, true);
                        this.show_graph(true);
                    }
                    Target::Original => this.locate_library_item(&id, false),
                    Target::Job => this.open_graph_job(&id, cx),
                    Target::Page(page) => this.open_project(&studio::id(&this.data["project"]).to_owned(), page, &id, cx),
                    Target::Missing => (),
                }
                cx.stop_propagation();
                cx.notify();
            })).when(enabled, |d| d.cursor_pointer())
                .tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone().into(), p == NativePalette::Contrast)).into())
                .when(labels, |node| node.child(div().max_w_full().truncate().flex_none().h(px(20. * scale)).text_size(px(16. * scale)).line_height(px(20. * scale))
                    .text_color(style::hover_ink(p, p.colors().text, lift)).child(star.title.clone()))
                .child(div().max_w_full().truncate().text_color(color).flex_none().h(px(17. * scale)).text_size(px(14. * scale)).line_height(px(17. * scale)).child(star.role.clone())));
            nodes.push(node);
        }
        let sky = self.orbit_surface(orbit, cx)
            .child(sky::backdrop(rays, p, pan, scale, orbit.radius)).child(center).children(nodes);
        let controls = div().w_full().flex().items_center().gap_1().flex_none()
            .child(div().flex_1().min_w_0().truncate().text_color(ink).text_size(type_px(15.)).child(name.to_owned()))
            .child(studio::caption(&stars.len().to_string(), p))
            .child(self.action("orbit-out", "−", window, cx, move |this, _| this.asset_grid.inspector.camera.step(orbit, 0.8))
                .size(px(30.)).p_0().accessibility_label(tr("缩小")))
            .child(self.action("orbit-fit", "⊙", window, cx, |this, _| this.asset_grid.inspector.camera.fit())
                .size(px(30.)).p_0().accessibility_label(tr("适应视图"))
                .tooltip(move |_, cx| cx.new(|_| StatusHint(tr("适应视图").into(), p == NativePalette::Contrast)).into()))
            .child(self.action("orbit-in", "+", window, cx, move |this, _| this.asset_grid.inspector.camera.step(orbit, 1.25))
                .size(px(30.)).p_0().accessibility_label(tr("放大")));
        div().w_full().flex().flex_col().items_center().gap_1().child(controls).child(sky)
            .when(stars.is_empty(), |d| d.child(creation_hint(tr("当前工程暂无引用。"), p)))
    }
}
