//! Inline images in user bubbles and expanded tool details.
use std::sync::Arc;

use gpui::{AnyElement, Div, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderImage, Rgba, Role,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, div, img, prelude::FluentBuilder, px, relative, rgb};

use crate::controls::content_glass::{SurfaceLevel, surface};

pub(crate) use super::image_viewer::Original;

const PREVIEW_RADIUS: f32 = 9.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Strip {
    pub(crate) original: Option<Original>,
    slots: Arc<[(u64, Option<Arc<RenderImage>>)]>,
    sizes: Arc<[Option<(u32, u32)>]>,
    omitted: u64,
}

impl Strip {
    pub(crate) fn new(slots: impl Iterator<Item = (u64, Option<Arc<RenderImage>>)>, omitted: u64) -> Self {
        Self { original: None, slots: slots.collect(), sizes: Arc::default(), omitted }
    }

    pub(crate) fn placeholders(images: &oneiron_native_dev::history_projection::ProjectedUserImages) -> Self {
        Self { original: None, slots: images.items.iter().map(|i| (i.part_index, None)).collect(),
            sizes: images.items.iter().map(|i| i.size).collect(), omitted: images.omitted }
    }

    fn size(&self, index: usize) -> Option<(u32, u32)> {
        self.slots[index].1.as_ref().map(|image| {
            let size = image.size(0);
            (size.width.0 as u32, size.height.0 as u32)
        }).or_else(|| self.sizes.get(index).copied().flatten())
    }

    pub(super) fn same_layout(&self, other: &Self) -> bool {
        self.omitted == other.omitted && self.slots.len() == other.slots.len()
            && (0..self.slots.len()).all(|i| self.size(i) == other.size(i))
    }

    pub(super) fn images(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.slots.iter().filter_map(|(_, thumbnail)| thumbnail.as_ref())
    }
}

pub(super) fn render(key: Option<u64>, index: usize, strip: &Strip, foreground: Rgba, forced: bool) -> impl gpui::IntoElement {
    let outline = forced.then(|| rgb(0xffffff));
    div().id(key.map_or(("send-image-strip", index as u64), |key| ("history-image-strip", key))).role(Role::Group).aria_label(crate::i18n::tr("消息中的图像"))
        .flex().flex_wrap().items_start().min_w(px(0.)).gap(px(7.))
        .children(strip.slots.iter().enumerate().map(|(index, (part, image))| {
            tile(*part, index + 1, image.as_ref(), strip.size(index), strip.original.clone(), !strip.sizes.is_empty(), foreground, outline)
        }))
        .when(strip.omitted > 0, |d| d.child(div().w_full().text_size(px(12.)).line_height(px(16.))
            .text_color(foreground).child(crate::tr_format!("另有 {} 张图像未显示", "{} more images hidden", strip.omitted))))
}

fn tile(part: u64, number: usize, image: Option<&Arc<RenderImage>>, size: Option<(u32, u32)>, original: Option<Original>, pending: bool, foreground: Rgba, outline: Option<Rgba>) -> impl gpui::IntoElement {
    let alt = crate::tr_format!("消息图像 {number}", "Message image {number}");
    let tile = preview_frame(outline).id(("history-image", part)).role(Role::Image).flex_none();
    if let Some((w, h)) = size {
        let (w, h) = (w as f32, h as f32);
        let width = w.min(460.).min(340. * w / h);
        tile.aria_label(alt).w(px(width)).aspect_ratio(w / h)
            .when_some(image, |tile, image| tile.cursor_pointer()
                .on_click(super::image_viewer::enlarge_part(image.clone(), original, part)).child(preview_image(image)))
    } else if pending {
        tile.aria_label(alt).w(px(134.)).h(px(42.))
    } else {
        let label = crate::tr_format!("{alt}不可用", "{alt} unavailable");
        tile.aria_label(label.clone()).w(px(134.)).h(px(42.))
            .flex().items_center().justify_center().px(px(5.))
            .child(div().truncate().text_size(px(12.)).line_height(px(16.)).text_color(foreground).child(label))
    }
}

