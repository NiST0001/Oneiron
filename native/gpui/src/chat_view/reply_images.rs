//! Local previews from the same Markdown tree as the displayed reply.
use gpui::{AnyImageCache, App, Div, Entity, ImageCacheProvider, ObjectFit, RetainAllImageCache,
    StyledImage, Window, div, img, prelude::*, px};
use gpui_base::text::markdown_ast::Node;
use oneiron_native_dev::image_attachment::image_attachment_mime;
use std::{cell::{Cell, RefCell}, collections::HashMap, path::{Path, PathBuf}, rc::Rc, time::SystemTime};
use url::Url;

// Row elements disappear on scroll. Keep the GPUI decoder and its in-flight
// request with the route instead; only check file changes on a fresh mount.
#[derive(Clone, Default)]
pub(super) struct Cache(Rc<RefCell<HashMap<PathBuf, Rc<Picture>>>>,
    Rc<RefCell<Option<(PathBuf, Rc<Picture>)>>>);

struct Picture {
    pixels: Entity<RetainAllImageCache>,
    stamp: Cell<Option<Option<(SystemTime, u64)>>>,
    checking: Cell<bool>,
}

impl Cache {
    fn create(cx: &mut App) -> Rc<Picture> {
        Rc::new(Picture {
            pixels: RetainAllImageCache::new(cx), stamp: Cell::new(None), checking: Cell::new(false),
        })
    }

    pub(super) fn park(&self) { self.1.borrow_mut().take(); }

    // Speculative decodes stay outside the route cache until actually mounted.
    pub(super) fn warm(&self, path: PathBuf, window: &mut Window, cx: &mut App) {
        if self.0.borrow().contains_key(&path) || self.1.borrow().as_ref().is_some_and(|(p, _)| p == &path) { return; }
        let picture = Self::create(cx);
        picture.pixels.update(cx, |cache, cx| { let _ = cache.load(&path.clone().into(), window, cx); });
        *self.1.borrow_mut() = Some((path, picture));
    }

    fn picture(&self, path: &Path, cx: &mut App) -> Rc<Picture> {
        if let Some(hit) = self.0.borrow().get(path) { return hit.clone(); }
        let picture = self.1.borrow_mut().take_if(|(p, _)| p == path)
            .map_or_else(|| Self::create(cx), |(_, picture)| picture);
        self.0.borrow_mut().insert(path.to_owned(), picture.clone());
        picture
    }
}

struct Mounted(Cache, PathBuf);

impl ImageCacheProvider for Mounted {
    fn provide(&mut self, window: &mut Window, cx: &mut App) -> AnyImageCache {
        let picture = self.0.picture(&self.1, cx);
        let key = ("reply-picture-cache", picture.pixels.entity_id());
        window.with_global_id(key.into(), |id, window| {
            window.with_element_state(id, |mounted: Option<()>, window| {
                if mounted.is_none() && !picture.checking.replace(true) {
                    let path = self.1.clone();
                    let weak = Rc::downgrade(&picture);
                    window.spawn(cx, async move |cx| {
                        let stamp = cx.background_executor().spawn(async move {
                            let file = path.metadata().ok()?;
                            Some((file.modified().ok()?, file.len()))
                        }).await;
                        let Some(picture) = weak.upgrade() else { return; };
                        picture.checking.set(false);
                        if picture.stamp.replace(Some(stamp)).is_some_and(|old| old != stamp) {
                            let _ = cx.update(|window, cx| {
                                picture.pixels.update(cx, |cache, cx| cache.clear(window, cx));
                                window.refresh();
                            });
                        }
                    }).detach();
                }
                ((), ())
            });
        });
        picture.pixels.clone().into()
    }
}

#[derive(Default)]
pub(super) struct Images(Vec<String>);

impl Images {
    pub(super) fn is_empty(&self) -> bool { self.0.is_empty() }

    pub(super) fn collect(&mut self, node: &Node, definitions: &HashMap<&str, &str>) {
        match node {
            Node::Image(image) => self.push(&image.url),
            Node::Link(link) => {
                self.push(&link.url);
                for child in &link.children {
                    if matches!(child, Node::Image(_) | Node::ImageReference(_)) {
                        self.collect(child, definitions);
                    }
                }
            }
            Node::ImageReference(image) => {
                if let Some(url) = definitions.get(image.identifier.as_str()) { self.push(url); }
            }
            Node::LinkReference(link) => {
                if let Some(url) = definitions.get(link.identifier.as_str()) { self.push(url); }
            }
            Node::InlineCode(code) => self.push_path(&code.value),
            Node::Text(text) => {
                for word in text.value.split(|c: char| c.is_whitespace() || "，。；：、！？（）【】‘’“”".contains(c)) {
                    self.push_path(word.trim_matches(&['(', ')', '[', ']', '<', '>', '"', '\'', ',', ';'][..]).trim_end_matches('.'));
                }
            }
            _ => {
                if let Some(children) = node.children() {
                    for child in children { self.collect(child, definitions); }
                }
            }
        }
    }

    // A filename in prose or inline code can just be an example. Markdown
    // destinations above are explicit and can still name a file in the cwd.
    fn push_path(&mut self, value: &str) {
        if value.contains(['/', '\\']) { self.push(value); }
    }

    fn push(&mut self, value: &str) {
        let path = value.split(['?', '#']).next().unwrap_or_default();
        if matches!(image_attachment_mime(path), Some(mime) if !matches!(mime, "image/avif" | "image/heic")) {
            self.0.push(value.to_owned());
        }
    }

