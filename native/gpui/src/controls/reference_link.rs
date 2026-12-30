//! Keep the editor's plain text, selection, IME and undo stack intact.
use gpui::{prelude::*, AnyElement, App, AvailableSpace, Bounds, ElementId, Entity, ImageSource, ObjectFit, Pixels,
    StyledImage, Window, canvas, div, img, px, rgb};
use gpui_base::input::{InputBaseState, InputModeKind};
#[cfg(test)]
use gpui_base::input::TextareaState;
use std::{ops::Range, rc::Rc};

#[derive(Clone)]
pub(crate) struct Link {
    pub id: String,
    pub title: String,
    pub image: Option<ImageSource>,
}

impl Render for Link {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let glass = crate::glass_window::RootView::deferred_layer(window, cx, 11., None);
        gpui_base::Tooltip::new("reference-preview").relative().rounded(px(11.)).p_2().flex().flex_col().gap_1()
            .w(px(224.).min(window.viewport_size().width)).overflow_hidden().children(glass)
            .when_some(self.image.clone(), |d, src| d.child(img(src).object_fit(ObjectFit::Contain).w_full().h(px(154.))))
            .child(div().truncate().text_color(rgb(0xffffff)).child(self.title.clone()))
    }
}

impl Link {
    pub fn decorate<E: StatefulInteractiveElement + Styled>(&self, element: E) -> E {
        let tip = self.clone();
        element.cursor_pointer().tooltip(move |_, cx| cx.new(|_| tip.clone()).into())
    }
}

// A wrapped marker occupies disjoint runs. A single bounding box would cover
// unrelated text on both sides. Base reports byte offsets in window space.
fn runs<M: InputModeKind>(input: &InputBaseState<M>, range: Range<usize>) -> Vec<Bounds<Pixels>> {
    // GPUI Base publishes both bounds during prepaint. The visible rows already
    // include vertical scrolling; the caret popup offset only carries horizontal scroll.
    let clip = input.input_bounds();
    let Some(height) = input.line_height() else { return vec![] };
    if range.end > input.text().len() { return vec![]; }
    let Ok(text) = input.text().try_slice(range.clone()) else { return vec![] };
    if let Some(b) = input.range_to_bounds(&range) && b.size.height <= height * 1.5 {
        let b = b.intersect(&clip);
        return if b.size.width > px(0.) && b.size.height > px(0.) { vec![b] } else { vec![] };
    }
    let mut result = Vec::new();
    let mut start = range.start;
    for end in text.char_indices().skip(1).map(|(i, _)| range.start + i).chain([range.end]) {
        let Some(mut b) = input.range_to_bounds(&(start..end)) else { start = end; continue };
        let wrapped = b.size.height > height * 1.5;
        if !wrapped && end < range.end { continue; }
        if wrapped {
            b.size.height = height;
            b.size.width = clip.right() - b.left();
        }
        let b = b.intersect(&clip);
        if b.size.width > px(0.) && b.size.height > px(0.) { result.push(b); }
        start = end;
    }
    result
}

pub(crate) fn overlay<M: InputModeKind>(input: &Entity<InputBaseState<M>>, links: Vec<(Range<usize>, Link)>,
    open: impl Fn(&str, &mut Window, &mut App) + 'static) -> Option<AnyElement> {
    overlay_shared(input, links, open)
}

pub(crate) fn overlay_shared<M: InputModeKind>(input: &Entity<InputBaseState<M>>, links: impl AsRef<[(Range<usize>, Link)]> + 'static,
    open: impl Fn(&str, &mut Window, &mut App) + 'static) -> Option<AnyElement> {
    if links.as_ref().is_empty() { return None; }
    let input = input.clone();
    let open = Rc::new(open);
    Some(canvas(move |_, window, cx| {
        // Compare hitboxes with the final painted ranges, including newly visible rows.
        if !M::CODE_EDITOR && input.read(cx).text_bounds().is_none() { window.request_animation_frame(); }
        let mut parts = Vec::new();
        for (range, link) in links.as_ref() {
            for b in runs(input.read(cx), range.clone()) {
                let open = open.clone();
                let id = link.id.clone();
                let key = ElementId::NamedInteger(format!("ref-{:?}-{}-{id}", input.entity_id(), range.start).into(), parts.len() as u64);
                let mut el = link.decorate(div().id(key).w(b.size.width).h(b.size.height)
                    .when(!M::CODE_EDITOR, |d| d.border_b_1().border_color(rgb(crate::theme::Role::Text.rgb()))))
                    .on_click(move |event, window, cx| {
                        if super::primary_activation(event) {
                            cx.stop_propagation();
                            open(&id, window, cx);
                        }
                    }).into_any_element();
                el.layout_as_root(b.size.map(AvailableSpace::Definite), window, cx);
                el.prepaint_at(b.origin, window, cx);
                parts.push((el, b));
            }
        }
        (parts, input, links)
    }, |_, (parts, input, links), window, cx| {
        let underline = gpui::UnderlineStyle {
            thickness: px(1.), color: Some(rgb(crate::theme::Role::Text.rgb()).into()), wavy: true,
        };
        if M::CODE_EDITOR {
            let mut previous = parts.iter().map(|(_, b)| *b);
            let mut changed = false;
            for (range, _) in links.as_ref() {
                for b in runs(input.read(cx), range.clone()) {
                    changed |= previous.next() != Some(b);
                    window.paint_underline(gpui::point(b.left(), b.bottom() - px(3.)), b.size.width, &underline);
                }
            }
            if changed || previous.next().is_some() { window.request_animation_frame(); }
        }
        for (mut part, _) in parts { part.paint(window, cx); }
    }).absolute().inset_0().into_any_element())
}

