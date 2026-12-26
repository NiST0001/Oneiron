//! Shared media and folder cards for the asset library.
use super::*;

#[cfg(test)]
#[test]
fn library_range_uses_filtered_display_order_and_control_toggles_one() {
    let mut panel = CreationPanel::new(Default::default());
    panel.page = CreationPage::Assets;
    panel.data = json!({"project":{"assets":[{"id":"a"},{"id":"hidden"},{"id":"b"},{"id":"c"},{"id":"d"}]}});
    let order = [4, 2, 0, 3];
    let pick = |panel: &mut CreationPanel, id, mods| panel.pick_library_item(id, mods, order.into_iter());
    pick(&mut panel, "a", Default::default());
    pick(&mut panel, "d", gpui::Modifiers { shift: true, ..Default::default() });
    assert_eq!(panel.selected_assets(), ["a", "b", "d"]);
    pick(&mut panel, "b", gpui::Modifiers::control());
    pick(&mut panel, "c", gpui::Modifiers::control());
    assert_eq!(panel.selected_assets(), ["a", "c", "d"]);
    pick(&mut panel, "b", Default::default());
    assert_eq!(panel.selected_assets(), ["b"]);
}

pub(in crate::creation) fn media_info(asset: &Value) -> String {
    let mut info = match label(&asset["kind"]) {
        "image" => crate::i18n::tr("图像"), "audio" => crate::i18n::tr("音频"),
        "text" => text::format_label(label(&asset["textFormat"])),
        _ => crate::i18n::tr("视频"),
    }.to_owned();
    if let (Some(w), Some(h)) = (asset["width"].as_u64(), asset["height"].as_u64()) {
        info.push_str(&format!(" · {w}×{h}"));
    }
    if let Some(d) = asset["duration"].as_f64() { info.push_str(&crate::tr_format!(" · {d:.2} 秒", " · {d:.2} s")); }
    if let Some(fps) = asset["fps"].as_f64() { info.push_str(&format!(" · {fps:.2} fps")); }
    info
}

// Keep columns anchored to the whole glass face, sampling only its visible slice.
pub(in crate::creation) fn waveform_canvas(color: u32, height: f32, max_columns: Option<usize>,
    sample: impl Fn(usize, usize) -> Option<f64> + 'static) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| {
        let columns = (bounds.size.width.as_f32() / 3.) as usize;
        let count = columns.min(max_columns.unwrap_or(columns)).max(1);
        let bounds = style::projected_icon(bounds);
        let shown = bounds.intersect(&window.content_mask().bounds);
        if shown.is_empty() { return; }
        let left = bounds.left().as_f32() as f64;
        let pitch = bounds.size.width.as_f32() as f64 / count as f64;
        let first = ((shown.left().as_f32() as f64 - left) / pitch).floor() as usize;
        let end = ((shown.right().as_f32() as f64 - left) / pitch).ceil() as usize;
        for i in first..end.min(count) {
            let Some(peak) = sample(i, count) else { continue };
            let height = (bounds.size.height * peak as f32).max(px(1.));
            let origin = point(px((left + i as f64 * pitch) as f32), bounds.center().y - height * 0.5);
            window.paint_quad(fill(gpui::Bounds::new(origin, size(px(pitch as f32 * 0.68), height)), rgb(color)));
        }
    }).w_full().h(px(height))
}

pub(in crate::creation) fn waveform(samples: &[Value], color: u32, height: f32) -> impl IntoElement + use<> {
    let levels: Vec<_> = samples.iter().map(Value::as_f64).collect();
    waveform_canvas(color, height, Some(levels.len()), move |i, count| {
        levels[i * levels.len() / count..(i + 1) * levels.len() / count].iter().flatten().copied().reduce(f64::max)
    })
}

