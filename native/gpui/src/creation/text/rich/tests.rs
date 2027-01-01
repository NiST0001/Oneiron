use super::*;
use formatting::format_code_markdown;

#[test]
fn source_mode_handoff_clips_shared_utf8_bytes_to_whole_characters() {
    assert_eq!(source_edit("甲🙂乙", "甲🙃乙"), Some((3..7, "🙃")));
    assert_eq!(source_edit("甲é乙", "甲ĩ乙"), Some((3..5, "ĩ")));
    assert_eq!(source_edit("甲乙", "甲\n乙"), Some((3..3, "\n")));
    assert_eq!(source_edit("甲\n乙", "甲乙"), Some((3..4, "")));
    assert_eq!(source_edit("甲乙", "甲乙"), None);
}

#[test]
fn source_blocks_keep_markers_escapes_and_trailing_newlines() {
    let source = "C:\\Users\\name\n+ item\n~~~rs\nx\n~~~\n";
    let blocks = parse_document(source);
    assert_eq!(blocks[0].inline.text, r"C:\Users\name");
    assert_eq!(blocks.iter().map(|b| b.source.as_str()).collect::<Vec<_>>().join("\n"), source);
    for literal in ["1. literal", "  1)", "  + item", r"C:\Users\name"] {
        let escaped = block_source(&BlockKind::Paragraph, literal, &InlineRanges::default());
        assert_eq!(parse_document(&escaped)[0].inline.text, literal);
    }
    assert_eq!(serialize_inline(r"C:\Users\name", &InlineRanges::default()), r"C:\Users\name");
}

#[test]
fn inline_markdown_roundtrips_common_styles_and_colors() {
    let source = "普通 **加粗** 和 *斜体*、~~删除~~、`代码`、<u>下划线</u>、<span style=\"color: #ff8a16\">**橙色**</span> 与 \\*星号\\*";
    let parsed = parse_inline(source);
    assert_eq!(parsed.text, "普通 加粗 和 斜体、删除、代码、下划线、橙色 与 *星号*");
    let serialized = serialize_inline(&parsed.text, &parsed.ranges);
    let reparsed = parse_inline(&serialized);
    assert_eq!(reparsed.text, parsed.text);
    assert_eq!(reparsed.ranges, parsed.ranges, "{serialized}");
    let plain = parse_inline("普通文字");
    assert_eq!(serialize_inline(&plain.text, &plain.ranges), "普通文字");
}

#[test]
fn document_lines_keep_blocks_blanks_and_fences() {
    let source = "# 标题\n\n- 第一项\n2. 第二项\n> 引用\n```rust\nfn main() {}\n```\n末尾";
    let blocks = parse_document(source);
    assert!(matches!(blocks[0].kind, BlockKind::Heading(1)));
    assert_eq!(blocks[0].inline.text, "标题");
    assert!(matches!(blocks[1].kind, BlockKind::Paragraph));
    assert_eq!(blocks[1].inline.text, "");
    assert!(matches!(blocks[2].kind, BlockKind::Bullet { indent: 0 }));
    assert!(matches!(blocks[3].kind, BlockKind::Ordered { indent: 0, number: 2 }));
    assert!(matches!(blocks[4].kind, BlockKind::Quote));
    assert!(matches!(&blocks[5].kind, BlockKind::Code { lang } if lang == "rust"));
    assert_eq!(blocks[5].inline.text, "fn main() {}");
    assert_eq!(blocks[6].inline.text, "末尾");
    assert_eq!(parse_document("").len(), 1);
}

