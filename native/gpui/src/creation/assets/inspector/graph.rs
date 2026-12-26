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
    assets: BTreeMap<String, usize>,
    edges: BTreeMap<String, Edges>,
    outputs: Vec<Vec<String>>,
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

fn branch(p: NativePalette, child: impl IntoElement) -> Div {
    let ink = rgb(p.selection_ink());
    div().relative().w_full().min_w_0().flex_none().pl(px(18.)).py_1()
        .child(div().absolute().left(px(4.)).top_0().bottom_0().w(px(1.)).bg(ink))
        .child(div().absolute().left(px(4.)).top(px(21.)).w(px(12.)).h(px(1.)).bg(ink))
        .child(child)
}

impl CreationPanel {
    pub(super) fn inspect_location(&self, asset: &Value, key: &str, title: &str, window: &mut Window,
        cx: &mut Context<Self>) -> style::Projected<Button> {
        let id = studio::id(asset).to_owned();
        self.action(format!("{key}-{id}"), title, window, cx, move |this, _| {
            this.locate_item(&id);
            this.form["assetAnchor"] = json!(id);
        }).h(px(34.)).px_2().text_size(type_px(15.))
    }

    pub(super) fn inspect_job(&self, job: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = studio::id(job).to_owned();
        let page = jobs::job_page(job);
        let target = match page {
            CreationPage::Nodes => label(&job["nodeId"]), CreationPage::Video => label(&job["input"]["sequenceId"]), _ => "",
        }.to_owned();
        let name = job["remote"]["model"].as_str().or(job["input"]["model"].as_str())
            .unwrap_or_else(|| providers::title(label(&job["input"]["provider"])));
        let title = crate::tr_format!("任务 · {name} · {id}", "Job · {name} · {id}");
        div().w_full().min_w_0().child(self.action(format!("inspect-job-{id}"), &title, window, cx, move |this, cx| {
            if page == CreationPage::Images {
                this.switch_page(page, &id, None);
            } else {
                this.switch_page(page, &target, None);
                if page == CreationPage::Nodes { this.locate_node(&target, cx); }
                this.show_jobs(true);
            }
            this.form["nodeJob"] = json!(id);
        }).w_full().px_2().h(px(34.)).text_size(type_px(15.)).accessibility_label(title.clone()))
    }

    fn relation_asset(&self, job: &Value, id: &str, input: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let current = self.asset_grid.inspector.index.asset(&self.data["project"], id);
        let snapshot = input.then(|| studio::find(&job["references"], id)).flatten();
        let Some(asset) = current else {
            let name = snapshot.map(file_name).unwrap_or(id);
            return branch(p, studio::caption(&crate::tr_format!("{name} · 原件缺失", "{name} · Original missing"), p));
        };
        let key = format!("inspect-{input}-{}", studio::id(job));
        let mut row = div().min_w_0().w_full().flex().flex_col().gap_1();
        if let Some(old) = snapshot && (old["path"] != asset["path"] || old["updatedAt"] != asset["updatedAt"]) {
            row = row.child(studio::caption(&crate::tr_format!("任务原件：{}", "Job original: {}", label(&old["path"])), p));
        }
        let caption = format!("{} · {}", file_name(asset), media_info(asset));
        branch(p, row.child(self.inspect_location(asset, &key, &caption, window, cx).w_full().accessibility_label(caption.clone())))
    }

    pub(super) fn relation_graph(&self, asset: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let project = &self.data["project"];
        let index = &self.asset_grid.inspector.index;
        let id = studio::id(asset);
        let mut graph = div().w_full().min_w_0().flex().flex_col().gap_1();
        for job in index.producers(project, asset) {
            graph = graph.child(studio::caption(tr("上游参考"), p));
            let mut seen = BTreeSet::new();
            for source in inputs(job).filter(|&a| a != id && seen.insert(a)) {
                graph = graph.child(self.relation_asset(job, source, true, window, cx));
            }
            for reference in rows(&job["input"]["entities"]) {
                let entity = label(&reference["entityId"]).to_owned();
                let Some(item) = studio::find(&project["entities"], &entity) else { continue };
                let mut title = format!("{} · {}", tr("实体"), label(&item["name"]));
                let variant = label(&reference["variantId"]);
                if let Some(look) = studio::find(&item["variants"], variant) { title.push_str(&format!(" · {}", label(&look["name"]))); }
                graph = graph.child(branch(p, self.action(format!("inspect-entity-{}-{entity}-{variant}", studio::id(job)), &title, window, cx,
                    move |this, _| this.switch_page(CreationPage::Entities, &entity, None)).w_full().text_size(type_px(15.))));
            }
            graph = graph.child(self.inspect_job(job, window, cx)).child(studio::caption("↓", p).self_center());
        }
        graph = graph.child(studio::heading(file_name(asset)).text_color(rgb(p.selection_ink())).self_center())
            .child(studio::caption(&media_info(asset), p).self_center());
        if let Some(edges) = index.edges.get(id).filter(|e| !e.used_by.is_empty()) {
            graph = graph.child(studio::caption(tr("↓ 下游任务与结果"), p));
            for &i in &edges.used_by {
                let job = &project["jobs"][i];
                if !edges.produced_by.contains(&i) { graph = graph.child(self.inspect_job(job, window, cx)); }
                for output in index.outputs[i].iter().filter(|s| *s != id) {
                    graph = graph.child(self.relation_asset(job, output, false, window, cx));
                }
            }
        }
        // Use the library's full slot resolver for variant inheritance, LUTs, trimmed
        // keyframes and node prompts. It runs only on demand, never in the grid path.
        if self.form["assetPanel"] != "references" {
            let (header, open) = self.section_header(None, "inspect-uses", tr("实体、节点与视频引用"), false, window, cx);
            let uses = open.then(|| (0, self.asset_references(id, window, cx).p_2().gap_2()));
            graph = graph.child(header.children(motion::drawer("inspect-uses", uses, p, window, cx)));
        }
        graph
    }
}

#[cfg(test)]
#[test]
fn references_follow_ids_and_revisions_including_legacy_deliveries() {
    let mut project = json!({"id":"p","revision":1,"assets":[{"id":"a"},{"id":"b","jobId":"historical"}],
        "jobs":[{"id":"historical","references":[{"id":"a"}],"input":{"assetIds":["a"]}},
            {"id":"next","input":{"assetIds":["b"]},"outputIds":["c","d"]}]});
    let mut index = Index::default();
    index.sync(&project);
    assert_eq!(index.edges["a"].used_by, [0]);
    assert_eq!(index.edges["b"].produced_by, [0]);
    assert_eq!(index.edges["b"].used_by, [1]);
    assert_eq!(index.outputs[1], ["c", "d"]);
    project["revision"] = json!(2);
    project["jobs"] = json!([]);
    index.sync(&project);
    assert!(index.edges.is_empty());
}
