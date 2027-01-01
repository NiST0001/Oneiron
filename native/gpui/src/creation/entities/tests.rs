use super::*;

#[test]
fn empty_variants_fall_back_to_the_base_look() {
    let mut form = json!({"variant":0, "entity":{"id":"style","name":"风格","variants":[]}});
    assert_eq!(current_look(&mut form)["id"], "style");
    form["entity"]["variants"] = json!([{"id":"night"}]);
    assert_eq!(current_look(&mut form)["id"], "night");
    let entity = json!({"id":"style","name":"风格","variants":[]});
    assert_eq!(look_title(&entity, &entity), "风格");
    let mut old = json!({"name":"程珢","baseName":"常服","variants":[]});
    independent(&mut old);
    assert_eq!(look_name(&old, &old), "常服");
    assert_eq!(look_title(&old, &old), "程珢·常服");
    old["baseName"] = json!("");
    assert_eq!(look_title(&old, &old), "程珢");
}

#[test]
fn first_variant_keeps_the_draft_without_changing_the_entity_name() {
    let mut panel = CreationPanel::new(Default::default());
    panel.form = json!({"entity":{"name":"程珢","variantMode":"only","variants":[],
        "description":"青衫","assetIds":["a"],"values":{"衣着":"白"}}});
    let mut variant = json!({"id":"v","name":"常服"});
    panel.take_first_look(Some(&mut variant));
    assert_eq!(variant["description"], "青衫");
    assert_eq!(variant["assetIds"], json!(["a"]));
    assert_eq!(variant["values"]["衣着"], "白");
    assert_eq!(panel.form["entity"]["name"], "程珢");
    assert_eq!(panel.form["entity"]["description"], "");
}

#[test]
fn legacy_looks_are_independent_before_editing() {
    let mut e = json!({"name":"山","baseName":"春","description":"青","assetIds":["a"],"values":{"季节":1},
        "variants":[{"name":"夏","id":"summer"},{"name":"秋","assetIds":["b"],"values":{"季节":3}}]});
    independent(&mut e);
    e["values"]["季节"] = json!(0);
    assert_eq!(looks(&e).map(|v| look_name(&e,v)).collect::<Vec<_>>(), ["春","夏","秋"]);
    assert_eq!(e["variants"][0]["values"]["季节"], 1);
    assert_eq!(e["variants"][0]["assetIds"], json!(["a"]));
    assert_eq!(e["variants"][1]["assetIds"], json!(["b"]));
    assert_eq!(e["variants"][1]["values"]["季节"], 3);
}

#[test]
fn excluded_attributes_stay_absent_until_restored_on_the_selected_look() {
    let mut panel = CreationPanel::new(Default::default());
    panel.form = json!({"variant":0,"entity":{"values":{"职业":"店员"},
        "variants":[{"excludedFields":["职业"]},{}]}});
    independent(&mut panel.form["entity"]);
    assert!(panel.form["entity"]["variants"][0]["values"]["职业"].is_null());
    assert_eq!(panel.form["entity"]["variants"][1]["values"]["职业"], "店员");
    panel.restore_local_field(&json!("职业"));
    assert!(panel.form["entity"]["variants"][0]["excludedFields"].is_null());
}

#[test]
fn legacy_character_media_and_local_fields_keep_distinct_owners() {
    let mut panel = CreationPanel::new(Default::default());
    panel.form = json!({"entity":{"id":"hero","typeId":"character","assetIds":[],
        "customFields":[{"name":"阵营","kind":"text"}],
        "values":{"三视图":"a","声音样本":"b","阵营":"北"},"variants":[{"id":"night","values":{"阵营":"南","声音样本":"c"}}]}});
    let base = &panel.form["entity"];
    let night = &base["variants"][0];
    assert_eq!(legacy_media(base, night, "audio").as_deref(), Some("c"));
    assert_eq!(legacy_media(base, night, "image").as_deref(), Some("a"));
    assert!(legacy_media(base, night, "video").is_none());
    panel.remove_local_field("阵营");
    let base = &panel.form["entity"];
    assert_eq!(base["customFields"], json!([]));
    assert_eq!(base["values"], json!({"三视图":"a","声音样本":"b"}));
    assert_eq!(base["variants"][0]["values"], json!({"声音样本":"c"}));
}

#[test]
fn preview_prefers_the_cover_then_the_first_image_in_reference_order() {
    let assets = json!([{"id":"a","kind":"image"},{"id":"b","kind":"image"},{"id":"c","kind":"audio"}]);
    let base = json!({"coverId":"a","assetIds":["c","b","a"]});
    assert_eq!(featured_image(&assets, &base, &json!({})).unwrap()["id"], "a");
    assert_eq!(featured_image(&assets, &base, &json!({"coverId":""})).unwrap()["id"], "b");
}

#[test]
fn audio_import_attaches_to_the_edited_variant_and_preserves_legacy_voice() {
    let mut panel = CreationPanel::new(Default::default());
    panel.form = json!({"variant":0, "entityImport":{"name":"","kind":"audio"}, "entity":{
        "assetIds":["portrait"], "voice":"legacy", "variants":[{"id":"night"}]
    }});
    panel.accept_entity_import(&json!({"assets":[{"id":"portrait"},{"id":"sample","kind":"audio"}]}));
    let entity = &panel.form["entity"];
    assert_eq!(entity["variants"][0]["assetIds"], json!(["portrait","sample"]));
    assert_eq!(panel.form["entityImports"], json!(["sample"]));
    assert_eq!(entity["assetIds"], json!(["portrait"]));
    assert_eq!(entity["voice"], "legacy");
}

#[test]
fn file_choice_fills_only_its_media_property() {
    let mut panel = CreationPanel::new(Default::default());
    panel.form = json!({"variant":0, "entityImport":{"name":"运镜参考","kind":"video"},
        "entity":{"assetIds":["portrait"],"variants":[{"id":"night"}]}});
    panel.accept_entity_import(&json!({"assets":[{"id":"take","kind":"video"}]}));
    assert_eq!(panel.form["entity"]["variants"][0]["values"]["运镜参考"], "take");
    assert_eq!(panel.form["entity"]["assetIds"], json!(["portrait"]));
    assert!(panel.form["entityImport"].is_null());
}

#[test]
fn variant_summary_inherits_each_setting_and_respects_a_cleared_cover() {
    let base = json!({"description":"基础", "voice":"A", "coverId":"portrait"});
    let variant = json!({"description":"夜景", "coverId":""});
    assert_eq!(effective_text(&base, Some(&variant), "description"), "夜景");
    assert_eq!(effective_text(&base, Some(&variant), "voice"), "A");
    assert_eq!(effective_text(&base, Some(&variant), "coverId"), "");
}

#[test]
fn variant_reference_edits_keep_the_base_and_other_variants_intact() {
    let mut form = json!({"variant":0, "entity":{
        "assetIds":["portrait","voice"], "coverId":"portrait", "variants":[{"id":"night"},{"id":"summer"}]
    }});
    edit_reference(&mut form, &json!("coat"), true);
    edit_reference(&mut form, &json!("portrait"), false);
    assert_eq!(form["entity"]["variants"][0], json!({"id":"night","assetIds":["voice","coat"],"coverId":""}));
    assert_eq!(form["entity"]["variants"][1], json!({"id":"summer"}));
    assert_eq!(form["entity"]["assetIds"], json!(["portrait","voice"]));
    assert_eq!(form["entity"]["coverId"], "portrait");
}
