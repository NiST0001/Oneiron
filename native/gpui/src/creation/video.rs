//! Native video desk. The monitor and timeline use the same sequence frame.
use oneiron_native_dev::scroll::SmoothViewport;
use super::*;
use std::collections::BTreeSet;
use std::time::Instant;

mod catalog;
mod edit;
mod inspector;
mod layout;
mod monitor;
mod playback;
mod review;
mod position;
mod timeline;
mod captions;
mod exchange;
mod bus;
mod recording;
mod compositions;
mod compare;
mod reference;
mod export;
mod models;
mod analysis;
#[cfg(test)] mod tests;
use edit::*;
use studio::{find, id, kind, uid};
pub(super) use models::{model_details, model_title};
pub(super) use playback::Playback as ResultPlayer;
pub(in crate::creation) use playback::VideoPicture;

#[derive(Clone, Default)]
pub(super) struct ThumbEntry {
    pub file: Option<String>,
    pub order: Vec<usize>,
    pub count: usize,
    pub failed: bool,
}

#[derive(Default)]
pub(super) struct VideoState {
    project: String,
    sequence: String,
    track: String,
    asset: String,
    cursor: i64,
    playing: Option<(Instant, i64)>,
    playback: playback::Playback,
    program_rail: Option<(i64, crate::controls::slider::Rail)>,
    scrub: Option<gpui::Bounds<gpui::Pixels>>,
    switcher: String,
    preview_revision: Option<u64>,
    desk: layout::Desk,
    positions: BTreeMap<String, position::Project>,
    zoom: f64,
    scale: bool,
    snap: bool,
    format: bool,
    drag: Option<timeline::Drag>,
    pub(super) pending_drop: Option<Value>,
    menu: Option<timeline::Menu>,
    review: Option<review::Review>,
    inspector_bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    catalog: Option<catalog::Catalog>,
    timeline: ScrollHandle,
    zoom_wheel: oneiron_native_dev::scroll::WheelAxis,
    zoom_anchor: gpui::Pixels,
    pan_wheel: oneiron_native_dev::scroll::WheelAxis,
    track_wheel: oneiron_native_dev::scroll::WheelAxis,
    lanes: Option<timeline::LaneViewport>,
    originals: BTreeMap<String, String>,
    pub(super) thumbs: BTreeMap<String, ThumbEntry>,
    pub(super) thumb_pending: BTreeSet<String>,
    save: inspector::Autosave,
}

impl VideoState {
    pub(super) fn stop(&mut self) {
        self.menu = None;
        self.catalog = None;
        self.review = None;
        self.stop_motion();
    }

    fn stop_motion(&mut self) {
        self.playing = None;
        self.playback.stop();
        self.scrub = None;
        self.zoom_wheel.cancel();
        self.pan_wheel.cancel();
        self.track_wheel.cancel();
        self.desk.cancel();
        self.drag = None;
        self.preview_revision = None;
    }

    fn seek(&mut self, frame: i64) {
        self.menu = None;
        self.catalog = None;
        self.review = None;
        self.playing = None;
        self.scrub = None;
        self.zoom_wheel.cancel();
        self.pan_wheel.cancel();
        self.track_wheel.cancel();
        self.desk.cancel();
        self.drag = None;
        self.preview_revision = None;
        self.cursor = frame.max(0);
        self.playback.seek_still(self.cursor);
    }

    pub(super) fn thumb_cancel(&mut self, owner: &Value) {
        if let Some(key) = owner["key"].as_str() { self.thumb_pending.remove(key); }
    }

