use super::*;
use wgpu::naga;
use gpui::{
    BorderStyle, ColorSpace, ContentMask, Corners, Edges, Hsla, MonochromeSprite,
    Point, PolychromeSprite, Quad, Shadow, Size, SubpixelSprite, Underline, linear_color_stop,
    linear_gradient,
};
// Run the offscreen pixel tests with --features test-support and the
// wgpu_renderer::tests::headless_ filter. CPU-side tests need no feature.
#[cfg(all(target_os = "linux", feature = "test-support"))]
use gpui::PlatformHeadlessRenderer;

#[cfg(target_os = "linux")]
fn device_size(width: i32, height: i32) -> Size<DevicePixels> {
    Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    }
}

fn globals_writes(
    queued: &mut QueuedRenderGlobals,
    globals: GlobalParams,
    gamma: GammaParams,
) -> Vec<(u64, Vec<u8>)> {
    let mut writes = Vec::new();
    queued.write_changes(globals, gamma, 256, |offset, bytes| {
        writes.push((offset, bytes.to_vec()));
    });
    writes
}

#[test]
fn render_globals_skip_repeated_writes_and_keep_decode_transitions() {
    let foreground = GlobalParams {
        viewport_size: [64.0, 32.0],
        premultiplied_alpha: 1,
        decode_source_srgb: 0,
    };
    let replay = GlobalParams {
        decode_source_srgb: 1,
        ..foreground
    };
    let gamma = GammaParams::zeroed();
    let mut queued = QueuedRenderGlobals::default();
    assert_eq!(
        globals_writes(&mut queued, replay, gamma),
        [
            (0, bytemuck::bytes_of(&replay).to_vec()),
            (256, bytemuck::bytes_of(&gamma).to_vec()),
        ],
    );
    // No submit step: a repeated prepare relies on the existing queued bytes.
    assert!(globals_writes(&mut queued, replay, gamma).is_empty());
    for globals in [foreground, replay, foreground] {
        assert_eq!(
            globals_writes(&mut queued, globals, gamma),
            [(0, bytemuck::bytes_of(&globals).to_vec())],
        );
    }
    // An sRGB target uses the same globals for replay and foreground.
    for _ in 0..2 {
        assert!(globals_writes(&mut queued, foreground, gamma).is_empty());
    }
    // A replacement buffer starts empty, even with identical inputs.
    let mut replacement = QueuedRenderGlobals::default();
    assert_eq!(globals_writes(&mut replacement, foreground, gamma).len(), 2);
}

