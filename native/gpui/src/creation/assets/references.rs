//! Group uses by the object the editor can open, keeping the individual locations visible.
use super::*;

pub(super) struct Reference<'a> {
    pub(super) page: CreationPage,
    pub(super) object: &'a str,
    pub(super) title: String,
    pub(super) detail: String,
}

fn look_uses(project: &Value, entity: &Value, look: &Value, fields: &[Value], id: &Value) -> Vec<String> {
    let mut uses = Vec::new();
    let entity = if entity["variantMode"].is_string() { look } else { entity };
    let listed = rows(look.get("assetIds").unwrap_or(&entity["assetIds"])).contains(id);
    // A variant replacing the reference list also drops an omitted base cover outside that list.
    let cover = look.get("coverId").map_or_else(|| {
        entity["coverId"] == *id && (!look["assetIds"].is_array() || listed)
    }, |cover| cover == id);
    if cover { uses.push(crate::i18n::tr("封面").into()); }
    if listed { uses.push(crate::i18n::tr("参考素材").into()); }
    if links::referenced(project, label(look.get("description").unwrap_or(&entity["description"])), id) { uses.push(crate::i18n::tr("描述").into()); }
    for field in fields.iter().chain(rows(&entity["customFields"])) {
        let name = label(&field["name"]);
        if field["kind"] == "longText" && links::referenced(project, label(look["values"].get(name).unwrap_or(&entity["values"][name])), id) { uses.push(name.to_owned()); }
        if !matches!(label(&field["kind"]), "image" | "video" | "audio") { continue; }
        if look["values"].get(name).unwrap_or(&entity["values"][name]) == id { uses.push(name.to_owned()); }
    }
    uses
}

fn track_uses(project: &Value, track: &Value, id: &Value) -> Vec<String> {
    let mut uses = Vec::new();
    let inline = |item: &Value| links::referenced(project, label(&item["prompt"]), id) || links::referenced(project, label(&item["text"]), id)
        || item["fields"].as_object().is_some_and(|fields| fields.values().any(|v| links::referenced(project, label(v), id)));
    if inline(&track["director"]) || rows(&track["director"]["assetIds"]).contains(id) { uses.push(crate::i18n::tr("片段参考").into()); }
    if rows(&track["director"]["animaticAssetIds"]).contains(id) { uses.push(crate::i18n::tr("预演视频附加原件").into()); }
    for (owner, key, title) in [(track, "clips", crate::i18n::tr("片段")), (track, "shots", crate::i18n::tr("镜头")), (track, "frames", crate::i18n::tr("关键帧")),
        (track, "cues", crate::i18n::tr("音频提示")), (&track["headTrim"], "cues", crate::i18n::tr("已裁音频提示")),
        (&track["headTrim"], "shots", crate::i18n::tr("已裁镜头")), (&track["headTrim"], "frames", crate::i18n::tr("已裁关键帧"))] {
        for (i, item) in rows(&owner[key]).iter().enumerate() {
            if item["assetId"] == *id {
                let mut place = format!("{title} {}", i + 1);
                if let Some(at) = item["start"].as_u64().or_else(|| item["at"].as_u64()) {
                    place.push_str(&crate::tr_format!("（第 {at} 帧）", " (frame {at})"));
                }
                uses.push(place);
            }
            if item["grade"]["lutId"] == *id { uses.push(crate::tr_format!("{title} {} 调色表", "{title} {} LUT", i + 1)); }
            if inline(item) || rows(&item["assetIds"]).contains(id) { uses.push(crate::tr_format!("{title} {} 参考", "{title} {} reference", i + 1)); }
        }
    }
    for block in std::iter::once(track).chain(rows(&track["clips"])) {
        if block["scriptLink"]["assetId"] == *id {
            let line = &block["scriptLink"]["line"];
            let frame = &block["start"];
            uses.push(crate::tr_format!("剧本第 {line} 行 → 第 {frame} 帧", "Script line {line} → frame {frame}"));
        }
    }
    let active = track["selectedId"] == *id;
    if let Some(i) = rows(&track["versions"]).iter().position(|v| v == id) {
        uses.push(crate::tr_format!("生成版本 {}{}", "Generated version {}{}", i + 1, if active { crate::i18n::tr("（当前）") } else { "" }));
    } else if active { uses.push(crate::i18n::tr("当前生成结果").into()); }
    uses
}

