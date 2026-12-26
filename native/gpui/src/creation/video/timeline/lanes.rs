//! Visible track headers, clips and markers on the same snapped row grid.
use super::*;
use gpui::img;

fn frame_preview_size(lane_height: f32) -> (f32, f32) {
    let height = lane_height - 7. - 4.;
    (height * 16. / 9., height)
}

#[derive(Clone, Copy)]
struct Lane {
    clip: Bounds<Pixels>,
    height: f32,
    rate: f64,
    scale: f64,
}

impl Lane {
    fn intersects(self, x: f32, y: f32, w: f32, h: f32) -> bool {
        px(x) < self.clip.right() && px(x + w) > self.clip.left()
            && px(y) < self.clip.bottom() && px(y + h) > self.clip.top()
    }
}

impl CreationPanel {
    fn video_block(&mut self, row: &Value, block: &Value, lane: Lane,
        window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let track = if ai(block) { block } else { row };
        let clip = (!ai(block)).then_some(block);
        let bounds = block_bounds(block, lane.scale, lane.height);
        let left = bounds.left().as_f32();
        let width = bounds.size.width.as_f32();
        let height = bounds.size.height.as_f32();
        if !lane.intersects(left, 3., width, height) { return None; }
        let key = id(block);
        let target = |edge| Target::Block { clip: clip.map(|c| id(c).to_owned()), edge };
        let selection = &self.form[CLIPS]["ids"];
        let sweep = self.video.drag.as_ref().filter(|d| matches!(d.target, Target::Marquee { area: Some(_), .. }));
        let selected = sweep.map_or_else(|| rows(selection).iter().any(|value| value == key), |d| d.ids.iter().any(|k| k == key));
        let active = selected || (sweep.is_none() && !selection.is_array() && self.video.track == id(track) && contains(block, self.video.cursor));
        let ink = self.palette.colors();
        let color = if active { ink.accent } else if audio(track) { ink.warm } else { ink.text };
        let source = match clip {
            Some(c) => c["assetId"].as_str(),
            None if audio(track) && track["preview"] != true => track["selectedId"].as_str(),
            None => None,
        };
        let asset = source.and_then(|key| find(&self.data["project"]["assets"], key)).cloned();
        let thumb = asset.as_ref().and_then(|a| self.clip_thumb(track, block, a, width, height, window, cx));
        let wave = asset.as_ref().and_then(|a| self.audio_waveform(track, clip, a, lane.rate, height, color));
        let title_height = if ai(track) && wave.is_some() { 18. } else { 20. };
        let title_left = left.max(lane.clip.left().as_f32());
        let title_width = (left + width).min(lane.clip.right().as_f32()) - title_left;
        let name = clip_name(block, asset.as_ref(), row);
        let paired = audio(row) && self.generated_sound(block);
        let link = if paired { crate::i18n::tr("AI 原声 · ") } else if block["link"].is_string() { crate::i18n::tr("联 · ") }
            else if ai(block) && asset.is_some() { "AI · " } else { "" };
        let adjusting = self.video.drag.as_ref().and_then(|drag| match &drag.target {
            Target::Mark(field, clip) if clip == key && drag.target.clip_handle() => Some(*field),
            _ => None,
        });
        let timing = if ai(block) { crate::tr_format!("{} 秒", "{} s", ai_seconds(duration(block), lane.rate, true)) }
            else { crate::tr_format!("{:.3} s · {} 帧", "{:.3} s · {} frames", duration(block) as f64 / lane.rate, duration(block)) };
        let two_lines = height >= 40. && !ai(track) && wave.is_none();
        let mut title = format!("{link}{name}");
        if !two_lines { title.push_str(&format!(" · {timing}")); }
        if let Some(field) = adjusting {
            title = if field == "volume" {
                format!("×{:.2}", block[field].as_f64().unwrap_or(1.))
            } else {
                crate::tr_format!("{} 帧", "{} frames", drag::fade_length(block, field))
            };
        }
        let text = |size| div().ml(px(title_left - left)).w(px(title_width)).truncate().px(px(12.))
            .text_size(type_px(size)).line_height(px(title_height));
        let face = ElementId::from(format!("video-block-{}-{key}", id(track)));
        let enabled = self.ready() && row["locked"] != true && !row["linkedTrackId"].is_string();
        let mut content = div().relative().w_full().h(px(height)).flex().flex_col().justify_center().overflow_hidden();
        if self.palette != NativePalette::Contrast
            && let Some(entry) = thumb
            && let Some(file) = entry.file.as_deref()
            && entry.count > 0 && !entry.order.is_empty() {
            let tile_h = height;
            let tile_w = (tile_h * 16. / 9.).max(1.);
            let tiles = ((width / tile_w).ceil() as usize).max(1);
            let sheet_width = tile_w * entry.count as f32;
            let mut strip = div().absolute().inset_0().flex().overflow_hidden().opacity(0.52);
            for i in 0..tiles {
                let tile = entry.order.get(i % entry.order.len()).copied().unwrap_or(0);
                strip = strip.child(div().relative().h(px(height)).w(px(tile_w)).flex_none().overflow_hidden()
                    .child(img(std::path::Path::new(file)).absolute().top_0().left(px(-(tile as f32) * tile_w))
                        .h(px(tile_h)).w(px(sheet_width))));
            }
            content = content.child(strip);
        }
        if ai(track) {
            if !audio(track) && rows(&track["frames"]).is_empty() && track["preview"] != true
                && let Some(asset) = find(&self.data["project"]["assets"], label(&track["selectedId"])) {
                let (w, h) = frame_preview_size(lane.height);
                content = content.child(self.thumb(label(&asset["thumbnail"]), w.min(width), h).absolute().left_0().top(px(2.)));
            }
            content = self.video_marks(content, track, lane, enabled, window, cx);
        }
        let body = self.time_grab(content,
            id(track), target(Edge::Body), cx).id(face.clone()).rounded(px(7.))
            .cursor(match self.video.desk.pointer {
                Pointer::Cut if enabled => gpui::CursorStyle::Crosshair,
                Pointer::Ripple if enabled && clip.is_some() => gpui::CursorStyle::ResizeLeftRight,
                _ => gpui::CursorStyle::PointingHand,
            })
            .when(self.palette == NativePalette::Contrast, |d| d.border_1().border_color(rgb(color)))
            .when(active, |d| d.child(div().absolute().top_0().left_0().w_full().h(px(2.)).bg(rgb(color))))
            .child(text(14.).text_color(rgb(color)).when(selected, |d| d.child("✓ ")).child(title)
                .when(ai(track) && wave.is_none(), |d| d.absolute().left_0().top(px(2.))))
            .when(two_lines, |d| d.child(text(13.).text_color(rgb(ink.muted)).child(timing)))
            .children(wave)
            .children(drag::key_times(block).map(|at| x_at(at, lane.scale).round() as i64)
                .filter(|&x| lane.intersects(left + x as f32, height - 5., 3., 6.))
                .collect::<BTreeSet<_>>().into_iter().map(|x| {
                    div().absolute().left(px(x as f32)).bottom(px(1.)).w(px(3.)).h(px(6.))
                        .bg(rgb(ink.accent)).border_1().border_color(rgb(ink.text))
                }));
        let mut element = div().absolute().left(px(left)).top(px(3.)).w(px(width)).h(px(height))
            .child(style::selection_feedback(body, face, self.wire.scope().epoch, enabled, 7., self.palette, window, cx).with_images());
        // Keep both grips above the opening cut and any marks close to the edges.
        if !enabled || paired { return Some(element); }
        for (edge, side) in [(Edge::Head, "head"), (Edge::Tail, "tail")] {
            let grip_id = ElementId::from(format!("video-{side}-{}-{key}", id(track)));
            let grip = self.time_grab(div().absolute().top_0().h(px(height)).w(px((width * 0.25).min(12.)))
                .map(|d| if edge == Edge::Head { d.left_0() } else { d.right_0() })
                .flex().items_center().justify_center(), id(track), target(edge), cx)
                .id(grip_id.clone()).cursor(gpui::CursorStyle::ResizeLeftRight);
            let (grip, gain) = style::feedback(grip, grip_id, self.wire.scope().epoch, enabled, self.palette, window, cx);
            element = element.child(grip.child(div().w(px(3.)).h(gpui::relative(0.68)).rounded_full()
                .bg(rgb(color).opacity(if self.palette == NativePalette::Contrast { 1. } else { 0.62 + 0.38 * gain }))));
        }
        if clip.is_some() && width >= 32. && self.video.desk.pointer == Pointer::Select {
            let contrast = self.palette == NativePalette::Contrast;
            let epoch = self.wire.scope().epoch;
            let handle = |field| Target::Mark(field, key.to_owned());
            let ink = |gain: f32| rgb(color).opacity(if contrast { 1. } else { 0.66 + 0.34 * gain });
            // Keep a fixed grab point on each corner even when the ramps overlap.
            // Below the corner the original edge grip remains available for trims.
            for field in ["fadeIn", "fadeOut"] {
                let head = field == "fadeIn";
                let side = |d: Div| if head { d.left_0() } else { d.right_0() };
                let span = x_at(drag::fade_length(block, field), lane.scale);
                let token = ElementId::from(format!("video-{field}-{}-{key}", id(track)));
                let grip = self.time_grab(side(div().absolute().top_0().size(px(12.)))
                    .flex().items_center().justify_center(), id(track), handle(field), cx)
                    .id(token.clone()).cursor(gpui::CursorStyle::ResizeLeftRight)
                    .aria_label(crate::i18n::tr(if head { "淡入（帧）" } else { "淡出（帧）" }));
                let (grip, gain) = style::feedback(grip, token, epoch, true, self.palette, window, cx);
                if span > 0. {
                    element = element.child(side(div().absolute().top(px(if head { 3. } else { 7. })).w(px(span)).h(px(2.)))
                        .bg(ink(gain)).child(div().absolute().top(px(-2.)).w(px(2.)).h(px(6.)).bg(ink(gain))
                            .map(|d| if head { d.right_0() } else { d.left_0() })));
                }
                element = element.child(grip.child(div().size(px(8.)).rounded_full().bg(ink(gain))));
            }
            // Automation supersedes the scalar in the mixer. Leave keyed clips to
            // the curve editor rather than writing a value with no audible effect.
            if audio(row) && width >= 48. && rows(&block["animation"]["volume"]).is_empty() {
                let original = if adjusting == Some("volume") {
                    self.sequence().and_then(|seq| subject(seq, id(track))).and_then(|t| find(&t["clips"], key))
                } else { None };
                let max = drag::volume_scale(original.unwrap_or(block));
                let gain = block["volume"].as_f64().unwrap_or(1.).max(0.) / max;
                let y = 14. + (1. - gain as f32) * drag::volume_travel(height);
                let token = ElementId::from(format!("video-volume-{}-{key}", id(track)));
                let line = self.time_grab(div().absolute().left(px(12.)).right(px(12.)).top(px(y - 4.))
                    .h(px(8.)).flex().items_center(), id(track), handle("volume"), cx)
                    .id(token.clone()).cursor(gpui::CursorStyle::ResizeUpDown)
                    .aria_label(crate::i18n::tr("音量倍数"));
                let (line, hover) = style::feedback(line, token, epoch, true, self.palette, window, cx);
                element = element.child(line.child(div().w_full().h(px(2.)).bg(ink(hover))));
            }
        }
        Some(element)
    }

