//! File selection, external drops and the platform clipboard share one room-local path list.
use super::*;
use crate::controls::{ButtonGeometry, ControlIcon, MEDIA_THUMB_SIZE, paint_icon};
use std::path::{Path, PathBuf};

use crate::glass_window::clipboard_attachment::{self, PastePayload};
use std::sync::Arc;

enum Paste { Paths(Vec<PathBuf>), Text(String), Media(Option<PastePayload>), Staged(Option<Arc<ClipboardImage>>) }

// Both the draft and its in-flight submission own the file until the group copy finishes.
pub(super) struct ClipboardImage(pub(super) String);
impl Drop for ClipboardImage {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
}
impl ClipboardImage {
    pub(super) fn stage(payload: PastePayload) -> Option<Arc<Self>> {
        use std::{io::Write, sync::atomic::{AtomicU64, Ordering}};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let PastePayload::Image { mime, bytes } = payload else { return None; };
        let ext = if mime == "image/jpeg" { "jpg" } else { "png" };
        let name = format!("clipboard-{}-{}-{}.{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis(),
            NEXT.fetch_add(1, Ordering::Relaxed), ext);
        let path = std::env::temp_dir().join(name).into_os_string().into_string().ok()?;
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path).ok()?;
        let image = Arc::new(Self(path));
        let result = file.write_all(&bytes);
        drop(file);
        result.ok().map(|_| image)
    }
}

fn pasted_paths(text: &str) -> Option<Vec<PathBuf>> {
    let paths = text.trim().lines().map(|s| {
        let s = s.trim();
        let s = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s);
        if s.starts_with("file://") { return url::Url::parse(s).ok()?.to_file_path().ok(); }
        Path::new(s).is_absolute().then(|| PathBuf::from(s))
    }).collect::<Option<Vec<_>>>()?;
    (!paths.is_empty()).then_some(paths)
}

impl GroupDraft {
    pub(in crate::bots::groups) fn add_paths(&mut self, paths: impl IntoIterator<Item=String>) {
        for path in paths {
            if Path::new(&path).is_absolute() && !self.attachments.contains(&path) { self.attachments.push(path); }
        }
    }
}

impl BotPanel {
    pub(super) fn add_room_paths(&mut self, paths: impl IntoIterator<Item=String>) {
        let room = label(&self.rooms.current["id"]);
        if let Some(draft) = self.rooms.drafts.get_mut(room) { draft.add_paths(paths); }
    }

