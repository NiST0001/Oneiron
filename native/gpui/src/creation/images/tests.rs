use super::*;

#[test]
fn prompt_tiles_keep_their_marker_without_latching_selection_lights() {
    let id = json!("a");
    let project = json!({"assets":[{"id":"a","kind":"image"},{"id":"b1","kind":"image"},
        {"id":"b2","kind":"image"},{"id":"c","kind":"audio"}]});
    let marked = links::referenced_images(&project, "@【海#a】 @【海#a】 @【雨#b】 @【风#c】");
    assert_eq!(marked.iter().collect::<Vec<_>>(), ["a"]);
    let tile = |image: Value| reference_tile(&image, &marked, &id, "海".into());
    assert_eq!(tile(json!({})), ("@ · 海".into(), false));
    assert!(!tile(json!({"pickImages":true})).1);
    assert_eq!(tile(json!({"assetIds":["a"]})), ("1 · 海".into(), false));
    assert!(tile(json!({"assetIds":["a"],"pickImages":true})).1);
}

#[test]
fn cast_choices_keep_the_real_entity_and_variant_across_namesakes_and_renames() {
    let mut project = json!({"entities":[{"name":"夏","id":"a"},{"name":"夏","id":"b","variants":[{"name":"雨","id":"look"}]}]});
    let reference = json!({"entityId":"b","variantId":"look"});
    assert_eq!(looks(&project)[2].reference, reference);
    project["entities"][1]["name"] = json!("小夏");
    let choices = looks(&project);
    assert_eq!(choices[2].reference, reference);
    assert!(choices[2].title.contains("小夏·雨"));
    assert_ne!(choices[0].title, choices[1].title);
}

#[test]
fn reference_toggle_never_adds_library_links_or_leaves_duplicates() {
    let mut data = json!({"assetIds":["a","a"], "links":["image"]});
    for _ in 0..3 {
        toggle(&mut data["assetIds"], &json!("a"));
        assert_eq!(data["assetIds"], json!([]));
        toggle(&mut data["assetIds"], &json!("a"));
        assert_eq!(data["assetIds"], json!(["a"]));
    }
    assert_eq!(data["links"], json!(["image"]));
}

#[test]
fn gallery_keeps_descending_numbers_after_edits_and_batch_imports() {
    let mut panel = CreationPanel::new(Default::default());
    panel.page = CreationPage::Images;
    let mut assets = vec![Value::Null; 59];
    assets[45] = json!({"id":"edited","kind":"image","folderId":"image","updatedAt":99});
    assets[46] = json!({"id":"hidden","kind":"image","folderId":"folder:other","updatedAt":100});
    assets[56] = json!({"id":"linked","kind":"image","links":["image","output:image"],"updatedAt":5});
    assets[57] = json!({"id":"new","kind":"image","folderId":"output:image","updatedAt":5});
    assets[58] = json!({"id":"audio","kind":"audio","folderId":"image"});
    panel.data["project"] = json!({"assets":assets,"jobs":[{"id":"batch","status":"done",
        "input":{"kind":"image"},"outputIds":["linked","new"]}]});
    let history: Vec<_> = panel.gallery_images().map(|(i, _)| i).collect();
    assert_eq!(history, [57, 56, 45]);
    let project = &panel.data["project"];
    assert_eq!(image_index(project, &history, ""), Some(57));
    assert_eq!(image_index(project, &history, "edited"), Some(45));
    assert_eq!(image_index(project, &history, "batch"), Some(57));
    panel.selected = "batch".into();
    panel.show_jobs(false);
    assert_eq!(panel.selected, "new");
}

#[test]
fn delivered_images_follow_gallery_order_once_and_ignore_node_jobs() {
    let mut p = CreationPanel::new(Default::default());
    p.page = CreationPage::Images;
    p.selected = "old".into();
    p.form = json!({"assetFolder":"folder:other","compareImage":"old","image":{"assetIds":["old"]}});
    p.data = json!({"project":{"id":"p","jobs":[{"id":"batch","status":"submitted"}]}});
    let reply = json!({"imageOutputId":"a","project":{"id":"p","jobs":[
        {"id":"batch","input":{"kind":"image"},"status":"done","outputIds":["a","b"]},
        {"id":"node","input":{"kind":"image"},"nodeId":"n","status":"done","outputId":"c"}],
        "assets":[{"id":"a","kind":"image","folderId":"output:image"},
            {"id":"b","kind":"image","folderId":"output:image"},{"id":"c","kind":"image","folderId":"output:image"}]}});
    let snapshot = json!({"project":reply["project"]});
    p.select_delivered_image(&reply);
    assert_eq!(p.selected,"b");
    assert_eq!(p.form["compareImage"],"old");
    assert_eq!(p.form["image"]["assetIds"],json!(["old"]));
    assert!(p.form["assetFolder"].is_null());
    p.selected = "old".into();
    p.select_delivered_image(&snapshot);
    assert_eq!(p.selected,"b");
    p.data = snapshot.clone();
    p.selected = "old".into();
    p.select_delivered_image(&snapshot);
    assert_eq!(p.selected,"old");
}

#[test]
fn focused_jobs_only_select_their_own_output() {
    let project = json!({"assets":[{"id":"other"}, {"id":"result"}], "jobs":[
        {"id":"failed", "status":"failed", "input":{"kind":"image"}},
        {"id":"waiting", "status":"submitted", "input":{"kind":"image"}},
        {"id":"done", "status":"done", "input":{"kind":"image"}, "outputId":"result"}
    ]});
    assert_eq!(image_index(&project, &[0, 1], "failed"), None);
    assert_eq!(image_index(&project, &[0, 1], "waiting"), None);
    assert_eq!(image_index(&project, &[0, 1], "done"), Some(1));
    assert_eq!(image_index(&project, &[0], "done"), None);

    let mut panel = CreationPanel::new(Default::default());
    panel.page = CreationPage::Images;
    panel.data["project"] = project;
    panel.data["project"]["assets"][1]["kind"] = json!("image");
    panel.data["project"]["assets"][1]["links"] = json!(["image"]);
    panel.selected = "done".into();
    assert!(panel.jobs_visible());
    panel.show_jobs(true);
    assert!(panel.jobs_visible());
    assert_eq!(panel.selected, "result");
    panel.show_jobs(false);
    assert!(!panel.jobs_visible());
    assert_eq!(panel.selected, "result");
    panel.data["project"]["assets"][1]["links"] = json!(["canvas:default"]);
    panel.selected = "done".into();
    panel.show_jobs(false);
    assert!(panel.selected.is_empty() && panel.page_assets().next().is_none());
}

#[test]
fn preview_uses_the_project_original_even_with_a_cached_thumbnail() {
    let mut panel = CreationPanel::new(Default::default());
    panel.data = json!({"entry":{"file":"/工程/海/project.oneironproj"}});
    let mut asset = json!({"id":"a","path":"assets/日落.png","thumbnail":"/工程/海/Cache/a.jpg"});
    assert_eq!(panel.original_path(&asset).unwrap(), std::path::Path::new("/工程/海/assets/日落.png"));
    asset["path"] = json!("assets/重连.png");
    assert_eq!(panel.original_path(&asset).unwrap(), std::path::Path::new("/工程/海/assets/重连.png"));
    asset["path"] = Value::Null;
    assert!(panel.original_path(&asset).is_none());
}