#[test]
fn code_format_wraps_toggles_and_switches_blocks() {
    let (text, range) = format_code_markdown("hello world", 6..11, FormatAction::Bold);
    assert_eq!((text.as_str(), range.clone()), ("hello **world**", 8..13));
    let (text, range) = format_code_markdown(&text, range, FormatAction::Bold);
    assert_eq!((text.as_str(), range), ("hello world", 6..11));
    let placeholder = crate::i18n::tr("文字");
    let (text, range) = format_code_markdown("abc", 0..0, FormatAction::Italic);
    assert_eq!(text, format!("*{placeholder}*abc"));
    assert_eq!(range, 1..1 + placeholder.len());
    let (text, range) = format_code_markdown("标题", 0..0, FormatAction::Heading(1));
    assert_eq!((text.as_str(), range.clone()), ("# 标题", 2..2));
    let (text, range) = format_code_markdown(&text, range, FormatAction::Heading(1));
    assert_eq!((text.as_str(), range), ("标题", 0..0));
    let (text, _) = format_code_markdown("正文", 0..0, FormatAction::Bullet);
    assert_eq!(text, "- 正文");
    let (text, _) = format_code_markdown(&text, 2..2, FormatAction::Ordered);
    assert_eq!(text, "1. 正文");
    let (text, range) = format_code_markdown("**粗体**", 0..10, FormatAction::Clear);
    assert_eq!((text.as_str(), range), ("粗体", 0..6));
    let (text, range) = format_code_markdown("颜色", 0..6, FormatAction::Color(Some(0xff8a16)));
    assert_eq!(text, "<span style=\"color: #ff8a16\">颜色</span>");
    assert_eq!(range, 29..35);
    let (text, range) = format_code_markdown(&text, range, FormatAction::Color(Some(0xff8a16)));
    assert_eq!((text.as_str(), range), ("颜色", 0..6));
}

#[test]
fn style_ranges_toggle_add_and_split() {
    assert!(range_covered(&[0..4, 4..8], &(1..7)));
    assert!(!range_covered(&[0..2, 4..8], &(1..7)));
    assert_eq!(add_range(&[0..2, 5..8], 2..5), vec![0..8]);
    assert_eq!(subtract_range(&[0..8], &(2..5)), vec![0..2, 5..8]);
    assert_eq!(toggle_range(&[], 1..3), vec![1..3]);
    assert_eq!(toggle_range(&[0..5], 1..3), vec![0..1, 3..5]);
    let ranges = InlineRanges { bold: vec![0..6], colors: BTreeMap::from([(0xff8a16, vec![0..6])]), ..Default::default() };
    let (left, right) = split_ranges(&ranges, 2, 4);
    assert_eq!(left.bold, vec![0..2]);
    assert_eq!(right.bold, vec![0..2]);
    let joined = append_ranges(&left, &right, 2);
    assert_eq!(joined.bold, vec![0..4]);
}