    pub(super) fn thumb_reply(&mut self, owner: &Value, payload: &Value) {
        let Some(key) = owner["key"].as_str() else { return; };
        self.thumb_pending.remove(key);
        let thumbs = &payload["thumbs"];
        if let Some(file) = thumbs["file"].as_str() {
            let order = rows(&thumbs["order"]).iter().filter_map(Value::as_u64).map(|i| i as usize).collect();
            let count = thumbs["count"].as_u64().unwrap_or(0) as usize;
            self.thumbs.insert(key.to_owned(), ThumbEntry {
                file: Some(file.to_owned()), order, count, failed: false,
            });
        } else {
            self.thumbs.insert(key.to_owned(), ThumbEntry { failed: true, ..Default::default() });
        }
    }

    pub(super) fn reset_library(&mut self) {
        self.asset.clear();
        self.desk.library.set_offset(Default::default());
    }

    pub(super) fn asset_folder(&self) -> String { format!("video:{}", self.sequence) }

    fn switch(&mut self, sequence: &str) -> String {
        self.stop();
        self.playback.reset_preview();
        self.format = false;
        self.switcher.clear();
        self.thumbs.clear();
        self.thumb_pending.clear();
        self.lanes = None;
        std::mem::replace(&mut self.sequence, sequence.to_owned())
    }
}

pub(super) fn generation<'a>(seq: &'a Value, key: &str) -> Option<(&'a Value, &'a Value)> {
    let lane = owner(seq, key)?;
    Some((lane, find(&lane["generations"], key)?))
}

fn pane(p: NativePalette, cx: &App) -> Div {
    style::settings_surface(p, cx).gap(px(6.)).p(px(9.))
}