fn preview_frame(outline: Option<Rgba>) -> Div {
    div().relative().min_w(px(0.)).max_w(relative(1.))
        .rounded(px(PREVIEW_RADIUS)).overflow_hidden()
        .when_some(outline, |d, ink| d.border_1().border_color(ink))
}

fn preview_image(image: &Arc<RenderImage>) -> impl IntoElement + use<> {
    img(image.clone()).absolute().inset_0().size_full().rounded(px(8.)).object_fit(ObjectFit::Contain)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolSlot {
    pub part_index: u64,
    pub dimensions: Option<(u64, u64)>,
    pub thumbnail: Option<Arc<RenderImage>>,
    pub pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolStrip {
    pub(crate) original: Option<Original>,
    slots: Arc<[ToolSlot]>,
    notice: Option<SharedString>,
    inline_result: Option<(String, String)>,
}

impl ToolStrip {
    pub(crate) fn new(slots: impl Iterator<Item = ToolSlot>, notice: Option<String>) -> Option<Self> {
        let slots: Arc<[_]> = slots.collect();
        let notice = notice.filter(|s| !s.is_empty()).map(SharedString::from);
        (!slots.is_empty() || notice.is_some()).then_some(Self { original: None, slots, notice, inline_result: None })
    }

    pub(crate) fn inline(assistant: &str, result: &str, images: &crate::backend_chat::HistoryUserImages) -> Option<Self> {
        let mut strip = Self::new(images.items.iter().map(|item| {
            let dimensions = item.thumbnail.as_ref().map(|image| {
                let size = image.size(0);
                (size.width.0 as u64, size.height.0 as u64)
            });
            ToolSlot { part_index: item.part_index, dimensions, thumbnail: item.thumbnail.clone(), pending: false }
        }), (images.omitted > 0).then(|| crate::tr_format!("另有 {} 张图像未显示", "{} more images hidden", images.omitted)))?;
        strip.inline_result = Some((assistant.to_owned(), result.to_owned()));
        Some(strip)
    }

    pub(super) fn inline_result(&self) -> Option<&(String, String)> { self.inline_result.as_ref() }

    pub(super) fn render(&self, id: SharedString, foreground: Rgba, forced: bool,
        mut track: impl FnMut(&Arc<RenderImage>),
    ) -> AnyElement {
        let outline = forced.then(|| rgb(0xffffff));
        let mut grid = div().w_full().min_w_0().flex().flex_wrap().items_start().gap(px(10.));
        for (index, slot) in self.slots.iter().enumerate() {
            let alt = crate::tr_format!("工具结果预览 {}", "Tool result preview {}", index + 1);
            let frame = preview_frame(outline).w_full().h(px(200.)).id("frame")
                .when(forced, |frame| frame.bg(rgb(0x000000)))
                .when(!forced && (slot.thumbnail.is_some() || !slot.pending || self.inline_result.is_some()),
                    |frame| frame.child(surface(SurfaceLevel::Raised, PREVIEW_RADIUS)));
            let frame = if let Some(image) = &slot.thumbnail {
                track(image);
                frame.role(Role::Image).aria_label(alt).cursor_pointer()
                    .on_click(super::image_viewer::enlarge_part(image.clone(), self.original.clone(), slot.part_index)).child(preview_image(image))
            } else if slot.pending && self.inline_result.is_none() {
                frame.role(Role::Image).aria_label(alt)
            } else {
                let status = if self.inline_result.is_some() { crate::tr_format!("{alt}不可用", "{alt} unavailable") }
                    else { crate::i18n::tr("预览加载失败，请查看工具输出中的原图路径。").into() };
                frame.flex().items_center().justify_center().px(px(12.))
                    .child(div().min_w_0().text_center().text_size(px(12.)).child(status))
            };
            let caption = div().mt(px(5.)).h(px(18.)).line_height(px(18.)).text_size(px(11.))
                .when_some(slot.dimensions, |d, (w, h)| d.child(crate::tr_format!("{w} × {h} · 预览", "{w} × {h} · Preview")));
            // The fixed frame participates in the same measured layout for
            // pending, failed and ready slots; pixels never supply geometry.
            grid = grid.child(div().id(("tool-result-image", slot.part_index))
                .w(px(224.)).min_w_0().max_w(relative(1.)).flex_grow(1.).flex().flex_col()
                .child(frame).child(caption));
        }
        div().id(id).role(Role::Group).aria_label(crate::i18n::tr("工具结果图片预览"))
            .w_full().min_w_0().mt(px(8.)).mb(px(4.)).text_color(foreground)
            .when(!self.slots.is_empty(), |d| d.child(grid))
            .when_some(self.notice.clone(), |d, notice| d.child(div().mt(px(6.))
                .text_size(px(12.)).line_height(px(18.)).child(notice)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::content_glass::{Frame, collect};
    use gpui::{AnyWindowHandle, AppContext, Bounds, Context, Pixels, Render, Window, WindowOptions};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn layout_slots_match_pixels_only_at_the_reserved_size() {
        use oneiron_native_dev::history_projection::{ProjectedUserImage, ProjectedUserImages};
        let slots = Strip::placeholders(&ProjectedUserImages { omitted: 0,
            items: vec![ProjectedUserImage { part_index: 2, size: Some((512, 180)), thumbnail: None }] });
        let loaded = |w, h| Strip::new(std::iter::once((2, Some(Arc::new(RenderImage::new([
            image::Frame::new(image::RgbaImage::new(w, h))
        ]))))), 0);
        assert!(slots.same_layout(&loaded(512, 180)));
        assert!(!slots.same_layout(&loaded(180, 512)));
        assert!(slots.images().next().is_none());
    }

    struct Preview { frame: Frame, forced: bool, tracked: bool, strip: ToolStrip, extent: Rc<Cell<Bounds<Pixels>>> }

    impl Render for Preview {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut tracked = false;
            let tile = self.strip.render("tool-images".into(), rgb(0xffffff), self.forced, |_| tracked = true);
            self.tracked = tracked;
            let extent = self.extent.clone();
            collect(div().size_full().child(tile).on_children_prepainted(move |children, _, _| extent.set(children[0])),
                self.frame.clone(), true)
        }
    }

    #[test]
    fn tool_frame_glass_keeps_geometry_and_tracks_only_ready_previews() {
        gpui_platform::headless().run(|cx| {
            let frame = Frame::default();
            let slot = ToolSlot { part_index: 1, dimensions: Some((2, 3)), thumbnail: None, pending: true };
            let strip = |slot| ToolStrip::new(std::iter::once(slot), None).unwrap();
            let window = cx.open_window_sync(WindowOptions::default(), |_, cx| cx.new(|_| Preview {
                frame: frame.clone(), forced: false, tracked: false, strip: strip(slot.clone()), extent: Rc::default(),
            })).unwrap();
            AnyWindowHandle::from(window).update(cx, |view, window, cx| {
                let view = view.downcast::<Preview>().ok().unwrap();
                window.draw(cx).clear(cx);
                assert!(frame.borrow().surfaces.is_empty(), "pending preview has no empty glass face");
                let extent = view.read(cx).extent.get();
                assert!(extent.size.height > px(200.));
                assert!(!view.read(cx).tracked);

                let ready = Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::new(2, 3))]));
                for (forced, thumbnail) in [(false, None), (false, Some(ready.clone())), (true, Some(ready))] {
                    let has_thumbnail = thumbnail.is_some();
                    view.update(cx, |preview, cx| {
                        preview.strip = strip(ToolSlot { thumbnail, pending: false, ..slot.clone() });
                        preview.forced = forced;
                        cx.notify();
                    });
                    window.draw(cx).clear(cx);
                    assert_eq!(view.read(cx).tracked, has_thumbnail);
                    assert_eq!(view.read(cx).extent.get(), extent, "preview state preserves the original layout slot");
                    let faces = &frame.borrow().surfaces;
                    assert_eq!(faces.len(), usize::from(!forced));
                    if !forced {
                        assert_eq!(faces[0].1, SurfaceLevel::Raised);
                        assert_eq!(faces[0].0.surface.corner_radius, PREVIEW_RADIUS);
                    }
                }
            }).unwrap();
            cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
        });
    }
}
