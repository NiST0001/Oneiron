//! Search and sort the original project indices so selection and keyboard order agree.
use super::*;
use std::{cmp::Ordering, collections::HashMap, hash::{DefaultHasher, Hash, Hasher}};

const SORTS: &[(&str, &str)] = &[("", "默认顺序"), ("name", "文件名"), ("updated", "修改时间"),
    ("kind", "类型"), ("tags", "标签"), ("rating", "评分"), ("dimensions", "尺寸"),
    ("size", "大小"), ("duration", "时长"), ("path", "路径")];

type Results = (Vec<usize>, Rc<Vec<usize>>);

#[derive(Default)]
pub(super) struct Index {
    project: String,
    file: String,
    revision: Value,
    content_stamp: u64,
    sizes_requested: bool,
    entities: Vec<Document>,
    assets: Vec<Document>,
    pub(super) counts: Rc<FolderCounts>,
    pub(super) children: Rc<BTreeMap<String, usize>>,
    // Retain the last filter for each directory, not every keystroke.
    directories: HashMap<(Option<String>, bool, bool), (Value, Results)>,
    sort: String,
    descending: bool,
    show_syntax: bool,
}

pub(in crate::creation) struct Document {
    id: String,
    stamp: u64,
    parent: String,
    name: String,
    paths: Vec<String>,
    tags: Vec<String>,
    kind: String,
    rating: f64,
    pub(in crate::creation) bytes: Option<u64>,
    updated: Option<u64>,
    original: String,
}

impl Document {
    fn update(data: &Value, item: &Value, entity: bool, previous: Option<Self>) -> Self {
        let id = studio::id(item);
        let parent = if entity { item["folderId"].as_str().unwrap_or("entity:").to_owned() } else { primary_folder(item) };
        let rating = data["project"]["library"]["ratings"][id].as_f64().unwrap_or_default();
        let updated = item["updatedAt"].as_u64();
        let bytes = item["bytes"].as_u64().or_else(|| item["size"].as_u64());
        let directories = std::iter::once(parent.as_str()).chain(rows(&item["links"]).iter().map(label))
            .map(|key| label(&data["assetDirectories"][key]));
        let mut hash = DefaultHasher::new();
        for key in ["name", "path", "kind", "folder", "tags", "links"] { item[key].hash(&mut hash); }
        for path in directories.clone() { path.hash(&mut hash); }
        let stamp = hash.finish();
        if let Some(mut old) = previous.filter(|old| old.stamp == stamp) {
            old.parent = parent;
            old.rating = rating;
            if old.updated != updated || bytes.is_some() { old.bytes = bytes; }
            old.updated = updated;
            return old;
        }
        let paths = [label(&item["path"]), label(&item["folder"])].into_iter().chain(directories)
            .filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
        Self { id: id.to_owned(), stamp, parent, paths, rating, bytes, updated,
            original: label(&item["name"]).to_lowercase(),
            name: file_name(item).to_lowercase(), tags: tags(item).map(str::to_lowercase).collect(),
            kind: if entity { "entity".into() } else { label(&item["kind"]).to_owned() } }
    }

    fn matches(&self, item: &Value, term: &Term<'_>) -> bool {
        if matches!(term.field, "kind" | "tag") {
            return term.value.split([',', '，', '、']).any(|value| !value.is_empty() && self.test(item, term, value));
        }
        self.test(item, term, term.value)
    }

    fn test(&self, item: &Value, term: &Term<'_>, value: &str) -> bool {
        let number = |key: &str| item[key].as_f64();
        let text = |s: &str| if term.op == "=" { s == value } else { s.contains(value) };
        match term.field {
            "kind" => self.kind == match value {
                "图像" | "图片" | "照片" => "image", "视频" => "video", "音频" | "声音" => "audio",
                "文本" | "文档" => "text", "实体" => "entity", other => other,
            },
            "name" => text(&self.name),
            "path" => self.paths.iter().any(|s| text(s)),
            "tag" => self.tags.iter().any(|s| text(s)),
            "rating" => term.compare(Some(self.rating), value),
            "size" => term.compare(self.bytes.map(|n| n as f64), value),
            "dimensions" => if let Some((w, h)) = value.split_once(['x', '×', '*']) {
                term.compare(number("width"), w) && term.compare(number("height"), h)
            } else { term.compare(area(item), value) },
            "duration" | "width" | "height" => term.compare(number(term.field), value),
            _ => text(&self.name) || self.paths.iter().chain(&self.tags).any(|s| text(s))
                || self.original.contains(value)
                || self.kind == "entity" && (std::iter::once(item).chain(rows(&item["variants"]))
                    .any(|look| super::super::entities::matches_look(look, value))
                    || text(&label(&item["baseName"]).to_lowercase())
                    || value.contains('·') && super::super::entities::looks(item).any(|look|
                        text(&format!("{}·{}", self.original, super::super::entities::look_name(item, look).to_lowercase())))),
        }
    }
}

