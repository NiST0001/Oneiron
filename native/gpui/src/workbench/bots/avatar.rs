use super::*;
#[path = "avatar/crop.rs"]
mod crop;
#[path = "avatar/personal.rs"]
pub(crate) mod personal;
use crop::Crop;
pub(super) use crop::CropPage;
use crate::system::file_picker::{Mode, PickerOutcome};
use gpui::{Image, ImageFormat, ObjectFit, img};
use oneiron_native_dev::{jpeg_preview_worker::decode_still, private_preview::base64};
use std::sync::Arc;

pub(super) type Picture = Arc<Image>;

#[derive(Default)]
pub(super) struct Editor {
    saved: Option<Picture>,
    current: Option<Picture>,
    pub(super) loading: bool,
    crop: Option<Crop>,
}

impl Editor {
    pub(super) fn new(saved: Option<Picture>) -> Self {
        Self { current: saved.clone(), saved, ..Default::default() }
    }
    pub(super) fn changed(&self) -> bool {
        self.saved.as_ref().map(|p| p.id) != self.current.as_ref().map(|p| p.id)
    }
    pub(super) fn apply(&self, args: &mut Value) {
        if self.changed() { args["avatarPng"] = json!(self.current.as_ref().map(|p| p.bytes())); }
    }
}

fn picture(bytes: Vec<u8>) -> Picture { Arc::new(Image::from_bytes(ImageFormat::Png, bytes)) }

pub(super) fn view(image: &Picture, size: f32) -> gpui::Img {
    img(image.clone()).size(px(size)).flex_none().rounded(px(size * 0.25)).object_fit(ObjectFit::Cover)
}

// Keep compressed images out of selection events, group forms and row clones.
pub(super) fn pictures(rows: &mut [Value], key: &str) -> BTreeMap<String, Picture> {
    rows.iter_mut().filter_map(|row| {
        let bytes = base64(row.as_object_mut()?.remove("avatar")?.as_str()?)?;
        Some((label(&row[key]).to_owned(), picture(bytes)))
    }).collect()
}

fn portrait(name: &str, picture: Option<&Picture>, side: f32, palette: NativePalette) -> Div {
    let face = div().relative().size(px(side)).flex_none().rounded_full().flex().items_center().justify_center();
    if let Some(image) = picture { return face.child(view(image, side).rounded_full()); }
    let initial = name.trim().chars().next().unwrap_or('+');
    face.bg(gpui::rgb(palette.colors().surface)).text_color(gpui::rgb(palette.colors().text))
        .text_size(px(side * 0.5)).line_height(px(side)).child(initial.to_string())
}

impl BotPanel {
    pub(super) fn badge(&self, name: &str, picture: Option<&Picture>, side: f32, running: bool) -> Div {
        use crate::{controls::{content_glass, ember}, theme::Role};
        use oneiron_raytrace_lab::ui_material::UiLightShape;
        const STROKE: f32 = 1.;
        let face = portrait(name, picture, side, self.palette);
        if !running { return face; }
        let contrast = self.palette == NativePalette::Contrast;
        let start = self.pulse_origin;
        face.child(gpui::canvas(move |slot, window, cx| {
            let face = style::projected_icon(slot).dilate(px(STROKE));
            if !face.intersects(&window.content_mask().bounds) { return None; }
            let lit = !contrast && content_glass::light_frame(window).is_some();
            let animate = lit && window.is_visible() && window.is_window_active() && !cx.reduce_motion();
            let power = if animate {
                window.request_animation_frame();
                0.7 + 1.1 * ember::RUNNING_PULSE.sample(start.elapsed().as_secs_f64())
            } else { 1.65 };
            if lit {
                let radius = (face.size.width.as_f32() - STROKE) * 0.5;
                content_glass::shaped_light(window, face.center(), UiLightShape::Ring { radius, stroke: STROKE },
                    power * 0.01, Role::Running.linear());
            }
            Some((face, lit, power))
        }, move |_, mark, window, _| {
            let Some((face, lit, power)) = mark else { return; };
            let ink = gpui::rgb(if contrast { 0xffffff } else { Role::Running.rgb() });
            let ink = ink.opacity(if lit { power * 0.5 } else { 1. });
            window.paint_quad(gpui::outline(face, ink, gpui::BorderStyle::Solid)
                .corner_radii(face.size.width * 0.5).border_widths(px(STROKE)));
        }).absolute().inset_0().size_full())
    }

