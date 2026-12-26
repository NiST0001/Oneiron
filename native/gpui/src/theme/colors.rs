//! Desktop color roles. All GPUI windows share the UI thread and the same profile.
use std::cell::RefCell;
use oneiron_raytrace_lab::ui_material::{UI_BLUE_SRGB, UI_GOLD_SRGB};
use super::SIGNAL_ORANGE;

macro_rules! roles {
    ($($role:ident: $key:literal, $title:literal, $default:expr;)*) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Role { $($role,)* }
        impl Role {
            pub const ALL: &[Self] = &[$(Self::$role,)*];
            pub fn key(self) -> &'static str { match self { $(Self::$role => $key,)* } }
            pub fn title(self) -> &'static str { match self { $(Self::$role => $title,)* } }
            fn base(self) -> Option<u32> { match self { $(Self::$role => $default,)* } }
        }
    };
}

// None follows the main accent until the user explicitly chooses a color.
roles! {
    Accent: "accent", "主强调色", Some(SIGNAL_ORANGE);
    Text: "text", "选中与强调文字", None;
    Tab: "tab", "选中页签文字", Some(0xfffaf4);
    Icon: "icon", "强调图标", None;
    Selection: "selection", "文本选区", Some(0x996844);
    Warm: "warm", "辅助强调色", Some(0xf4cb78);
    Light: "light", "角灯与导航灯", None;
    Send: "send", "发送按钮与灯光", None;
    Running: "running", "运行与压缩", None;
    Unread: "unread", "未读提示", Some(0x55baff);
    Alert: "alert", "待处理与警示灯", Some(0xff3730);
    Gold: "gold", "思考与主波", Some(UI_GOLD_SRGB);
    Blue: "blue", "指针波与顶栏亮边", Some(UI_BLUE_SRGB);
    Branch: "branch", "当前分支灯", None;
    Assistant: "assistant", "AI 消息光条", None;
    User: "user", "用户消息光条", Some(UI_BLUE_SRGB);
    Attachment: "attachment", "附件灯", Some(0xffffff);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiColors([Option<u32>; Role::ALL.len()]);

// Resolve once per edit, including the transfer function used by every particle and lamp.
struct Palette {
    settings: UiColors,
    srgb: [u32; Role::ALL.len()],
    linear: [[f32; 3]; Role::ALL.len()],
}

impl Palette {
    fn new(settings: UiColors) -> Self {
        let srgb = std::array::from_fn(|i| settings.resolve(Role::ALL[i]));
        let linear = srgb.map(|rgb| [16, 8, 0].map(|shift| {
            oneiron_ui::color::srgb_to_linear(((rgb >> shift) & 255) as f32 / 255.)
        }));
        Self { settings, srgb, linear }
    }
}

thread_local! { static CURRENT: RefCell<Palette> = RefCell::new(Palette::new(UiColors::default())); }

impl UiColors {
    pub fn current() -> Self { CURRENT.with_borrow(|p| p.settings) }
    pub fn install(self) { CURRENT.set(Palette::new(self)); }
    pub fn set(&mut self, role: Role, rgb: Option<u32>) { self.0[role as usize] = rgb; }
    pub fn custom(&self, role: Role) -> Option<u32> { self.0[role as usize] }
    pub fn resolve(&self, role: Role) -> u32 {
        self.custom(role).or_else(|| role.base()).or_else(|| self.custom(Role::Accent)).unwrap_or(SIGNAL_ORANGE)
    }
    pub fn source_colors(&self) -> [u32; 3] {
        [Role::Assistant, Role::User, Role::Attachment].map(|role| self.resolve(role))
    }
}

impl Role {
    pub fn follows_accent(self) -> bool { self.base().is_none() }
    pub fn rgb(self) -> u32 { CURRENT.with_borrow(|p| p.srgb[self as usize]) }
    pub fn linear(self) -> [f32; 3] { CURRENT.with_borrow(|p| p.linear[self as usize]) }
}

#[test]
fn accent_edits_refresh_both_color_spaces_without_overwriting_local_ink() {
    let original = UiColors::current();
    let mut colors = UiColors::default();
    colors.set(Role::Accent, Some(0x0080ff));
    colors.set(Role::Icon, Some(0));
    colors.install();
    assert_eq!(Role::Icon.rgb(), 0);
    assert_eq!(Role::Send.rgb(), 0x0080ff);
    assert_eq!(Role::Light.linear(), [0., oneiron_ui::color::srgb_to_linear(128. / 255.), 1.]);
    assert_eq!(super::NativePalette::Contrast.selection_ink(), 0xffffff);
    original.install();
}