fn area(item: &Value) -> Option<f64> { Some(item["width"].as_f64()? * item["height"].as_f64()?) }

struct Term<'a> { field: &'static str, op: &'a str, value: &'a str, negative: bool }

impl<'a> Term<'a> {
    fn parse(token: &'a str) -> Self {
        let negative = token.starts_with(['-', '!']);
        let token = token.trim_start_matches(['-', '!']);
        let split = token.find([':', '：', '=', '<', '>', '≥', '≤']).unwrap_or(token.len());
        let field = match &token[..split] {
            "type" | "kind" | "类型" => "kind", "name" | "文件名" | "名称" => "name",
            "tag" | "标签" => "tag", "path" | "路径" | "目录" => "path",
            "rating" | "评分" | "星级" => "rating", "size" | "大小" => "size",
            "dimensions" | "尺寸" | "分辨率" => "dimensions", "width" | "宽" | "宽度" => "width",
            "height" | "高" | "高度" => "height", "duration" | "时长" => "duration", _ => "",
        };
        if field.is_empty() || split == token.len() {
            return Self { field: "", op: "", value: token.trim_matches('"'), negative };
        }
        let rest = token[split..].trim_start_matches([':', '：']);
        let op = [">=", "<=", "≥", "≤", "=", ">", "<"].into_iter().find(|op| rest.starts_with(*op)).unwrap_or("");
        Self { field, op, value: rest[op.len()..].trim_matches('"'), negative }
    }

    fn compare(&self, actual: Option<f64>, value: &str) -> bool {
        let Some(actual) = actual else { return false };
        let n = value.trim_end_matches(|c: char| c.is_alphabetic());
        let Ok(numeric) = n.parse::<f64>() else { return false };
        let expected = numeric * match (self.field, &value[n.len()..]) {
            (_, "") | ("size", "b" | "字节") | ("duration", "秒" | "s") | ("rating", "星") => 1.,
            ("size", "k" | "kb" | "kib") => 1024., ("size", "m" | "mb" | "mib") => 1048576.,
            ("size", "g" | "gb" | "gib") => 1073741824., ("duration", "m" | "分" | "分钟" | "min") => 60.,
            ("duration", "h" | "小时") => 3600., ("width" | "height" | "dimensions", "px" | "像素") => 1.,
            _ => return false,
        };
        match self.op { ">=" | "≥" => actual >= expected, "<=" | "≤" => actual <= expected,
            ">" => actual > expected, "<" => actual < expected, _ => actual == expected }
    }
}

// Whitespace joins restrictions; | starts an alternative group. Respect quoted filenames.
fn tokens(query: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    query.split_inclusive(move |c: char| {
        if c == '"' { quoted = !quoted; }
        !quoted && (c.is_whitespace() || matches!(c, '|' | '｜'))
    }).flat_map(|part| {
        let part = part.trim();
        let text = part.trim_end_matches(['|', '｜']);
        [text, &part[text.len()..]]
    }).filter(|s| !s.is_empty())
}

// Only positive free text can select a variant; tags and other fields filter the owner.
pub(in crate::creation) fn variant_terms(query: &str) -> impl Iterator<Item = &str> {
    tokens(query).map(Term::parse).filter_map(|t| {
        (!t.negative && t.field.is_empty() && !matches!(t.value, "" | "|" | "｜" | "或" | "or"))
            .then_some(t.value)
    })
}

