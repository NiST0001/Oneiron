//! Fullscreen local original. The library and timeline keep their own selection and playback.
use super::*;
use crate::controls::media_viewport::MediaViewport;
use gpui::{Bounds, FocusHandle, KeyDownEvent, ObjectFit, Render, StyledImage, WindowBounds,
    WindowOptions, img, retain_all, rgba};

struct Browse {
    owner: gpui::WeakEntity<CreationPanel>,
    project: Value,
    revision: Value,
    order: Rc<Vec<usize>>,
    index: usize,
}

struct Viewer {
    browse: Option<Browse>,
    viewport: MediaViewport,
    asset: Value,
    path: PathBuf,
    focus: FocusHandle,
    player: video::ResultPlayer,
    error: Option<String>,
}

impl CreationPanel {
    pub(in crate::creation) fn view_original(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opening) = self.open_original(id, window, cx) { opening.detach(); }
    }

    fn open_original(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Task<()>> {
        self.open_view(id, None, window, cx)
    }

    pub(super) fn quick_view(&mut self, id: &str, order: Rc<Vec<usize>>, window: &mut Window, cx: &mut Context<Self>) {
        let project = &self.data["project"];
        let Some(index) = order.iter().position(|&i| project["assets"][i]["id"] == id) else { return };
        let browse = Browse { owner: cx.weak_entity(), project: project["id"].clone(), revision: project["revision"].clone(), order, index };
        if let Some(task) = self.open_view(id, Some(browse), window, cx) { task.detach(); }
    }

    fn open_view(&mut self, id: &str, browse: Option<Browse>, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Task<()>> {
        let (asset, path) = if let Some((base, variant)) = id.strip_prefix('@').and_then(|s| s.split_once('/')) {
            let entity = studio::find(&self.data["project"]["entities"], base)?;
            let look = studio::find(&entity["variants"], variant).unwrap_or(entity);
            let description = look.get("description").unwrap_or(&entity["description"]);
            (json!({"kind":"entity","name":look["name"],"description":description}), PathBuf::new())
        } else {
            let asset = studio::find(&self.data["project"]["assets"], id)?;
            if asset["kind"] == "text" {
                self.open_text_asset(id, cx);
                return None;
            }
            let Some(path) = self.original_path(asset) else { self.error = Some(crate::i18n::tr("素材缺失").into()); cx.notify(); return None };
            (asset.clone(), path)
        };
        self.audition.stop();
        let display_id = window.display(cx).map(|d| d.id());
        let bounds = Bounds::centered(display_id, window.viewport_size(), cx);
        let options = WindowOptions { display_id, window_bounds: Some(WindowBounds::Fullscreen(bounds)),
            app_id: Some("dev.oneiron.native".into()), ..Default::default() };
        let parent = window.window_handle();
        let opening = cx.open_window(options, move |w, cx| {
            w.set_window_title(&format!("{} — Oneiron", file_name(&asset)));
            let view = cx.new(|cx| {
                let focus = cx.focus_handle();
                w.focus(&focus, cx);
                cx.on_release(move |_: &mut Viewer, cx| {
                    let _ = parent.update(cx, |_, w, _| w.activate_window());
                }).detach();
                let mut player = video::ResultPlayer::default();
                if matches!(label(&asset["kind"]), "video" | "audio") { player.toggle_result(); }
                Viewer { browse, asset, path, focus, player, error: None, viewport: Default::default() }
            });
            cx.new(|cx| gpui_base::Root::new(view, w, cx))
        });
        Some(cx.spawn(async move |panel, cx| {
            if let Err(error) = opening.await {
                let _ = parent.update(cx, |_, _, cx| {
                    let _ = panel.update(cx, |this, cx| {
                        this.error = Some(crate::tr_format!("打开全屏预览失败：{error}", "Fullscreen preview failed: {error}"));
                        cx.notify();
                    });
                });
            }
        }))
    }
}

impl Viewer {
    fn navigate(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.browse else { return };
        let Some(panel) = b.owner.upgrade() else { return };
        let view = panel.read(cx);
        let project = &view.data["project"];
        if project["id"] != b.project || project["revision"] != b.revision { return; }
        let mut pos = b.index;
        while let Some(next) = pos.checked_add_signed(step).filter(|&i| i < b.order.len()) {
            pos = next;
            let asset = &project["assets"][b.order[pos]];
            if !matches!(label(&asset["kind"]), "image" | "video" | "audio") { continue; }
            let Some(path) = view.original_path(asset) else { continue };
            self.asset = asset.clone();
            self.path = path;
            b.index = pos;
            self.error = None;
            self.viewport = Default::default();
            self.player = Default::default();
            if self.asset["kind"] != "image" { self.player.toggle_result(); }
            window.set_window_title(&format!("{} — Oneiron", file_name(&self.asset)));
            cx.notify();
            break;
        }
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.player.toggle_result();
        cx.notify();
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn fullscreen_opens_the_original_and_escape_closes_only_the_viewer() {
    use gpui::{AnyWindowHandle, Keystroke, PlatformInput};
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let panel = cx.new(|_| CreationPanel::new(Default::default()));
        let parent = AnyWindowHandle::from(cx.open_window_sync(Default::default(), |_, cx| cx.new(|_| gpui::Empty)).unwrap());
        let seen = Rc::new(Cell::new(false));
        let opened = seen.clone();
        cx.observe_new::<Viewer>(move |view, _, _| {
            assert_eq!(view.path, PathBuf::from("/海风/assets/图像/原图.png"));
            opened.set(true);
        }).detach();
        cx.to_async().spawn(async move |cx| {
            cx.update(|cx| parent.update(cx, |_, w, cx| panel.update(cx, |p, cx| {
                p.data = json!({"entry":{"file":"/海风/project.oneironproj"},
                    "project":{"assets":[{"id":"a","kind":"image","path":"assets/图像/原图.png","thumbnail":"Cache/small.png"}]}});
                p.open_original("a", w, cx).unwrap()
            })).unwrap()).await;
            assert!(seen.get());
            cx.update(|cx| {
                let viewer = cx.windows().into_iter().find(|w| *w != parent).unwrap();
                viewer.update(cx, |_, w, cx| {
                    w.refresh(); w.draw(cx).clear(cx);
                    w.dispatch_event(PlatformInput::KeyDown(KeyDownEvent {
                        keystroke: Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false,
                    }), cx);
                }).unwrap();
            });
            cx.update(|cx| {
                assert_eq!(cx.windows(), vec![parent]);
                cx.quit();
            });
        }).detach();
    });
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = self.asset["kind"] == "entity";
        let image = entity || self.asset["kind"] == "image";
        let visual = !entity && (image || self.asset["kind"] == "video");
        let mut screen = div().image_cache(retain_all(format!("fullscreen-original-{}", studio::id(&self.asset)))).id("original-viewer").size_full().relative().flex().items_center().justify_center()
            .bg(rgb(0)).text_color(rgb(0xffffff)).text_size(type_px(17.)).track_focus(&self.focus)
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
                let key = event.keystroke.key.as_str();
                if this.browse.is_some() && event.keystroke.modifiers == Default::default()
                    && matches!(key, "left" | "right" | "up" | "down" | "space") {
                    match key {
                        "left" | "up" => this.navigate(-1, w, cx),
                        "right" | "down" => this.navigate(1, w, cx),
                        _ => { if !event.is_held { w.remove_window(); } }
                    }
                    cx.stop_propagation();
                    return;
                }
                if visual && this.viewport.key(event, w) {
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if event.is_held { return; }
                match event.keystroke.key.as_str() {
                    "escape" | "f11" => w.remove_window(),
                    "space" if !image => this.toggle(cx),
                    _ => return,
                }
                cx.stop_propagation();
            })).on_click(|event, w, _| {
                if primary_activation(event) && event.click_count() == 2 { w.remove_window(); }
            });
        if entity {
            screen = screen.child(div().max_w(px(680.)).flex().flex_col().gap_4()
                .child(studio::heading(label(&self.asset["name"])))
                .child(label(&self.asset["description"]).to_owned()));
        } else if image {
            screen = screen.child(self.viewport.layer(img(self.path.clone()).size_full().object_fit(ObjectFit::Contain)
                    .with_fallback(|| div().child(crate::i18n::tr("原图读取失败")).into_any_element()),
                |view| &mut view.viewport, window, cx));
        } else if let Some(frame) = self.player.result_frame(&self.asset, &self.path, &mut self.error, window, cx) {
            screen = screen.child(self.viewport.layer(frame.element(), |view| &mut view.viewport, window, cx));
        } else if self.asset["kind"] == "audio" {
            screen = screen.child(div().w_full().px_12().child(waveform(rows(&self.asset["waveform"]), crate::theme::Role::Light.rgb(),
                f32::from(window.viewport_size().height) * 0.45)));
        }
        let mut bar = div().occlude().absolute().bottom_0().left_0().w_full().flex().items_center().gap_4().p_4().bg(rgba(0x000000aa))
            .child(div().min_w_0().flex_1().truncate().child(file_name(&self.asset).to_owned()))
            .child(media_info(&self.asset));
        if !image {
            bar = bar.child(Button::new("original-play").cursor_pointer().p_2()
                .child(if self.player.playing() { crate::i18n::tr("停止") } else { crate::i18n::tr("播放") })
                .on_click(cx.listener(|this, event, _, cx| {
                    if primary_activation(event) { this.toggle(cx); cx.stop_propagation(); }
                })));
        }
        screen.children(self.error.clone()).child(bar.child(Button::new("original-close").p_2().cursor_pointer()
            .child(crate::i18n::tr("退出全屏  Esc")).on_click(|event, w, _| { if primary_activation(event) { w.remove_window(); } })))
    }
}