    pub(crate) fn avatar_event(&mut self, data: &Value) {
        let id = label(&data["botId"]);
        let next = data["avatar"].as_str().and_then(base64).map(picture);
        if self.page == Page::Profile && self.form["botId"] == id {
            if !self.avatar.changed() { self.avatar.current = next.clone(); }
            self.avatar.saved = next.clone();
        }
        if let Some(image) = next { self.avatars.insert(id.to_owned(), image); }
        else { self.avatars.remove(id); }
    }

    pub(super) fn set_directory(&mut self, items: Value) {
        let Value::Array(mut rows) = items else { return; };
        self.avatars = pictures(&mut rows, "botId");
        self.bots = rows.into();
    }

    pub(super) fn avatar_view(&self, cx: &gpui::App) -> gpui::AnyElement {
        if let Some(image) = &self.avatar.current { return view(image, 80.).into_any_element(); }
        let initial = label(&self.form["name"]).trim().chars().next().unwrap_or('+');
        style::raised(div().size(px(80.)).flex_none().flex().items_center().justify_center(),
            self.palette, self.palette.colors().surface, 20., cx)
            .text_size(px(34.)).child(initial.to_string()).into_any_element()
    }

    pub(super) fn avatar_actions(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let title = if self.avatar.current.is_some() { crate::i18n::tr("更换头像") } else { crate::i18n::tr("选择头像") };
        style::actions().child(self.file_button("bot-avatar", title, Mode::File, window, cx))
            .when(self.avatar.current.is_some() && !self.avatar.loading, |row| row
                .child(self.action("bot-avatar-edit", crate::i18n::tr("裁剪头像"), window, cx, |p, cx| {
                    let Some(Field::Line(name)) = p.fields.get("/name") else { return; };
                    let Some(image) = p.avatar.current.clone() else { return; };
                    p.avatar_job(name.entity_id(), move || Crop::load(image.bytes()),
                        |editor, image, cx| editor.crop = Some(Crop::new(image, cx)), cx);
                }))
                .child(self.action("bot-avatar-remove", crate::i18n::tr("移除头像"), window, cx, |p, _| p.avatar.current = None)))
    }

}

impl AvatarHost for BotPanel {
    fn editor(&self) -> &Editor { &self.avatar }
    fn editor_mut(&mut self) -> &mut Editor { &mut self.avatar }
    fn owner(&self) -> Option<gpui::EntityId> {
        match self.fields.get("/name") { Some(Field::Line(name)) => Some(name.entity_id()), _ => None }
    }
    fn error(&mut self) -> &mut Option<String> { &mut self.error }
    fn palette(&self) -> NativePalette { self.palette }
    fn ready(&self) -> bool { self.ready() }
    fn action(&self, id: &'static str, title: &'static str, window: &mut Window, cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> style::Projected<Button> {
        self.action(id, title, window, cx, f)
    }
}

pub(super) trait AvatarHost: Sized + 'static {
    fn editor(&self) -> &Editor;
    fn editor_mut(&mut self) -> &mut Editor;
    fn owner(&self) -> Option<gpui::EntityId>;
    fn error(&mut self) -> &mut Option<String>;
    fn palette(&self) -> NativePalette;
    fn ready(&self) -> bool;
    fn action(&self, id: &'static str, title: &'static str, window: &mut Window, cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> style::Projected<Button>;

    fn pick_avatar(&mut self, owner: gpui::EntityId, outcome: PickerOutcome, cx: &mut Context<Self>) {
        let path = match outcome {
            PickerOutcome::Selected(paths) => match paths.into_iter().next() { Some(path) => path, None => return },
            PickerOutcome::Unknown(message) => { *self.error() = Some(message); return; }
            PickerOutcome::Cancelled => return,
        };
        self.avatar_job(owner, move || std::fs::read(path).ok().and_then(|bytes| Crop::load(&bytes)),
            |editor, image, cx| editor.crop = Some(Crop::new(image, cx)), cx);
    }

    fn avatar_job<T: Send + 'static>(&mut self, owner: gpui::EntityId,
        work: impl FnOnce() -> Option<T> + Send + 'static,
        apply: impl FnOnce(&mut Editor, T, &mut gpui::App) + 'static, cx: &mut Context<Self>) {
        self.editor_mut().loading = true;
        cx.spawn(async move |panel, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            let _ = panel.update(cx, |panel, cx| {
                if panel.owner() != Some(owner) { return; }
                panel.editor_mut().loading = false;
                if let Some(image) = result {
                    apply(panel.editor_mut(), image, cx);
                    *panel.error() = None;
                } else { *panel.error() = Some(crate::i18n::tr("请选择图片文件").into()); }
                cx.notify();
            });
        }).detach();
    }
}