pub(super) fn placements<'a>(project: &'a Value, asset: &Value) -> Vec<Reference<'a>> {
    let id = &asset["id"];
    let mut result = Vec::new();
    let types: BTreeMap<_, _> = rows(&project["types"]).iter()
        .map(|t| (label(&t["id"]), rows(&t["fields"]))).collect();
    for entity in rows(&project["entities"]) {
        let fields = types.get(label(&entity["typeId"])).copied().unwrap_or_default();
        let mut places = look_uses(project, entity, entity, fields, id);
        for variant in rows(&entity["variants"]) {
            let uses = look_uses(project, entity, variant, fields, id);
            if !uses.is_empty() { places.push(crate::tr_format!("变体「{}」：{}", "Variant “{}”: {}", label(&variant["name"]), uses.join("、"))); }
        }
        if !places.is_empty() {
            result.push(Reference { page: CreationPage::Entities, object: label(&entity["id"]),
                title: crate::tr_format!("实体 · {}", "Entity · {}", label(&entity["name"])), detail: places.join("；") });
        }
    }
    for sequence in rows(&project["sequences"]) {
        let mut places = Vec::new();
        if sequence["coverId"] == *id { places.push(crate::i18n::tr("封面").to_owned()); }
        for track in rows(&sequence["tracks"]).iter().flat_map(|t| std::iter::once(t).chain(rows(&t["generations"]))) {
            let uses = track_uses(project, track, id);
            if !uses.is_empty() { places.push(format!("{}：{}", label(&track["name"]), uses.join("、"))); }
        }
        if !places.is_empty() {
            result.push(Reference { page: CreationPage::Video, object: label(&sequence["id"]),
                title: crate::tr_format!("视频 · {}", "Video · {}", label(&sequence["name"])), detail: places.join("；") });
        }
    }
    for node in rows(&project["nodes"]).iter().filter(|n| n["assetId"] == *id || links::referenced(project, label(&n["prompt"]), id)) {
        result.push(Reference { page: CreationPage::Nodes, object: label(&node["id"]),
            title: crate::tr_format!("节点 · {}{}", "Node · {}{}", images::media_title(label(&node["kind"])), if node["assetId"] == *id { crate::i18n::tr("输出") } else { crate::i18n::tr("引用") }), detail: label(&node["prompt"]).to_owned() });
    }
    result
}

fn references<'a>(project: &'a Value, asset: &Value) -> Vec<Reference<'a>> {
    let id = &asset["id"];
    let mut result = placements(project, asset);
    for job in rows(&project["jobs"]) {
        let input = &job["input"];
        let source = links::referenced(project, label(&input["prompt"]), id) || rows(&input["assetIds"]).contains(id) || rows(&job["references"]).iter().any(|a| a["id"] == *id);
        let output = job["outputId"] == *id || rows(&job["outputIds"]).contains(id)
            || asset["jobId"].is_string() && asset["jobId"] == job["id"];
        let role = match (source, output) {
            (true, true) => crate::i18n::tr("输入和结果"), (true, false) => crate::i18n::tr("输入"), (false, true) => crate::i18n::tr("结果"), _ => continue,
        };
        let kind = match label(&input["kind"]) { "video" => crate::i18n::tr("视频"), "audio" => crate::i18n::tr("音频"), _ => crate::i18n::tr("图像") };
        let (page, object) = input["sequenceId"].as_str()
            .filter(|&seq| rows(&project["sequences"]).iter().any(|s| s["id"] == seq))
            .map_or((CreationPage::Images, label(&job["id"])), |seq| (CreationPage::Video, seq));
        let (page, object) = job["nodeId"].as_str().filter(|&id| studio::find(&project["nodes"], id).is_some())
            .map_or((page, object), |id| (CreationPage::Nodes, id));
        result.push(Reference { page, object, title: crate::tr_format!("{kind}生成 · {role} · {}", "{kind} generation · {role} · {}", label(&job["id"])),
            detail: label(&input["prompt"]).lines().next().unwrap_or_default().to_owned() });
    }
    result
}

