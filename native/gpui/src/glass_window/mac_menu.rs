//! Keep Dock, application menu and keyboard commands on the original GPUI window.
use super::{Graphics, owner_pump, shutdown};
use crate::i18n::{Language, tr};
use gpui::{App, Application, KeyBinding, Menu, MenuItem, SystemMenuType};
use std::rc::Rc;

gpui::actions!(oneiron, [ShowWorkspace, HideApp, HideOthers, ShowAll, Minimize, Quit]);

fn show(state: &Graphics, cx: &mut App) {
    let handle = state.borrow().window;
    if let Some(handle) = handle.filter(|_| !state.borrow().closing) {
        let _ = handle.update(cx, |_, window, cx| owner_pump::activate(window, cx, String::new()));
    }
}

pub(super) fn on_reopen(application: &Application, state: &Graphics) {
    let state = Rc::downgrade(state);
    application.on_reopen(move |cx| {
        if let Some(state) = state.upgrade() { show(&state, cx); }
    });
}

pub(super) fn install(cx: &mut App, state: &Graphics) {
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]);
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| {
        if let Some(handle) = cx.active_window() {
            cx.defer(move |cx| { let _ = handle.update(cx, |_, window, _| window.minimize_window()); });
        }
    });
    let workspace = state.clone();
    cx.on_action(move |_: &ShowWorkspace, cx| {
        let workspace = workspace.clone();
        cx.defer(move |cx| show(&workspace, cx));
    });
    let owner = state.clone();
    cx.on_action(move |_: &Quit, cx| shutdown::request(&owner, &cx.to_async()));
    menus(cx);
    cx.observe_global::<Language>(menus).detach();
}

fn menus(cx: &mut App) {
    let show = || MenuItem::action(tr("显示 Oneiron"), ShowWorkspace);
    cx.set_menus([
        Menu::new("Oneiron").items([
            MenuItem::os_submenu(tr("服务"), SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(tr("隐藏 Oneiron"), HideApp),
            MenuItem::action(tr("隐藏其他应用"), HideOthers),
            MenuItem::action(tr("显示全部"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(tr("退出 Oneiron"), Quit),
        ]),
        Menu::new(tr("窗口")).items([MenuItem::action(tr("最小化"), Minimize), show()]),
    ]);
    cx.set_dock_menu(vec![show()]);
}