#[test]
fn render_globals_compare_exact_bytes_per_uniform() {
    let mut queued = QueuedRenderGlobals::default();
    let mut globals = GlobalParams::zeroed();
    let mut gamma = GammaParams::zeroed();
    assert_eq!(globals_writes(&mut queued, globals, gamma).len(), 2);
    globals.viewport_size = [128.0, 72.0];
    assert_eq!(
        globals_writes(&mut queued, globals, gamma),
        [(0, bytemuck::bytes_of(&globals).to_vec())],
    );
    globals.premultiplied_alpha = 1;
    assert_eq!(
        globals_writes(&mut queued, globals, gamma),
        [(0, bytemuck::bytes_of(&globals).to_vec())],
    );

    // Signed zero changes the bytes; identical NaN payloads do not.
    for (is_bgr, contrast) in [
        (0, -0.0),
        (1, -0.0),
        (1, f32::from_bits(0x7fc0_0001)),
        (1, f32::from_bits(0x7fc0_0002)),
    ] {
        gamma.is_bgr = is_bgr;
        gamma.grayscale_enhanced_contrast = contrast;
        assert_eq!(
            globals_writes(&mut queued, globals, gamma),
            [(256, bytemuck::bytes_of(&gamma).to_vec())],
        );
        assert!(globals_writes(&mut queued, globals, gamma).is_empty());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn video_sprite_direct_i420_matches_sdr_and_chroma_siting() -> anyhow::Result<()> {
    use crate::video::{ChromaSiting, VideoTexture, Yuv420Info, Yuv420Layout, YuvRange, YuvTransfer};
    use gpui::{AtlasKey, ImageId, PlatformAtlas, RenderImageParams};
    fn reference(y: u8, u: u8, v: u8, info: Yuv420Info) -> [f64; 3] {
        let (cy, cu, cv) = (y as f64 / 255., u as f64 / 255., v as f64 / 255.);
        let (yy, cb, cr) = match info.range {
            YuvRange::Limited => ((cy - 16. / 255.) * 255. / 219., (cu - 128. / 255.) * 255. / 224., (cv - 128. / 255.) * 255. / 224.),
            YuvRange::Full => (cy, cu - 128. / 255., cv - 128. / 255.),
        };
        let rgb = [yy + 1.5748 * cr, yy - 0.187324 * cb - 0.468124 * cr, yy + 1.8556 * cb];
        rgb.map(|c| {
            let c = c.clamp(0., 1.);
            let linear = match info.transfer {
                YuvTransfer::Bt709 => if c < 0.081 { c / 4.5 } else { ((c + 0.099) / 1.099).powf(1. / 0.45) },
                YuvTransfer::Srgb => return (c * 255.).round(),
            };
            let out = if linear <= 0.0031308 { linear * 12.92 } else { 1.055 * linear.powf(1. / 2.4) - 0.055 };
            (out * 255.).round()
        })
    }

    let mut renderer = WgpuHeadlessRenderer::new()?;
    let image_id = ImageId(9004);
    let video = VideoTexture::new(image_id, 4, 4);
    let mut paint = |y: u8, uv: [u8; 4], v: u8, info| -> anyhow::Result<Vec<u8>> {
        let layout = Yuv420Layout { y_stride: 4, u_stride: 2, v_stride: 2, u_offset: 16, v_offset: 20, info };
        let pixels = Arc::new([&[y; 16][..], &uv, &[v; 4]].concat());
        assert!(video.update(4, 4, pixels, Some(layout)));
        let key = AtlasKey::Image(RenderImageParams { image_id, frame_index: 0 });
        let tile = renderer.core.atlas.get_or_insert_with(key, &mut || Ok(None))?.unwrap();
        let mut scene = Scene::default();
        let bg = solid_quad(0., 0., 4., 4., gpui::black());
        scene.insert_primitive(bg);
        scene.insert_primitive(PolychromeSprite {
            order: 0, pad: 0, tile, grayscale: false.into(), opacity: 1., bounds: bg.bounds,
            content_mask: ContentMask { bounds: solid_quad(0., 0., 3., 4., gpui::white()).bounds },
            corner_radii: Corners::default(),
        });
        scene.finish();
        renderer.render(&scene, device_size(4, 4))?;
        let (_, _, bytes) = renderer.read_pixels()?;
        assert_eq!(&bytes[28..32], &[0, 0, 0, 255]);
        Ok(bytes)
    };
    let limited = Yuv420Info { range: YuvRange::Limited, transfer: YuvTransfer::Bt709, siting: ChromaSiting::LeftTop };
    let full = Yuv420Info { range: YuvRange::Full, siting: ChromaSiting::Center, ..limited };
    let srgb = Yuv420Info { transfer: YuvTransfer::Srgb, ..full };
    for info in [limited, full, srgb] {
        for (y, u, v) in [(16, 128, 128), (235, 128, 128), (63, 102, 240), (128, 128, 128),
            (35, 210, 146), (0, 128, 128), (255, 128, 128), (76, 85, 255), (150, 44, 21)] {
            let bytes = paint(y, [u; 4], v, info)?;
            let got = &bytes[20..24];
            let expected = reference(y, u, v, info);
            for channel in 0..3 {
                assert!((got[channel] as f64 - expected[channel]).abs() <= 2., "{info:?} {y}/{u}/{v} got {got:?} want {expected:?}");
            }
            assert_eq!(got[3], 255);
        }
    }
    // Pixel (1,1): quarter/quarter, half/quarter, and half/half chroma offsets.
    for (siting, u) in [(ChromaSiting::Center, 120), (ChromaSiting::Left, 128), (ChromaSiting::LeftTop, 144)] {
        let got = paint(128, [96, 128, 160, 192], 128, Yuv420Info { siting, ..srgb })?;
        let expected = reference(128, u, 128, srgb);
        assert!((got[22] as f64 - expected[2]).abs() <= 2., "{siting:?}: {got:?}");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn solid_quad(x: f32, y: f32, width: f32, height: f32, color: Hsla) -> Quad {
    let bounds = Bounds {
        origin: Point {
            x: x.into(),
            y: y.into(),
        },
        size: Size {
            width: width.into(),
            height: height.into(),
        },
    };
    Quad {
        order: 0,
        border_style: BorderStyle::Solid,
        bounds,
        content_mask: ContentMask { bounds },
        background: color.into(),
        border_color: color,
        corner_radii: Corners::default(),
        border_widths: Edges::default(),
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "explicit offscreen glass label readback"]
fn headless_projected_label_tracks_both_edges_and_its_clip() -> anyhow::Result<()> {
    use gpui::{AtlasKey, PlatformAtlas, RenderGlyphParams, TransformationMatrix, bounds, point, px, size};
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let key = AtlasKey::Glyph(RenderGlyphParams {
        font_id: gpui::FontId(0), glyph_id: gpui::GlyphId(1), font_size: px(8.),
        subpixel_variant: point(0, 0), scale_factor: 1., is_emoji: false,
        subpixel_rendering: false, dilation: 0,
    });
    let tile = renderer.core.atlas.get_or_insert_with(key, &mut || {
        Ok(Some((device_size(6, 8), std::borrow::Cow::Owned(vec![255; 48]))))
    })?.unwrap();
    let mut scene = Scene::default();
    let background = solid_quad(0., 0., 1000., 80., gpui::black());
    scene.insert_primitive(background);
    let glyph = |x, y, mask| MonochromeSprite {
        order: 0, animation: Default::default(), tile, color: gpui::white(),
        bounds: solid_quad(x, y, 6., 8., gpui::white()).bounds,
        content_mask: ContentMask { bounds: mask }, transformation: TransformationMatrix::unit(),
    };
    scene.insert_primitive(glyph(200., 36., background.bounds));
    let rect = |x, y, w| bounds(point(px(x), px(y)), size(px(w), px(40.)));
    let [open, close] = crate::projected_text::markers(rect(20., 20., 950.), rect(25.5, 14., 945.), 1.);
    let marker = |p: gpui::PaintQuad| Quad {
        bounds: p.bounds.scale(1.), corner_radii: p.corner_radii.scale(1.),
        background: p.background, border_color: p.border_color, ..background
    };
    scene.insert_primitive(marker(open));
    // GPUI emits each shaped line in a layer. A tight local clip must
    // travel with the left label; the vertical scrollport stays fixed.
    scene.push_layer();
    scene.insert_primitive(glyph(24., 36., solid_quad(24., 36., 6., 8., gpui::white()).bounds));
    scene.insert_primitive(glyph(960., 36., background.bounds));
    scene.pop_layer();
    scene.insert_primitive(marker(close));
    scene.insert_primitive(glyph(400., 36., background.bounds));
    let [mut open, close] = crate::projected_text::markers(rect(490., 20., 80.), rect(496., 14., 78.), 1.);
    open.border_color.h = crate::projected_text::PANEL;
    scene.insert_primitive(marker(open));
    scene.push_layer();
    scene.insert_primitive(solid_quad(500., 36., 3., 8., gpui::white()));
    scene.insert_primitive(glyph(520., 36., background.bounds));
    scene.pop_layer();
    scene.insert_primitive(marker(close));
    scene.finish();
    renderer.render(&scene, device_size(1000, 80))?;
    let (_, _, bytes) = renderer.read_pixels()?;
    let lit = |x: usize, y: usize| bytes[(1000 * y + x) * 4] > 200;
    assert!(lit(33, 32) && lit(962, 32), "both ends rise; the near edge moves further");
    assert!(!lit(24, 39) && !lit(962, 40), "no ink left at rest positions");
    assert!(lit(507, 32) && lit(527, 32), "panel caret and glyph move together");
    assert!(!lit(501, 39) && !lit(522, 39));
    for x in [202, 402] {
        assert!(lit(x, 39) && !lit(x, 32), "other layers stay fixed");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "explicit offscreen file window glass readback"]
fn headless_picker_glass_samples_only_lower_draws() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let size = device_size(96, 64);
    renderer.ensure_render_target(size)?;
    let mut scene = Scene::default();
    let white = Hsla::from(gpui::rgb(0xffffff));
    scene.insert_primitive(solid_quad(20., 10., 3., 44., white));
    let mut face = solid_quad(8., 8., 80., 48., white);
    face.corner_radii = gpui::Corners::<gpui::Pixels>::from(10.).scale(1.);
    face.background = gpui::Background::picker_glass([48., 32.], [0., 0.], 1., 0., false).picker_card(9., 1.);
    scene.insert_primitive(face);
    scene.insert_primitive(solid_quad(38., 28., 4., 8., white));
    scene.insert_primitive(solid_quad(52., 10., 2., 20., white));
    let mut tip = solid_quad(46., 10., 44., 20., white);
    tip.background = gpui::Background::picker_glass([48., 32.], [0., 0.], 1., 0., true);
    scene.insert_primitive(tip);
    scene.insert_primitive(solid_quad(60., 14., 2., 10., white));
    scene.finish();
    let view = renderer.render_target.as_ref().unwrap().view.clone();
    let scope = renderer.core.resources.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let frame = renderer.core.render_frame(renderer.context.errors(), &ProjectedScene::new(&scene), &view, size,
        false, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), None, None);
    if let Some(err) = gpui::block_on(scope.pop()) { anyhow::bail!("{err}"); }
    renderer.check_gpu_errors()?;
    frame?;
    let (_, _, pixels) = renderer.read_pixels()?;
    let pixel = |x: usize, y: usize| &pixels[(y * 96 + x) * 4..][..4];
    assert_eq!(pixel(8, 8), [0; 4]);
    assert_eq!(pixel(11, 11), [0; 4]);
    assert!(pixel(13, 13)[3] > 0);
    assert!((1..255).contains(&pixel(67, 32)[3]));
    assert!(pixel(24, 32)[0] > pixel(67, 32)[0] + 10);
    assert!(pixel(21, 32)[0] < 240);
    assert_eq!(pixel(39, 32), [255; 4]);
    assert!(pixel(52, 20)[0].abs_diff(pixel(55, 20)[0]) < 12);
    assert_eq!(pixel(60, 20), [255; 4]);
    scene.clear();
    assert!(!scene.has_picker_glass);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "explicit offscreen UNORM gradient readback"]
fn headless_sidebar_fade_uses_stable_subcode_steps() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let mut scene = Scene::default();
    let dark = Hsla::from(gpui::rgb(0x0d0d0d));
    scene.insert_primitive(solid_quad(0., 0., 232., 32., dark));
    for (width, alpha) in [(224., 0.10), (224. * 0.58, 0.06)] {
        let mut quad = solid_quad(0., 0., width, 32., dark);
        let white = gpui::rgb(0xf5f5f5);
        quad.background = linear_gradient(90.,
            linear_color_stop(white.alpha(alpha), 0.),
            linear_color_stop(white.alpha(0.), 1.));
        scene.insert_primitive(quad);
    }
    scene.finish();
    let size = device_size(232, 32);
    renderer.render(&scene, size)?;
    let (_, _, pixels) = renderer.read_pixels()?;
    renderer.render(&scene, size)?;
    assert_eq!(pixels, renderer.read_pixels()?.2, "stationary gradients must not shimmer");
    let mut previous = None;
    let mut changes = 0;
    for x in 0..232 {
        let mut sum = 0;
        let mut low = 255;
        let mut high = 0;
        for y in 0..32 {
            let i = (y * 232 + x) * 4;
            let code = pixels[i];
            assert_eq!(pixels[i..i + 4], [code, code, code, 255]);
            sum += u32::from(code);
            low = low.min(code);
            high = high.max(code);
        }
        if x >= 224 { assert_eq!((low, high), (13, 13)); continue; }
        let a = 0.10 * (1. - (x as f32 + 0.5) / 224.);
        let b = 0.06 * (1. - (x as f32 + 0.5) / (224. * 0.58)).max(0.);
        let expected = 13. + 232. * (a + b - a * b);
        assert!((sum as f32 / 32. - expected).abs() < 2., "brightness drift at {x}");
        assert!(high - low <= 3, "visible noise at {x}");
        if previous.is_some_and(|last| last != sum) { changes += 1; }
        previous = Some(sum);
    }
    eprintln!("sidebar fade: {changes}/223 adjacent columns differ in mean brightness");
    assert!(changes > 170, "long uniform bands remain");
    Ok(())
}

/// Channels are compared with a small tolerance so the assertions hold across
/// drivers without pinning exact rasterizer output.
#[cfg(all(target_os = "linux", feature = "test-support"))]
fn assert_pixel(image: &image::RgbaImage, x: u32, y: u32, expected: [u8; 4]) {
    let actual = image.get_pixel(x, y).0;
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 3),
        "pixel ({x}, {y}) was {actual:?}, expected {expected:?}"
    );
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
const RED: [u8; 4] = [255, 0, 0, 255];
#[cfg(all(target_os = "linux", feature = "test-support"))]
const BLUE: [u8; 4] = [0, 0, 255, 255];
#[cfg(all(target_os = "linux", feature = "test-support"))]
const BLACK: [u8; 4] = [0, 0, 0, 255];

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn headless_renderer_draws_quads_with_distinct_colors() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(0.0, 0.0, 32.0, 32.0, gpui::red()));
    scene.insert_primitive(solid_quad(32.0, 0.0, 32.0, 32.0, gpui::blue()));
    scene.finish();

    let image = renderer.render_scene_to_image(&scene, device_size(64, 32))?;
    assert_eq!(image.dimensions(), (64, 32));
    assert_pixel(&image, 8, 16, RED);
    assert_pixel(&image, 24, 16, RED);
    assert_pixel(&image, 40, 16, BLUE);
    assert_pixel(&image, 56, 16, BLUE);
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn headless_opening_glow_blurs_the_stamen_not_the_padded_quad() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let mut scene = Scene::default();
    let background = solid_quad(0., 0., 40., 40., gpui::black());
    let shape = solid_quad(16., 16., 8., 8., gpui::red()).bounds;
    let blur = gpui::ScaledPixels(3.);
    scene.insert_primitive(background);
    scene.insert_primitive(Shadow {
        order: 0, blur_radius: blur, bounds: shape.dilate(blur * 3.),
        corner_radii: Corners::default(), content_mask: background.content_mask,
        color: gpui::red(), shape_bounds: shape, shape_corner_radii: Corners::from(gpui::px(4.)).scale(1.),
        inset: false.into(), pad: 0,
    });
    scene.finish();
    let image = renderer.render_scene_to_image(&scene, device_size(40, 40))?;
    let red = |x| image.get_pixel(x, 20).0[0];
    assert!(red(20) > red(24) && red(24) > red(29));
    assert!(red(29) < red(20) / 3, "centre={}, tail={}", red(20), red(29));
    assert_pixel(&image, 34, 20, BLACK);
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn headless_path_tiles_respect_clipping_and_paint_order() -> anyhow::Result<()> {
    use gpui::{PathBuilder, bounds, point, px, size};
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(0., 0., 32., 32., gpui::red()));
    let mut path = PathBuilder::fill();
    path.move_to(point(px(0.), px(0.)));
    path.line_to(point(px(32.), px(0.)));
    path.line_to(point(px(32.), px(32.)));
    path.line_to(point(px(0.), px(32.)));
    path.close();
    let mask = ContentMask { bounds: bounds(point(px(8.), px(0.)), size(px(24.), px(32.))) };
    scene.insert_primitive(PaintedPath::new(path.build()?, 1., mask, gpui::blue().into()));
    scene.insert_primitive(solid_quad(24., 0., 8., 32., gpui::black()));
    scene.finish();
    let image = renderer.render_scene_to_image(&scene, device_size(32, 32))?;
    assert_pixel(&image, 4, 16, RED);
    assert_pixel(&image, 16, 16, BLUE);
    assert_pixel(&image, 28, 16, BLACK);
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn headless_storage_bindings_reuse_exact_descriptors() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let size = device_size(32, 16);
    renderer.ensure_render_target(size)?;
    let view = renderer.render_target.as_ref().unwrap().view.clone();
    let core = &mut renderer.core;
    assert!(!core.uses_webgl_instance_data);

    // Explicit scene indices: this exercises allocation independently of paint order.
    let mut scene = Scene::default();
    scene.quads.push(solid_quad(0.0, 0.0, 16.0, 16.0, gpui::red()));
    let mut blue = solid_quad(16.0, 0.0, 16.0, 16.0, gpui::blue());
    blue.content_mask.bounds.size.width = 8.0.into();
    scene.quads.push(blue);

    let bind = |core: &mut WgpuRendererCore, mut offset, quads: Option<Range<usize>>| {
        let ranges = quads.map(|quads| InstanceRanges {
            quads,
            ..Default::default()
        });
        core.write_instances(&ProjectedScene::new(&scene), &mut offset, ranges.as_ref())
            .map(|bindings| bindings.quads.unwrap())
    };
    let foreground = bind(core, 0, None)?;
    let mut cursor = 0;
    let blank = core.write_instances(&ProjectedScene::new(&Scene::default()), &mut cursor, None)?;
    assert!(blank.quads.is_none() && cursor == 0);

    let full_replay = bind(core, 0, Some(0..2))?;
    assert_ne!(foreground.bind_group, full_replay.bind_group);
    let short_replay = bind(core, 0, Some(0..1))?;
    assert_ne!(full_replay.bind_group, short_replay.bind_group);
    let shifted_replay = bind(core, 0, Some(1..2))?;
    assert_eq!(short_replay.bind_group, shifted_replay.bind_group);
    assert_eq!(shifted_replay.draw_range(1..2), 0..1);
    assert_eq!(bind(core, 0, None)?.bind_group, foreground.bind_group);

    let offset = 2 * std::mem::size_of::<Quad>() as u64;
    let other_offset = bind(core, offset, Some(1..2))?;
    assert_ne!(other_offset.bind_group, shifted_replay.bind_group);
    // A hit must still overwrite the old red record with blue. The next
    // allocation forces growth, then binds the same offset and size.
    let red_replay = bind(core, 0, Some(0..1))?;
    let before_growth = bind(core, 0, Some(1..2))?;
    assert_eq!(red_replay.bind_group, before_growth.bind_group);
    let capacity = core.instance_data_capacity;
    let after_growth = bind(core, capacity, Some(0..1))?;
    assert!(core.instance_data_capacity > capacity);
    assert_ne!(before_growth.bind_group, after_growth.bind_group);

    core.resources.invalidate_queued_resources();
    let after_error = bind(core, 0, Some(0..1))?;
    assert_ne!(after_growth.bind_group, after_error.bind_group);

    core.prepare_render_globals(size, false, false);
    let mut encoder = core.resources.device.create_command_encoder(&Default::default());
    {
        let mut pass = WgpuRendererCore::main_pass(
            &mut encoder,
            &view,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let pipeline = &core.resources.pipelines.quads;
        core.draw_instances(Some(&before_growth), pipeline, 1..2, &mut pass);
        core.draw_instances(Some(&after_growth), pipeline, 0..1, &mut pass);
    }
    core.resources.queue.submit([encoder.finish()]);
    let image = renderer.read_image()?;
    assert_pixel(&image, 8, 8, RED);
    assert_pixel(&image, 20, 8, BLUE);
    assert_pixel(&image, 28, 8, BLACK);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "explicit headless GPU regression; run this filter with --ignored"]
fn headless_three_sources_replay_same_encoder_with_independent_barriers() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let (mut scene, mut span) = crate::transcript_glass::tests::overlapping_sources_scene(!renderer.core.target_format.has_srgb_suffix());
    let core = &mut renderer.core;
    let device = core.resources.device.clone();
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut offset = 0;
    let mut readbacks = Vec::new();
    // Preserve each full-size source before replaying the next overlapping
    // crop. All GPUI captures share one encoder and one eventual submission.
    for band in [1, 2, 4] {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("three-source-real-GPUI-replay"),
            size: wgpu::Extent3d { width: 32, height: 32, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[], texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        drop(WgpuRendererCore::main_pass(&mut encoder, &view, wgpu::LoadOp::Clear(wgpu::Color::BLACK)));
        core.paint_transcript_source(&ProjectedScene::new(&scene), &span, band, Size { width: DevicePixels(32), height: DevicePixels(32) },
            wgpu::CompositeAlphaMode::Opaque, None, &mut encoder, &view, &mut offset, None)?;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("three-source-readback"), size: 32 * 256,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout {
                offset: 0, bytes_per_row: Some(256), rows_per_image: Some(32),
            } }, texture.size(),
        );
        readbacks.push((band, buffer));
    }
    assert!(offset > 0);
    let submission = core.resources.queue.submit([encoder.finish()]).unwrap();
    for (band, buffer) in readbacks {
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| { let _ = tx.send(result); });
        device.poll(wgpu::PollType::Wait { submission_index: Some(submission.clone()),
            timeout: Some(std::time::Duration::from_secs(30)) })?;
        rx.recv_timeout(std::time::Duration::from_secs(30))??;
        let bytes = buffer.slice(..).get_mapped_range()?;
        let pixel = |x: usize, y: usize| -> [u16; 3] {
            let at = y * 256 + x * 8;
            std::array::from_fn(|i| u16::from_le_bytes(bytes[at + i * 2..at + i * 2 + 2].try_into().unwrap()))
        };
        let red = [0x3c00, 0, 0];
        let blue = [0, 0, 0x3c00];
        let green = [0, 0x3c00, 0];
        assert_eq!(pixel(10, 10), red, "band {band} retained lower ink");
        assert_eq!(pixel(20, 10), if band == 1 { [0; 3] } else { blue }, "band {band} own closing barrier");
        assert_eq!(pixel(10, 20), if band == 4 { green } else { red }, "band {band} foreground scope");
        assert_eq!(pixel(20, 20), match band { 1 => [0; 3], 2 => blue, _ => green }, "band {band} clipped donors");
        assert_eq!(pixel(2, 2), [0; 3], "crop scissor");
        drop(bytes);
        buffer.unmap();
    }
    // Exercise the real main-pass event splitting and snapshot copies too.
    // The popup's white foreground was useful for exclusion above; remove
    // only that last draw so the sharp-removal results remain observable.
    assert_eq!(scene.quads.pop().unwrap().background.as_solid(), Some(gpui::white()));
    let extent = wgpu::Extent3d { width: 32, height: 32, depth_or_array_layers: 1 };
    let make_texture = |format, usage| device.create_texture(&wgpu::TextureDescriptor {
        label: Some("three-source-sharp-capture"), size: extent, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let hdr = make_texture(wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::TEXTURE_BINDING);
    let reflected = make_texture(wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::TEXTURE_BINDING);
    let guide = make_texture(wgpu::TextureFormat::Rgba32Float,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    let mut guide_data = vec![[0f32; 4]; 32 * 32];
    for y in 0..32 {
        for x in 0..32 {
            let packed = if y < 16 { 4 } else if x < 16 { 5 * 4 } else { 25 * 2 };
            guide_data[y * 32 + x][3] = 3102. + packed as f32 / 256.;
        }
    }
    core.resources.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &guide, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        bytemuck::cast_slice(&guide_data),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(32 * 16), rows_per_image: Some(32) }, extent,
    );
    span.owner = Some(crate::transcript_glass::GlassOwner {
        hdr: hdr.create_view(&Default::default()), guide: guide.create_view(&Default::default()),
        reflected: reflected.create_view(&Default::default()),
    });
    let target = make_texture(core.target_format,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let mut encoder = device.create_command_encoder(&Default::default());
    core.encode_batches(&ProjectedScene::new(&scene), scene.batches().map(|batch| (batch, 1)), &mut encoder,
        &target.create_view(&Default::default()), wgpu::LoadOp::Clear(wgpu::Color::BLACK), None,
        Some((&target, &span)))?;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("three-source-sharp-readback"), size: 32 * 256,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout {
            offset: 0, bytes_per_row: Some(256), rows_per_image: Some(32),
        } }, extent,
    );
    let submission = core.resources.queue.submit([encoder.finish()]).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| { let _ = tx.send(result); });
    device.poll(wgpu::PollType::Wait { submission_index: Some(submission),
        timeout: Some(std::time::Duration::from_secs(30)) })?;
    rx.recv_timeout(std::time::Duration::from_secs(30))??;
    let bytes = buffer.slice(..).get_mapped_range()?;
    let pixel = |x: usize, y: usize| -> [u8; 3] {
        let at = y * 256 + x * 4;
        let rgb = [bytes[at], bytes[at + 1], bytes[at + 2]];
        if matches!(core.target_format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb) {
            [rgb[2], rgb[1], rgb[0]]
        } else { rgb }
    };
    assert_eq!(pixel(10, 10), [0, 0, 0], "lower digit removes its own red sharp ink");
    assert_eq!(pixel(20, 10), [0, 0, 255], "lower coverage preserves topbar-only blue ink");
    assert_eq!(pixel(10, 20), [0, 255, 0], "topbar coverage preserves later foreground green ink");
    let half = pixel(20, 20);
    assert_eq!([half[0], half[2]], [0, 0]);
    assert!((i16::from(half[1]) - 188).abs() <= 1, "foreground count two: {half:?}");
    drop(bytes);
    buffer.unmap();
    renderer.check_gpu_errors()?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "explicit headless HDR composited replay; run this filter with --ignored"]