impl CreationPanel {
    pub(super) fn asset_references(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let project = &self.data["project"];
        let Some(asset) = rows(&project["assets"]).iter().find(|a| a["id"] == id) else { return div(); };
        let mut card = style::settings_card(&crate::tr_format!("{} · 引用位置", "{} · References", file_name(asset)), "", self.palette, cx);
        let usages = references(project, asset);
        if usages.is_empty() { return card.child(creation_hint(crate::i18n::tr("当前工程暂无引用。"), self.palette)); }
        for (i, usage) in usages.into_iter().enumerate() {
            let project_id = label(&project["id"]).to_owned();
            let object = usage.object.to_owned();
            let page = usage.page;
            card = card.child(self.action(format!("asset-use-{id}-{i}-{object}"), &usage.title, window, cx, move |this, cx| {
                this.open_project(&project_id, page, &object, cx);
            }).w_full().h_auto().py_2().flex_col().items_start().text_left().whitespace_normal()
                .accessibility_label(format!("{}，{}", usage.title, usage.detail))
                .child(creation_hint(&usage.detail, self.palette).w_full().text_size(type_px(16.))));
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_asset_numbers_do_not_create_false_placements() {
        let project = json!({"assets":[{"id":"12345678a"},{"id":"12345678b"}],
            "nodes":[{"id":"both","prompt":"@【海#12345678】"},{"id":"exact","prompt":"@【海#12345678b】"}]});
        assert!(placements(&project, &project["assets"][0]).is_empty());
        let uses = placements(&project, &project["assets"][1]);
        assert_eq!(uses.len(), 1);
        assert_eq!(uses[0].object, "exact");
    }

    #[test]
    fn group_real_media_slots_and_generation_snapshots_by_destination() {
        let project = json!({
            "types":[{"id":"type","fields":[{"kind":"image","name":"立绘"},{"kind":"text","name":"别名"}]}],
            "entities":[{"id":"hero","typeId":"type","coverId":"a","assetIds":["a"],"values":{"别名":"a"},
                "variants":[{"name":"夜","assetIds":[],"values":{"立绘":"a"}},{"name":"空","assetIds":[]},{"name":"春"}]}],
            "sequences":[{"id":"movie","coverId":"a","tracks":[{"name":"轨道","director":{"assetIds":["a"]},
                "clips":[{"assetId":"a"},{"assetId":"a"}],"frames":[{"assetId":"a","assetIds":["a"]}],
                "shots":[{"assetIds":["a"]}],"versions":["x","a"],"selectedId":"a"}]}],
            "jobs":[{"id":"old","references":[{"id":"a"}],"input":{"assetIds":["a"]}},
                {"id":"source"},{"id":"result","outputId":"a"},{"id":"other","input":{"prompt":"a"}}]
        });
        let uses = references(&project, &json!({"id":"a","jobId":"source"}));
        assert_eq!(uses.iter().map(|u| (u.page, u.object)).collect::<Vec<_>>(), [
            (CreationPage::Entities, "hero"), (CreationPage::Video, "movie"), (CreationPage::Images, "old"),
            (CreationPage::Images, "source"), (CreationPage::Images, "result")]);
        assert_eq!(uses[0].detail, "封面；参考素材；变体「夜」：立绘；变体「春」：封面、参考素材");
        for place in ["封面", "片段参考", "片段 2", "镜头 1 参考", "关键帧 1、关键帧 1 参考", "生成版本 2（当前）"] {
            assert!(uses[1].detail.contains(place));
        }
    }
}