    pub(super) fn room_paste(&mut self, _: &keys::Paste, window: &mut Window, cx: &mut Context<Self>) {
        let room = label(&self.rooms.current["id"]).to_owned();
        let Some(editor) = self.rooms.drafts.get(&room).and_then(|draft| draft.editor.clone()) else { return; };
        if !self.enabled || !editor.focus_handle(cx).is_focused(window)
            || editor.update(cx, |e,cx| e.marked_text_range(window,cx).is_some()) { return; }
        #[cfg(target_os="linux")]
        if !gpui_linux::is_composer_paste_key() { return; }
        cx.stop_propagation();
        #[cfg(target_os="linux")]
        let read = {
            let Some(read) = gpui_linux::request_composer_paste(true) else { return; };
            async move { read.await.map(|data| match data {
                gpui_linux::ComposerPaste::Files(files) => Paste::Paths(files),
                gpui_linux::ComposerPaste::Text(text) => Paste::Text(text),
                image @ gpui_linux::ComposerPaste::Image { .. } => Paste::Media(clipboard_attachment::media_payload(image)),
            }) }
        };
        #[cfg(not(target_os="linux"))]
        let read = {
            let read = cx.read_from_clipboard_async();
            let executor = cx.background_executor().clone();
            async move {
                let entry = crate::glass_window::clipboard_attachment::desktop_entry(read.await.ok()??, true)?;
                Some(match entry {
                    gpui::ClipboardEntry::ExternalPaths(paths) => Paste::Paths(paths.0.into_vec()),
                    gpui::ClipboardEntry::String(s) => Paste::Text(s.text),
                    image @ gpui::ClipboardEntry::Image(_) => Paste::Media(executor.spawn(async move { clipboard_attachment::desktop_media(image) }).await),
                })
            }
        };
        let text = editor.read(cx).value();
        let selection = editor.read(cx).selected_range();
        cx.spawn_in(window, async move |panel, cx| {
            let Some(mut paste) = read.await else { return; };
            if let Paste::Media(Some(payload)) = paste {
                paste = Paste::Staged(cx.background_executor().spawn(async move { ClipboardImage::stage(payload) }).await);
            }
            // A command or paragraph starting with '/' is still ordinary text.
            if let Paste::Text(text) = &paste && let Some(paths) = pasted_paths(text)
                && let Some(paths) = cx.background_executor().spawn(async move {
                    paths.iter().all(|p| p.exists()).then_some(paths)
                }).await { paste = Paste::Paths(paths); }
            let _ = panel.update_in(cx, |panel,window,cx| {
                if panel.page != Page::Group || !panel.enabled || panel.rooms.current["id"] != room
                    || !editor.focus_handle(cx).is_focused(window) || editor.read(cx).value() != text
                    || editor.read(cx).selected_range() != selection
                    || editor.update(cx, |e,cx| e.marked_text_range(window,cx).is_some()) { return; }
                match paste {
                    Paste::Paths(paths) => panel.add_room_paths(paths.into_iter().filter_map(|p| p.into_os_string().into_string().ok())),
                    Paste::Text(text) => editor.update(cx, |e,cx| e.replace_text_in_range(None,&text,window,cx)),
                    Paste::Staged(Some(image)) => {
                        if let Some(draft) = panel.rooms.drafts.get_mut(&room) {
                            draft.add_paths([image.0.clone()]);
                            draft.clipboard.push(image);
                        }
                    }
                    Paste::Staged(None) | Paste::Media(_) => panel.error = Some(tr("剪贴板附件未加入 · 已有草稿保留").into()),
                }
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn room_attach_button(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Button {
        let forced = self.palette == NativePalette::Contrast;
        let button = &mut self.rooms.extras.attachment;
        if !self.enabled || !window.is_window_hovered() { button.hover(false); }
        button.advance(window.is_visible(),window.is_window_active(),false,false,cx.reduce_motion(),forced);
        if button.needs_frame() { window.request_animation_frame(); }
        let frame = button.frame;
        Button::new("group-attachment").disabled(!self.enabled).size(px(30.)).flex_none().rounded_full()
            .cursor_pointer().accessibility_label(tr("选择本地附件"))
            .tooltip(move |_,cx| cx.new(|_| StatusHint(tr("选择本地附件").into(),forced)).into())
            .focus_visible(|s| s.border_1().border_color(rgb(0xffffff)))
            .capture_any_mouse_down(|_,window,_| window.prevent_default())
            .on_hover(cx.listener(|panel, over: &bool, _, cx| {
                panel.rooms.extras.attachment.hover(*over); cx.notify();
            }))
            .on_click(cx.listener(|panel,_,_,cx| {
                cx.emit(crate::bots::GroupFiles { room: label(&panel.rooms.current["id"]).to_owned() });
                cx.stop_propagation();
            }))
            .child(gpui::canvas(move |slot,_,_| ButtonGeometry::new(slot,px(18.),frame),
                |_,g,window,_| paint_icon(ControlIcon::Plus,g.icon,g.frame.rotation,g.frame.scale,window)).size_full())
    }

    pub(super) fn room_attachments(&self, id: &str, files: &[String], input: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if files.is_empty() { return None; }
        let p = self.palette;
        let forced = p == NativePalette::Contrast;
        let epoch = self.wire.scope().epoch;
        let mut strip = div().id(format!("group-files-{id}")).w_full().min_w_0().h(px(60.)).flex_none()
            .flex().items_center().gap(px(10.)).px(px(22.)).smooth_x(window,cx,None);
        for path in files {
            let file = Path::new(path);
            let name = file.file_name().and_then(|s| s.to_str()).unwrap_or(path);
            let key = ElementId::from(format!("group-file-{path}"));
            let chip = div().id(key.clone()).relative().h(px(52.)).flex_none().flex().items_center().rounded(px(13.)).px_1();
            let token = crate::inline_trigger::reference_token(name)?;
            let target = input.clone();
            let hint: gpui::SharedString = format!("{} · {path}", tr("引用")).into();
            let image = oneiron_native_dev::image_attachment::image_attachment_mime(path).is_some();
            let reference = Button::new(format!("group-reference-{path}")).disabled(!self.enabled).cursor_pointer().h(px(48.)).max_w(px(200.))
                .accessibility_label(hint.clone()).tooltip(move |_,cx| cx.new(|_| StatusHint(hint.clone(),forced)).into())
                .focus_visible(|s| s.underline()).capture_any_mouse_down(|_,window,_| window.prevent_default())
                .on_click(move |_,window,cx| insert_token(&target,&token,false,window,cx))
                .when(image, |button| button.child(gpui::img(file).size(px(MEDIA_THUMB_SIZE)).rounded(px(10.))
                    .object_fit(gpui::ObjectFit::Cover).with_fallback(|| div().child("▧").into_any_element())))
                .when(!image, |button| button.child(div().px_2().truncate().child(name.to_owned())));
            let remove_key = ElementId::from(format!("group-remove-{path}"));
            let remove = Button::new(remove_key.clone()).disabled(!self.enabled).cursor_pointer().w(px(26.)).h(px(44.)).flex_none()
                .focus_visible(|s| s.underline()).accessibility_label(format!("{} · {name}",tr("移除")))
                .capture_any_mouse_down(|_,window,_| window.prevent_default()).child("×");
            let (remove, gain) = style::feedback(remove,remove_key,epoch,self.enabled,p,window,cx);
            let path = path.clone();
            let room = id.to_owned();
            let remove = remove.text_color(rgb(p.colors().text).blend(rgb(crate::theme::Role::Alert.rgb()).opacity(gain)))
                .on_click(cx.listener(move |panel,_,_,cx| {
                    if let Some(draft) = panel.rooms.drafts.get_mut(&room) {
                        draft.attachments.retain(|p| p != &path);
                        draft.clipboard.retain(|image| image.0 != path);
                    }
                    cx.notify();
                }));
            strip = strip.child(style::selection_feedback(chip,key,epoch,self.enabled,13.,p,window,cx)
                .child(reference).child(remove).with_images());
        }
        Some(div().w_full().min_w_0().flex_none().child(strip))
    }
}

#[test]
fn pasted_files_keep_unicode_spaces_and_mixed_prose_intact() {
    let root = std::env::temp_dir();
    let file = root.join("图 1.png");
    let uri = url::Url::from_file_path(&file).unwrap();
    assert_eq!(pasted_paths(&format!("\"{}\"\r\n{uri}",root.display())), Some(vec![root,file]));
    assert!(pasted_paths(&format!("{uri}\n这是说明")).is_none());
}
