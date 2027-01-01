//! Entity directory, drag targets and shared variant/media tiles.
use super::*;
use oneiron_native_dev::row_band::RowBand;

#[derive(Clone)]
struct EntityDrag { project: Value, revision: Value, id: Value, name: String }
impl Render for EntityDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().text_color(rgb(0xffffff)).text_size(type_px(17.)).child(self.name.clone())
    }
}

impl CreationPanel {
    pub(in crate::creation) fn entity_directory(&self, id: &str) -> bool {
        assets::entity_directory(&self.data["assetTree"], id)
    }

    pub(in crate::creation) fn entity_drop<E: InteractiveElement>(&self, element: E, parent: String, cx: &Context<Self>) -> E {
        element.on_drop(cx.listener(move |this, drag: &EntityDrag, _, cx| {
            let project = &this.data["project"];
            if this.ready() && project["id"] == drag.project && project["revision"] == drag.revision
                && this.form["assetFolder"] != parent {
                this.send("folders.edit", json!({"action":"entityMove","id":drag.id,"parent":parent}), cx);
            }
            cx.stop_propagation();
        })).drag_over::<EntityDrag>(|s, _, _, _| s.underline())
    }

    pub(in crate::creation) fn browse_entity(&mut self, id: &str) {
        let flat_search = self.fields.remove("asset-search");
        let folder = self.form["assetFolder"].take();
        let tag = self.form["assetTag"].take();
        let back = if self.recursive_results() {
            json!({"folder":folder,"group":self.form["assetGroup"],"kind":self.form["assetKind"],
                "flat":self.flat_library(),"search":self.form["searchingLibrary"],"tag":tag})
        } else { self.form["flatReturn"].take() };
        self.select(id);
        if let Some(search) = flat_search { self.fields.insert("asset-search".into(), search); }
        if back.is_object() && id.is_empty() {
            self.page = if back["flat"] != true && self.entity_directory(label(&back["folder"])) {
                CreationPage::Entities
            } else { CreationPage::Assets };
            self.form["flat"] = back["flat"].clone();
            self.form["searchingLibrary"] = back["search"].clone();
            self.form["assetTag"] = back["tag"].clone();
            self.form["flatEntity"] = json!(true);
            self.form["assetFolder"] = back["folder"].clone();
            self.form["assetGroup"] = back["group"].clone();
            self.form["assetKind"] = back["kind"].clone();
            self.error = None;
            self.scroll.set_offset(Default::default());
            return;
        }
        self.form["flatReturn"] = back;
        self.form["assetFolder"] = folder;
        self.form["assetTag"] = tag;
        self.error = None;
        self.scroll.set_offset(Default::default());
    }

    pub(in crate::creation) fn entity_tiles(&self, indices: Vec<usize>, expanded: Option<&str>) -> Vec<(usize, Option<usize>)> {
        let mut tiles = Vec::new();
        for i in indices {
            let e = &self.data["project"]["entities"][i];
            tiles.push((i, None));
            if expanded == e["id"].as_str() && e["id"].is_string() {
                tiles.extend((0..looks(e).count()).step_by(4).map(|start| (i, Some(start))));
            }
        }
        tiles
    }

    pub(in crate::creation) fn variant_tile(&self, entity: &Value, start: usize, width: f32, height: f32,
        popup: Option<(&Option<studio::Surface>, usize)>, handle: Option<&gpui::FocusHandle>, fold: &motion::Variants, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let w = ((width - 6.) / 2.).max(1.);
        let h = ((height - 6.) / 2.).max(1.);
        let p = self.palette;
        let mut group = div().w(px(width)).h(px(height)).flex_none().flex().flex_col().gap(px(6.));
        let mut variants = looks(entity).skip(start);
        for y in 0..2 {
            let mut line = div().w_full().flex().gap(px(6.));
            for x in 0..2 {
                let Some(look) = variants.next() else {
                    line = line.child(div().w(px(w)).h(px(h)));
                    continue;
                };
                let index = start + y * 2 + x;
                let name = look_name(entity, look);
                let name = if name.is_empty() { label(&entity["name"]) } else { name }.to_owned();
                let id = entity["id"].clone();
                let variant = if std::ptr::eq(entity, look) { Value::Null } else { look["id"].clone() };
                let selected = popup.map_or_else(|| std::ptr::eq(display_look(entity), look), |(_, active)| active == index);
                let key = ElementId::from(format!("variant-cell-{}-{id}-{index}", popup.is_some()));
                let path = featured_image(&self.data["project"]["assets"], entity, look)
                    .map_or("", |a| label(&a["thumbnail"]));
                let card = style::selection_card(Button::new(key.clone()).when_some(handle.filter(|_| index == start), |b, h| b.track_focus(h)).disabled(!fold.open).focusable(fold.open && popup.is_none()).cursor_pointer()
                    .accessibility_label(look_title(entity, look)), selected, p)
                    .w(px(w)).h(px(h)).p(px(2.)).gap_0().overflow_hidden()
                    .when(!path.is_empty(), |b| b.child(self.thumb(path, (w-4.).max(1.), (h-27.).max(1.))))
                    .child(div().w_full().truncate().text_size(type_px(14.)).when(selected, |d| d.underline().text_color(rgb(p.selection_ink()))).child(name));
                let card = if let Some((layer, _)) = popup {
                    let (card, lift) = style::feedback(card, key, self.wire.scope().epoch, true, p, window, cx);
                    style::Projected(card.relative().children(layer.as_ref().map(|g| g(10., lift))))
                } else { style::selection_feedback(card, key, self.wire.scope().epoch, true, 10., p, window, cx) };
                let mention = popup.is_some();
                line = line.child(card.on_click(cx.listener(move |this, event, window, cx| {
                    if !primary_activation(event) { return; }
                    if mention { this.insert_variant(&id, index, window, cx); }
                    else if this.ready() && !selected { this.send("entities.display", json!({"id":id,"variantId":variant}), cx); }
                    cx.stop_propagation();
                })).with_images());
            }
            group = group.child(line);
        }
        if fold.amount >= 1. { return group.into_any_element(); }
        let dy = px(height * 0.12 * (1. - fold.amount));
        div().w(px(width)).h(px(height)).flex_none().overflow_hidden()
            .child(div().w(px(width * fold.amount)).h_full().overflow_hidden()
                .child(group.relative().top(-dy).opacity(fold.amount))).into_any_element()
    }

