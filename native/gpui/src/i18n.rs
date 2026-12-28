//! Translate application labels, never identifiers, paths or user-authored content.
mod en;

use gpui::{App, Global};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Chinese,
    English,
}

impl Language {
    pub fn from_code(code: Option<&str>) -> Self {
        if code == Some("en") { Self::English } else { Self::Chinese }
    }

    pub fn code(self) -> &'static str {
        match self { Self::Chinese => "zh-CN", Self::English => "en" }
    }
}

struct Save(Box<dyn Fn(Language) -> Result<(), String>>);
impl Global for Save {}
impl Global for Language {}

// File and media workers share the desktop language, without needing a GPUI context.
static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn current() -> Language {
    if ENGLISH.load(Ordering::Relaxed) { Language::English } else { Language::Chinese }
}

fn apply(cx: &mut App, language: Language) {
    ENGLISH.store(language == Language::English, Ordering::Relaxed);
    cx.set_global(language);
}

pub fn install(cx: &mut App, initial: Language, save: impl Fn(Language) -> Result<(), String> + 'static) {
    apply(cx, initial);
    cx.set_global(Save(Box::new(save)));
}

pub(crate) fn installed(cx: &App) -> bool { cx.has_global::<Save>() }

pub(crate) fn select(cx: &mut App, language: Language) -> Result<(), String> {
    if current() != language {
        (cx.global::<Save>().0)(language)?;
        apply(cx, language);
    }
    Ok(())
}

macro_rules! placeholder_binding {
    ($name:ident, $state:ty) => {
        pub fn $name(label: &'static str, window: &gpui::Window, cx: &mut gpui::Context<$state>) -> &'static str {
            cx.observe_global_in::<Language>(window, move |input, window, cx| {
                input.set_placeholder(tr(label), window, cx);
            }).detach();
            tr(label)
        }
    };
}
placeholder_binding!(placeholder, gpui_base::input::InputState);
#[cfg(feature = "creation")]
placeholder_binding!(editor_placeholder, gpui_base::input::EditorState);
placeholder_binding!(textarea_placeholder, gpui_base::input::TextareaState);

/// Keep format checking and argument evaluation in the selected language.
#[macro_export]
macro_rules! tr_format {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Language::Chinese => format!($zh $(, $arg)*),
            $crate::i18n::Language::English => format!($en $(, $arg)*),
        }
    };
}

pub fn tr(label: &str) -> &str {
    match current() { Language::Chinese => label, Language::English => english(label) }
}

fn english(label: &str) -> &str {
    en::LABELS.binary_search_by_key(&label, |&(source, _)| source)
        .map_or(label, |index| en::LABELS[index].1)
}

/// Host errors may append a filename, ID or service detail. Preserve that suffix verbatim.
pub fn message(text: &str) -> String {
    if current() == Language::Chinese { return text.to_owned(); }
    english_message(text)
}

fn english_message(text: &str) -> String {
    let translated = english(text);
    if translated == text && let Some((prefix, detail)) = text.split_once('：') {
        let title = english(prefix);
        if title != prefix { return format!("{title}: {detail}"); }
    }
    translated.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_defaults_and_label_fallback() {
        assert_eq!(Language::from_code(None), Language::Chinese);
        assert_eq!(Language::from_code(Some("unknown")), Language::Chinese);
        assert_eq!(Language::from_code(Some("en")), Language::English);
        assert_eq!(english("界面语言"), "Language");
        assert_eq!(english("Oneiron"), "Oneiron");
        assert_eq!(english_message("找不到素材：/项目/视频：新建.mp4"), "Asset not found: /项目/视频：新建.mp4");
    }

    #[test]
    fn catalog_is_unique_sorted_and_searchable() {
        for pair in en::LABELS.windows(2) {
            assert!(pair[0].0 < pair[1].0, "{pair:?}");
        }
        for &(source, translation) in en::LABELS {
            assert!(!translation.trim().is_empty(), "{source}");
            assert_eq!(english(source), translation);
        }
    }
}
