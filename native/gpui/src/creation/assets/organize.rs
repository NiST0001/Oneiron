//! Library-wide selection tools. Only explicit edits change project metadata.
use super::*;
use crate::i18n::tr;
use std::collections::{HashMap, HashSet};

mod rename;

#[derive(Default)]
pub(in crate::creation) struct State {
    duplicates: Option<(String, Value, Value)>,
}

struct Set<'a> {
    title: String,
    ids: Vec<&'a str>,
    cover: &'a str,
    manual: Option<&'a str>,
}

// Explicit groups take precedence over automatic task stacks. Output IDs are
// authoritative when present, including for older assets without a jobId.
fn versions(project: &Value, manual: bool, tasks: bool) -> Vec<Set<'_>> {
    let mut result = Vec::new();
    let mut claimed = HashSet::new();
    if manual && let Some(groups) = project["library"]["groups"].as_object() {
        for (id, group) in groups {
            let ids = rows(&group["ids"]).iter().map(label).collect::<Vec<_>>();
            claimed.extend(ids.iter().copied());
            result.push(Set { title: label(&group["name"]).to_owned(), ids,
                cover: label(&group["coverId"]), manual: Some(id) });
        }
    }
    if tasks {
        let mut by_output = HashMap::new();
        for job in rows(&project["jobs"]) {
            for id in rows(&job["outputIds"]).iter().filter_map(Value::as_str)
                .chain(job["outputId"].as_str()) {
                by_output.insert(id, studio::id(job));
            }
        }
        let mut by_job = std::collections::BTreeMap::<_, Vec<_>>::new();
        for asset in rows(&project["assets"]) {
            let id = studio::id(asset);
            if !claimed.contains(id) && let Some(job) = by_output.get(id).copied().or(asset["jobId"].as_str()) {
                by_job.entry(job).or_default().push(id);
            }
        }
        for (job, ids) in by_job.into_iter().rev().filter(|(_, ids)| ids.len() > 1) {
            result.push(Set { title: format!("{} · {job}", tr("任务")), cover: ids[ids.len()-1], ids, manual: None });
        }
    }
    result
}