    fn clip_thumb(&mut self, track: &Value, block: &Value, asset: &Value, width: f32, height: f32,
        window: &mut Window, cx: &mut Context<Self>) -> Option<ThumbEntry> {
        if ai(track) || audio(track) || !self.ready() { return None; }
        if label(&asset["kind"]) == "image" {
            let file = asset["thumbnail"].as_str().filter(|path| !path.is_empty())?;
            return Some(ThumbEntry { file: Some(file.to_owned()), order: vec![0], count: 1, failed: false });
        }
        if label(&asset["kind"]) != "video" { return None; }
        let tile_h = height.max(1.);
        let tile_w = (tile_h * 16. / 9.).max(1.);
        let count = ((width / tile_w).ceil() as usize).clamp(1, 24);
        let (width_px, height_px) = (128u32, 72u32);
        let key = format!("{}:{}:{}:{}:{}:{}:{}x{}", id(asset), asset["updatedAt"], frame(&block["offset"]),
            duration(block), block["speed"], block["speedKeys"], count, width_px);
        if let Some(entry) = self.video.thumbs.get(&key) {
            return (!entry.failed).then(|| entry.clone());
        }
        if self.video.thumb_pending.contains(&key) { return None; }
        let project = &self.data["project"];
        if project["id"] != self.video.project || project["revision"].as_u64().is_none() { return None; }
        let owner = json!({"projectId": project["id"], "revision": project["revision"],
            "sequenceId": self.video.sequence, "trackId": id(track), "clipId": id(block),
            "count": count, "width": width_px, "height": height_px, "key": key.clone()});
        self.video.thumb_pending.insert(key.clone());
        cx.defer_in(window, move |this, _, cx| {
            if !this.video.thumb_pending.contains(&key) { return; }
            if !this.request_thumbnail(owner.clone(), cx) { this.video.thumb_pending.remove(&key); }
        });
        None
    }