fn headless_composited_popup_retires_scoped_hdr_ink_same_encoder() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let (scene, mut span) = crate::transcript_glass::tests::overlapping_sources_scene(!renderer.core.target_format.has_srgb_suffix());
    // Exercise Popup-only admission: Lower/Topbar events must come from
    // the original Scene, even with neither source present in GlassSpan.
    span.crops[0] = None;
    span.crops[1] = None;
    let core = &mut renderer.core;
    let device = core.resources.device.clone();
    let extent = wgpu::Extent3d { width: 32, height: 32, depth_or_array_layers: 1 };
    let make = |format, usage| device.create_texture(&wgpu::TextureDescriptor {
        label: Some("composited-popup-regression"), size: extent, mip_level_count: 1, sample_count: 1,
        dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let guide = make(wgpu::TextureFormat::Rgba32Float, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    let zero_guide = make(wgpu::TextureFormat::Rgba32Float, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    let mut data = vec![[0f32; 4]; 32 * 32];
    for y in 0..32 { for x in 0..32 {
        let packed = if y >= 16 { 4 + 5 * 4 } else if y >= 12 { 0 }
            else if x < 12 { 4 } else if x < 16 { 5 * 2 } else if x < 22 { 4 } else { 5 * 4 };
        data[y * 32 + x][3] = 3000. + packed as f32 / 256.;
    } }
    for (texture, bytes) in [(&guide, bytemuck::cast_slice(&data)),
        (&zero_guide, bytemuck::cast_slice(&vec![[0f32; 4]; 32 * 32]))] {
        core.resources.queue.write_texture(texture.as_image_copy(), bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(32 * 16), rows_per_image: Some(32) }, extent);
    }
    let guide_view = guide.create_view(&Default::default());
    let zero_view = zero_guide.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut offset = 0;
    let mut readbacks = Vec::new();
    // Same encoder, different event masks; immutable parameter buffers must
    // preserve earlier callback commands when the following one is encoded.
    for variant in 0..5 {
        let shifted = (variant == 4).then(|| {
            let (scene, mut span) = crate::transcript_glass::tests::overlapping_sources_scene_offset(!core.target_format.has_srgb_suffix(), 4.);
            span.crops[0] = None;
            span.crops[1] = None;
            (scene, span)
        });
        let (scene, span) = shifted.as_ref().map_or((&scene, &span), |(scene, span)| (scene, span));
        let target = make(wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC);
        let view = target.create_view(&Default::default());
        drop(WgpuRendererCore::main_pass(&mut encoder, &view, wgpu::LoadOp::Clear(wgpu::Color {
            r: 2., g: 0.5, b: 0.25, a: 0.75,
        })));
        let composited = match variant { 0 => None, 1 => Some((&zero_view, 3)),
            2 => Some((&guide_view, 1)), _ => Some((&guide_view, 3)) };
        core.paint_transcript_source(&ProjectedScene::new(scene), span, 4, Size { width: DevicePixels(32), height: DevicePixels(32) }, wgpu::CompositeAlphaMode::Opaque,
            None, &mut encoder, &view, &mut offset, composited)?;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: 32 * 256, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo {
            buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(256), rows_per_image: Some(32) },
        }, extent);
        readbacks.push(buffer);
    }
    let submission = core.resources.queue.submit([encoder.finish()]).unwrap();
    renderer.check_gpu_errors()?;
    let mut images = Vec::new();
    for buffer in readbacks {
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        device.poll(wgpu::PollType::Wait { submission_index: Some(submission.clone()),
            timeout: Some(std::time::Duration::from_secs(30)) })?;
        rx.recv_timeout(std::time::Duration::from_secs(30))??;
        images.push(buffer.slice(..).get_mapped_range()?.to_vec());
        buffer.unmap();
    }
    assert_eq!(images[0], images[1], "zero-coverage composited replay is bit-exact ordinary replay");
    let pixel = |image: usize, x: usize, y: usize| -> [u16; 4] {
        let bytes = &images[image];
        let at = y * 256 + x * 8;
        std::array::from_fn(|i| u16::from_le_bytes(bytes[at + i * 2..at + i * 2 + 2].try_into().unwrap()))
    };
    let base = [0x4000, 0x3800, 0x3400, 0x3a00];
    let red = [0x3c00, 0, 0, 0x3c00];
    let blue = [0, 0, 0x3c00, 0x3c00];
    for image in [2, 3] {
        assert_eq!(pixel(image, 10, 10), base, "covered body restores nonblack HDR and alpha");
        assert_eq!(pixel(image, 10, 14), red, "exposed body stays sharp");
        assert_eq!(pixel(image, 20, 10), blue, "Lower coverage preserves Topbar-only ink");
        assert_eq!(pixel(image, 10, 20), [0, 0x3c00, 0, 0x3c00], "Composer foreground survives both covered scopes");
        assert_eq!(pixel(image, 2, 2), base, "physical crop isolation");
    }
    assert_eq!(pixel(2, 14, 10), red, "earlier callback retains its own mask");
    assert_eq!(pixel(3, 14, 10), [0x3e00, 0x3400, 0x3000, 0x3b00], "nested body uses Topbar half coverage once");
    assert_eq!(pixel(4, 10, 10), base, "later callback has an independent shifted crop");
    assert_eq!(pixel(4, 14, 10), [0x3e00, 0x3400, 0x3000, 0x3b00], "shifted local snapshot maps back to physical guide pixels");
    assert_eq!(pixel(2, 22, 10), blue);
    assert_eq!(pixel(3, 22, 10), base, "Topbar own segment retires only Topbar coverage");
    renderer.check_gpu_errors()?;
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn headless_renderer_captures_each_requested_size() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let mut scene = Scene::default();
    scene.insert_primitive(solid_quad(2.0, 2.0, 4.0, 3.0, gpui::red()));
    scene.finish();

    // 13 px rows are 52 bytes, forcing readback to strip copy-row padding.
    let image = renderer.render_scene_to_image(&scene, device_size(13, 7))?;
    assert_eq!(image.dimensions(), (13, 7));
    assert_pixel(&image, 0, 0, BLACK);
    assert_pixel(&image, 3, 3, RED);
    assert_pixel(&image, 12, 6, BLACK);

    let image = renderer.render_scene_to_image(&scene, device_size(17, 9))?;
    assert_eq!(image.dimensions(), (17, 9));
    assert_pixel(&image, 3, 3, RED);
    assert_pixel(&image, 16, 8, BLACK);

    let image = renderer.render_scene_to_image(&Scene::default(), device_size(13, 7))?;
    assert_eq!(image.dimensions(), (13, 7));
    assert!(image.pixels().all(|pixel| pixel.0 == BLACK));
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn headless_renderer_reuses_target_for_same_size() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let target_texture = |renderer: &WgpuHeadlessRenderer| {
        renderer
            .render_target
            .as_ref()
            .map(|target| target.texture.clone())
    };

    renderer.render_scene(&Scene::default(), device_size(16, 16))?;
    let first = target_texture(&renderer);
    assert!(first.is_some());

    renderer.render_scene(&Scene::default(), device_size(16, 16))?;
    assert_eq!(target_texture(&renderer), first);

    renderer.render_scene(&Scene::default(), device_size(16, 17))?;
    assert_ne!(target_texture(&renderer), first);
    Ok(())
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn headless_renderer_rejects_invalid_sizes() -> anyhow::Result<()> {
    let mut renderer = WgpuHeadlessRenderer::new()?;
    let too_large = renderer.core.max_texture_size as i32 + 1;

    for size in [
        device_size(0, 8),
        device_size(8, 0),
        device_size(-1, 8),
        device_size(too_large, 8),
    ] {
        assert!(
            renderer.render_scene(&Scene::default(), size).is_err(),
            "{size:?} should be rejected"
        );
        assert!(
            renderer
                .render_scene_to_image(&Scene::default(), size)
                .is_err(),
            "{size:?} should be rejected"
        );
    }

    // Rejection must leave the renderer usable.
    let image = renderer.render_scene_to_image(&Scene::default(), device_size(4, 4))?;
    assert_eq!(image.dimensions(), (4, 4));
    Ok(())
}

#[test]
fn webgl_shader_is_valid_wgsl_without_storage_buffers() {
    assert!(!WEBGL_SHADERS.contains("var<storage"));
    validate_wgsl(WEBGL_SHADERS, naga::valid::Capabilities::empty());
}

#[test]
fn storage_buffer_shader_is_valid_wgsl() {
    validate_wgsl(STORAGE_BUFFER_SHADERS, naga::valid::Capabilities::empty());
}

#[test]
fn subpixel_shader_is_valid_wgsl() {
    validate_wgsl(
        SUBPIXEL_SHADERS,
        naga::valid::Capabilities::DUAL_SOURCE_BLENDING,
    );
}

fn validate_wgsl(source: &str, capabilities: naga::valid::Capabilities) {
    let module = naga::front::wgsl::parse_str(source).expect("shader should parse");
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities)
        .validate(&module)
        .expect("shader should validate");
}