#[test]
fn wrapped_link_click_preserves_the_editable_text() {
    use std::cell::Cell;
    use gpui::{AnyWindowHandle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    use gpui_base::input::EditorState;
    struct Editor(Entity<TextareaState>, Entity<EditorState>, Rc<Cell<usize>>);
    const PREFIX: &str = "前文\n场景01";
    const TOKENS: [&str; 3] = ["@星港-49·基础", "@斯维特兰娜-冈察仁科·常服", "@程琅·程琅"];
    const MARK: &str = "@【long reference with multiple words#12345678】";
    impl Render for Editor {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let link = Link { id: "a".into(), title: "sample".into(), image: None };
            let text = self.1.read(cx).value();
            let links = TOKENS.into_iter().chain([MARK]).filter_map(|token| {
                let start = text.find(token)?;
                Some((start..start + token.len(), link.clone()))
            }).collect();
            let clicks = self.2.clone();
            let open = move |id: &str, _: &mut Window, _: &mut App| {
                assert_eq!(id, "a"); clicks.set(clicks.get()+1);
            };
            div().w(px(160.)).flex().flex_col()
                .child(div().relative().child(gpui_base::input::Textarea::new(&self.0))
                    .children(overlay(&self.0, vec![(0..MARK.len(), link.clone())], open.clone())))
                .child(div().relative().h(px(250.)).child(gpui_base::input::Editor::new(&self.1))
                    .children(overlay(&self.1, links, open)))
        }
    }
    gpui_platform::headless().run(|cx| {
        gpui_base::init(cx);
        let mut state = None;
        let clicks = Rc::new(Cell::new(0));
        let win = cx.open_window_sync(Default::default(), |window, cx| {
            let input = cx.new(|cx| oneiron_native_dev::scroll::textarea(window, cx).auto_grow(1, 10).default_value(format!("{MARK} after")));
            let source = cx.new(|cx| EditorState::new(window, cx).soft_wrap(true).default_value(format!("{PREFIX}{MARK} after")));
            state = Some((input.clone(), source.clone()));
            let view = cx.new(|_| Editor(input, source, clicks.clone()));
            cx.new(|cx| gpui_base::Root::new(view, window, cx))
        }).unwrap();
        AnyWindowHandle::from(win).update(cx, |_, w, cx| {
            let (input, source) = state.unwrap();
            for _ in 0..2 { w.refresh(); w.draw(cx).clear(cx); }
            let click = |w: &mut Window, cx: &mut App, position| {
                let button = MouseButton::Left;
                w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, ..Default::default() }), cx);
                w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { position, button, click_count:1, ..Default::default() }), cx);
                w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { position, button, click_count:1, ..Default::default() }), cx);
            };
            for parts in [runs(input.read(cx), 0..MARK.len()), runs(source.read(cx), PREFIX.len()..PREFIX.len()+MARK.len())] {
                assert!(parts.len() >= 2, "{parts:?}");
                click(w, cx, parts.last().unwrap().center());
            }
            assert_eq!(clicks.get(), 2);
            assert_eq!(source.read(cx).value().as_ref(), format!("{PREFIX}{MARK} after"));
            assert_eq!(input.read(cx).value().as_ref(), format!("{MARK} after"));

            let line = "众人鱼贯进入@星港-49·基础 ，@斯维特兰娜-冈察仁科·常服 和@程琅·程琅 进入驾驶室。";
            let value = format!("{}{line}\n{}", "前文\n".repeat(63), "后文\n".repeat(10));
            source.update(cx, |s, cx| s.set_value(value.clone(), w, cx));
            w.refresh(); w.draw(cx).clear(cx);
            source.update(cx, |s, cx| s.set_scroll_offset(gpui::point(px(0.), -s.line_height().unwrap() * 63.), cx));
            for _ in 0..3 { w.refresh(); w.draw(cx).clear(cx); }
            for (i, token) in TOKENS.into_iter().enumerate() {
                let state = source.read(cx);
                let start = value.find(token).unwrap();
                let parts = runs(state, start..start + token.len());
                assert!(!parts.is_empty(), "missing {token} on scrolled row 64");
                let position = parts.last().unwrap().center();
                let hit = state.index_for_mouse_position(position).0;
                assert!((start..start + token.len()).contains(&hit), "{token}: {start} vs {hit}");
                click(w, cx, position);
                assert_eq!(clicks.get(), 3 + i, "{token}");
            }
        }).unwrap();
        cx.to_async().spawn(async |cx| { cx.update(|cx| cx.quit()); }).detach();
    });
}