pub(in crate::creation) fn highlight_term(query: &str) -> &str {
    let mut fallback = "";
    for t in tokens(query).map(Term::parse) {
        if t.negative || matches!(t.value, "" | "|" | "｜" | "或" | "or") { continue; }
        if matches!(t.field, "" | "name") { return t.value; }
        if matches!(t.field, "tag" | "path") && fallback.is_empty() { fallback = t.value; }
    }
    fallback
}

fn expression(query: &str) -> Vec<Vec<Term<'_>>> {
    let mut groups = Vec::new();
    let mut group = Vec::new();
    for token in tokens(query) {
        if matches!(token, "|" | "｜" | "或" | "or") {
            if !group.is_empty() { groups.push(std::mem::take(&mut group)); }
        } else { group.push(Term::parse(token)); }
    }
    if !group.is_empty() { groups.push(group); }
    groups
}

impl Index {
    fn sync(&mut self, data: &Value) {
        let project = &data["project"];
        let id = studio::id(project);
        let file = label(&data["entry"]["file"]);
        if self.project != id || self.file != file {
            *self = Self { project: id.to_owned(), file: file.to_owned(), ..Default::default() };
        }
        if !self.revision.is_null() && self.revision == project["revision"]
            && self.assets.len() == rows(&project["assets"]).len()
            && self.entities.len() == rows(&project["entities"]).len() { return; }
        self.revision = project["revision"].clone();
        self.sizes_requested = false;
        // Timeline and job-only revisions can keep the previous directory results.
        let mut hash = DefaultHasher::new();
        data["assetTree"].hash(&mut hash);
        for (key, list) in [("entities", &mut self.entities), ("assets", &mut self.assets)] {
            let mut prior: HashMap<_, _> = list.drain(..).map(|doc| (doc.id.clone(), doc)).collect();
            for item in rows(&project[key]) {
                let doc = Document::update(data, item, key == "entities", prior.remove(studio::id(item)));
                (&doc.id, &doc.parent, doc.stamp, doc.rating.to_bits(), doc.updated, doc.bytes).hash(&mut hash);
                if key == "entities" { item.hash(&mut hash); }
                else { for field in ["width", "height", "duration"] { item[field].hash(&mut hash); } }
                list.push(doc);
            }
        }
        let stamp = hash.finish();
        if self.content_stamp != stamp {
            self.directories.clear();
            self.counts = Rc::new(folder_counts(rows(&project["assets"]).iter()));
            self.children = Rc::new(child_counts(rows(&data["assetTree"])));
            self.content_stamp = stamp;
        }
    }

    pub(super) fn items(&mut self, data: &Value, form: &Value, query: &str, recursive: bool, entities: bool) -> Results {
        self.sync(data);
        let folder = form["assetFolder"].as_str().or(form["assetGroup"].as_str());
        let key = (folder.map(str::to_owned), recursive, entities);
        let manual = form["collapseVersions"] == true;
        let tasks = form["collapseJobs"] == true;
        // Job outputs and manual groups can change independently of document metadata.
        let stacks = (manual || tasks).then_some(&self.revision);
        let filter = json!([query, form["assetKind"], form["assetTag"], self.sort, self.descending, manual, tasks, stacks]);
        if let Some((prior, results)) = self.directories.get(&key) && *prior == filter { return results.clone(); }
        let query = query.to_lowercase();
        let groups = expression(&query);
        let scope = if recursive { flat::scope(data, form) } else { folder.map(|id| BTreeSet::from([id])) };
        let collect = |list: &[Document], items: &[Value], entity| {
            if !recursive && entities != entity { return Vec::new(); }
            let mut result: Vec<_> = list.iter().enumerate().filter_map(|(i, doc)| {
                let item = &items[i];
                let inside = if !recursive && entity { doc.parent == label(&form["assetFolder"]) }
                    else { scope.as_ref().is_none_or(|ids| ids.contains(doc.parent.as_str())
                        || rows(&item["links"]).iter().any(|l| ids.contains(label(l)))) };
                (inside && matches_filters(form, item, &doc.kind) && (groups.is_empty() || groups.iter().any(|group|
                    group.iter().all(|term| doc.matches(item, term) != term.negative)))).then_some(i)
            }).collect();
            self.order(&mut result, items, list);
            result
        };
        let results = (collect(&self.entities, rows(&data["project"]["entities"]), true),
            Rc::new(organize::grouped_assets(&data["project"], collect(&self.assets, rows(&data["project"]["assets"]), false), manual, tasks)));
        self.directories.insert(key, (filter, results.clone()));
        results
    }

