use super::*;

#[test]
fn controls_route_without_relying_on_optional_object_ids() {
    use CreationPage::*;
    let panel = CreationPanel::new(Default::default());
    for (op, page) in [("ui.filter", Assets), ("ui.search", Assets), ("ui.graph", Assets),
        ("ui.play", Video), ("ui.pause", Video), ("ui.seek", Video), ("ui.focus", Nodes)] {
        assert_eq!(panel.collaboration_target(&json!({"op":op})), Some(page));
    }
}

#[test]
fn controls_use_the_pane_search_inspector_board_and_program_transport() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let mut view = None;
        let win = cx.open_window_sync(Default::default(), |window, cx| {
            let panel = cx.new(|_| CreationPanel::new(Default::default()));
            view = Some(panel.clone());
            cx.new(|cx| gpui_base::Root::new(panel, window, cx))
        }).unwrap();
        let view = view.unwrap();
        view.update(cx, |panel, _| {
            panel.page = CreationPage::Assets;
            panel.data = json!({"project":{"id":"p","revision":5,
                "assets":[{"id":"a","name":"山","kind":"image","tags":["风景"]}],
                "nodeCanvases":[{"id":"c"},{"id":"empty"}], "nodes":[{"id":"n","canvasId":"c"}],
                "sequences":[{"id":"s","fps":24,"tracks":[{"id":"lane","kind":"audio",
                    "clips":[{"id":"sound","start":0,"duration":12}]}]}]}});
        });
        let ui = |request: Value, cx: &mut App| gpui::AnyWindowHandle::from(win).update(cx, |_, window, cx| {
            view.update(cx, |panel, cx| panel.apply_collaboration(&request, window, cx))
        }).unwrap();
        assert_eq!(ui(json!({"op":"ui.search","query":"山"}), cx).unwrap()["query"], "山");
        let report = ui(json!({"op":"ui.filter","kinds":["image"],"tags":["风景"],"flat":true}), cx).unwrap();
        assert_eq!(view.read(cx).value("asset-search", cx), "山");
        assert_eq!(report["kinds"], json!(["image"]));
        assert_eq!(report["tags"], json!(["风景"]));
        assert_eq!(report["flat"], true);
        for _ in 0..2 {
            let report = ui(json!({"op":"ui.graph","assetId":"a"}), cx).unwrap();
            assert_eq!(report["assetIds"], json!(["a"]));
            assert_eq!(report["graphOpen"], true);
        }
        assert_eq!(ui(json!({"op":"ui.graph","open":false}), cx).unwrap()["graphOpen"], false);
        assert!(ui(json!({"op":"ui.focus","nodeId":"missing"}), cx).is_err());
        let report = ui(json!({"op":"ui.focus","nodeId":"n"}), cx).unwrap();
        assert_eq!(report["nodeIds"], json!(["n"]));
        assert_eq!(report["canvasId"], "c");
        for request in [json!({"op":"ui.focus","nodeIds":[]}), json!({"op":"ui.focus","canvasId":"empty"})] {
            assert!(ui(request, cx).is_err());
            assert_eq!(ui(json!({"op":"ui.selection"}), cx).unwrap(), report);
            assert!(view.read(cx).board.frame_selection);
        }
        assert_eq!(ui(json!({"op":"ui.focus"}), cx).unwrap(), report);
        assert!(ui(json!({"op":"ui.seek","frame":-1}), cx).is_err());
        assert_eq!(ui(json!({"op":"ui.seek","sequenceId":"s","frame":4}), cx).unwrap()["frame"], 4);
        for playing in [true, true, false, false] {
            let op = if playing { "ui.play" } else { "ui.pause" };
            let report = ui(json!({"op":op}), cx).unwrap();
            assert_eq!(report["playing"], playing);
            assert_eq!(report["frame"], 4);
        }
        for previous in [None, Some("旧错误".to_owned())] {
            view.update(cx, |panel, _| {
                panel.form["videoRange"]["p"]["s"] = json!({"loop":true,"in":4,"out":4});
                panel.error = previous;
            });
            assert!(ui(json!({"op":"ui.play"}), cx).unwrap_err().contains("一帧"));
            assert!(!view.read(cx).program_running());
        }
        view.update(cx, |panel, _| {
            panel.form["videoRange"] = Value::Null;
            panel.enabled = true;
            panel.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
        });
        for operation in ["generate.confirm", "generate.status", "open", "sequences.save"] {
            let pending = view.update(cx, |panel, _| panel.wire.request(operation, json!({"projectId":"p"})).unwrap());
            assert!(ui(json!({"op":"ui.focus","nodeId":"n"}), cx).is_err());
            if operation == "sequences.save" {
                assert!(ui(json!({"op":"ui.play"}), cx).is_err());
            } else {
                assert_eq!(ui(json!({"op":"ui.seek","frame":2}), cx).unwrap()["frame"], 2);
                assert_eq!(ui(json!({"op":"ui.play"}), cx).unwrap()["playing"], true);
                assert_eq!(ui(json!({"op":"ui.pause"}), cx).unwrap()["playing"], false);
            }
            view.update(cx, |panel, _| { panel.wire.rejected(pending.ticket); });
        }
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