fn collapse(assets: &[Value], mut items: Vec<usize>, groups: &[Set<'_>]) -> Vec<usize> {
    let visible: HashSet<_> = items.iter().map(|&i| studio::id(&assets[i])).collect();
    let mut stacks = HashMap::new();
    for (index, group) in groups.iter().enumerate() {
        let cover = visible.get(group.cover).copied();
        for &id in &group.ids { stacks.insert(id, (index, cover)); }
    }
    let mut shown = HashSet::new();
    items.retain(|&i| {
        let id = studio::id(&assets[i]);
        match stacks.get(id) {
            Some((_, Some(cover))) => id == *cover,
            Some((index, None)) => shown.insert(*index),
            None => true,
        }
    });
    items
}

impl CreationPanel {
    pub(in crate::creation) fn grouped_assets(&self, items: Vec<usize>) -> Vec<usize> {
        let manual = self.form["collapseVersions"] == true;
        let tasks = self.form["collapseJobs"] == true;
        if (!manual && !tasks) || items.len() < 2 { return items; }
        let project = &self.data["project"];
        collapse(rows(&project["assets"]), items, &versions(project, manual, tasks))
    }

    pub(in crate::creation) fn duplicate_results(&mut self, value: &Value) {
        let project = &self.data["project"];
        self.asset_grid.organize.duplicates = Some((studio::id(project).to_owned(), project["revision"].clone(), value.clone()));
    }

    pub(in crate::creation) fn organize_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (header, open) = self.section_header(None, "library-organize", tr("整理素材"), false, window, cx);
        let body = open.then(|| {
            let tab = self.form["organizeTab"].as_u64().unwrap_or(0) as usize;
            let tabs = style::actions().children([tr("评分与封面"), tr("版本组"), tr("重复素材"), tr("批量重命名")]
                .into_iter().enumerate().map(|(i, title)| {
                    let button = self.action(format!("organize-tab-{i}"), title, window, cx,
                        move |this, _| this.form["organizeTab"] = json!(i));
                    studio::active(button, tab == i, self.palette, window, cx)
                }));
            let ids = if self.entity_target() { Vec::new() } else { self.selected_assets() };
            let tools = match tab {
                1 => self.version_tools(&ids, window, cx),
                2 => self.duplicate_tools(window, cx),
                3 => self.batch_names(&ids, window, cx),
                _ => self.rating_cover(&ids, window, cx),
            };
            (tab, div().pt_2().flex().flex_col().gap_2().child(tabs).child(tools))
        });
        header.children(motion::drawer("library-organize", body, self.palette, window, cx))
    }

    fn rating_cover(&self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let project = &self.data["project"];
        let ratings = &project["library"]["ratings"];
        let mut tools = div().flex().flex_col().gap_2();
        if ids.is_empty() {
            tools = tools.child(studio::caption(tr("选择素材评分，选择图片设置文件夹封面。"), self.palette));
        } else {
            let rating = |id: &String| ratings[id].as_u64().unwrap_or(0);
            let common = rating(&ids[0]);
            let uniform = ids.iter().all(|id| rating(id) == common);
            let line = style::actions().child(format!("{} · {}", tr("评分"), ids.len()));
            tools = tools.child(line.children((0..=5).map(|value| {
                let title = if value == 0 { tr("清除评分").to_owned() } else { format!("{value} ★") };
                let button = self.action(format!("rating-{value}"), &title, window, cx, move |this, cx| {
                    this.send("assets.organize", json!({"ids":this.selected_assets(), "rating":value}), cx);
                });
                studio::active(button, uniform && common == value, self.palette, window, cx)
            })));
        }
        let image = |id: &str| studio::find(&project["assets"], id).filter(|a| studio::kind(a) == "image");
        let chosen = ids.first().filter(|_| ids.len() == 1).and_then(|id| image(id));
        let pinned = self.form["coverSource"].as_str().and_then(image);
        let mut line = style::actions();
        if let Some(asset) = chosen {
            let id = asset["id"].clone();
            line = line.child(self.action("pin-cover", tr("记住此图作封面"), window, cx,
                move |this, _| this.form["coverSource"] = id.clone()));
        }
        if let Some(asset) = pinned {
            line = line.child(self.action("forget-cover", &format!("{} ×", file_name(asset)), window, cx,
                |this, _| this.form["coverSource"] = Value::Null).truncate());
        }
        let folder = self.form["pickedFolder"].as_str().or(self.form["assetFolder"].as_str())
            .filter(|id| id.starts_with("folder:") && *id != "folder:")
            .and_then(|id| studio::find(&self.data["assetTree"], id)).filter(|f| f["shortcut"] != true);
        if let Some(folder) = folder {
            let key = studio::id(folder);
            line = line.child(folder_title(folder));
            if let Some(asset) = chosen.or(pinned) {
                let args = json!({"folderId":key, "coverId":asset["id"]});
                line = line.child(self.action("apply-cover", tr("设为文件夹封面"), window, cx, move |this, cx| {
                    this.send("assets.organize", args.clone(), cx);
                }));
            }
            if project["library"]["covers"][key].is_string() {
                let args = json!({"folderId":key, "coverId":""});
                line = line.child(self.action("reset-cover", tr("恢复自动封面"), window, cx,
                    move |this, cx| this.send("assets.organize", args.clone(), cx)));
            }
        }
        tools.child(line)
    }

    fn version_tools(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut actions = style::actions().items_end();
        for (key, title) in [("collapseVersions", tr("折叠版本组")), ("collapseJobs", tr("按任务聚合"))] {
            let on = self.form[key] == true;
            let button = self.action(key, title, window, cx, move |this, _| {
                this.form[key] = json!(!on);
                this.reset_filter_selection();
            });
            actions = actions.child(studio::active(button, on, self.palette, window, cx));
        }
        if ids.len() >= 2 {
            let args = ids.to_vec();
            actions = actions.child(self.field("version-name", tr("版本组名称"), tr("版本组"), window, cx).flex_1())
                .child(self.action("make-version", tr("创建版本组"), window, cx, move |this, cx| {
                    this.send("assets.organize", json!({"ids":args, "groupName":this.value("version-name", cx)}), cx);
                }));
        } else {
            actions = actions.child(studio::caption(tr("选择两项以上创建版本组，单选组内素材可设为代表。"), self.palette));
        }
        let mut body = div().flex().flex_col().gap_2().child(actions);
        let sets = versions(&self.data["project"], true, true);
        if !sets.is_empty() { body = body.child(self.set_list(sets, ids, window, cx)); }
        body
    }

    fn duplicate_tools(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap_2().child(style::actions().child(self.action("scan-duplicates",
            tr("扫描工程重复素材"), window, cx, |this, cx| this.send("assets.duplicates", json!({}), cx))));
        let project = &self.data["project"];
        if let Some((owner, revision, results)) = &self.asset_grid.organize.duplicates
            && owner == studio::id(project) && revision == &project["revision"] {
            let mut sets = Vec::new();
            for (key, title) in [("exact", tr("完全相同")), ("similar", tr("相似"))] {
                for (i, group) in rows(&results[key]).iter().enumerate() {
                    let ids = rows(group).iter().map(label).collect::<Vec<_>>();
                    sets.push(Set { title: format!("{title} {}", i + 1), ids, cover: "", manual: None });
                }
            }
            if let Some(skipped) = results["skipped"].as_u64().filter(|&n| n > 0) {
                body = body.child(studio::caption(&crate::tr_format!(
                    "相似检测跳过了 {skipped} 张图片，可能有漏检。请检查 FFmpeg 和图片格式。",
                    "Images skipped during similarity detection: {skipped}. Some matches may be missing. Check FFmpeg and image formats."
                ), self.palette));
            }
            if sets.is_empty() { body = body.child(studio::caption(tr("未发现重复素材。"), self.palette)); }
            else { body = body.child(self.set_list(sets, &[], window, cx)); }
        }
        body
    }

    fn set_list(&self, sets: Vec<Set<'_>>, selection: &[String], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let assets = rows(&self.data["project"]["assets"]).iter().map(|a| (studio::id(a), file_name(a))).collect::<HashMap<_,_>>();
        let selected = selection.first().filter(|_| selection.len() == 1).cloned();
        let entries = sets.into_iter().map(|set| {
            let ids = set.ids.iter().copied().map(str::to_owned).collect::<Vec<_>>();
            let names = set.ids.iter().filter_map(|&id| assets.get(id).map(|name|
                if id == set.cover { format!("★ {name}") } else { name.to_string() })).collect::<Vec<_>>().join(" · ");
            let representative = selected.clone().filter(|id| id != set.cover && ids.contains(id));
            (format!("{} ({}) · {names}", set.title, ids.len()), ids, set.manual.map(str::to_owned), representative)
        }).collect::<Vec<_>>();
        let owner = cx.weak_entity();
        let count = entries.len();
        let band = RowBand::new(count, 42., 4., move |range, _, window, cx| {
            owner.update(cx, |view, cx| range.map(|i| {
                let (title, ids, group, representative) = &entries[i];
                let ids = ids.clone();
                let hint = gpui::SharedString::from(title.clone());
                let forced = view.palette == NativePalette::Contrast;
                let button = view.action(format!("select-set-{i}"), title, window, cx,
                    move |this, _| this.select_set(&ids)).min_w_0().flex_1().truncate();
                let mut line = div().flex().items_center().gap_2().child(style::Projected(button.0
                    .tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into())));
                if let Some(group) = group {
                    if let Some(id) = representative {
                        let args = json!({"groupId":group,"coverId":id});
                        line = line.child(view.action(format!("set-primary-{i}"), tr("设为代表"), window, cx,
                            move |this, cx| this.send("assets.organize", args.clone(), cx)));
                    }
                    let args = json!({"groupId":group,"ungroup":true});
                    line = line.child(view.action(format!("ungroup-{i}"), tr("解散"), window, cx,
                        move |this, cx| this.send("assets.organize", args.clone(), cx)));
                }
                line.into_any_element()
            }).collect()).unwrap_or_default()
        });
        div().child(div().id("library-sets").w_full().h(px(46. * count.min(4) as f32))
            .smooth_y(window, cx, None).child(band))
    }

    pub(in crate::creation) fn select_set(&mut self, ids: &[String]) {
        self.visit_asset_folder("");
        self.form["flat"] = json!(true);
        self.form["collapseVersions"] = Value::Null;
        self.form["collapseJobs"] = Value::Null;
        for id in ids { self.form["assetIds"][id] = json!(true); }
        self.form["assetAnchor"] = json!(ids.first());
        self.form["locateItem"] = json!(ids.first());
    }
}

#[cfg(test)]
#[test]
fn a_filtered_stack_keeps_a_match_and_manual_versions_win_over_task_outputs() {
    let project = json!({"assets":[{"id":"a"},{"id":"b"},{"id":"c"},{"id":"d"}],
        "library":{"groups":{"g":{"ids":["a","b"],"name":"v","coverId":"b"}}},
        "jobs":[{"id":"j","outputIds":["b","c","d"]}]});
    let sets = versions(&project, true, true);
    let assets = rows(&project["assets"]);
    assert_eq!(collapse(assets, vec![0, 1, 2, 3], &sets), vec![1, 3]);
    assert_eq!(collapse(assets, vec![2, 0], &sets), vec![2, 0]);
}