#[test]
fn webgl_record_sizes_match_shader_word_strides() {
    assert_eq!(std::mem::size_of::<Quad>(), 40 * 4);
    assert_eq!(std::mem::size_of::<Shadow>(), 28 * 4);
    assert_eq!(std::mem::size_of::<gpui::PathTile>(), 14 * 4);
    assert_eq!(std::mem::size_of::<gpui::PathCurve>(), 10 * 4);
    assert_eq!(std::mem::size_of::<gpui::PathPaint>(), 28 * 4);
    assert_eq!(std::mem::size_of::<Underline>(), 16 * 4);
    assert_eq!(std::mem::size_of::<MonochromeSprite>(), 28 * 4);
    assert_eq!(std::mem::size_of::<SubpixelSprite>(), 28 * 4);
    assert_eq!(std::mem::size_of::<PolychromeSprite>(), 24 * 4);
}

#[test]
fn webgl_quad_layout_matches_fixed_decoder() {
    let quad = Quad {
        order: 41,
        border_style: BorderStyle::Dashed,
        bounds: Bounds {
            origin: Point {
                x: 1.0.into(),
                y: 2.0.into(),
            },
            size: Size {
                width: 3.0.into(),
                height: 4.0.into(),
            },
        },
        content_mask: ContentMask {
            bounds: Bounds {
                origin: Point {
                    x: 5.0.into(),
                    y: 6.0.into(),
                },
                size: Size {
                    width: 7.0.into(),
                    height: 8.0.into(),
                },
            },
        },
        background: linear_gradient(
            11.0,
            linear_color_stop(
                Hsla {
                    h: 12.0,
                    s: 13.0,
                    l: 14.0,
                    a: 15.0,
                },
                16.0,
            ),
            linear_color_stop(
                Hsla {
                    h: 17.0,
                    s: 18.0,
                    l: 19.0,
                    a: 20.0,
                },
                21.0,
            ),
        )
        .color_space(ColorSpace::Oklab),
        border_color: Hsla {
            h: 22.0,
            s: 23.0,
            l: 24.0,
            a: 25.0,
        },
        corner_radii: Corners {
            top_left: 26.0.into(),
            top_right: 27.0.into(),
            bottom_right: 28.0.into(),
            bottom_left: 29.0.into(),
        },
        border_widths: Edges {
            top: 30.0.into(),
            right: 31.0.into(),
            bottom: 32.0.into(),
            left: 33.0.into(),
        },
    };

    let bytes = unsafe { WgpuRendererCore::instance_bytes(std::slice::from_ref(&quad)) };
    let words: &[u32] = bytemuck::cast_slice(bytes);
    assert_eq!(
        words,
        &[
            41,
            1,
            1.0_f32.to_bits(),
            2.0_f32.to_bits(),
            3.0_f32.to_bits(),
            4.0_f32.to_bits(),
            5.0_f32.to_bits(),
            6.0_f32.to_bits(),
            7.0_f32.to_bits(),
            8.0_f32.to_bits(),
            1,
            1,
            0,
            0,
            0,
            0,
            11.0_f32.to_bits(),
            12.0_f32.to_bits(),
            13.0_f32.to_bits(),
            14.0_f32.to_bits(),
            15.0_f32.to_bits(),
            16.0_f32.to_bits(),
            17.0_f32.to_bits(),
            18.0_f32.to_bits(),
            19.0_f32.to_bits(),
            20.0_f32.to_bits(),
            21.0_f32.to_bits(),
            0,
            22.0_f32.to_bits(),
            23.0_f32.to_bits(),
            24.0_f32.to_bits(),
            25.0_f32.to_bits(),
            26.0_f32.to_bits(),
            27.0_f32.to_bits(),
            28.0_f32.to_bits(),
            29.0_f32.to_bits(),
            30.0_f32.to_bits(),
            31.0_f32.to_bits(),
            32.0_f32.to_bits(),
            33.0_f32.to_bits(),
        ]
    );
}
