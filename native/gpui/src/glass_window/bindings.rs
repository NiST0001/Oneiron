//! Workspace key contexts, Tab handling and routing outside the focused root.
use super::*;

pub(super) const WORKSPACE_KEYS: &str = "OneironGlassWorkspace";
const TAB_KEYS: &str = "OneironGlassTabKeys";

pub(crate) fn workspace_tab_bindings() -> Vec<gpui::KeyBinding> {
    ["tab", "shift-tab"].into_iter().flat_map(|key| {
        // GPUI resolves bindings before raw capture. Suppress Root focus
        // traversal, leaving Input's deeper Tab bindings intact and the
        // terminal grid's raw Tab handlers reachable.
        [TAB_KEYS, "OneironTerminal"].map(|context| {
            gpui::KeyBinding::new(key, gpui::NoAction, Some(context))
        })
    }).chain([
        gpui::KeyBinding::new("ctrl-c", gpui::NoAction, Some("OneironTerminal")),
        #[cfg(not(target_os = "macos"))]
        gpui::KeyBinding::new("shift-delete", gpui_base::input::Delete, Some("Input")),
        #[cfg(target_os = "macos")]
        gpui::KeyBinding::new("cmd-c", gpui::NoAction, Some("OneironTerminal")),
        #[cfg(target_os = "macos")]
        gpui::KeyBinding::new("ctrl-c", gpui_base::input::Copy, Some("Input")),
        #[cfg(target_os = "macos")]
        gpui::KeyBinding::new("ctrl-x", gpui_base::input::Cut, Some("Input")),
        #[cfg(target_os = "macos")]
        gpui::KeyBinding::new("ctrl-v", gpui_base::input::Paste, Some("Input")),
    ])
    .chain([TAB_KEYS, "OneironGlassTabKeys > Input"].map(|context| {
        gpui::KeyBinding::new("ctrl-tab", gpui::NoAction, Some(context))
    })).chain(std::iter::once(gpui::KeyBinding::new(
        "ctrl-tab", gpui::NoAction, Some("OneironProjectSearch > Input"),
    ))).chain(["up", "down", "enter", "tab", "escape"].into_iter().map(|key| {
        // The measured command popup adds this ancestor only to a live editor.
        gpui::KeyBinding::new(key, gpui::NoAction, Some("OneironSlashActive > Input"))
    })).chain(std::iter::once(gpui::KeyBinding::new("tab", gpui::NoAction, Some("OneironQueueInput > Input"))))
    .chain(["up", "down", "left", "right", "enter"].into_iter().map(|key| {
        gpui::KeyBinding::new(key, gpui::NoAction, Some("OneironModelGrid > Input"))
    })).chain(["escape", "tab", "shift-tab"].into_iter().flat_map(|key| {
        [crate::backend_interactions::MODEL_KEYS, "OneironModelDrawer > Input", "OneironProjectManager", "OneironProjectManager > Input"].map(|context|
            gpui::KeyBinding::new(key, gpui::NoAction, Some(context)))
    })).collect()
}

pub(crate) fn workspace_tab_press(stroke: &gpui::Keystroke, window: &Window) -> bool {
    let mods = stroke.modifiers;
    stroke.key == "tab" && !mods.control && !mods.alt && !mods.platform && !mods.function
        && !window.context_stack().iter().any(|c| c.contains("Input") || c.contains("OneironTerminal"))
}

pub(crate) fn dispatch_topbar_shortcut(owner: &Entity<TopbarView>, event: &KeyDownEvent, tab: bool, blocked: bool,
    window: &mut Window, cx: &mut App,
) {
    let handled = owner.update(cx, |view, cx| {
        view.set_input_guard(blocked, window, cx);
        !blocked && view.shortcut(event, window, cx)
    });
    // Own admitted Tab packets, including repeat/blocked ones; do not let
    // them fall through to a second navigation or GPUI focus traversal.
    if handled || tab {
        window.prevent_default();
        cx.stop_propagation();
    }
}

pub(super) fn is_chat_mode_chord(stroke: &gpui::Keystroke) -> bool {
    let mods = stroke.modifiers;
    stroke.key == "tab" && mods.control && !mods.shift && !mods.alt && !mods.platform && !mods.function
}

pub(super) fn is_chat_mode_press(event: &KeyDownEvent) -> bool {
    !event.is_held && !event.prefer_character_input && is_chat_mode_chord(&event.keystroke)
}

pub(super) fn keyword_step(stroke: &gpui::Keystroke) -> Option<bool> {
    let stroke = oneiron_native_dev::shortcuts::local_key(stroke);
    let mods = stroke.modifiers;
    (stroke.key.eq_ignore_ascii_case("n") && !mods.control && !mods.platform && !mods.alt && !mods.function)
        .then_some(mods.shift || stroke.key == "N")
}

pub(super) fn init_workspace_keys(cx: &mut App) {
    cx.bind_keys(workspace_tab_bindings());
    #[cfg(not(target_os = "linux"))]
    desktop_keys::install(cx);
    // GPUI's no-focus dispatch starts above the workspace. Bridge that
    // case, plus F12 from an outer overlay, only for this window root type.
    cx.intercept_keystrokes(|event, window, cx| {
        let Some(root) = RootView::for_window(window, cx) else { return; };
        if oneiron_native_dev::shortcuts::capture(&event.keystroke, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        #[cfg(not(target_os = "linux"))]
        if desktop_keys::remap(event, &root, window, cx) { return; }
        if root.read(cx).opening.is_some() {
            root.update(cx, |root, cx| root.skip_opening(window, cx));
            if matches!(event.keystroke.key.as_str(), "escape" | "enter" | "space") {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        // Intercept before Textarea bindings, including keys which never reach
        // raw capture. Ordinary input still reaches its original owner.
        if root.read(cx).backend.as_ref().is_some_and(|backend| backend.searching())
            && root.update(cx, |root, cx| root.keyword_key(&event.keystroke, window, cx)) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        #[cfg(not(target_os = "linux"))]
        if desktop_keys::capture_paste(event, &root, window, cx) { return; }
        // This legacy bridge has no repeat bit. Never admit a mode switch here.
        if is_chat_mode_chord(&event.keystroke) { return; }
        // Textarea's vertical movement is bound before raw capture. Consume only
        // an actual history step; otherwise keep the ordinary cursor movement.
        let key = &event.keystroke;
        if matches!(key.key.as_str(), "up" | "down") && !key.modifiers.modified() && !key.modifiers.shift
            && !key.modifiers.function && event.input_preference != gpui::InputPreference::CharacterInput
            && !event.context_stack.iter().any(|c| c.contains("OneironSlashActive"))
            && root.update(cx, |root, cx| root.history_bottom_allowed(window, cx)
                && root.backend.as_mut().is_some_and(|backend|
                    backend.recall_input(key.key == "up", &root.content, window, cx))) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let outside = !event.context_stack.iter().any(|context| context.contains(WORKSPACE_KEYS));
        if !outside || (window.focused(cx).is_some() && event.keystroke.key != "f12") { return; }
        let event = KeyDownEvent {
            keystroke: event.keystroke.clone(), is_held: false,
            prefer_character_input: event.input_preference == gpui::InputPreference::CharacterInput,
        };
        root.update(cx, |root, cx| root.key(&event, window, cx));
    }).detach();
}