    pub(super) fn append(&self, body: Div, cwd: &str, measure: bool, cache: &Cache) -> Div {
        body.children(self.paths(cwd).into_iter().enumerate().map(|(slot, path)| {
            // Keep the same extent during anchor measurement, loading and playback.
            let frame = div().w(px(480.)).max_w_full().h(px(300.)).flex_none().overflow_hidden();
            if measure { return frame.into_any_element(); }
            let label = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            frame.image_cache(Mounted(cache.clone(), path.clone()))
                .id(("reply-image-frame", slot)).cursor_pointer()
                .on_click(super::image_viewer::enlarge(path.clone()))
                .child(img(path).id(("reply-picture", slot)).size_full().object_fit(ObjectFit::Contain)
                    .with_fallback(move || div().child(crate::tr_format!("无法预览：{label}", "Preview unavailable: {label}")).into_any_element()))
                .into_any_element()
        }))
    }

    pub(super) fn paths(&self, cwd: &str) -> Vec<PathBuf> {
        if self.0.is_empty() { return Vec::new(); }
        let base = Url::from_directory_path(cwd).ok();
        let mut paths = Vec::new();
        for value in &self.0 {
            let raw = value.strip_prefix("sandbox:").unwrap_or(value);
            if raw.starts_with("//") || raw.starts_with(r"\\") { continue; }
            let path = if Path::new(raw).is_absolute() && (cfg!(windows) || !raw.contains(['%', '?', '#'])) {
                PathBuf::from(raw)
            } else {
                let url = if Path::new(raw).is_absolute() {
                    Url::parse(&format!("file://{raw}"))
                } else {
                    Url::options().base_url(base.as_ref()).parse(raw)
                };
                let Ok(url) = url else { continue };
                if url.scheme() != "file" || url.host_str().is_some() { continue; }
                let Ok(path) = url.to_file_path() else { continue };
                path
            };
            if !paths.contains(&path) { paths.push(path); }
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::super::native_markdown_blocks::OwnedBlocks;

    #[cfg(target_os = "linux")]
    #[test]
    fn reply_image_cache_survives_unmount_and_is_scoped_to_the_route() {
        use super::*;
        struct Probe(Option<Cache>, Option<Cache>);
        impl gpui::Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                if let Some(cache) = self.1.take() {
                    return div().child(gpui::canvas(move |_, window, cx| {
                        cache.warm(concat!(env!("CARGO_MANIFEST_DIR"), "/icons/lily.png").into(), window, cx);
                    }, |_, _, _, _| {}).size_full());
                }
                let Some(cache) = &self.0 else { return div(); };
                Images(vec![concat!(env!("CARGO_MANIFEST_DIR"), "/icons/lily.png").into()])
                    .append(div(), "/", false, cache)
            }
        }
        gpui_platform::headless().run(|cx| {
            gpui_base::init(cx);
            let route = Cache::default();
            let other = Cache::default();
            let win = cx.open_window_sync(Default::default(), |_, cx| cx.new(|_| Probe(None, Some(route.clone())))).unwrap();
            let draw = |cache, cx: &mut App| win.update(cx, |view, window, _| {
                view.0 = cache;
                window.refresh();
            }).and_then(|_| gpui::AnyWindowHandle::from(win).update(cx, |_, w, cx| w.draw(cx).clear(cx))).unwrap();
            let id = |cache: &Cache| cache.0.borrow().values().next().unwrap().pixels.entity_id();
            draw(None, cx);
            assert!(route.0.borrow().is_empty());
            let warm = route.1.borrow().as_ref().unwrap().1.pixels.entity_id();
            draw(Some(route.clone()), cx);
            let first = id(&route);
            assert_eq!(first, warm);
            assert!(route.1.borrow().is_none());
            draw(None, cx);
            draw(Some(other.clone()), cx);
            assert_ne!(id(&other), first);
            draw(Some(route.clone()), cx);
            assert_eq!(id(&route), first);
            cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
        });
    }

    #[test]
    fn filenames_in_prose_are_not_image_requests() {
        let mut body = OwnedBlocks::default();
        let root = std::env::current_dir().unwrap();
        let cwd = root.to_str().unwrap();
        body.update("素材显示名是“天空.png”，实际文件名是“a.png”。另见 `example.jpg` 和 demo.gif");
        assert!(body.images.paths(cwd).is_empty());
        body.update("![图](天空.png) [查看](a.png) `./example.jpg` 和 ./demo.gif");
        assert_eq!(body.images.paths(cwd), ["天空.png", "a.png", "example.jpg", "demo.gif"].map(|s| root.join(s)));
    }

    #[test]
    fn reply_paths_follow_markdown_and_skip_remote_images_and_code_blocks() {
        let mut body = OwnedBlocks::default();
        body.update("![图](art/a%20b.png) [动图][g] `art/a b.png`\n\n结果：art/动画.webp。\n\n[g]: ./art/movie.gif\n\n```\nexample.png\n```\n\n[远程](https://example.org/x.png) ![](//example.org/y.gif)");
        let root = std::env::current_dir().unwrap();
        assert_eq!(body.images.paths(root.to_str().unwrap()), [root.join("art/a b.png"), root.join("art/movie.gif"), root.join("art/动画.webp")]);
        let absolute = root.join("movie.gif");
        body.update(&format!("`{}` [查看]({})", absolute.display(), url::Url::from_file_path(&absolute).unwrap()));
        assert_eq!(body.images.paths(""), [absolute]);
        body.update("完成");
        assert!(body.images.paths(root.to_str().unwrap()).is_empty());
    }
}