#[test]
fn avatar_event_updates_the_member_and_preserves_local_edits_and_room_icon() {
    let mut panel = BotPanel::new(Default::default(), false);
    panel.set_directory(json!([{"botId":"a","avatar":"AQID"}, {"botId":"b","avatar":"BAUG"}]));
    panel.rooms.set_list(json!([{"id":"a","avatar":"BAUG"}]));
    panel.show(Page::Profile, json!({"botId":"a"}));
    panel.avatar_event(&json!({"botId":"a","avatar":"BwgJ"}));
    assert_eq!(panel.avatar.current.as_ref().unwrap().bytes(), &[7, 8, 9]);
    assert!(!panel.avatar.changed());
    panel.avatar.current = Some(picture(vec![2, 3]));
    panel.avatar_event(&json!({"botId":"a","avatar":null}));
    assert!(!panel.avatars.contains_key("a"));
    assert_eq!(panel.avatars["b"].bytes(), &[4, 5, 6]);
    assert_eq!(panel.rooms.avatars["a"].bytes(), &[4, 5, 6]);
    assert_eq!(panel.avatar.current.as_ref().unwrap().bytes(), &[2, 3]);
    assert!(panel.avatar.changed());
}

#[test]
fn avatar_edits_are_local_and_only_the_square_thumbnail_is_submitted() {
    let image = picture(vec![7, 8, 9]);
    assert!(Crop::load(b"invalid").is_none());
    let mut panel = BotPanel::new(Default::default(), false);
    panel.set_directory(json!([{"botId":"a","avatar":"AQID"}, {"botId":"b"}]));
    panel.show(Page::Profile, json!({"botId":"a"}));
    let mut args = json!({});
    panel.avatar.apply(&mut args);
    assert_eq!(args, json!({}));
    panel.avatar.current = None;
    panel.avatar.apply(&mut args);
    assert_eq!(args, json!({"avatarPng":null}));
    panel.show(Page::Profile, json!({"botId":"b"}));
    assert!(panel.avatar.current.is_none());
    panel.rooms.set_list(json!([{"id":"a","avatar":"BAUG"}]));
    panel.show(Page::GroupEdit, json!({"id":"a"}));
    assert_eq!(panel.avatar.current.as_ref().unwrap().bytes(), &[4, 5, 6]);
    assert!(panel.rooms.list[0].get("avatar").is_none());
    panel.avatar.current = Some(image.clone());
    panel.avatar.apply(&mut args);
    assert_eq!(args["avatarPng"], json!(image.bytes()));
    panel.show(Page::Profile, json!({"botId":"a"}));
    assert_eq!(panel.avatar.current.unwrap().bytes(), &[1, 2, 3]);
}