    fn video_marks(&self, mut lane: Div, t: &Value, view: Lane, enabled: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let scale = view.scale;
        for group in ["frames", "shots", "cues"] {
            let marks = rows(&t[group]);
            let cut = group == "shots";
            let pos = if cut { "start" } else { "at" };
            let (preview_width, preview_height) = frame_preview_size(view.height);
            let frame_mark = group == "frames";
            let max_width = if cut { 8. } else if frame_mark { preview_width } else { 100. };
            let height = if cut { (preview_height - 16.).max(12.) } else { 17. };
            let top = if cut { 3. } else { view.height - 4. - height };
            let x = |m: &Value| x_at(start(t) + frame(&m[pos]), scale);
            let first = marks.partition_point(|m| x(m) + max_width <= view.clip.left().as_f32());
            for (i, mark) in marks.iter().enumerate().skip(first) {
                let at = frame(&mark[pos]);
                let left = x(mark);
                if at >= duration(t) || left >= view.clip.right().as_f32() { break; }
                let next = marks.get(i + 1).map_or(duration(t), |m| frame(&m[pos])).min(duration(t));
                let width = x_at(next - at, scale).clamp(2., max_width);
                if !view.intersects(left, 3., width, view.height - 7.) { continue; }
                if frame_mark && let Some(asset) = find(&self.data["project"]["assets"], label(&mark["assetId"])) {
                    lane = lane.child(self.thumb(label(&asset["thumbnail"]), width, preview_height)
                        .absolute().top(px(2.)).left(px(x_at(at, scale)))
                        .when(mark["submit"] == false, |d| d.opacity(0.5)));
                }
                let width = if frame_mark { width.min(30.) } else { width };
                let lock = !enabled || (cut && at == 0);
                let target = if lock { Target::Seek } else { Target::Mark(group, id(mark).to_owned()) };
                let element_id = ElementId::from(format!("video-mark-{}", id(mark)));
                let base = div().absolute().left(px(x_at(at, scale))).top(px(top - 3.)).h(px(height)).w(px(width)).overflow_hidden();
                let base = self.time_grab(base, id(t), target, cx).id(element_id.clone())
                    .cursor(if lock { gpui::CursorStyle::Crosshair } else { gpui::CursorStyle::ResizeLeftRight });
                let (base, gain) = style::feedback(base, element_id, self.wire.scope().epoch, self.ready(), p, window, cx);
                let ink = rgb(if cut { p.colors().accent } else { p.colors().text });
                let mut mark_area = base.flex().items_center().gap_1().text_size(type_px(13.))
                    .child(div().h_full().flex_none().w(px(if cut { 3. } else { 1. }))
                        .bg(ink.opacity(if p == NativePalette::Contrast { 1. } else { 0.66 + 0.34 * gain })));
                if frame_mark {
                    mark_area = mark_area.child(div().flex_1().text_center().child("◆"));
                } else if group == "cues" {
                    mark_area = mark_area.child(div().truncate().child(format!("♪ {}", label(&mark["text"]))));
                }
                lane = lane.child(mark_area);
            }
        }
        lane
    }