#[cfg(all(target_os = "linux", feature = "creation"))]
#[test]
fn rendered_mode_scrolls_the_reading_viewport_instead_of_clipping_a_block() {
    use crate::creation::CreationPanel;
    use gpui::{AnyWindowHandle, PlatformInput, ScrollDelta, ScrollEvent, WindowBounds, WindowOptions, bounds, point, size};
    let content = (0..32).map(|index|
        format!("第 {index} 段，包含足够长的中文正文，用于确认渲染模式只滚动整篇阅读区域。")
    ).collect::<Vec<_>>().join("\n\n");
    gpui_platform::headless().run(move |cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| {
            let mut p = CreationPanel::new(Default::default());
            p.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
            p.enabled = true;
            p.settings = json!({"installed": true, "enabled": true});
            p.data = json!({
                "assetTree": [
                    {"id":"group:text","parent":"","group":true},
                    {"id":"text","name":"素材","parent":"group:text"}
                ],
                "assetDirectories": {"text":"assets/文本/素材"},
                "project": {"id":"p","revision":1,"name":"工程","assets":[
                    {"id":"doc","name":"笔记.md","kind":"text","path":"assets/文本/素材/笔记.md",
                        "folder":"assets/文本/素材","textFormat":"markdown","tags":[]}
                ]}
            });
            p.page = CreationPage::Text;
            p.text.project = "p".into();
            p.form["assetIds"] = json!({"doc": true});
            p.text.selected = "doc".into();
            p.text.loaded = "doc".into();
            p.text.docs.insert("doc".into(), Document {
                format: "markdown".into(), content: content.clone(), hash: "h".into(),
                line_ending: "lf".into(), updated_at: 1,
            });
            p.text.editor_pending = Some(("doc".into(), content.clone()));
            p.text.mode = Mode::Render;
            p.text.focus_mode = true;
            p
        });
        let win = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds(Default::default(), size(px(1000.), px(700.))))),
            ..Default::default()
        }, |_, _| panel.clone()).unwrap();
        let handle = AnyWindowHandle::from(win);
        let draw = |cx: &mut App| {
            handle.update(cx, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            }).unwrap();
        };
        draw(cx);
        draw(cx);
        let max = panel.read(cx).text.preview_scroll.max_offset().y;
        assert!(max > px(0.), "rendered body should overflow its viewport: {max:?}");
        let before = panel.read(cx).text.preview_scroll.offset().y;
        let position = panel.read(cx).text.preview_scroll.bounds().center();
        let anchor = panel.read(cx).text.view.visible.iter()
            .find(|e| e.read(cx).input_bounds().contains(&position)).unwrap().clone();
        let byte = anchor.read(cx).index_for_mouse_position(position).0;
        let anchor_y = |cx: &App| anchor.read(cx).range_to_bounds(&(byte..byte)).unwrap().top();
        let y = anchor_y(cx);
        for (dy, size) in [(1., 21.), (-1., 20.)] {
            handle.update(cx, |_, window, cx| {
                window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                    position, modifiers: gpui::Modifiers::control(),
                    delta: ScrollDelta::Lines(point(0., dy)), ..Default::default()
                }), cx);
            }).unwrap();
            draw(cx);
            assert_eq!(panel.read(cx).text.font_size.px(), size);
            draw(cx);
            draw(cx);
            assert!((anchor_y(cx) - y).abs() <= px(1.), "anchor moved: {y:?} -> {:?}", anchor_y(cx));
        }
        handle.update(cx, |_, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
                ..Default::default()
            }), cx);
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        let after = panel.read(cx).text.preview_scroll.offset().y;
        assert!(after < before, "rendered body did not scroll: {before:?} -> {after:?}");
        for block in &panel.read(cx).text.rich.as_ref().unwrap().blocks {
            assert_eq!(block.editor.read(cx).scroll_offset().y, px(0.), "block text scrolled away");
        }
        panel.update(cx, |p, cx| p.text_set_focus_mode(false, cx));
        draw(cx);
        draw(cx);
        let viewport = &panel.read(cx).text.preview_scroll;
        assert!(viewport.bounds().size.height > px(0.) && viewport.max_offset().y > px(0.));
        assert!(viewport.bounds().bottom() <= px(700.));
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.data["project"]["entities"] = json!([{"id":"actor","name":"程","variants":[{"name":"雨衣"},{"name":"礼服"},{"name":"冬装"},{"name":"运动服"},{"name":"常服"}]}]);
                p.text_rich_focus_index(2, 3, window, cx);
            });
            let editor = panel.read(cx).active_rich_editor().unwrap().1.clone();
            editor.update(cx, |state, cx| crate::controls::replace_explicit_text(state, None, "@常服", window, cx));
        }).unwrap();
        draw(cx);
        assert!(panel.read(cx).mention.is_some());
        handle.update(cx, |_, window, cx| {
            let focus = panel.update(cx, |p, cx| {
                let focus = p.focus_mention_search(window, cx);
                p.edit_path(window, cx);
                focus
            });
            assert!(!focus.is_focused(window));
            window.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false,
            }), cx);
            assert!(focus.is_focused(window));
            panel.read(cx).active_rich_editor().unwrap().1.focus_handle(cx).focus(window, cx);
        }).unwrap();
        for key in ["enter", "right", "down", "enter"] {
            handle.update(cx, |_, window, cx| {
                window.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: gpui::Keystroke::parse(key).unwrap(), is_held: false, prefer_character_input: false,
                }), cx);
            }).unwrap();
            draw(cx);
        }
        let result = panel.read(cx).text_current_value(cx).unwrap();
        assert!(result.contains("第@程·常服 "), "{}", result.lines().nth(2).unwrap());

        let key = |name: &'static str, cx: &mut App| {
            handle.update(cx, |_, window, cx| {
                window.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: gpui::Keystroke::parse(name).unwrap(), is_held: false, prefer_character_input: false,
                }), cx);
            }).unwrap();
        };
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| p.toggle_text_vim(window, cx));
        }).unwrap();
        draw(cx);
        key("i", cx);
        assert!(panel.read(cx).text.vim == vim::Mode::Insert);
        key("escape", cx);
        assert!(panel.read(cx).text.vim == vim::Mode::Normal);
        let preview = panel.read(cx).text.preview_scroll.clone();
        cx.set_reduce_motion(true);
        draw(cx);
        preview.set_offset(Default::default());
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| p.text_rich_focus_index(0, 0, window, cx));
        }).unwrap();
        draw(cx);
        let caret = |cx: &App| {
            let (index, editor) = panel.read(cx).active_rich_editor().unwrap();
            (index, editor.read(cx).cursor())
        };
        key("down", cx);
        assert!(caret(cx) > (0, 0));
        key("k", cx);
        assert_eq!(caret(cx), (0, 0));
        key("ctrl-d", cx);
        assert!(caret(cx).0 > 0);
        // The caret must stay on a complete visual row when half a screen is fractional.
        let line = panel.read(cx).active_rich_editor().unwrap().1.read(cx).line_height().unwrap();
        assert!((preview.offset().y + preview.bounds().size.height * 0.5).abs() <= line * 0.5);
        key("ctrl-u", cx);
        assert_eq!(preview.offset().y, px(0.));
        assert_eq!(caret(cx), (0, 0));
        assert_eq!(panel.read(cx).text_current_value(cx).unwrap(), result);

        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| p.text_set_mode(Mode::Code, window, cx));
        }).unwrap();
        draw(cx);
        draw(cx);
        cx.set_reduce_motion(false);
        draw(cx);
        let source = panel.read(cx).text.editor.clone().unwrap();
        let motion = panel.read(cx).text.source_motion.clone();
        source.update(cx, |state, cx| state.set_selected_range(0..0, cx));
        draw(cx);
        key("right", cx);
        assert_eq!(source.read(cx).cursor(), "第".len());
        key("h", cx);
        assert_eq!(source.read(cx).cursor(), 0);
        key("down", cx);
        assert!(source.read(cx).cursor() > 0);
        key("up", cx);
        assert_eq!(source.read(cx).cursor(), 0);
        let offset = source.read(cx).scroll_offset().y;
        motion.set_animation_enabled(true);
        key("ctrl-d", cx);
        assert!(source.read(cx).cursor() > 0);
        assert_eq!(source.read(cx).scroll_offset().y, offset);
        assert!(motion.advance_host(true).1, "source paging should start a smooth scroll");
        motion.cancel();
        let bounds = source.read(cx).input_bounds();
        handle.update(cx, |_, window, cx| {
            window.dispatch_event(PlatformInput::Scroll(ScrollEvent {
                position: bounds.center(), modifiers: gpui::Modifiers::control(),
                delta: ScrollDelta::Pixels(point(px(0.), px(32.))), ..Default::default()
            }), cx);
        }).unwrap();
        draw(cx);
        assert_eq!(panel.read(cx).text.font_size.px(), 21.);
        assert_eq!(source.read(cx).value().as_ref(), result);
        key("shift-g", cx);
        assert!(source.read(cx).cursor() > result.len() / 2);
        for name in ["g", "g", "y", "y", "p"] { key(name, cx); }
        assert!(source.read(cx).value().len() > result.len());
        key("u", cx);
        assert_eq!(source.read(cx).value().as_ref(), result);
        for name in ["ctrl-r", "d", "d"] { key(name, cx); }
        assert_eq!(source.read(cx).value().as_ref(), result);

        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| p.toggle_text_vim(window, cx));
        }).unwrap();
        assert!(panel.read(cx).text.vim == vim::Mode::Off);
        source.update(cx, |s, cx| {
            s.set_selected_range(0..0, cx);
            s.set_scroll_y_f64(0., cx);
        });
        draw(cx);
        let rows = (source.read(cx).input_bounds().size.height / source.read(cx).line_height().unwrap()).ceil() as usize;
        for _ in 0..rows { key("down", cx); }
        assert!(source.read(cx).cursor() > 0);
        assert!(motion.advance_host(true).1, "ordinary arrows should smoothly reveal the caret");
        assert_eq!(source.read(cx).value().as_ref(), result);
        panel.update(cx, |p, cx| {
            assert_eq!(p.text.autosave.timers.len(), 1);
            p.text_save_due("doc".into(), cx);
            assert!(p.text.autosave.timers.is_empty());
            assert_eq!(p.text.pending_save.as_ref().unwrap().1, result);
        });
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}

