use super::*;
use super::{candidates::choices, path::folders};

#[test]
fn text_editor_mentions_offer_cast_and_all_project_assets() {
    assert_eq!(mention_field("text.editor"), Some(true));
    assert_eq!(mention_field("image.prompt"), Some(true));
    assert_eq!(mention_field("entity:value:note"), Some(false));
    let project = json!({"nodes": []});
    assert!(!images_only(&project, "text.editor"));
}

#[test]
fn dropped_assets_use_global_ids_in_drag_order() {
    let project = json!({"assets":[{"id":"12345678a","name":"海","kind":"image"},{"id":"12345678b","name":"风","kind":"audio"}]});
    let ids = ["12345678b".to_owned(), "12345678a".to_owned()];
    assert_eq!(drop_tokens(&project, &ids, false), "@【风#12345678b】 @【海#12345678a】 ");
    assert_eq!(drop_tokens(&project, &ids, true), "@【海#12345678a】 ");
    assert_eq!(pasted_asset(&project, "12345678a", true).as_deref(), Some("@【海#12345678a】 "));
    assert_eq!(pasted_asset(&project, "12345678", false), None);
    assert_eq!(pasted_asset(&project, "12345678b", true), None);
}

#[test]
fn variant_media_only_appears_inside_the_variant_or_in_flat_view() {
    let data = json!({"assetTree":[{"id":"group:entity:e","group":true},{"id":"look","parent":"group:entity:e","name":"常服"}],
        "project":{"assets":[{"id":"img","kind":"image","folderId":"look","path":"look/a.png"}]}});
    let list = |folder, flat| scoped(&data, "", false, true, Some(folder), flat);
    assert_eq!(list("group:entity:e", false).len(), 1);
    assert_eq!(list("look", false)[0].cover, Some(0));
    assert_eq!(list("group:entity:e", true)[0].cover, Some(0));
}

#[test]
fn relation_mentions_skip_self_and_media_and_resolve_variant_search_to_owner() {
    let data = json!({"project":{"assets":[{"id":"pic","kind":"image","name":"雪"}],
        "entities":[{"id":"a","name":"雪"},{"id":"b","name":"山","variants":[{"id":"v","name":"雪"}]}]}});
    let list = related_choices(&data, "a", "雪", None, false);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].entity.as_deref(), Some("b"));
}

#[test]
fn exact_entity_names_precede_description_and_path_hits() {
    let data = json!({"project":{"entities":[
        {"id":"a","name":"李","description":"程的朋友"},
        {"id":"b","name":"小程","tags":["角色"]},
        {"id":"c","name":"程","tags":["角色"]}]}});
    let names = |query: &str| scoped(&data, query, false, true, Some("entity:"), false)
        .into_iter().map(|c| c.title).collect::<Vec<_>>();
    assert_eq!(names("程"), ["程", "小程", "李"]);
    assert_eq!(names("标签:角色 程"), ["程", "小程"]);
    assert_eq!(related_choices(&data, "a", "标签:角色 程", None, false)[0].title, "程");
}

#[test]
fn entity_folder_counts_include_empty_and_nested_directories() {
    let data = json!({"assetTree":[{"id":"folder:a","parent":"entity:","name":"人物"},
        {"id":"folder:b","parent":"folder:a","name":"配角"},
        {"id":"group:entity:hero","parent":"folder:a"}]});
    for (root, count) in [("entity:", 2), ("folder:a", 0)] {
        let items = scoped(&data, "", false, true, Some(root), false);
        assert_eq!(items[0].detail, crate::tr_format!("{} 项", "{} items", count));
    }
}

#[test]
fn mention_search_recurses_before_flattening_and_keeps_the_media_filter() {
    let data = json!({"assetTree":[{"id":"entity:","parent":""},{"id":"folder:cast","parent":"entity:","name":"人物"},
        {"id":"folder:lead","parent":"folder:cast","name":"主角"}],
        "project":{"id":"p","revision":1,"entities":[
            {"id":"actor","name":"小程","folderId":"folder:lead","variants":[{"id":"v","name":"冬装"}],"tags":["演员"]},
            {"id":"other","name":"程外","folderId":"folder:other"}],
            "assets":[{"id":"a","name":"程.png","kind":"image","folderId":"folder:lead","links":["folder:cast"]},
                {"id":"b","name":"程.wav","kind":"audio","folderId":"folder:cast"}]}});
    for flat in [false, true] {
        let found = scoped(&data, "程", true, true, Some("entity:"), flat);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].entity.as_deref(), Some("actor"));
        assert_eq!(found[1].cover, Some(0));
        for query in ["演员", "冬装", "小程·冬装"] {
            assert_eq!(scoped(&data, query, true, true, Some("entity:"), flat)[0].title, "小程");
        }
    }
    assert_eq!(scoped(&data, "", true, true, Some("entity:"), false)[0].title, "人物");
    assert_eq!(scoped(&data, "程", true, true, None, false).len(), 3);
}