    fn video_track_name(&self, track: &Value, number: usize, timeline: &gpui::FocusHandle, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let key = id(track).to_owned();
        let timeline = timeline.clone();
        let active = self.video.drag.as_ref().and_then(|d| d.destination.as_ref().map(Destination::key))
            .map_or_else(|| owns(track, &self.video.track), |to| key == to);
        let at = start(track);
        let ink = self.palette.colors();
        let color = if active { ink.accent } else if audio(track) { ink.warm } else { ink.text };
        let code = format!("{}{number}", if audio(track) { "A" } else { "V" });
        let name = track["name"].as_str().unwrap_or_else(|| track_name(kind(track)));
        let mut detail = [("locked", crate::i18n::tr("锁定")), ("hidden", crate::i18n::tr("隐藏")), ("muted", crate::i18n::tr("静音")), ("solo", crate::i18n::tr("独奏"))]
            .into_iter().filter_map(|(flag, title)| (track[flag] == true).then_some(title)).collect::<Vec<_>>().join(" · ");
        if detail.is_empty() {
            detail = crate::tr_format!("{} 段", "{} segments", blocks(track).count());
        }
        let title: gpui::SharedString = format!("{code} · {name} · {detail}").into();
        let contrast = self.palette == NativePalette::Contrast;
        let height = self.video.desk.lane_height();
        let manage = key.clone();
        let button = self.action(format!("video-track-{key}"), "", window, cx, move |this, _| {
            this.video.track = key.clone();
            this.timeline_seek(at);
        }).w_full().h(px((height - 12.).clamp(32., 56.))).min_w_0().overflow_hidden().px_2().gap_2().selected(active)
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .accessibility_label(title.clone())
            .tooltip(move |_, cx| cx.new(|_| crate::controls::StatusHint(title.clone(), contrast)).into())
            .child(style::CodeText(div().flex_none().text_size(type_px(15.)).text_color(rgb(color))
                .font_weight(gpui::FontWeight::SEMIBOLD).when(active, |d| d.underline()).child(code)))
            .child(div().flex_1().min_w_0().text_left().line_height(px(19.))
                .child(div().text_size(type_px(15.)).truncate().text_color(rgb(if active { color } else { ink.text })).child(name.to_owned()))
                .when(height >= 56., |d| d.child(div().text_size(type_px(13.)).truncate().text_color(rgb(ink.muted)).child(detail))));
        div().size_full().min_w_0().flex().items_center().child(button)
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.open_track_menu(&manage, &timeline, event.position, window, cx);
            }))
    }

    fn video_lane(&mut self, track: &Value, view: Lane, landing: Option<(i64, Placement)>,
        window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = self.palette.colors();
        let mut lane = div().relative().size_full().cursor(gpui::CursorStyle::Crosshair)
            .child(div().absolute().bottom_0().w_full().h(px(1.)).bg(rgb(colors.border)));
        // Both sorted lists use the same row, time origin and visible bounds.
        for group in ["clips", "generations"] {
            let items = rows(&track[group]);
            let stop = items.partition_point(|c| x_at(start(c), view.scale) < view.clip.right().as_f32());
            lane = lane.children(items[..stop].iter().filter_map(|c|
                self.video_block(track, c, view, window, cx)));
        }
        if let Some((at, action)) = landing {
            let title = match action { Placement::Clip => crate::i18n::tr("插入片段"), Placement::Frame => crate::i18n::tr("放入本镜头"), Placement::CutFrame => crate::i18n::tr("切镜放图") };
            lane = lane.child(div().absolute().left(px(x_at(at, view.scale))).h_full().px_1()
                .border_l_2().border_color(rgb(colors.accent)).text_size(type_px(14.)).child(crate::tr_format!("{title} · 第 {at} 帧", "{title} · Frame {at}")));
        }
        lane
    }

    pub(super) fn video_lanes(&self, seq: Rc<Value>, focus: gpui::FocusHandle, track_space: f32, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let rate = fps(&seq);
        let pps = self.video.pixels_per_second();
        let scale = pps / rate;
        let rate_label = if frame(&seq["fpsDen"]) > 1 { format!("{}/{} fps", seq["fps"], seq["fpsDen"]) }
            else { format!("{rate} fps") };
        let length = extent(&seq);
        let width = self.video.width(length, rate);
        let ruler = self.video_ruler(&seq, length, scale, cx);
        // Project the new lane as an insertion line, keeping all hit rows stationary.
        let insertion = self.video.drag.as_ref().and_then(|drag| {
            let Destination::Insert { index, lane } = drag.destination.as_ref()? else { return None };
            (id(&seq["tracks"][*index]) == id(lane)).then_some(*index)
        });
        let count = rows(&seq["tracks"]).len() - usize::from(insertion.is_some());
        let source_row = move |i: usize| i + usize::from(insertion.is_some_and(|at| i >= at));
        let mut counts = [0; 2];
        let mut active = None;
        let numbers: Vec<_> = (0..count).map(|i| {
            let t = &seq["tracks"][source_row(i)];
            if owns(t, &self.video.track) { active = Some(i); }
            let n = &mut counts[audio(t) as usize];
            *n += 1;
            *n
        }).collect();
        let labels = seq.clone();
        let owner = cx.weak_entity();
        let gutter = || div().flex().flex_col().w(px(146.)).max_w(gpui::relative(0.35)).min_w_0().flex_none();
        let height = self.video.desk.lane_height();
        let name_focus = focus.clone();
        let names = gutter()
            .child(RowBand::new(count, height, 0., move |visible, _, window, cx| {
                owner.update(cx, |view, cx| visible.map(|i|
                    view.video_track_name(&labels["tracks"][source_row(i)], numbers[i], &name_focus, window, cx)
                    .into_any_element()).collect()).unwrap_or_default()
            }));
        let owner = cx.weak_entity();
        let tracks = RowBand::new(count, height, 0., move |visible, grid, window, cx| {
            let clip = window.content_mask().bounds;
            owner.update(cx, |view, cx| {
                // Reveal a newly selected off-screen track once, then let manual scrolling win.
                let desk = &mut view.video.desk;
                if desk.active_row != active {
                    desk.active_row = active;
                    if let Some(i) = active && !visible.contains(&i) && !visible.is_empty() {
                        let delta = desk.tracks.bounds().center().y - grid.bounds(i).center().y;
                        desk.tracks.set_offset(desk.tracks.offset() + point(px(0.), delta));
                        window.request_animation_frame();
                    }
                }
                view.video.lanes = Some(LaneViewport { visible: visible.clone(), grid, clip });
                let landing = view.asset_drop(&seq, window.mouse_position());
                let last = visible.end;
                visible.map(|i| {
                    let row = grid.bounds(i);
                    let clip = Bounds::new(clip.origin - row.origin, clip.size);
                    let lane = Lane { clip, height: row.size.height.as_f32(), rate, scale };
                    let drop = landing.filter(|&(row, _, _)| row == i).map(|(_, at, action)| (at, action));
                    let mut body = view.video_lane(&seq["tracks"][source_row(i)], lane, drop, window, cx);
                    if let Some(at) = insertion && (at == i || (at == last && i + 1 == last)) {
                        let track = &seq["tracks"][at];
                        let top = if at == i { clip.top().max(px(0.)) }
                            else { row.size.height.min(clip.bottom()) - px(24.) };
                        let left = px(x_at(start(track), scale));
                        let color = rgb(p.colors().accent);
                        body = body.child(div().absolute().top(top).w_full().h(px(24.)).text_color(color)
                            .child(div().absolute().w_full().h(px(2.)).bg(color).when(at != i, |d| d.bottom_0()))
                            .child(div().absolute().left(left).w(px(x_at(duration(track), scale))).h_full().bg(color.opacity(0.22)))
                            .child(div().ml(left.max(clip.left()).min(clip.right() - px(170.))).px_1().text_size(type_px(15.))
                                .child(crate::tr_format!("＋ {}轨 · 第 {} 帧", "＋ {} track · Frame {}", track_name(kind(track)), start(track)))));
                    }
                    body.into_any_element()
                }).collect()
            }).unwrap_or_default()
        });
        let timeline = focus.clone();
        let lanes = div().relative().w(px(width)).min_w(gpui::relative(1.)).min_h(gpui::relative(1.))
            .flex_none().flex().flex_col().child(tracks)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::blank_press))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.open_lane_menu(&timeline, event.position, window, cx);
            }))
            .on_scroll(cx.listener(Self::timeline_wheel));
        let needle = div().absolute().left(px(x_at(self.video.cursor, scale))).top_0().bottom_0()
            .w(px(2.)).bg(rgb(p.colors().accent));
        let marquee = self.video.drag.as_ref().and_then(|d| {
            let Target::Marquee { area: Some(area), .. } = &d.target else { return None };
            let ink = rgb(p.colors().accent);
            Some(div().absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height)
                .border_1().border_color(ink).bg(ink.opacity(0.14)))
        });
        let key_focus = focus.clone();
        let lines = div().id("video-scroll-x").min_w_0().flex_1().overflow_x_scroll()
            .restrict_scroll_to_axis().track_scroll(&self.video.timeline)
            .child(lanes.child(needle).children(marquee));
        let tracks = div().id("video-scroll-y").w_full().flex_1().min_h_0().flex().flex_col()
            .overflow_y_scroll().restrict_scroll_to_axis().track_scroll(&self.video.desk.tracks)
            .child(div().w_full().min_h(gpui::relative(1.)).flex_shrink_0().flex().gap_2()
                .on_scroll(cx.listener(Self::timeline_wheel)).child(names).child(lines));
        // Prepaint the lanes first. The fixed ruler reads this frame's snapped
        // horizontal origin after GPUI has clamped the scroll range.
        let fixed = div().absolute().top_0().left_0().h(px(RULER)).w_full().flex().gap_2()
            .on_scroll(cx.listener(Self::timeline_wheel))
            .child(gutter().justify_center().truncate().text_size(type_px(14.)).child(rate_label))
            .child(div().flex_1().min_w_0().overflow_hidden().child(ruler));
        let surface = div().id("video-timeline-surface").relative().size_full().flex().flex_col().pt(px(RULER))
            .role(gpui::Role::Group).aria_label(crate::i18n::tr(shortcuts::FINE_HINT))
            .track_focus(&focus)
            .capture_any_mouse_down(move |e, window, cx| {
                if e.button == MouseButton::Left { window.focus(&focus, cx); }
            })
            .on_key_down(cx.listener(move |this, event, window, cx| {
                if key_focus.is_focused(window) { this.timeline_key(event, window, cx); }
            })).child(tracks).child(fixed);
        div().w_full().min_w_0().h(px(RULER + track_space)).flex_grow(1.).flex_shrink_0().child(surface)
    }
}

#[cfg(test)]
#[test]
fn frame_preview_uses_the_clip_height_at_every_zoom() {
    for height in [40., LANE, 160.] {
        let (w, h) = frame_preview_size(height);
        assert_eq!(h + 4., height - 7.);
        assert!((w / h - 16. / 9.).abs() < 0.001);
    }
    assert!(frame_preview_size(LANE).0 > 90.);
}

#[cfg(test)]
#[test]
fn lane_clip_keeps_crossing_blocks_and_skips_invisible_marker_rows() {
    let clip = Bounds::new(point(px(400.), px(28.)), gpui::size(px(200.), px(20.)));
    let lane = Lane { clip, height: LANE, rate: 30., scale: 1. };
    assert!(lane.intersects(0., 3., 800., 57.));
    assert!(lane.intersects(599., 28., 2., 34.));
    assert!(!lane.intersects(0., 28., 400., 34.));
    assert!(!lane.intersects(600., 28., 2., 34.));
    assert!(!lane.intersects(430., 3., 8., 23.));
}