impl CreationPanel {
    pub(super) fn asset_card(&self, asset: &Value, order: Rc<Vec<usize>>, branch: Option<&BTreeSet<&str>>, slot: gpui::Bounds<gpui::Pixels>, handle: &gpui::FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let side = slot.size.width.as_f32();
        let id = label(&asset["id"]).to_owned();
        let key = ElementId::from(format!("asset-{id}"));
        let selected = !self.entity_target() && self.form["assetIds"][&id] == true;
        let p = self.palette;
        let ink = p.colors().text;
        let forced = p == NativePalette::Contrast;
        let name = file_name(asset);
        let info = media_info(asset);
        let links = rows(&asset["links"]);
        let linked = if self.recursive_results() {
            branch.is_some_and(|scope| !scope.contains(primary_folder(asset).as_str()))
        } else { self.form["assetFolder"].is_string() && links.contains(&self.form["assetFolder"]) };
        let mut location = Vec::new();
        let folder = label(&asset["folder"]);
        if !folder.is_empty() { location.push(folder.to_owned()); }
        for link in links {
            if let Some(f) = studio::find(&self.data["assetFolders"], label(link)) {
                location.push(format!("↗ {}", folder_title(f)));
            }
        }
        location.extend(tags(asset).map(str::to_owned));
        let location = location.join(" · ");
        let original = original_crumbs(&self.data, asset);
        let current = label(&self.form["assetFolder"]);
        let expected = self.data["assetDirectories"][current].as_str().unwrap_or("assets");
        let show_original = linked || label(&asset["path"]).rsplit_once('/').is_some_and(|(dir, _)| dir != expected);
        let hint = gpui::SharedString::from(crate::tr_format!("{name} · {info}\n原件：{original} › {name}\n{location}", "{name} · {info}\nOriginal: {original} › {name}\n{location}"));
        let lines = if show_original { [original, info] } else { [info, location] };
        let peaks = rows(&asset["waveform"]);
        let cover = label(&asset["thumbnail"]);
        let mut preview = div().w_full().min_h_0().flex_1().flex().flex_col().items_center().justify_center().gap_1();
        if asset["kind"] == "text" {
            preview = preview.child(div().flex_none().px_3().py_2().rounded(px(8.))
                .bg(rgb(p.colors().surface)).text_size(type_px(16.))
                .when(p == NativePalette::Contrast, |d| d.border_1().border_color(rgb(p.colors().text)))
                .child(text::short_badge(label(&asset["path"]), label(&asset["textFormat"]))));
        }
        let has_cover = !cover.is_empty() || asset["kind"] == "video";
        let details = if side < 150. { usize::from(show_original) } else if side < 192. { 1 } else { 2 };
        if has_cover {
            let waveform = if peaks.is_empty() { 0. } else { 26. };
            let height = (side - 58. - details as f32 * 20. - waveform).max(0.);
            preview = preview.child(self.hover_thumb(asset, slot, (side - 28.).max(0.), height, window, cx));
        }
        if !peaks.is_empty() {
            preview = preview.child(waveform(peaks, ink, if has_cover { 22. } else { 64. }));
        }
        let focus = handle.clone();
        let button = style::selection_card(Button::new(key.clone()).track_focus(&focus).disabled(!self.ready())
            .when(self.ready(), |b| b.cursor_pointer()).focus_visible(|s| s.underline())
            .accessibility_label(hint.clone()).tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into()), selected, p)
            .overflow_hidden().text_left().child(preview)
            .child(div().w_full().flex().items_center().gap_1()
                .children(tags(asset).take(if side < 150. { 1 } else { 3 }).map(|tag| self.item_tag_dot(tag, false)))
                .child(div().min_w_0().truncate().text_color(motion::asset_ink(&key, selected, p, window, cx)).text_size(type_px(18.)).line_height(px(25.))
                    .when(linked, |d| d.child(crate::i18n::tr("↗ 链接 · "))).child(name.to_owned())))
            .children(lines.into_iter().take(details).map(|text| div().w_full().truncate().text_size(type_px(14.))
                .line_height(px(20.)).text_color(rgb(p.colors().muted)).child(text)));
        let target = id.clone();
        let trigger = focus.clone();
        let keyboard = id.clone();
        let button = self.asset_source(button, asset, cx);
        let folder = if self.recursive_results() { primary_folder(asset) } else { self.asset_folder().unwrap_or_else(|| primary_folder(asset)) };
        let button = self.asset_destination(button, folder, cx);
        let card = self.asset_feedback(button, key, selected, window, cx)
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                this.select_kind(false);
                this.open_asset_menu(Some(&target), &trigger, event.position, false, window, cx);
            }))
            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                if event.is_held { return; }
                if event.keystroke.key == "f10" && event.keystroke.modifiers == gpui::Modifiers::shift() {
                    this.select_kind(false);
                    this.open_asset_menu(Some(&keyboard), &focus, slot.center(), false, window, cx);
                    return;
                }
                if event.keystroke.modifiers != Default::default() { return; }
                if event.keystroke.key == "f11" {
                    this.view_original(&keyboard, window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "f2" {
                    this.select_kind(false);
                    this.open_asset_menu(Some(&keyboard), &focus, slot.center(), true, window, cx);
                }
            }))
            .on_click(cx.listener(move |this, event, window, cx| {
                if !this.ready() || !primary_activation(event) { return; }
                if event.click_count() == 2 || matches!(event, gpui::ClickEvent::Keyboard(_)) { return this.view_original(&id, window, cx); }
                this.select_kind(false);
                this.pick_library_item(&id, event.modifiers(), order.iter().copied());
                cx.notify();
            })).with_images();
        if asset["kind"] != "audio" { return card.into_any_element(); }
        div().relative().size_full().child(card)
            .child(div().absolute().top_2().right_2().occlude()
                .child(self.audition_button(asset, "library", window, cx))).into_any_element()
    }

    pub(in crate::creation) fn folder_card(&self, folder: &Value, favorite: bool, side: f32, counts: &FolderCounts,
        children: &BTreeMap<String, usize>, page_focus: &gpui::FocusHandle, handle: Option<&gpui::FocusHandle>, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.palette;
        let id = studio::id(folder);
        let name = label(&folder["name"]).to_owned();
        let shortcut = folder["shortcut"] == true;
        let detail = if shortcut {
            format!("↗ {}", label(&self.data["assetDirectories"][id]))
        } else if self.entity_directory(id) {
            entity_count(children, id)
        } else if folder["group"] == true {
            crate::tr_format!("{} 个目录", "{} folders", children.get(id).copied().unwrap_or_default())
        } else {
            let (own, links) = counts.entries.get(id).copied().unwrap_or_default();
            crate::tr_format!("{} 项 · {links} 个链接", "{} items · {links} links", own + links)
        };
        let key = ElementId::from(format!("assetFolder:{favorite}:{id}"));
        let target = id.to_owned();
        let hint = gpui::SharedString::from(format!("{} · {detail}", label(&self.data["assetDirectories"][id])));
        let forced = p == NativePalette::Contrast;
        let focus = handle.cloned().unwrap_or_else(|| window.use_keyed_state((key.clone(), "focus"), cx, |_, cx| cx.focus_handle()).read(cx).clone());
        let selected = if favorite { self.form["assetFolder"] == id || self.form["assetGroup"] == id }
            else { self.form["pickedFolder"] == id };
        let button = style::selection_card(Button::new(key.clone()).track_focus(&focus).disabled(!self.ready())
            .accessibility_label(hint.clone()).tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into())
            .cursor_pointer().focus_visible(|s| s.underline()), selected, p)
            .rounded(px(12.)).items_center().gap_2().p_2()
            .when(favorite, |b| b.flex_none().flex_row().text_left()
                .when(self.page == CreationPage::Video, |b| b.size_full())
                .when(self.page != CreationPage::Video, |b| b.w(px(206.)).h(px(58.))))
            .when(!favorite, |b| b.size_full().flex_col().justify_center())
            .child(folder_icon(id, if favorite { 32. } else { (side * 0.4).clamp(32., 88.) }, p))
            .child(div().min_w_0().flex().flex_col().when(favorite, |d| d.flex_1()).when(!favorite, |d| d.w_full().items_center())
                .child(div().truncate().text_size(type_px(17.)).child(name))
                .when((favorite && self.page != CreationPage::Video) || side > 142., |d| d.child(studio::caption(&detail, p).truncate())));
        let button = {
            let folder = id.to_owned();
            button.on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                this.open_folder_menu(&folder, shortcut, &focus, event.position, window, cx);
            }))
        };
        let focus = page_focus.clone();
        let button = if self.page == CreationPage::Entities && self.entity_directory(id) { self.entity_drop(button, target.clone(), cx) }
            else { button.when_some(folder_destination(folder), |b, folder| self.asset_destination(b, folder, cx)
                .drag_over::<drag::Drag>(|s, _, _, _| s.underline())) }
            .on_click(cx.listener(move |this, event, window, cx| {
                let mods = window.modifiers();
                if matches!(this.page, CreationPage::Assets | CreationPage::Entities) && this.ready() && !shortcut && target.starts_with("folder:") && (mods.control || mods.platform) {
                    this.form["assetIds"] = Value::Null;
                    this.form["pickedFolder"] = if this.form["pickedFolder"] == target { Value::Null } else { json!(target) };
                    this.reset_asset_editor();
                    cx.stop_propagation();
                    cx.notify();
                } else if this.ready() && primary_activation(event) {
                    this.visit_asset_folder(&target);
                    if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                        let name = if this.page == CreationPage::Video { "video-keys" } else { "library-keys" };
                        this.keys.pending = Some((name, 0, Default::default()));
                    }
                    window.focus(&focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        style::selection_feedback(button, key.clone(), self.wire.scope().epoch, self.ready(), 12., p, window, cx)
            .relative().when(!favorite, |b| b.child(crate::controls::selection_corners(key, selected, p))).into_any_element()
    }

}