#[cfg(all(target_os = "linux", feature = "creation"))]
#[test]
fn rendered_mode_builds_editable_blocks_and_roundtrips_through_code_mode() {
    use crate::creation::CreationPanel;
    use gpui::{AnyWindowHandle, Render, WindowBounds, WindowOptions, bounds, size};

    struct Host(Entity<CreationPanel>);
    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.0.update(cx, |panel, cx| panel.text_page(window, cx))
        }
    }
    let content = "# 标题\n\n**加粗** *斜体* <span style=\"color: #ff8a16\">颜色</span>\n+ 项目\n~~~rust\n// 序幕\nfn main() {}\n~~~";
    gpui_platform::headless().run(move |cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| {
            let mut p = CreationPanel::new(Default::default());
            p.wire.set_scope(BusinessScope { target: None, epoch: 1, selection: 1, active: true });
            p.enabled = true;
            p.settings = json!({"installed": true, "enabled": true});
            p.data = json!({
                "assetTree": [
                    {"id":"group:text","parent":"","group":true},
                    {"id":"text","name":"素材","parent":"group:text"}
                ],
                "assetDirectories": {"text":"assets/文本/素材"},
                "project": {"id":"p","revision":1,"name":"工程","assets":[
                    {"id":"doc","name":"笔记.md","kind":"text","path":"assets/文本/素材/笔记.md",
                        "folder":"assets/文本/素材","textFormat":"markdown","tags":[]}
                ]}
            });
            p.page = CreationPage::Text;
            p.text.project = "p".into();
            p.form["assetIds"] = json!({"doc": true});
            p.text.selected = "doc".into();
            p.text.loaded = "doc".into();
            p.text.docs.insert("doc".into(), Document {
                format: "markdown".into(), content: content.into(), hash: "h".into(),
                line_ending: "lf".into(), updated_at: 1,
            });
            p.text.editor_pending = Some(("doc".into(), content.into()));
            p.text.mode = Mode::Render;
            p
        });
        let win = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds(Default::default(), size(px(1200.), px(820.))))),
            ..Default::default()
        }, |_, cx| cx.new(|_| Host(panel.clone()))).unwrap();
        let handle = AnyWindowHandle::from(win);
        let draw = |cx: &mut App| {
            handle.update(cx, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            }).unwrap();
        };
        draw(cx);
        let doc = panel.read(cx).text.rich.as_ref().expect("rich document");
        assert_eq!(doc.blocks.len(), 5);
        assert!(matches!(doc.blocks[0].kind, BlockKind::Heading(1)));
        assert_eq!(doc.blocks[0].editor.read(cx).value().as_ref(), "标题");
        assert!(matches!(doc.blocks[3].kind, BlockKind::Bullet { indent: 0 }));
        assert_eq!(doc.blocks[3].editor.read(cx).value().as_ref(), "项目");
        assert!(matches!(&doc.blocks[4].kind, BlockKind::Code { lang } if lang == "rust"));
        let code = doc.blocks[4].editor.clone();
        assert_eq!(code.read(cx).value().as_ref(), "// 序幕\nfn main() {}");
        let editor = doc.blocks[2].editor.clone();
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.text_goto(content.find("fn main").unwrap(), window, cx);
                assert_eq!(code.read(cx).selected_range().start, "// 序幕\n".len());
                p.pick_script_line(false, cx);
                assert_eq!(p.form["scriptPick"]["line"], 7);
                assert_eq!(p.form["scriptPick"]["text"], "fn main() {}");
                p.pick_script_line(true, cx);
            });
            editor.update(cx, |state, cx| state.set_selected_range(0..6, cx));
            let focus = editor.focus_handle(cx);
            window.focus(&focus, cx);
            panel.update(cx, |p, cx| {
                p.text_apply_format(FormatAction::Underline, window, cx);
            });
        }).unwrap();
        let synced = panel.read(cx).text_current_value(cx).unwrap();
        assert!(panel.read(cx).text.dirty);
        assert_eq!(panel.read(cx).text.editor.as_ref().unwrap().read(cx).value().as_ref(), content);
        assert!(synced.ends_with("\n+ 项目\n~~~rust\n// 序幕\nfn main() {}\n~~~"));
        panel.update(cx, |p, cx| {
            p.text_select("doc", cx);
            assert!(p.text.editor_pending.is_none());
            assert!(p.text.rich.is_some());
            p.text.editor_pending = Some(("doc".into(), "新草稿".into()));
            p.text_store_current(cx);
            assert_eq!(p.text.drafts["doc"], "新草稿");
            p.text.editor_pending = None;
            p.text_store_current(cx);
            assert_eq!(p.text.drafts["doc"], synced);
        });
        assert!(synced.contains("<u>**加粗**</u>"), "{synced}");
        assert!(synced.contains("<span style=\"color: #ff8a16\">颜色</span>"), "{synced}");
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| p.text_set_mode(Mode::Code, window, cx));
        }).unwrap();
        assert!(panel.read(cx).text.rich.is_none());
        let editor = panel.read(cx).text.editor.clone().unwrap();
        assert_eq!(editor.read(cx).value().as_ref(), synced);
        handle.update(cx, |_, window, cx| {
            editor.update(cx, |s, cx| assert!(s.set_folded(0, true, cx)));
            panel.update(cx, |p, cx| {
                p.text_store_current(cx);
                p.text.editor_pending = Some(("doc".into(), synced.clone()));
            });
            window.refresh();
            window.draw(cx).clear(cx);
            assert_eq!(editor.read(cx).display_map().folded_ranges().len(), 1);
            panel.update(cx, |p, cx| p.text_open_find(window, cx));
            assert!(editor.read(cx).search_session().is_active());
            let query = panel.read(cx).fields["text.find.query"].clone();
            query.update(cx, |s, cx| s.replace_all("颜色", window, cx));
        }).unwrap();
        draw(cx);
        assert!(editor.read(cx).display_map().folded_ranges().is_empty());
        assert_eq!(editor.read(cx).selected_text().to_string(), "颜色");
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| {
                p.text_close_find(cx);
                p.text_apply_format(FormatAction::Bold, window, cx);
                assert_eq!(editor.read(cx).value().as_ref(), synced.replace("颜色", "**颜色**"));
                p.text_apply_format(FormatAction::Bold, window, cx);
                assert_eq!(editor.read(cx).value().as_ref(), synced);
            });
        }).unwrap();
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| p.text_set_mode(Mode::Render, window, cx));
            window.refresh();
            window.draw(cx).clear(cx);
        }).unwrap();
        assert_eq!(panel.read(cx).text.rich.as_ref().unwrap().blocks.len(), 5);
        let block2_id = panel.read(cx).text.rich.as_ref().unwrap().blocks[2].id;
        handle.update(cx, |_, window, cx| {
            panel.update(cx, |p, cx| {
                let editor = p.text.rich.as_ref().unwrap().blocks[2].editor.clone();
                editor.update(cx, |state, cx| state.set_selected_range(6..6, cx));
                let enter = KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                    is_held: false, prefer_character_input: false,
                };
                assert!(p.text_rich_key(block2_id, &enter, window, cx));
                let split = p.text.rich.as_ref().unwrap();
                assert_eq!(split.blocks.len(), 6);
                assert_eq!(split.source_len, split.source().len());
                assert_eq!(p.text.rich.as_ref().unwrap().blocks[2].editor.read(cx).value().as_ref(), "加粗");
                let next = p.text.rich.as_ref().unwrap().blocks[3].id;
                let backspace = KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("backspace").unwrap(),
                    is_held: false, prefer_character_input: false,
                };
                assert!(p.text_rich_key(next, &backspace, window, cx));
                let merged = p.text.rich.as_ref().unwrap();
                assert_eq!(merged.blocks.len(), 5);
                assert!(merged.matches_source(&merged.source()));
            });
        }).unwrap();
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}
