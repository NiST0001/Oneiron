use super::*;

#[test]
fn moves_follow_output_links_in_merged_views_only() {
    let mut panel = CreationPanel::new(Default::default());
    panel.data = json!({"assetTree":[{"id":"output:node:n","parent":"outputs:canvas:a"},
        {"id":"output:node:other","parent":"outputs:canvas:b"},
        {"id":"video:v","parent":"group:video:v"}]});
    let mut asset = json!({"id":"i","folderId":"entity:hero/",
        "links":["output:node:other","output:image","output:node:n"]});
    panel.page = CreationPage::Images;
    assert_eq!(panel.entry_folder(&asset).as_deref(), Some("output:image"));
    asset["links"].as_array_mut().unwrap().push(json!("image"));
    assert_eq!(panel.entry_folder(&asset).as_deref(), Some("image"));
    panel.page = CreationPage::Nodes;
    panel.board.canvas = "a".into();
    assert_eq!(panel.entry_folder(&asset).as_deref(), Some("output:node:n"));
    panel.page = CreationPage::Video;
    panel.form["assetFolder"] = json!("video:v");
    assert_eq!(panel.entry_folder(&asset), None);
    asset["links"].as_array_mut().unwrap().push(json!("video:v"));
    assert_eq!(panel.entry_folder(&asset).as_deref(), Some("video:v"));
}

#[test]
fn module_library_subfolders_keep_links_scoped_to_the_current_directory() {
    let mut panel = CreationPanel::new(Default::default());
    panel.page = CreationPage::Images;
    panel.data = json!({"assetTree":[{"id":"folder:a","parent":"image"},{"id":"folder:b","parent":"folder:a"}],
        "project":{"assets":[{"id":"one","folderId":"output:image"},{"id":"two","links":["folder:b"]}]}});
    panel.visit_asset_folder("folder:a");
    panel.visit_asset_folder("folder:b");
    assert_eq!(panel.page_assets().map(|(_, a)| studio::id(a)).collect::<Vec<_>>(), ["two"]);
    panel.visit_asset_folder("");
    assert_eq!(panel.asset_folder().as_deref(), Some("folder:a"));
    panel.visit_asset_folder("");
    assert_eq!(panel.asset_folder().as_deref(), Some("image"));
    assert_eq!(panel.page_assets().map(|(_, a)| studio::id(a)).collect::<Vec<_>>(), ["one"]);
}

#[test]
fn context_target_keeps_a_batch_or_replaces_it_and_retires_the_editor() {
    let mut panel = CreationPanel::new(Rc::new(Cell::new(0)));
    panel.data = json!({"project":{"assets":[{"id":"a"},{"id":"b"},{"id":"c"}]}});
    panel.form = json!({"assetIds":{"b":true,"a":true},"assetPanel":"edit"});
    panel.target_asset("b");
    assert_eq!(panel.selected_assets(), ["a", "b"]);
    panel.target_asset("c");
    assert_eq!(panel.selected_assets(), ["c"]);
    assert!(panel.form["assetPanel"].is_null());
}

#[test]
fn original_path_starts_at_project_directory() {
    let data = json!({"entry":{"file":"/home/example/创作/海风/film.oneiron"}});
    let linked = json!({"path":"assets/图像/浪.png","links":["video:a"]});
    assert_eq!(original_crumbs(&data, &linked), "海风 › assets › 图像");
    assert_eq!(original_crumbs(&data, &json!({"path":"assets/旧.png"})), "海风 › assets");
}

#[test]
fn dedicated_folders_stay_first_even_when_favorited() {
    let tree = json!([
        {"id":"folder:x","name":"外部参考","parent":""},
        {"id":"entity:","name":"实体","parent":""},
        {"id":"group:image","name":"图像","parent":""},
        {"id":"video:","name":"视频","parent":""},
        {"id":"canvas:","name":"画布","parent":""},
        {"id":"image","name":"素材","parent":"group:image"}]);
    let mut form = json!({"createdFolder":"folder:x"});
    assert_eq!(matching_folders(rows(&tree), "", &form, ""), [2,3,4,1,0]);
    form["assetKind"] = json!(["folder"]);
    assert_eq!(matching_folders(rows(&tree), "", &form, ""), [2,3,4,1,0,5]);
    assert_eq!(matching_folders(rows(&tree), "", &form, "画"), [4]);
    form["assetKind"] = json!(["image"]);
    assert!(matching_folders(rows(&tree), "", &form, "").is_empty());
}