pub(super) fn pane_scroll(id: impl Into<ElementId>, window: &mut Window, cx: &mut gpui::App, handle: Option<&ScrollHandle>) -> gpui::Stateful<Div> {
    div().id(id).flex().flex_col().flex_1().min_h_0().smooth_y(window, cx, handle)
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

impl CreationPanel {
    fn live_field(&mut self, key: &str, title: &str, initial: &str, window: &mut Window, cx: &mut Context<Self>) -> Div {
        use gpui_base::input::InputEvent;
        let fresh = !self.fields.contains_key(key);
        let field = self.field(key, title, initial, window, cx);
        if fresh {
            cx.subscribe(&self.fields[key], |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) { cx.notify(); }
            }).detach();
        }
        field
    }

    fn sequence(&self) -> Option<&Value> {
        find(&self.data["project"]["sequences"], &self.video.sequence)
    }

    fn video_save(&mut self, seq: Value, cx: &mut Context<Self>) {
        self.video.menu = None;
        self.video.catalog = None;
        self.video.stop_motion();
        self.send("sequences.save", json!({"sequence":seq}), cx);
    }

    fn video_edit(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Value) -> Result<(), String>) {
        let Some(mut seq) = self.sequence().cloned() else { return };
        match edit(&mut seq) {
            Ok(()) => self.video_save(seq, cx),
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn track_edit(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Value) -> Result<(), String>) {
        let key = self.video.track.clone();
        self.video_edit(cx, |seq| {
            let t = subject_mut(seq, &key).ok_or(crate::i18n::tr("请选择轨道"))?;
            edit(t)
        });
    }

    fn add_track(&mut self, k: &str, cx: &mut Context<Self>) {
        let Some(mut seq) = self.sequence().cloned() else { return };
        let lane = new_track(k, self.video.cursor, 0);
        self.video.track = id(&lane).to_owned();
        self.clear_clip_selection();
        list(&mut seq, "tracks").push(lane);
        self.video.desk.timeline = None;
        self.video_save(seq, cx);
    }

    fn add_generation(&mut self, k: &str, cx: &mut Context<Self>) {
        let Some(mut seq) = self.sequence().cloned() else { return };
        let mode = inspector::AUDIO_MODES.iter().find(|(key, _)| *key == k);
        let mut block = new_track(if mode.is_some() { "aiAudio" } else { "aiVideo" },
            self.video.cursor, seconds_to_frames(&seq, 15.));
        if let Some((mode, name)) = mode {
            block["mode"] = json!(mode);
            block["name"] = json!(format!("AI {name}"));
        }
        self.video.track = insert_generation(&mut seq, &self.video.track, block);
        if let Some(g) = subject(&seq, &self.video.track) { self.video.cursor = start(g); }
        self.clear_clip_selection();
        self.video.desk.timeline = None;
        self.video_save(seq, cx);
    }

    fn place_asset(&mut self, cx: &mut Context<Self>) {
        let Some(mut seq) = self.sequence().cloned() else { return };
        let Some(asset) = find(&self.data["project"]["assets"], &self.video.asset) else { return };
        (self.video.track, self.video.cursor) = insert_asset(&mut seq, &self.video.track, asset, self.video.cursor);
        self.clear_clip_selection();
        self.video_save(seq, cx);
    }

    fn add_marker(&mut self, group: &'static str, cut: bool, cx: &mut Context<Self>) {
        let position = self.video.cursor;
        let asset = self.video.asset.clone();
        self.track_edit(cx, |track| {
            let at = position - start(track);
            if cut { put_marker(track, "shots", at, "")?; }
            put_marker(track, group, at, &asset)
        });
    }

    fn video_library(&self, seq: &Value, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let assets = &self.data["project"]["assets"];
        let current = self.asset_folder().unwrap_or_else(|| self.video.asset_folder());
        let tree = &self.data["assetTree"];
        let group = find(tree, &current).is_some_and(|item| item["group"] == true);
        let mut actions = if group { style::actions() } else { self.asset_import(window, cx).gap_1() };
        if let Some(asset) = find(assets, &self.video.asset) {
            actions = actions.child(self.action("video-place", crate::i18n::tr("插入片段"), window, cx, Self::place_asset));
            let target = owner(seq, &self.video.track).filter(|t| t["locked"] != true)
                .and_then(|t| generation_at(t, self.video.cursor));
            if target.is_some_and(|t| matches!((kind(t), kind(asset)), ("aiAudio", "audio") | ("aiVideo", "video"))
                && t["selectedId"] != asset["id"]) {
                let source = asset["id"].clone();
                actions = actions.child(self.action("video-import-version", crate::i18n::tr("用作当前片段版本"), window, cx,
                    move |this, cx| this.timeline_command("version.select", json!({"assetId":source}), cx)));
            }
            if kind(asset) == "image" && target.is_some_and(|t| kind(t) == "aiVideo") {
                actions = actions.child(self.action("video-frame", crate::i18n::tr("放入本镜头"), window, cx,
                    |this, cx| this.add_marker("frames", false, cx)))
                    .child(self.action("video-cut-frame", crate::i18n::tr("切镜并放图"), window, cx,
                        |this, cx| this.add_marker("frames", true, cx)));
            }
        }
        let owner = cx.weak_entity();
        let items: Vec<_> = self.page_assets().map(|(i, _)| i).collect();
        let folders: Vec<_> = rows(tree).iter().enumerate().filter_map(|(i, f)| (f["parent"] == current).then_some(i)).collect();
        let counts = assets::folder_counts(rows(assets).iter());
        let mut children = std::collections::BTreeMap::new();
        for f in rows(tree) { *children.entry(label(&f["parent"]).to_owned()).or_default() += 1; }
        let focus = window.use_keyed_state("video-library-focus", cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let count = folders.len() + items.len();
        let list = self.form["videoAssetList"] == true;
        let (surface, zoom) = if list { (assets::Surface::List, &self.asset_grid.list) }
            else { (assets::Surface::Video, &self.asset_grid.video) };
        let side = zoom.sample(surface, &self.video.desk.library, count, p, window, cx);
        let scroll = self.video.desk.library.clone();
        let page_focus = focus.clone();
        let build = move |visible: std::ops::Range<usize>, grid: crate::controls::RowGrid, window: &mut Window, cx: &mut App| {
            owner.update(cx, |view, cx| {
                surface.measure(view, grid, count, &scroll);
                let nav = keyboard::Grid::new("video-keys", count, grid, &scroll, &mut view.keys);
                visible.map(|i| nav.cell(i, window, cx, |handle, moved, window, cx| {
                    let assets = rows(&view.data["project"]["assets"]);
                    let size = grid.bounds(i).size;
                    if let Some(&index) = folders.get(i) {
                        view.folder_card(&view.data["assetTree"][index], list, size.height.as_f32(),
                            &counts, &children, &page_focus, Some(handle), window, cx)
                    } else {
                        let asset = &assets[items[i - folders.len()]];
                        if moved.is_some() { view.video.asset = id(asset).to_owned(); }
                        view.video_asset_card(asset, list, size, handle, window, cx)
                    }
                })).collect()
            }).unwrap_or_default()
        };
        let band = if list { crate::controls::RowBand::new(count, side.height(), surface.gap(), build) }
            else { crate::controls::RowBand::squares(count, side, surface.gap(), build) };
        let content = surface.content(band, &self.video.desk.library, cx);
        let library = pane_scroll("video-library", window, cx, Some(&self.video.desk.library))
            .child(self.folder_motion("video-navigation", &current, list.to_string(), content, window, cx));
        let switch = self.action("video-library-layout", if list { crate::i18n::tr("网格") } else { crate::i18n::tr("列表") },
            window, cx, move |this, _| {
                this.form["videoAssetList"] = json!(!list);
                this.video.desk.library.set_offset(Default::default());
            });
        let pane = pane(p, cx).track_focus(&focus);
        let pane = if group { pane } else { self.module_asset_menu(pane, None, cx) };
        pane.child(style::actions().justify_between().child(studio::heading(crate::i18n::tr("素材")))
            .child(studio::caption(&crate::tr_format!("{count} 项", "{count} items"), p)).child(switch))
            .children(self.video_library_path(&current, window, cx))
            .when(!group, |panel| panel.child(actions.flex_none()))
            .when(count == 0 && !group, |panel| panel.child(studio::caption(crate::i18n::tr("可直接导入，或从素材库链接到本视频。"), p)))
            .child(library)
    }

    fn video_asset_card(&self, asset: &Value, list: bool, size: gpui::Size<gpui::Pixels>, handle: &gpui::FocusHandle,
        window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.palette;
        let key = id(asset).to_owned();
        let selected = key == self.video.asset;
        let name = label(&asset["name"]).to_owned();
        let preview = label(&asset["thumbnail"]);
        let enabled = self.ready();
        let button_id = ElementId::from(format!("video-asset-{key}"));
        let mut detail = track_name(kind(asset)).to_owned();
        if let Some(s) = asset["duration"].as_f64() { detail.push_str(&format!(" · {s:.2} s")); }
        if frame(&asset["audioStreams"]) > 0 { detail.push_str(crate::i18n::tr(" · 有声")); }
        let hint = gpui::SharedString::from(format!("{name} · {detail}"));
        let show_detail = list || size.width >= px(150.);
        let height = (size.height.as_f32() - if list { 16. } else if show_detail { 62. } else { 40. }).max(1.);
        let width = if list { (height * 1.4).min(size.width.as_f32() * 0.45) } else { (size.width.as_f32() - 16.).max(1.) };
        let mut media = div().flex_none().w(px(width)).h(px(height)).flex().items_center().justify_center().overflow_hidden();
        if !preview.is_empty() {
            media = media.child(self.thumb(preview, width, height));
        } else if !rows(&asset["waveform"]).is_empty() {
            media = media.child(assets::waveform(rows(&asset["waveform"]), p.colors().text, height.min(64.)));
        } else {
            media = media.child(track_name(kind(asset)).to_owned());
        }
        let card = style::selection_card(Button::new(button_id.clone()).track_focus(handle).disabled(!enabled)
            .when(enabled, |b| b.cursor_pointer()).accessibility_label(hint.clone())
            .tooltip(move |_, cx| cx.new(|_| crate::controls::StatusHint(hint.clone(), p == NativePalette::Contrast)).into())
            .focus_visible(|s| s.underline()), selected, p)
            .overflow_hidden().p(px(8.)).items_center().when(list, |b| b.flex_row().gap_2())
            .child(media)
            .child(div().min_w_0().flex().flex_col().text_left().when(list, |d| d.flex_1()).when(!list, |d| d.w_full())
                .child(div().truncate().text_size(type_px(15.)).line_height(px(20.)).text_color(motion::asset_ink(&button_id, selected, p, window, cx)).child(name))
                .when(show_detail, |d| d.child(div().truncate().text_size(type_px(14.)).line_height(px(20.)).text_color(rgb(p.colors().muted)).child(detail))));
        let card = self.module_asset_menu(card, Some(asset), cx);
        let card = self.asset_source(card, asset, cx);
        let card = self.video_asset_source(card, asset, cx);
        self.asset_feedback(card, button_id, selected, window, cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.ready() { this.video.asset = key.clone(); cx.notify(); }
            })).with_images().into_any_element()
    }

    fn video_header(&mut self, seq: Option<&Value>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut header = div().w_full().min_w_0().flex().flex_col().gap_3();
        if let Some(seq) = seq {
            let film = style::actions().min_w_0().gap_1()
                .child(self.catalog_selector(label(&seq["name"]), window, cx))
                .child(self.action("video-new-sequence", if self.video.format { crate::i18n::tr("取消新建") } else { crate::i18n::tr("＋ 视频") },
                    window, cx, |this, _| {
                        this.video.format = !this.video.format;
                        if this.video.format { this.video.stop(); }
                    }).accessibility_label(if self.video.format { crate::i18n::tr("取消新建") } else { crate::i18n::tr("新建视频") }));
            header = header.child(style::actions().justify_between().child(film)
                .when(!self.video.format, |d| d.child(self.tool_tabs(seq, window, cx)).child(self.desk_controls(window, cx))));
        }
        if self.video.format || seq.is_none() {
            let mut form = style::settings_surface(p, cx).max_w(px(704.)).self_center().gap_4()
                .when(seq.is_none(), |d| d.mt(px(32.)))
                .child(style::actions().gap_4().child(studio::media_mark(true, p))
                    .child(studio::heading(crate::i18n::tr("新建视频")).text_size(type_px(23.))))
                .child(self.field("movie-name", crate::i18n::tr("视频名称"), crate::i18n::tr("新视频"), window, cx));
            for group in [[("width", crate::i18n::tr("宽度 · px"), "1920"), ("height", crate::i18n::tr("高度 · px"), "1080")],
                [("fps", crate::i18n::tr("帧率分子"), "30"), ("fpsDen", crate::i18n::tr("帧率分母"), "1")]] {
                let mut pair = style::actions().gap_3();
                for (key, title, initial) in group {
                    pair = pair.child(self.field(&format!("movie-{key}"), title, initial, window, cx)
                        .w(px(130.)).flex_grow(1.));
                }
                form = form.child(pair);
            }
            let footer = style::actions().items_end().justify_between()
                .child(self.field("movie-sampleRate", crate::i18n::tr("音频采样率 · Hz"), "48000", window, cx).w(px(180.)))
                .child(studio::primary(self.action("video-create", crate::i18n::tr("创建视频"), window, cx, |this, cx| {
                    let mut movie = json!({"id":uid(), "name":this.value("movie-name", cx), "updatedAt":chrono::Utc::now().timestamp_millis()});
                    for key in ["width", "height", "fps", "fpsDen", "sampleRate"] {
                        let Some(n) = this.value(&format!("movie-{key}"), cx).trim().parse::<u32>().ok().filter(|n| *n > 0) else {
                            this.error = Some(crate::i18n::tr("请填写正整数尺寸、帧率和采样率").into());
                            return;
                        };
                        movie[key] = json!(n);
                    }
                    this.selected = id(&movie).to_owned();
                    this.video_save(movie, cx);
                }), p));
            header = header.child(form.child(footer));
        }
        header
    }

    // Keep the released frame visible without changing the editable project snapshot.
    fn pending_drop(&self) -> Option<&Value> {
        let args = self.wire.pending_args("timeline.edit")?;
        let project = &self.data["project"];
        self.video.pending_drop.as_ref().filter(|seq| args["projectId"] == project["id"]
            && args["revision"] == project["revision"] && args["sequenceId"] == self.video.sequence
            && seq["id"] == args["sequenceId"])
    }

    pub(super) fn video_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.sync_video_position();
        if !self.ready() { self.video.menu = None; self.video.catalog = None; }
        // The window owner already revokes input on blur, hide or navigation.
        // Do not cancel an accepted transport click on the redraw that launches it.
        if !self.enabled || !self.wire.scope().active {
            self.video.stop_motion();
        } else if !self.transport_ready() {
            // A pending still request keeps its preview revision.
            self.video.playing = None;
            // Play can flush the final keystroke. Start with the acknowledged recipe.
            if !(self.saving_properties() && self.video.playback.needs_source() && self.video.playback.playing()) {
                self.video.playback.stop();
            }
            self.video.scrub = None;
            self.video.desk.cancel();
            self.video.drag = None;
        }
        let sequence = self.pending_drop().or_else(|| self.sequence()).cloned();
        let mut root = div().relative().w_full().min_w_0().flex().flex_col().flex_grow(1.).flex_shrink_0().text_size(type_px(16.))
            .child(self.video_header(sequence.as_ref(), window, cx).mb_2());
        let Some(seq) = sequence.filter(|_| !self.video.format) else { self.video.stop_motion(); return root };

        let previous = self.video.cursor;
        self.advance_storyboard(&seq, window, cx);
        // Advance the monitor first; all controls read its playhead in this frame.
        // During an edit the previous revision can still be missing the selected cut.
        if self.video.drag.is_none() && !self.wire.busy()
            && let Some(lane) = owner(&seq, &self.video.track).or_else(|| rows(&seq["tracks"]).first()) {
            let target = self.picked_block(lane).map(|c| if ai(c) { c } else { lane })
                .or_else(|| generation_at(lane, self.video.cursor)).unwrap_or(lane);
            if self.video.track != id(target) { self.video.track = id(target).to_owned(); }
        }
        let preview = self.video.drag.as_ref().and_then(|drag| drag.preview(&seq, &self.video));
        let displayed = preview.as_ref().unwrap_or(&seq);
        let monitor = self.video_monitor(displayed, window, cx);
        if previous != self.video.cursor { self.video.reveal_cursor(fps(displayed)); }
        let inspector = self.video.desk.inspector_visible().then(|| {
            let slot = self.video.inspector_bounds.clone();
            let measure = gpui::canvas(move |bounds, window, _| {
                slot.set(Some(bounds.intersect(&window.content_mask().bounds)));
            }, |_, _, _, _| ()).absolute().inset_0().size_full();
            self.video_inspector(&seq, window, cx).relative().child(measure)
        });
        let tool = self.tool_panel(displayed, window, cx);
        let (desk, below, heights) = self.video_desk(displayed, monitor, inspector, tool, window, cx);
        root = root.child(desk).child(self.timeline_divider(window, cx))
            .child(self.video_timeline(preview.unwrap_or(seq), heights, window, cx))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.dismiss_review_key(window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && (this.video.desk.cancel() || this.video.scrub.take().is_some()) {
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        root.children(below.map(|panel| panel.mt_2())).child(self.video_gestures(cx)).children(self.review_panel(window, cx))
    }
}
