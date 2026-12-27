//! Job edges use the captured inputs and actual results, never names or prompt proximity.
use super::*;

#[derive(Default)]
struct Edges {
    produced_by: Vec<usize>,
    used_by: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Index {
    project: String,
    revision: Option<u64>,
    pub(super) orbit: Option<Vec<Star>>,
    assets: BTreeMap<String, usize>,
    edges: BTreeMap<String, Edges>,
    outputs: Vec<Vec<String>>,
    entity_jobs: BTreeMap<String, Vec<usize>>,
}

fn inputs(job: &Value) -> impl Iterator<Item = &str> {
    rows(&job["input"]["assetIds"]).iter().filter_map(Value::as_str)
        .chain(rows(&job["references"]).iter().map(studio::id))
}

impl Index {
    pub(super) fn sync(&mut self, project: &Value) {
        let revision = project["revision"].as_u64();
        if self.project == studio::id(project) && self.revision == revision { return; }
        *self = Self { project: studio::id(project).to_owned(), revision, ..Default::default() };
        let mut delivered = BTreeMap::<_, Vec<_>>::new();
        for (i, asset) in rows(&project["assets"]).iter().enumerate() {
            self.assets.insert(studio::id(asset).to_owned(), i);
            if let Some(job) = asset["jobId"].as_str() {
                delivered.entry(job).or_default().push(studio::id(asset));
            }
        }
        for (i, job) in rows(&project["jobs"]).iter().enumerate() {
            for reference in rows(&job["input"]["entities"]) {
                let Some(id) = reference["entityId"].as_str() else { continue };
                let jobs = self.entity_jobs.entry(id.to_owned()).or_default();
                if jobs.last() != Some(&i) { jobs.push(i); }
            }
            for id in inputs(job) {
                let users = &mut self.edges.entry(id.to_owned()).or_default().used_by;
                if users.last() != Some(&i) { users.push(i); }
            }
            let results = if let Some(ids) = job["outputIds"].as_array() {
                ids.iter().filter_map(Value::as_str).collect()
            } else if let Some(id) = job["outputId"].as_str() { vec![id] }
            else { delivered.remove(studio::id(job)).unwrap_or_default() };
            for id in &results {
                self.edges.entry((*id).to_owned()).or_default().produced_by.push(i);
            }
            self.outputs.push(results.into_iter().map(str::to_owned).collect());
        }
    }

    pub(super) fn asset<'a>(&self, project: &'a Value, id: &str) -> Option<&'a Value> {
        self.assets.get(id).map(|&i| &project["assets"][i])
    }

    pub(super) fn producers<'a>(&'a self, project: &'a Value, asset: &Value) -> impl Iterator<Item = &'a Value> {
        self.edges.get(studio::id(asset)).into_iter().flat_map(|edges| &edges.produced_by)
            .map(move |&i| &project["jobs"][i])
    }
}

mod orbit;
pub(super) use orbit::{Camera, Star};

impl CreationPanel {
    pub(super) fn inspect_location(&self, asset: &Value, key: &str, title: &str, window: &mut Window,
        cx: &mut Context<Self>) -> style::Projected<Button> {
        let id = studio::id(asset).to_owned();
        self.action(format!("{key}-{id}"), title, window, cx, move |this, _| {
            this.locate_library_item(&id, false);
            this.form["assetAnchor"] = json!(id);
        }).h(px(34.)).px_2().text_size(type_px(15.))
    }

    fn open_graph_job(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(job) = studio::find(&self.data["project"]["jobs"], id) else { return };
        let page = jobs::job_page(job);
        let target = match page {
            CreationPage::Nodes => label(&job["nodeId"]), CreationPage::Video => label(&job["input"]["sequenceId"]), _ => "",
        }.to_owned();
        if page == CreationPage::Images { self.switch_page(page, id, None); }
        else {
            self.switch_page(page, &target, None);
            if page == CreationPage::Nodes { self.locate_node(&target, cx); }
            self.show_jobs(true);
        }
        self.form["nodeJob"] = json!(id);
    }

    pub(super) fn inspect_job(&self, job: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = studio::id(job).to_owned();
        let name = job["remote"]["model"].as_str().or(job["input"]["model"].as_str())
            .unwrap_or_else(|| providers::title(label(&job["input"]["provider"])));
        let title = crate::tr_format!("任务 · {name} · {id}", "Job · {name} · {id}");
        div().w_full().min_w_0().child(self.action(format!("inspect-job-{id}"), &title, window, cx, move |this, cx| {
            this.open_graph_job(&id, cx);
        }).w_full().px_2().h(px(34.)).text_size(type_px(15.)).accessibility_label(title.clone()))
    }

    pub(super) fn entity_details(&self, entity: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut body = div().w_full().min_w_0().flex().flex_col().gap_2()
            .child(studio::heading(label(&entity["name"])).text_color(rgb(self.palette.selection_ink())));
        let tags = rows(&entity["tags"]).iter().filter_map(Value::as_str).collect::<Vec<_>>();
        if !tags.is_empty() { body = body.child(studio::caption(&tags.join(" · "), self.palette)); }
        for (i, (other, edge, incoming)) in entities::connections(&self.data["project"], entity).enumerate() {
            if i == 0 { body = body.child(studio::heading(tr("关系"))); }
            let arrow = if incoming { "←" } else { "→" };
            let title = format!("{arrow}  @{}  ·  {}", label(&other["name"]), label(&edge["label"]));
            let target = studio::id(other).to_owned();
            let button = self.action(("related-entity", i), &title, window, cx,
                move |this, _| this.locate_library_item(&target, true));
            body = body.child(button.w_full().truncate().text_size(type_px(16.)).accessibility_label(title));
            let note = label(&edge["note"]);
            if !note.is_empty() { body = body.child(studio::caption(note, self.palette)); }
        }
        for look in entities::looks(entity) {
            let variant = (!std::ptr::eq(entity, look)).then_some(look);
            body = body.child(self.look_summary(entity, variant, entities::look_name(entity, look), cx));
        }
        body
    }
}

#[cfg(test)]
#[test]
fn references_follow_ids_and_revisions_including_legacy_deliveries() {
    let mut project = json!({"id":"p","revision":1,"assets":[{"id":"a"},{"id":"b","jobId":"historical"}],
        "jobs":[{"id":"historical","references":[{"id":"a"}],"input":{"assetIds":["a"]}},
            {"id":"next","input":{"assetIds":["b"],"entities":[{"entityId":"e"},{"entityId":"e","variantId":"v"}]},"outputIds":["c","d"]}]});
    let mut index = Index::default();
    index.sync(&project);
    assert_eq!(index.entity_jobs["e"], [1]);
    assert_eq!(index.edges["a"].used_by, [0]);
    assert_eq!(index.edges["b"].produced_by, [0]);
    assert_eq!(index.edges["b"].used_by, [1]);
    assert_eq!(index.outputs[1], ["c", "d"]);
    project["revision"] = json!(2);
    project["jobs"] = json!([]);
    index.sync(&project);
    assert!(index.edges.is_empty());
    assert!(index.entity_jobs.is_empty());
}
