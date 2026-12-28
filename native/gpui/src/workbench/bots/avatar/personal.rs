use super::*;
use crate::{i18n::tr, system::file_picker};
use gpui::EntityInputHandler;
use oneiron_native_dev::p4_preferences::PersonalCard;

#[derive(Clone, Default)]
pub(crate) struct PersonalProfile {
    name: String,
    pub(crate) image: Option<Picture>,
}
impl gpui::Global for PersonalProfile {}
impl PersonalProfile {
    pub(crate) fn current(cx: &gpui::App) -> Self { cx.try_global::<Self>().cloned().unwrap_or_default() }
    pub(crate) fn name(&self) -> &str { if self.name.is_empty() { tr("我") } else { &self.name } }
    pub(crate) fn heading(&self, forced: bool) -> Div {
        let palette = palette(forced);
        div().w_full().flex().justify_end().items_center().gap_2().h(px(40.)).flex_none()
            .child(div().min_w_0().truncate().text_size(px(16.)).text_color(gpui::rgb(palette.selection_ink())).child(self.name().to_owned()))
            .child(portrait(self.name(), self.image.as_ref(), 36., palette))
    }
}

fn palette(forced: bool) -> NativePalette {
    if forced { NativePalette::Contrast } else { NativePalette::DivisionDark }
}

type Save = dyn Fn(&str, Option<&[u8]>) -> Result<(), String>;
struct ProfileEditor {
    name: Entity<InputState>,
    avatar: Editor,
    palette: NativePalette,
    save: Box<Save>,
    error: Option<String>,
}

pub(crate) fn install_profile((name, png): (String, Option<Vec<u8>>), forced: bool, window: &mut Window, cx: &mut gpui::App,
    save: impl Fn(&str, Option<&[u8]>) -> Result<(), String> + 'static) {
    let image = png.map(picture);
    cx.set_global(PersonalProfile { name: name.clone(), image: image.clone() });
    let editor = cx.new(|cx| ProfileEditor {
        name: cx.new(|cx| InputState::new(window, cx).default_value(name)),
        avatar: Editor::new(image), palette: palette(forced), save: Box::new(save), error: None,
    });
    cx.set_global(PersonalCard(editor.into()));
}

impl AvatarHost for ProfileEditor {
    fn editor(&self) -> &Editor { &self.avatar }
    fn editor_mut(&mut self) -> &mut Editor { &mut self.avatar }
    fn owner(&self) -> Option<gpui::EntityId> { Some(self.name.entity_id()) }
    fn error(&mut self) -> &mut Option<String> { &mut self.error }
    fn palette(&self) -> NativePalette { self.palette }
    fn ready(&self) -> bool { !self.avatar.loading }
    fn action(&self, id: &'static str, title: &'static str, window: &mut Window, cx: &mut Context<Self>,
        f: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> style::Projected<Button> {
        style::action(id, title, self.ready(), 0, self.palette, window, cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.ready() { f(this, cx); cx.stop_propagation(); cx.notify(); }
            }))
    }
}

impl ProfileEditor {
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() || self.name.update(cx, |s, cx| s.marked_text_range(window, cx).is_some()) { return; }
        let name = self.name.read(cx).value().trim().to_owned();
        let image = self.avatar.current.clone();
        self.error = (self.save)(&name, image.as_ref().map(|p| p.bytes())).err();
        if self.error.is_none() {
            cx.set_global(PersonalProfile { name, image });
            style::notifications::show(tr("已保存"), window, cx);
            window.refresh();
        }
        cx.notify();
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn personal_profile_publishes_only_after_save() {
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let fail = Rc::new(Cell::new(true));
        let mut editor = None;
        let window = cx.open_window_sync(Default::default(), |window, cx| {
            install_profile(("原名".into(), None), false, window, cx, move |_, _| {
                if fail.replace(false) { Err("save failed".into()) } else { Ok(()) }
            });
            let view = cx.global::<PersonalCard>().0.clone();
            editor = Some(view.clone().downcast::<ProfileEditor>().ok().unwrap());
            cx.new(|cx| gpui_base::Root::new(view, window, cx))
        }).unwrap();
        gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            editor.unwrap().update(cx, |panel, cx| {
                panel.name.update(cx, |s, cx| s.set_value("  小星  ", window, cx));
                panel.avatar.current = Some(picture(vec![1, 2]));
                panel.apply(window, cx);
                assert_eq!(PersonalProfile::current(cx).name(), "原名");
                assert!(PersonalProfile::current(cx).image.is_none());
                panel.apply(window, cx);
                let saved = PersonalProfile::current(cx);
                assert_eq!(saved.name(), "小星");
                assert_eq!(saved.image.unwrap().bytes(), &[1, 2]);
                panel.name.update(cx, |s, cx| s.set_value("", window, cx));
                panel.avatar.current = None;
                panel.apply(window, cx);
                assert_eq!(PersonalProfile::current(cx).name(), tr("我"));
                assert!(PersonalProfile::current(cx).image.is_none());
            });
        }).unwrap();
        cx.to_async().spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

impl Render for ProfileEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(crop) = self.crop_page(window, cx) {
            return div().h(px(560.)).w_full().flex_none().child(crop);
        }
        let p = self.palette;
        let name = self.name.read(cx).value().to_string();
        let title = if self.avatar.current.is_some() { tr("更换头像") } else { tr("选择头像") };
        let pick = style::action("personal-avatar", title, self.ready() && cx.has_global::<file_picker::WindowPicker>(), 0, p, window, cx)
            .on_click(cx.listener(|this, _, window, cx| {
                if !this.ready() { return; }
                file_picker::choose(Mode::File, window, cx, |panel, _, outcome, _, cx| {
                    panel.pick_avatar(panel.name.entity_id(), outcome, cx);
                    cx.notify();
                });
            }));
        let mut bar = style::actions().child(pick);
        if let Some(image) = self.avatar.current.clone() {
            bar = bar.child(self.action("personal-crop", tr("裁剪头像"), window, cx, move |panel, cx| {
                let image = image.clone();
                panel.avatar_job(panel.name.entity_id(), move || Crop::load(image.bytes()),
                    |editor, source, cx| editor.crop = Some(Crop::new(source, cx)), cx);
            })).child(self.action("personal-remove", tr("移除头像"), window, cx, |panel, _| panel.avatar.current = None));
        }
        bar = bar.child(style::action("personal-save", tr("保存"), self.ready(), 0, p, window, cx)
            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))));
        style::settings_card(tr("个人资料"), "", p, cx).flex_none()
            .child(div().flex().items_center().gap_3()
                .child(portrait(if name.trim().is_empty() { tr("我") } else { &name }, self.avatar.current.as_ref(), 68., p))
                .child(div().flex_1().min_w_0().flex().flex_col().gap_1().child(tr("昵称")).child(style::input(&self.name, p, cx))))
            .child(bar).when_some(self.error.as_deref(), |card, error| card.child(style::settings_hint(error, p)))
    }
}
