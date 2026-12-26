use super::*;
use gpui::{PathBuilder, relative};

const PAGE: usize = 6;

#[derive(Clone, Copy)]
enum Target { Original, Job, Page(CreationPage), Missing }

pub(in crate::creation::assets::inspector) struct Star {
    target: Target,
    id: String,
    title: String,
    role: String,
    hint: String,
    thumbnail: String,
}

impl Star {
    fn new(target: Target, id: &str, title: &str, role: &str, hint: &str) -> Self {
        Self { target, id: id.into(), title: title.into(), role: role.into(), hint: hint.into(), thumbnail: String::new() }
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
            for look in entities::looks(item) {
                let base = if item["variantMode"].is_string() { look } else { item };
                let refs = rows(look.get("assetIds").unwrap_or(&base["assetIds"]));
                let cover = look.get("coverId").or_else(|| look.get("assetIds").is_none().then_some(&base["coverId"]));
                let mut seen = BTreeSet::new();
                for source in cover.into_iter().chain(refs).filter_map(Value::as_str).filter(|s| seen.insert(*s)) {
                    stars.push(original(source, entities::look_name(item, look), &Value::Null));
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
            let direction = if n < producers.len() { "→ ◎" } else { "◎ →" };
            stars.push(Star::new(Target::Job, studio::id(job), model, &format!("{direction} {} {tag}", tr("任务")), studio::id(job)));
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
fn orbit_keeps_references_and_job_outputs_distinct() {
    let project = json!({"id":"p","revision":1,"assets":[{"id":"a"},{"id":"b"}],
        "jobs":[{"id":"job","input":{"entities":[{"entityId":"e"}],"assetIds":["a"]},"outputIds":["b"]}]});
    let mut index = Index::default();
    index.sync(&project);
    let entity = json!({"id":"e","assetIds":["a"],"coverId":"a"});
    let stars = index.stars(&project, &entity, true);
    assert_eq!(stars.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a", "job", "b"]);
    let stars = index.stars(&project, &project["assets"][1], false);
    assert_eq!(stars.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["job", "a"]);
}

fn position(i: usize, count: usize) -> (f32, f32) {
    let angle = std::f32::consts::TAU * i as f32 / count as f32;
    (0.5 + 0.34 * angle.sin(), 0.5 - 0.375 * angle.cos())
}

fn slot(x: f32, y: f32) -> Div {
    div().absolute().left(relative(x - 0.155)).top(relative(y)).mt(px(-40.)).w(relative(0.31)).h(px(80.))
        .flex().flex_col().items_center().justify_center().overflow_hidden()
}

impl CreationPanel {
    pub(in crate::creation::assets::inspector) fn relation_graph(&self, item: &Value, entity: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let state = &self.asset_grid.inspector;
        let p = self.palette;
        let ink = rgb(p.selection_ink());
        let all = state.index.orbit.as_deref().unwrap_or_default();
        let pages = all.len().div_ceil(PAGE).max(1);
        let page = state.orbit.min(pages - 1);
        let stars = &all[page * PAGE..all.len().min((page + 1) * PAGE)];
        let count = stars.len();
        let mut sky = div().relative().w_full().h(px(364.)).flex_none().child(canvas(|_, _, _| (), move |b, _, window, _| {
            let mut lines = PathBuilder::stroke(px(1.3));
            for i in 0..count {
                let (x, y) = position(i, count);
                let delta = point(b.size.width * (x - 0.5), b.size.height * (y - 0.5));
                lines.move_to(b.center() + delta * 0.30);
                lines.line_to(b.center() + delta * 0.78);
            }
            if count > 0 && let Ok(path) = lines.build() { window.paint_path(path, ink.opacity(0.72)); }
        }).absolute().inset_0().size_full());
        let cover = if entity { entities::featured_image(&self.data["project"]["assets"], item, entities::display_look(item)) } else { Some(item) };
        let name = if entity { label(&item["name"]) } else { file_name(item) };
        let icon = |path: &str, side: f32| self.thumb(path, side, side).rounded_full().bg(ink.opacity(0.18))
            .flex().items_center().justify_center().when(path.is_empty(), |d| d.child("✦"));
        sky = sky.child(slot(0.5, 0.5).child(icon(cover.map(|a| label(&a["thumbnail"])).unwrap_or_default(), 48.))
            .child(div().max_w_full().truncate().text_color(ink).text_size(type_px(14.)).child(name.to_owned())));
        for (i, star) in stars.iter().enumerate() {
            let (x, y) = position(i, count);
            let hint = format!("{} · {}\n{}", star.role, star.title, star.hint);
            let index = page * PAGE + i;
            let id = star.id.clone();
            let target = star.target;
            let button = self.action(format!("orbit-{index}-{id}"), "", window, cx, move |this, cx| {
                match target {
                    Target::Original => this.locate_library_item(&id, false),
                    Target::Job => this.open_graph_job(&id, cx),
                    Target::Page(page) => this.open_project(&studio::id(&this.data["project"]).to_owned(), page, &id, cx),
                    Target::Missing => (),
                }
            }).size_full().flex_col().gap_0().px_1().py_0().text_size(type_px(13.)).line_height(px(18.))
                .child(icon(&star.thumbnail, 32.))
                .child(div().max_w_full().truncate().text_color(ink).child(star.role.clone()))
                .child(div().max_w_full().truncate().child(star.title.clone()))
                .accessibility_label(hint.clone()).tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone().into(), p == NativePalette::Contrast)).into());
            sky = sky.child(slot(x, y).child(button));
        }
        let mut body = div().w_full().flex().flex_col().items_center();
        if pages > 1 {
            let step = |delta: usize| move |this: &mut Self, _: &mut Context<Self>| this.asset_grid.inspector.orbit = (page + delta) % pages;
            body = body.child(style::actions().child(self.action("orbit-prev", tr("上一页"), window, cx, step(pages - 1)))
                .child(format!("{} / {pages}", page + 1)).child(self.action("orbit-next", tr("下一页"), window, cx, step(1))));
        }
        body.child(sky).when(count == 0, |d| d.child(creation_hint(tr("当前工程暂无引用。"), p)))
    }
}
