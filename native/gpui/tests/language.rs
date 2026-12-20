//! Separate process so the desktop language never changes under unrelated tests.
use oneiron_native_dev::{i18n::{self, Language}, tr_format};

#[test]
fn desktop_language_reaches_workers_and_preserves_arguments() {
    gpui_platform::headless().run(|cx| {
        i18n::install(cx, Language::English, |_| Ok(()));
        for (source, expected) in [
            ("会话", "Sessions"), ("发送", "Send"), ("允许一次", "Allow once"),
            ("通用", "General"), ("任务", "Tasks"), ("智能体", "Agents"),
            ("创作", "Studio"), ("视频", "Video"), ("选择目录", "Choose folder"),
        ] {
            assert_eq!(i18n::tr(source), expected);
        }
        let path = "/项目/打开/视频.mp4";
        assert_eq!(tr_format!("打开 {path}", "Open {path}"), "Open /项目/打开/视频.mp4");
        assert_eq!(std::thread::spawn(|| i18n::tr("任务已取消")).join().unwrap(), "Task cancelled");
        i18n::install(cx, Language::Chinese, |_| Ok(()));
        assert_eq!(i18n::tr("选择目录"), "选择目录");
        assert_eq!(tr_format!("打开 {path}", "Open {path}"), "打开 /项目/打开/视频.mp4");
        cx.to_async().spawn(async move |cx| cx.update(|cx| cx.quit())).detach();
    });
}