    fn order(&self, result: &mut [usize], items: &[Value], docs: &[Document]) {
        if self.sort.is_empty() {
            if self.descending { result.reverse(); }
            return;
        }
        let direction = |cmp: Ordering| if self.descending { cmp.reverse() } else { cmp };
        let number = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => direction(a.total_cmp(&b)), _ => b.is_some().cmp(&a.is_some()),
        };
        result.sort_by(|&i, &j| {
            let (a, b) = (&docs[i], &docs[j]);
            match self.sort.as_str() {
                "kind" => direction(a.kind.cmp(&b.kind)), "tags" => direction(a.tags.cmp(&b.tags)),
                "path" => direction(a.paths.first().cmp(&b.paths.first())),
                "rating" => direction(a.rating.total_cmp(&b.rating)),
                "size" => number(a.bytes.map(|n| n as f64), b.bytes.map(|n| n as f64)),
                "dimensions" => number(area(&items[i]), area(&items[j])),
                "duration" => number(items[i]["duration"].as_f64(), items[j]["duration"].as_f64()),
                "updated" => number(items[i]["updatedAt"].as_f64(), items[j]["updatedAt"].as_f64()),
                _ => direction(a.name.cmp(&b.name)),
            }.then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id))
        });
    }
}

impl CreationPanel {
    pub(super) fn query_library(&self, query: &str) -> Results {
        self.asset_grid.index.borrow_mut().items(&self.data, &self.form, query, self.recursive_results(), self.page == CreationPage::Entities)
    }

    // The status bar and size filter use the same asynchronous file metadata.
    pub(in crate::creation) fn library_sizes(&self, cx: &mut Context<Self>) -> std::cell::Ref<'_, [Document]> {
        let mut index = self.asset_grid.index.borrow_mut();
        index.sync(&self.data);
        if !index.sizes_requested && !index.file.is_empty() && !index.revision.is_null() {
            index.sizes_requested = true;
            let assets = rows(&self.data["project"]["assets"]);
            let missing: Vec<_> = index.assets.iter().enumerate().filter(|(_, doc)| doc.bytes.is_none())
                .filter_map(|(i, _)| self.original_path(&assets[i]).map(|path| (i, path))).collect();
            if !missing.is_empty() {
                let (project, file, revision) = (index.project.clone(), index.file.clone(), index.revision.clone());
                let task = cx.background_executor().spawn(async move {
                    missing.into_iter().filter_map(|(i, path)| Some((i, path.metadata().ok()?.len()))).collect::<Vec<_>>()
                });
                cx.spawn(async move |this, cx| {
                    let sizes = task.await;
                    let _ = this.update(cx, |this, cx| {
                        let mut index = this.asset_grid.index.borrow_mut();
                        if index.project != project || index.file != file || index.revision != revision { return; }
                        for (i, size) in sizes { index.assets[i].bytes = Some(size); }
                        index.directories.clear();
                        cx.notify();
                    });
                }).detach();
            }
        }
        drop(index);
        std::cell::Ref::map(self.asset_grid.index.borrow(), |index| index.assets.as_slice())
    }

    pub(super) fn query_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        drop(self.library_sizes(cx));
        let index = self.asset_grid.index.borrow();
        let title = SORTS.iter().find(|(key, _)| *key == index.sort).unwrap().1;
        let choices = SORTS.iter().map(|&(key, name)| style::PickerChoice {
            value: key.to_owned(), label: format!("{}{}", if key == index.sort { "✓  " } else { "" }, crate::i18n::tr(name)),
        }).collect();
        let picker = self.studio_picker("library-sort", crate::i18n::tr(title), choices, window, cx, |this, sort, _| {
            this.asset_grid.index.borrow_mut().sort = sort;
            this.scroll.set_offset(Default::default());
        });
        let direction = if index.descending { crate::i18n::tr("降序") } else { crate::i18n::tr("升序") };
        let controls = style::actions().child(div().w(px(158.)).child(picker))
            .child(self.action("library-direction", direction, window, cx, |this, _| {
                let mut index = this.asset_grid.index.borrow_mut();
                index.descending = !index.descending;
                this.scroll.set_offset(Default::default());
            }))
            .child(self.action("library-syntax", crate::i18n::tr("搜索语法"), window, cx, |this, _| {
                let mut index = this.asset_grid.index.borrow_mut();
                index.show_syntax = !index.show_syntax;
            }));
        controls.when(index.show_syntax, |row| row.child(studio::caption(crate::i18n::tr(
            "空格表示同时满足，| 表示或，- 排除。示例：类型:图片,视频 标签:夜景 评分>=4 尺寸>=1920x1080 大小<20MB -路径:草稿 | 文件名:\"海 边\" 时长>5秒"), self.palette)))
    }
}