#[test]
fn library_filters_reach_module_subfolders_and_respect_the_selected_branch() {
    let mut pane = CreationPanel::new(Default::default());
    pane.page = CreationPage::Assets;
    pane.data = json!({"assetTree":[
        {"id":"group:image","parent":"","name":"图像"},
        {"id":"image","parent":"group:image","name":"素材"},
        {"id":"folder:n","parent":"image","name":"海边"},
        {"id":"video:v","parent":"","name":"视频"}],
        "project":{"assets":[
            {"id":"a","name":"Day.png","kind":"image","folderId":"folder:n","tags":["晴"]},
            {"id":"b","name":"Day.png","kind":"image","folderId":"video:v"},
            {"id":"c","name":"Day.wav","kind":"audio","folderId":"image"}]}});
    pane.form = json!({"assetFolder":"folder:","assetKind":["image"]});
    pane.select_matching("");
    assert_eq!(pane.selected_assets(), ["a", "b"]);
    pane.form = json!({"assetGroup":"group:image","searchingLibrary":true});
    pane.select_matching("day");
    assert_eq!(pane.selected_assets(), ["a", "c"]);
    assert_eq!(matching_folders(rows(&pane.data["assetTree"]), "group:image", &pane.form, "海边"), [2]);
    pane.form["assetTag"] = json!(["晴"]);
    pane.select_matching("day");
    assert_eq!(pane.selected_assets(), ["a"]);
}

#[test]
fn all_toggles_flattening_and_preserves_combined_type_and_tag_filters() {
    let mut pane = CreationPanel::new(Default::default());
    pane.page = CreationPage::Assets;
    pane.form = json!({"assetFolder":"folder:"});
    pane.data = json!({"assetTree":[{"id":"image","parent":"","name":"素材"}],
        "project":{"assets":[{"id":"a","kind":"image","folderId":"image","tags":["海"]},
            {"id":"b","kind":"video","folderId":"image","tags":["山"]},
            {"id":"c","kind":"audio","folderId":"image","tags":["海"]}]}});
    pane.toggle_flat();
    assert_eq!(pane.library_items("").1, [0, 1, 2]);
    assert!(matching_folders(rows(&pane.data["assetTree"]), "", &pane.form, "").is_empty());
    for kind in ["image", "video", "folder"] { images::toggle(&mut pane.form["assetKind"], &json!(kind)); }
    assert_eq!(matching_folders(rows(&pane.data["assetTree"]), "", &pane.form, ""), [0]);
    assert_eq!(pane.library_items("").1, [0, 1]);
    images::toggle(&mut pane.form["assetTag"], &json!("山"));
    assert_eq!(pane.library_items("").1, [1]);
    images::toggle(&mut pane.form["assetTag"], &json!("海"));
    assert_eq!(pane.library_items("").1, [0, 1]);
    images::toggle(&mut pane.form["assetKind"], &json!("image"));
    pane.toggle_flat();
    assert_eq!(pane.library_items("").1, [1]);
    for kind in ["video", "folder"] { images::toggle(&mut pane.form["assetKind"], &json!(kind)); }
    for tag in ["海", "山"] { images::toggle(&mut pane.form["assetTag"], &json!(tag)); }
    assert!(!pane.recursive_results());
    assert!(pane.library_items("").1.is_empty());
}

#[test]
fn asset_search_combines_kind_exact_folder_tag_and_case_insensitive_query() {
    let data = json!({"assetFolders":[{"id":"video:v","name":"视频/远景"}],"project":{"assets":[
        {"kind":"video", "folder":"", "name":"Day 01.mov", "tags":["海边", "Wide Shot"], "links":["video:v"]}
    ]}});
    let mut form = json!({"assetFolder":"folder:", "assetTag":["海边"], "assetKind":["video"]});
    assert_eq!(matching_assets(&data, &form, "day"), [0]);
    assert_eq!(matching_assets(&data, &form, "wide shot"), [0]);
    form["assetFolder"] = json!("video:v");
    assert_eq!(matching_assets(&data, &form, "远景"), [0]);
    form["assetFolder"] = json!("folder:海边");
    assert!(matching_assets(&data, &form, "").is_empty());
    form["assetFolder"] = Value::Null;
    form["assetKind"] = json!(["audio"]);
    assert!(matching_assets(&data, &form, "").is_empty());
}
