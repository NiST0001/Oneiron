//! Shared media and folder cards for the asset library.
use super::*;

// Lowercasing can change the UTF-8 length (e.g. İ). Keep highlight offsets in the displayed string.
fn matches_in(text: &str, term: &str) -> Vec<std::ops::Range<usize>> {
    if term.is_empty() { return Vec::new(); }
    let lower = text.to_lowercase();
    let term = term.to_lowercase();
    let mut chars = text.char_indices();
    let mut folded = 0;
    let mut byte = 0;
    let mut boundary = |at| {
        while folded < at && let Some((i, ch)) = chars.next() {
            byte = i + ch.len_utf8();
            folded += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        }
        byte
    };
    lower.match_indices(&term).filter_map(|(i, hit)| {
        let range = boundary(i)..boundary(i + hit.len());
        (!range.is_empty()).then_some(range)
    }).collect()
}

fn marked(text: String, term: &str, p: NativePalette) -> gpui::AnyElement {
    let hits = matches_in(&text, term);
    if hits.is_empty() { return text.into_any_element(); }
    gpui::StyledText::new(text).with_highlights(hits.into_iter().map(|range| (range, gpui::HighlightStyle {
        color: Some(rgb(p.selection_ink()).into()),
        underline: Some(gpui::UnderlineStyle { thickness: px(1.), color: None, wavy: false }),
        ..Default::default()
    }))).into_any_element()
}

// One scan per visible library revision, shared by all its visible folders. Retain indices only:
// a preview refresh can replace thumbnail paths without changing the project revision.
fn cover_index(data: &Value) -> BTreeMap<String, Vec<usize>> {
    let project = &data["project"];
    let mut covers = BTreeMap::<String, Vec<usize>>::new();
    let parents: BTreeMap<_, _> = rows(&data["assetTree"]).iter().filter(|f| f["shortcut"] != true)
        .map(|f| (studio::id(f), label(&f["parent"]))).collect();
    let mut pinned = BTreeMap::<&str, Vec<&str>>::new();
    for (folder, image) in project["library"]["covers"].as_object().into_iter().flatten() {
        pinned.entry(label(image)).or_default().push(folder);
    }
    let mut chosen = Vec::new();
    for (index, asset) in rows(&project["assets"]).iter().enumerate() {
        if asset["kind"] == "image" && let Some(ids) = pinned.get(studio::id(asset)) {
            for &folder in ids { chosen.push((folder.to_owned(), vec![index])); }
        }
        if label(&asset["thumbnail"]).is_empty() { continue; }
        let home = primary_folder(asset);
        for mut folder in std::iter::once(home.as_str()).chain(rows(&asset["links"]).iter().map(label)) {
            while !folder.is_empty() {
                let items = covers.entry(folder.to_owned()).or_default();
                if items.len() == 4 || items.last() == Some(&index) { break; }
                items.push(index);
                folder = parents.get(folder).copied().unwrap_or_default();
            }
        }
    }
    covers.extend(chosen);
    covers
}

#[cfg(test)]
#[test]
fn library_name_hits_preserve_displayed_byte_ranges() {
    let name = "İ海Sea 海SEA";
    let hits = matches_in(name, "海sea");
    assert_eq!(hits.into_iter().map(|r| &name[r]).collect::<Vec<_>>(), ["海Sea", "海SEA"]);
    assert!(matches_in(name, "").is_empty());
}

