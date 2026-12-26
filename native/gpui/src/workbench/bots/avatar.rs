use super::*;
#[path = "avatar/crop.rs"]
mod crop;
use crop::Crop;
use crate::system::file_picker::{Mode, PickerOutcome};
use gpui::{Image, ImageFormat, ObjectFit, img};
use oneiron_native_dev::{jpeg_preview_worker::decode_still, private_preview::base64};
use std::{io::Cursor, sync::Arc};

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

impl BotPanel {
    pub(super) fn set_directory(&mut self, items: Value) {
        // Keep the compressed image out of selection events and row clones.
        let Value::Array(mut rows) = items else { return; };
        self.avatars = rows.iter_mut().filter_map(|row| {
            let bytes = base64(row.as_object_mut()?.remove("avatar")?.as_str()?)?;
            Some((label(&row["botId"]).to_owned(), picture(bytes)))
        }).collect();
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

    pub(super) fn pick_avatar(&mut self, owner: gpui::EntityId, outcome: PickerOutcome, cx: &mut Context<Self>) {
        let path = match outcome {
            PickerOutcome::Selected(paths) => match paths.into_iter().next() { Some(path) => path, None => return },
            PickerOutcome::Unknown(message) => { self.error = Some(message); return; }
            PickerOutcome::Cancelled => return,
        };
        self.avatar_job(owner, move || std::fs::read(path).ok().and_then(|bytes| Crop::load(&bytes)),
            |editor, image, cx| editor.crop = Some(Crop::new(image, cx)), cx);
    }

    fn avatar_job<T: Send + 'static>(&mut self, owner: gpui::EntityId,
        work: impl FnOnce() -> Option<T> + Send + 'static,
        apply: impl FnOnce(&mut Editor, T, &mut gpui::App) + 'static, cx: &mut Context<Self>) {
        self.avatar.loading = true;
        cx.spawn(async move |panel, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            let _ = panel.update(cx, |panel, cx| {
                if !matches!(panel.fields.get("/name"), Some(Field::Line(input)) if input.entity_id() == owner) { return; }
                panel.avatar.loading = false;
                if let Some(image) = result {
                    apply(&mut panel.avatar, image, cx);
                    panel.error = None;
                } else { panel.error = Some(crate::i18n::tr("请选择图片文件").into()); }
                cx.notify();
            });
        }).detach();
    }
}

#[test]
fn avatar_edits_are_local_and_only_the_square_thumbnail_is_submitted() {
    let image = picture(vec![4, 5, 6]);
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
    panel.avatar.current = Some(image.clone());
    panel.avatar.apply(&mut args);
    assert_eq!(args["avatarPng"], json!(image.bytes()));
    panel.show(Page::Profile, json!({"botId":"a"}));
    assert_eq!(panel.avatar.current.unwrap().bytes(), &[1, 2, 3]);
}