    pub(in crate::creation) fn entity_card(&self, index: usize, start: Option<usize>, order: Rc<Vec<(usize, Option<usize>)>>, fold: &motion::Variants, property: Option<String>, side: f32, handle: &gpui::FocusHandle,
        window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let project = &self.data["project"];
        let enabled = self.ready();
        let p = self.palette;
        if let Some(start) = start { return self.variant_tile(&project["entities"][index], start, side, side, None, Some(handle), fold, window, cx); }
        let (item, path, detail) = if property.is_some() {
            let asset = &project["assets"][index];
            let detail = format!("{} · {}", kind_name(label(&asset["kind"])), label(&asset["path"]));
            (asset, label(&asset["thumbnail"]), detail)
        } else {
            let entity = &project["entities"][index];
            let count = looks(entity).count();
            let ty = rows(&entity["tags"]).iter().map(label).collect::<Vec<_>>().join(" · ");
            let mut detail = if count == 0 { ty.to_owned() } else { crate::tr_format!("{ty} · {count} 个变体", "{ty} · {count} variants") };
            let links = rows(&entity["links"]).len();
            if links > 0 { detail.push_str(&crate::tr_format!(" · ↗ {links} 个目录", " · ↗ {links} folders")); }
            let path = featured_image(&project["assets"], entity, display_look(entity))
                .map_or("", |a| label(&a["thumbnail"]));
            (entity, path, detail)
        };
        let id = item["id"].clone();
        let name = label(&item["name"]);
        let title = if property.is_none() { look_title(item, display_look(item)) }
            else { format!("#{} · {name}", index + 1) };
        let field = property;
        let key = ElementId::from(format!("entity-tile-{field:?}-{id}"));
        let w = (side - 20.).max(1.);
        let compact = w < 110.;
        let h = (w - if compact { 30. } else { 56. }).max(1.);
        let audio = field.is_some() && item["kind"] == "audio";
        let cover = if audio {
            let peaks = rows(&item["waveform"]);
            div().w(px(w)).h(px(h)).flex().flex_col().items_center().justify_center().pb_8()
                .when(peaks.is_empty(), |d| d.child("♫"))
                .when(!peaks.is_empty(), |d| d.child(assets::waveform(peaks, p.selection_ink(), (h - 36.).max(1.))))
        } else if path.is_empty() {
            div().w(px(w)).h(px(h)).flex().items_center().justify_center().text_size(px(32.))
                .text_color(rgb(p.selection_ink())).child(name.chars().take(1).collect::<String>())
        } else { self.thumb(path, w, h) };
        let card = style::selection_card(Button::new(key.clone()).track_focus(handle).disabled(!enabled).accessibility_label(format!("{title}，{detail}，{id}"))
            .when(enabled, |b| b.cursor_pointer()).focus_visible(|s| s.underline()),
            field.is_none() && self.entity_target() && self.form["assetIds"][label(&id)] == true, p)
            .p(px(10.)).text_left().child(cover)
            .child(div().w_full().truncate().text_size(type_px(18.)).text_color(rgb(p.colors().text)).child(title))
            .when(!compact, |card| card.child(div().w_full().truncate().text_size(type_px(15.)).text_color(rgb(p.colors().muted)).flex().items_center().gap_1()
                .when(field.is_none(), |d| d.children(rows(&item["tags"]).iter().map(|t| self.item_tag_dot(label(t), true))))
                .child(div().truncate().child(detail))));
        let card = if field.is_some() { self.asset_source(card, item, cx) } else {
            let target = id.clone();
            let directory = format!("group:entity:{}", label(&id));
            let drag = EntityDrag { project: project["id"].clone(), revision: project["revision"].clone(), id: id.clone(), name: name.to_owned() };
            card.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                .on_mouse_down(gpui::MouseButton::Middle, cx.listener(move |this, _, window, cx| {
                    if !this.ready() { return; }
                    window.prevent_default();
                    cx.stop_propagation();
                    this.visit_asset_folder(&directory);
                    cx.notify();
                }))
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    let focus = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
                    this.select_kind(true);
                    this.open_asset_menu(target.as_str(), &focus, event.position, false, window, cx);
                }))
        };
        let card = style::selection_feedback(card, key, self.wire.scope().epoch, enabled, 15., p, window, cx)
            .on_click(cx.listener(move |this, event, _, cx| {
                if !this.ready() || !primary_activation(event) { return; }
                match field.as_deref() {
                    None if event.click_count() == 2 || matches!(event, gpui::ClickEvent::Keyboard(_)) => {
                        this.page = CreationPage::Entities;
                        this.browse_entity(label(&id));
                    }
                    None => {
                        this.select_kind(true);
                        let mods = event.modifiers();
                        if !mods.control && !mods.platform && !mods.shift {
                            this.form["expandedEntity"] = if this.form["expandedEntity"] == id { Value::Null } else { id.clone() };
                        }
                        this.pick_library_item(label(&id), mods, order.iter().filter_map(|&(i, start)| start.is_none().then_some(i)));
                    }
                    Some("") => edit_reference(&mut this.form, &id, true),
                    Some(name) => {
                        current_look(&mut this.form)["values"][name] = id.clone();
                        this.form["media"] = Value::Null;
                    }
                }
                cx.stop_propagation();
                cx.notify();
            })).with_images();
        if !audio { return card.into_any_element(); }
        div().relative().size_full().child(card)
            .child(div().absolute().bottom(px(if compact { 40. } else { 66. })).right_3().occlude()
                .child(self.audition_button(item, "candidate", window, cx))).into_any_element()
    }

    // The library and the media chooser share the parent viewport and visible card layout.
    pub(in crate::creation) fn entity_grid(&self, indices: Vec<usize>, property: Option<String>,
        directories: Option<(Vec<usize>, BTreeMap<String, usize>, gpui::FocusHandle)>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let owner = cx.weak_entity();
        let (surface, zoom) = if property.is_some() { (assets::Surface::EntityMedia, &self.asset_grid.entity_media) }
            else { (assets::Surface::Entities, &self.asset_grid.entities) };
        let scroll = self.scroll.clone();
        let prefix = directories.as_ref().map_or(0, |d| d.0.len());
        let fold = if property.is_some() { motion::Variants::default() } else {
            motion::Variants::sample("entity-variants", self.form["expandedEntity"].as_str(), self.palette, window, cx)
        };
        let indices = if property.is_some() { indices.into_iter().map(|i| (i,None)).collect() } else { self.entity_tiles(indices, fold.id.as_deref()) };
        let indices = Rc::new(indices);
        let count = indices.len() + prefix;
        let locate = self.form["locateItem"].as_str().and_then(|id|
            indices.iter().position(|&(i,_)| self.data["project"]["entities"][i]["id"] == id))
            .map(|i| prefix + i);
        let side = zoom.sample(surface, &scroll, count, self.palette, window, cx);
        let band = RowBand::squares(count, side, surface.gap(), move |visible, grid, window, cx| {
            owner.update(cx, |view, cx| {
                surface.measure(view, grid, count, &scroll);
                view.locate_row(grid, locate, cx);
                let nav = keyboard::Grid::new(if property.is_some() { "media-keys" } else { "library-keys" }, count, grid, &scroll, &mut view.keys);
                visible.map(|i| nav.cell(i, window, cx, |handle, moved, window, cx| {
                    if let Some((folders, counts, focus)) = &directories && i < prefix {
                        if moved.is_some() { view.pick_directory(folders[i]); }
                        return view.folder_card(&view.data["assetTree"][folders[i]], false, grid.bounds(i).size.width.as_f32(), grid.bounds(i).size.height.as_f32(),
                            &Default::default(), counts, focus, Some(handle), window, cx);
                    }
                    let (index, start) = indices[i - prefix];
                    if property.is_none() && let Some(mods) = moved { view.pick_entity_key(index, mods, &indices); }
                    view.entity_card(index, start, indices.clone(), &fold, property.clone(), grid.bounds(i).size.width.as_f32(), handle, window, cx)
                })).collect()
            }).unwrap_or_default()
        });
        if matches!(surface, assets::Surface::EntityMedia) {
            surface.content(band, &self.scroll, cx)
        } else { div().w_full().child(band) }
    }
}