#[cfg(test)]
#[test]
fn library_cover_resolves_pins_and_distinct_descendants() {
    let data = json!({"assetTree":[{"id":"a","parent":"group"},{"id":"b","parent":"group"}],
        "project":{"library":{"covers":{"a":"p","b":"missing"}},"assets":[
            {"id":"p","kind":"image","folderId":"other","thumbnail":"p"},
            {"id":"1","kind":"image","folderId":"a","links":["b"],"thumbnail":"1"},
            {"id":"2","kind":"image","folderId":"a","thumbnail":"2"},
            {"id":"3","kind":"image","folderId":"a","thumbnail":"3"},
            {"id":"4","kind":"image","folderId":"a","thumbnail":"4"},
            {"id":"5","kind":"image","folderId":"a","thumbnail":"5"}]}});
    let covers = cover_index(&data);
    assert_eq!(covers["a"], [0]);
    assert_eq!(covers["b"], [1]);
    assert_eq!(covers["group"], [1, 2, 3, 4]);
}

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
        let height = slot.size.height.as_f32();
        let list = side > height + 1.;
        let search = self.value("asset-search", cx);
        let term = query::highlight_term(&search);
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
        let rating = self.data["project"]["library"]["ratings"][&id].as_u64().unwrap_or_default();
        let stars = if rating > 0 { format!(" ★{rating}") } else { String::new() };
        let hint = gpui::SharedString::from(crate::tr_format!("{name}{stars} · {info}\n原件：{original} › {name}\n{location}", "{name}{stars} · {info}\nOriginal: {original} › {name}\n{location}"));
        let lines = if show_original { [original, info] } else { [info, location] };
        let peaks = rows(&asset["waveform"]);
        let preview_width = if list { ((height - 12.) * 1.35).min(side * 0.35) } else { side - 28. };
        let mut preview = div().min_h_0().flex().flex_col().items_center().justify_center().gap_1().overflow_hidden()
            .when(list, |d| d.flex_none().w(px(preview_width)).h_full())
            .when(!list, |d| d.w_full().flex_1());
        if asset["kind"] == "text" {
            preview = preview.child(div().flex_none().px_3().py_2().rounded(px(8.))
                .bg(rgb(p.colors().surface)).text_size(type_px(16.))
                .when(p == NativePalette::Contrast, |d| d.border_1().border_color(rgb(p.colors().text)))
                .child(text::short_badge(label(&asset["path"]), label(&asset["textFormat"]))));
        }
        let has_cover = matches!(label(&asset["kind"]), "image" | "video") || !label(&asset["thumbnail"]).is_empty();
        let details = if list { ((height - 37.) / 20.).clamp(0., 2.) as usize }
            else if side < 150. { usize::from(show_original) } else if side < 192. { 1 } else { 2 };
        let wave_height = if peaks.is_empty() { 0. } else if !has_cover { (height - 16.).min(64.) }
            else if list { 12. } else { 22. };
        if has_cover {
            let available = if list { height - 12. } else { height - 58. - details as f32 * 20. };
            let h = (available - wave_height - if wave_height > 0. { 4. } else { 0. }).max(0.);
            preview = preview.child(if asset["kind"] == "video" {
                self.video_hover(asset, slot, preview_width, h, window, cx)
            } else { self.library_thumb(asset, slot, preview_width, h, window, cx) });
        }
        if wave_height > 0. { preview = preview.child(waveform(peaks, ink, wave_height)); }
        let focus = handle.clone();
        let button = style::selection_card(Button::new(key.clone()).track_focus(&focus).disabled(!self.ready())
            .when(self.ready(), |b| b.cursor_pointer()).focus_visible(|s| s.underline())
            .accessibility_label(hint.clone()).tooltip(move |_, cx| cx.new(|_| StatusHint(hint.clone(), forced)).into()), selected, p)
            .overflow_hidden().text_left()
            .when(list, |b| b.flex_row().items_center().gap_2().py(px(6.)).when(asset["kind"] == "audio", |b| b.pr(px(96.))))
            .child(preview)
            .child(div().min_w_0().flex().flex_col().when(list, |d| d.flex_1()).when(!list, |d| d.w_full().flex_none())
                .child(div().w_full().flex().items_center().gap_1()
                    .children(tags(asset).take(if side < 150. { 1 } else { 3 }).map(|tag| self.item_tag_dot(tag, false)))
                    .child(div().min_w_0().flex_1().truncate().text_color(motion::asset_ink(&key, selected, p, window, cx)).text_size(type_px(18.)).line_height(px(25.))
                        .child(marked(if linked { format!("{}{name}", crate::i18n::tr("↗ 链接 · ")) } else { name.to_owned() }, term, p)))
                    .when(rating > 0, |d| d.child(div().flex_none().text_size(type_px(14.)).text_color(rgb(p.selection_ink())).child(stars))))
                .children(lines.into_iter().take(details).map(|text| div().w_full().truncate().text_size(type_px(14.))
                    .line_height(px(20.)).text_color(rgb(p.colors().muted)).child(marked(text, term, p)))));
        let target = id.clone();
        let trigger = focus.clone();
        let keyboard = id.clone();
        let browse = order.clone();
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
                if event.keystroke.key == "space" {
                    this.quick_view(&keyboard, browse.clone(), window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "f11" {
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

    pub(in crate::creation) fn library_folder_icon(&self, id: &str, edge: f32, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        use gpui::{ObjectFit, StyledImage, img};
        let project = &self.data["project"];
        let key = format!("library-covers:{}:{}", studio::id(project), project["revision"]);
        let index = window.use_keyed_state(key, cx, |_, _| cover_index(&self.data));
        let Some(items) = index.read(cx).get(id) else { return folder_icon(id, edge, self.palette) };
        let tile = if items.len() == 1 { edge } else { (edge - 2.) / 2. };
        let mut face = div().relative().flex_none().size(px(edge)).rounded(px(7.)).overflow_hidden();
        for (i, &asset) in items.iter().enumerate() {
            let path = label(&project["assets"][asset]["thumbnail"]);
            face = face.child(img(std::path::Path::new(path)).absolute().size(px(tile)).object_fit(ObjectFit::Cover)
                .left(px((i % 2) as f32 * (tile + 2.))).top(px((i / 2) as f32 * (tile + 2.))));
        }
        face.child(div().absolute().bottom_0().right_0().child(folder_icon(id, (edge * 0.32).max(16.), self.palette))).into_any_element()
    }

    pub(in crate::creation) fn folder_card(&self, folder: &Value, favorite: bool, side: f32, height: f32, counts: &FolderCounts,
        children: &BTreeMap<String, usize>, page_focus: &gpui::FocusHandle, handle: Option<&gpui::FocusHandle>, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.palette;
        let id = studio::id(folder);
        let name = label(&folder["name"]).to_owned();
        let list = !favorite && side > height + 1.;
        let row = favorite || list;
        let library = !favorite && matches!(self.page, CreationPage::Assets | CreationPage::Entities);
        let search = if library { self.value("asset-search", cx) } else { String::new() };
        let icon = if favorite { 32. } else if list { (height - 14.).min(80.) } else { (side * 0.4).clamp(32., 88.) };
        let icon = if library { self.library_folder_icon(id, icon, window, cx) } else { folder_icon(id, icon, p) };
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
            .when(list, |b| b.size_full().flex_row().text_left().justify_start().py(px(6.)))
            .when(!row, |b| b.size_full().flex_col().justify_center())
            .child(icon)
            .child(div().min_w_0().flex().flex_col().when(row, |d| d.flex_1()).when(!row, |d| d.w_full().items_center())
                .child(div().truncate().text_size(type_px(17.)).child(marked(name, query::highlight_term(&search), p)))
                .when((favorite && self.page != CreationPage::Video) || (side > 142. && (!list || height >= 58.)), |d| d.child(studio::caption(&detail, p).truncate())));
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
            .relative().when(!favorite, |b| b.child(crate::controls::selection_corners(key, selected, p))).with_images().into_any_element()
    }

}