#[cfg(test)]
#[test]
fn cached_stacks_follow_filters_and_job_only_revisions() {
    let mut data = json!({"project":{"id":"p","revision":1,"assets":[{"id":"a"},{"id":"b"}],
        "jobs":[{"id":"j","outputIds":["a","b"]}]}});
    let mut index = Index::default();
    let form = json!({"collapseJobs":true});
    let cached = index.items(&data, &form, "", true, false).1;
    assert_eq!(cached.as_slice(), [1]);
    assert!(Rc::ptr_eq(&cached, &index.items(&data, &form, "", true, false).1));
    assert_eq!(index.items(&data, &json!({}), "", true, false).1.as_slice(), [0,1]);
    assert_eq!(index.items(&data, &form, "", true, false).1.as_slice(), [1]);
    data["project"]["revision"] = json!(2);
    data["project"]["jobs"] = json!([]);
    assert_eq!(index.items(&data, &form, "", true, false).1.as_slice(), [0,1]);
}

#[cfg(test)]
#[test]
fn search_uses_original_indices_across_filters_sort_and_revision_changes() {
    let mut data = json!({"project":{"id":"p", "revision":1, "library":{"ratings":{"a":4,"b":5}},"assets":[
        {"id":"a","kind":"image","path":"assets/图像/Day 01.png","folderId":"image","tags":["海边"],"width":1920,"height":1080,"size":1048576},
        {"id":"b","kind":"video","folderId":"video","links":["image"],"duration":90,"path":"assets/海边.mp4"},
        {"id":"c","kind":"audio","folderId":"video","duration":80}]}});
    let form = json!({"assetFolder":"image"});
    let mut index = Index::default();
    let query = "类型:图像,视频 标签:海边 评分≥4 尺寸:1920×1080 大小<=1MB 文件名:\"Day 01\" | 时长>1分 -路径:海边";
    assert_eq!(highlight_term(query), "Day 01");
    assert_eq!(index.items(&data, &form, query, true, false).1.as_slice(), [0]);
    let counts = index.counts.clone();
    assert_eq!(counts.entries["image"], (1, 1));
    index.sort = "rating".into();
    index.descending = true;
    assert_eq!(index.items(&data, &form, "", false, false).1.as_slice(), [1, 0]);
    assert_eq!(index.items(&data, &json!({"assetFolder":"video"}), "", false, false).1.as_slice(), [1, 2]);
    assert_eq!(index.items(&data, &form, "", false, false).1.as_slice(), [1, 0]);
    assert!(Rc::ptr_eq(&counts, &index.counts));
    data["project"]["revision"] = json!(2);
    data["project"]["library"]["ratings"]["b"] = json!(2);
    data["project"]["assets"][0]["tags"] = json!(["晴"]);
    assert_eq!(index.items(&data, &form, "", false, false).1.as_slice(), [0, 1]);
    assert!(index.items(&data, &form, query, true, false).1.is_empty());
    data["project"]["revision"] = json!(3);
    data["project"]["assets"][1]["links"] = json!([]);
    data["assetTree"] = json!([{"parent":"image"}]);
    index.sync(&data);
    assert_eq!(index.counts.entries["image"], (1, 0));
    assert_eq!(index.children["image"], 1);
}