#[test]
fn module_shortcuts_include_their_children_and_ignore_folder_links() {
    let data = json!({"assetTree":[{"id":"entity:","group":true},{"id":"folder:s","parent":"entity:"},
        {"id":"alias","parent":"entity:","shortcut":true}],"assetDirectories":{"entity:":"assets/实体","folder:s":"assets/实体/春"},
        "project":{"entities":[{"id":"sky","name":"云","folderId":"folder:s"}]}});
    assert_eq!(folders(&data).len(),3);
    assert_eq!(assets::trail(&data, "folder:s").iter().map(|v|v.0).collect::<Vec<_>>(), ["","folder:","entity:","folder:s"]);
    assert_eq!(scoped(&data, "", false, true, Some("entity:"), false)[0].directory.as_deref(), Some("folder:s"));
    assert_eq!(scoped(&data, "", false, true, Some("entity:"), true)[0].title, "云");
    assert_eq!(scoped(&data, "", false, true, Some("folder:s"), false)[0].title, "云");
}

#[test]
fn references_search_all_folders_and_leave_caret_context_intact() {
    let p = json!({"assets":[{"id":"12345678-a","name":"风","kind":"audio","folder":"视频/雨"},
        {"id":"12345678-b","name":"风","kind":"image","folder":"画布/林","tags":["晴"]}],
        "entities":[{"id":"actor","name":"小满","variants":[{"id":"night","name":"夜"}]}]});
    let all = choices(&p, "", false, true, None);
    assert_eq!(all.len(), 3);
    assert_eq!(variant_token(&p["entities"][0], 1).unwrap(), "@小满·夜");
    let e = json!({"name":"小满","variantMode":"only","variants":[{"id":"rain","name":"雨"}]});
    assert_eq!(variant_token(&e, 0).as_deref(), Some("@小满·雨"));
    assert_eq!(variant_token(&e, 1), None);
    let blank = json!({"name":"程珢","variantMode":"only","variants":[{"id":"v","name":""}]});
    assert_eq!(variant_token(&blank, 0).as_deref(), Some("@程珢"));
    let old = json!({"name":"程珢","baseName":"常服","variants":[]});
    assert_eq!(variant_token(&old, 0).as_deref(), Some("@程珢·常服"));
    let looks = json!({"name":"程","variantMode":"only","variants":[{"name":"黑色常服"},{"name":"常服"}]});
    assert_eq!(matching_variant(&looks, "常服"), 1);
    assert_eq!(matching_variant(&looks, "程·常服"), 1);
    assert_eq!(matching_variant(&looks, "黑色"), 0);
    assert_eq!(matching_variant(&looks, "程 常服"), 1);
    assert_eq!(matching_variant(&looks, "类型:实体 常服"), 1);
    let mut linked = p.clone();
    linked["entities"][0]["links"] = json!(["video:a", "image"]);
    assert_eq!(choices(&linked, "", true, true, Some("image"))[0].title, "小满");
    assert_eq!(choices(&linked, "", false, true, Some("video:a"))[0].title, "小满");
    linked["assets"][0]["folderId"] = json!("video:a");
    linked["assets"][1]["links"] = json!(["video:a"]);
    assert_eq!(choices(&linked, "", false, true, Some("video:a")).len(), 3);
    assert_eq!(choices(&linked, "风", true, true, Some("video:a"))[0].token, all[1].token);
    assert!(choices(&linked, "", false, true, Some("canvas:b")).is_empty());
    assert_eq!(choices(&linked, "", false, true, None).len(), 3);
    linked["entities"][0]["tags"] = json!(["演员"]);
    assert_eq!(choices(&linked, "演员", true, true, Some("video:a"))[0].title, "小满");
    assert_eq!(choices(&linked, "夜", true, true, Some("video:a"))[0].title, "小满");
    assert!(choices(&linked, "夜", true, true, Some("canvas:b")).is_empty());
    let photos = choices(&p, "晴", true, true, None);
    assert_eq!(photos.len(), 1);
    assert!(links::referenced(&p, &photos[0].token, &p["assets"][1]["id"]));
    assert!(!links::referenced(&p, &photos[0].token, &p["assets"][0]["id"]));
    let trigger = |text: &str, range| trigger(&Rope::from(text), range);
    assert_eq!(trigger("🌊@风后", 8..8), Some((4..8, "风".into())));
    assert_eq!(trigger("前，@", 7..7), Some((6..7, String::new())));
    assert!(trigger("@风，雨", 10..10).is_none());
    assert!(trigger("@@风", 5..5).is_none());
    assert!(trigger("x@y", 3..3).is_none());
    assert_eq!(trigger("01@Alex", 7..7), Some((2..7, "Alex".into())));
    assert_eq!(trigger("01@程", 6..6), Some((2..6, "程".into())));
    assert!(trigger("@风", 1..4).is_none());
    assert!(trigger("@【风#abc】 ", 16..16).is_none());
}
