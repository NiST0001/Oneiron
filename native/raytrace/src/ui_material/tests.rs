use super::*;

#[test]
fn upward_tag_preserves_finite_shape_profile_clip_and_gpu_abi() {
    let viewport = [200., 160.];
    let segment = UiLight::graded_segment(13, [20., 90.], [80., 90.], viewport,
        UI_GOLD, 2., [1.65, 0.5]).unwrap();
    let clip = [30., 0., 70., 91.];
    let clipped = segment.clipped_to(clip).unwrap();
    let tab = UiLight::topbar_tab(60., [0., 91.], viewport, 80.).unwrap();
    for lamp in [segment, clipped, tab] {
        let ordinary = lamp.gpu().unwrap();
        let upward = lamp.upward().gpu().unwrap();
        assert_eq!(upward.shape[0], ordinary.shape[0] + 0.25);
        assert_eq!(upward.shape[1..], ordinary.shape[1..]);
        assert_eq!(upward.position, ordinary.position);
        assert_eq!(upward.params, ordinary.params);
        assert_eq!(upward.color, ordinary.color);
        assert_eq!(lamp.upward().upward(), lamp.upward());
    }
    assert_eq!(segment.upward().clipped_to(clip), Some(clipped.upward()));
    assert_eq!(tab.upward().trapezoid_corners(), tab.trapezoid_corners());
    assert_eq!(std::mem::size_of::<GpuUiLight>(), 64);
    // A colliding ID alone has no emission-direction meaning.
    assert_eq!(UiLight { id: 9044, ..segment }.gpu().unwrap().shape[0], 2.);
}

#[test]
fn attenuation_metadata_spans_sixteen_lanes_after_real_lights() {
    for count in [0usize, 1, 15, 16, 17, 33] {
        let lamp = UiLight::topbar_tab(80.0, [10.0, 20.0], [160.0, 120.0], 40.0).unwrap().gpu().unwrap();
        let mut packed = vec![lamp; count];
        let values: Vec<_> = (0..count).map(|i| i as f32 + 0.25).collect();
        append_light_attenuations(&mut packed, &values);
        assert_eq!(packed.len(), light_storage_blocks(count).unwrap());
        for (id, expected) in values.iter().enumerate() {
            let lanes: &[f32] = bytemuck::cast_slice(&packed[count + id / 16..count + id / 16 + 1]);
            assert_eq!(lanes[id % 16], *expected);
        }
        assert_eq!(std::mem::size_of::<GpuUiLight>(), 64);
    }
    assert_eq!(light_storage_blocks(usize::MAX), None);
}

#[test]
fn resolve_spans_keep_disabled_slots_and_use_effective_clip_bounds() {
    let disc = UiLight {
        id: 1, center: [50.0, 50.0], viewport: [100.0, 100.0], color: UI_BLUE,
        power: 1.0, shape: UiLightShape::Disc { radius: 30.0 },
    };
    let visible = disc.clipped_to([50.0, 40.0, 70.0, 60.0]).unwrap().gpu().unwrap();
    let tail = UiLight { center: [90.0, 80.0], ..disc }.gpu().unwrap();
    let dark = UiLight { power: 0.0, ..disc }.gpu().unwrap();
    let black = UiLight { color: [0.0; 3], ..disc }.gpu().unwrap();
    let mut lights = [dark; 10];
    lights[1] = black;
    lights[4] = visible;
    lights[8] = visible;
    lights[9] = tail;
    let spans = UiLightSpans::from_gpu(&lights);
    assert_eq!(UiLightSpans::from_gpu(&lights[..8]).width, 0);
    assert_eq!(spans.width, 3);
    assert_eq!(spans.bounds, [UiLightSpans::EMPTY, visible.params, visible.params, tail.params]);
    assert_ne!(visible.params, disc.gpu().unwrap().params);
    assert_eq!(spans.max_pixel, 1. / 100.);
    let mut mixed = lights;
    mixed[9] = UiLight { viewport: [100., 80.], ..disc }.gpu().unwrap();
    assert_eq!(UiLightSpans::from_gpu(&mixed).max_pixel, 1. / 80.);

    lights[5] = tail;
    assert_eq!(UiLightSpans::from_gpu(&lights).bounds[1], [
        visible.params[0].min(tail.params[0]), visible.params[1].min(tail.params[1]),
        visible.params[2].max(tail.params[2]), visible.params[3].max(tail.params[3]),
    ]);
}

#[test]
fn resolve_span_boundary_includes_square_footprint_and_rounded_ties() {
    // Mirrors the shader's outward comparisons, also used by lens_light_aabb.
    let misses = |[lx, ly, hx, hy]: [f32; 4], [x, y]: [f32; 2], width: f32, aperture: f32| {
        let margin = aperture.max(0.5 * width);
        let outside = |p: f32, lo: f32, hi: f32| {
            let scale = lo.abs().max(hi.abs()).max(margin);
            let reach = margin + (scale * 9.536743e-7 + 1.0e-37);
            p < lo - reach || p > hi + reach
        };
        lx > hx || ly > hy || (margin < 1.0e30 && (outside(x, lx, hx) || outside(y, ly, hy)))
    };
    let bounds = [-0.1, -0.1, 0.1, 0.1];
    let edge = 0.1_f32 + 0.2;
    assert!(edge - bounds[2] > 0.2); // A gap comparison would reject the rounded tie.
    assert!(!misses(bounds, [edge, 0.0], 0.4, 0.1));
    assert!(!misses(bounds, [-edge, -edge], 0.1, 0.2));
    assert!(!misses(bounds, [edge.next_up(), 0.0], 0.4, 0.1));
    assert!(misses(bounds, [0.301, 0.0], 0.4, 0.1));
    assert!(misses(UiLightSpans::EMPTY, [0.0, 0.0], 1.0, f32::MAX));
    assert!(!misses(bounds, [0.0, 0.0], 1.0, f32::MAX));
}

#[test]
fn film_band_packs_exact_vertices_bounds_and_tip_in_64_bytes() {
    let a = [64.0, 72.0, 112.0];
    let b = [128.0, 104.0, 104.0];
    let c = [160.0, 86.0, 122.0];
    let viewport = [256.0; 2];
    let color = [1.0, 0.35, 0.02];
    let film = UiLight::film_band(6150, a, b, viewport, color, 0.08).unwrap();
    assert_eq!(std::mem::size_of::<GpuUiLight>(), 64);
    let GpuUiLight { position, shape, color: rgb_power, params } = film.gpu().unwrap();
    assert_eq!(position, [0.8 - 192.0/256.0, 0.5 - 112.0/256.0, 0.8 - 128.0/256.0, 0.5 - 104.0/256.0]);
    assert_eq!(shape, [5.0, 0.5 - 72.0/256.0, position[3], 1.0/256.0]);
    assert_eq!(rgb_power, [1.0, 0.35, 0.02, 0.08]);
    assert_eq!(params, [position[0], position[1], position[2], shape[1]]);
    let next = UiLight::film_band(6151, b, c, viewport, color, 0.08).unwrap().gpu().unwrap();
    assert_eq!(next.position[..2], position[2..]);
    assert_eq!(next.shape[1], shape[2]);
    assert_eq!(film.clipped_to([64.0, 72.0, 128.0, 112.0]), Some(film));
    assert!(film.clipped_to([65.0, 72.0, 128.0, 112.0]).is_none());
    let mut retired = film;
    retired.power = 0.0;
    assert_eq!(retired.gpu().unwrap().color[3], 0.0);
}

#[test]
fn film_band_rejects_empty_or_malformed_inputs() {
    let a = [64.0, 72.0, 112.0];
    let b = [128.0, 104.0, 104.0];
    let v = [256.0; 2];
    let rgb = [1.0, 0.35, 0.02];
    for (a,b) in [(a,a), (b,a), ([64.0, 72.0, 72.0],b), ([64.0, 92.0, 72.0],b),
        (a,[128.0, 112.0, 100.0]), ([f32::NAN, 72.0, 112.0],b), (a,[128.0, 100.0, f32::INFINITY])] {
        assert!(UiLight::film_band(0, a, b, v, rgb, 0.08).is_none());
    }
    for (v, rgb, power) in [(v,rgb,0.0), (v,rgb,-1.0), (v,rgb,f32::NAN), (v,rgb,f32::INFINITY),
        ([256.0, 0.0],rgb,0.08), ([256.0, f32::MAX],rgb,0.08), (v,[-1.0, 1.0, 1.0],0.08)] {
        assert!(UiLight::film_band(0, a, b, v, rgb, power).is_none());
    }
    let mut invalid = UiLight::film_band(0, a, b, v, rgb, 0.08).unwrap();
    invalid.shape = UiLightShape::FilmBand { left: b, right: a };
    assert!(invalid.gpu().is_err());
}

#[test]
#[ignore = "explicit headless readback on a hardware Vulkan GPU"]
fn film_band_vulkan() {
    use crate::{glass_surface::{ChatGlassSurface, GlassSurface}, panel::{Control::*, PanelEdit},
        renderer::{RenderOptions, Renderer}};
    const W: u32 = 512;
    const H: u32 = 256;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    assert_eq!(info.backend, wgpu::Backend::Vulkan);
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    eprintln!("Film GPU: {} ({})", info.name, info.driver_info);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()), ..Default::default()
    })).unwrap();
    let size = wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 };
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = device.create_texture(&wgpu::TextureDescriptor { label: Some("film fixture"), size,
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[],
        texture_binding_view_dimension: None });
    let view = target.create_view(&Default::default());
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("film readback"),
        size: u64::from(4*W*H), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut r = pollster::block_on(Renderer::new_shared(&adapter, device.clone(), queue.clone(), W, H, format,
        RenderOptions::default(), false)).unwrap();
    let finish = |r: &Renderer| match r.finish() {
        Ok(error) => assert!(error.is_none(), "{error:?}"),
        Err(error) => {
            eprintln!("film GPU completion unknown, retaining fixture: {error}");
            loop { std::thread::park(); }
        }
    };
    let draw = |r: &mut Renderer, label: &str| {
        let rendered = r.render_into(false, false, &view);
        if rendered.is_err() { finish(r); }
        rendered.unwrap();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut copy = device.create_command_encoder(&Default::default());
        copy.copy_texture_to_buffer(wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0,
            origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }, wgpu::TexelCopyBufferInfo {
            buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4*W), rows_per_image: Some(H) }
        }, size);
        queue.submit([copy.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| { let _ = tx.send(result); });
        finish(r);
        rx.try_recv().expect("completed readback callback").unwrap();
        assert!(pollster::block_on(scope.pop()).is_none());
        let data = buffer.get_mapped_range(..).unwrap();
        let rgb = crate::capture::rgb(&data, W, H, false).unwrap();
        drop(data);
        buffer.unmap();
        if let Some(dir) = std::env::var_os("ONEIRON_FILM_EVIDENCE_DIR") {
            crate::capture::write_ppm(&std::path::PathBuf::from(dir).join(format!("{label}.ppm")), W, H, &rgb, format, 1).unwrap();
        }
        rgb
    };
    let [w,h] = [W as f32, H as f32];
    r.set_composer_visible(false);
    assert_eq!(r.set_chat_glass(&[ChatGlassSurface { surface: GlassSurface { x: 32.0, y: 50.0,
        width: 448.0, height: 150.0, corner_radius: 12.0, viewport_width: w, viewport_height: h },
        clip: [32.0, 50.0, 480.0, 200.0] }]), Ok(true));
    for (control,value) in [(Glass,1.0), (Opacity,0.0), (BackgroundBlur,0.0), (ReflectionStrength,0.0),
        (ReflectionRoughness,0.35), (AntiAlias,0.0), (Sharpen,0.0), (Exposure,0.0)] {
        r.apply_panel_edit(PanelEdit::scalar(control,value)).unwrap();
    }
    assert!(r.update_media_background(1,1,1,1,&[10,13,18,255]).unwrap());
    let base = draw(&mut r,"base");
    r.apply_panel_edit(PanelEdit::scalar(ReflectionStrength,0.8)).unwrap();
    let rough_base = draw(&mut r,"rough-base");
    r.apply_panel_edit(PanelEdit::scalar(ReflectionRoughness,0.0)).unwrap();
    let delta_base = draw(&mut r,"delta-base");
    r.apply_panel_edit(PanelEdit::scalar(ReflectionStrength,0.0)).unwrap();
    r.apply_panel_edit(PanelEdit::scalar(ReflectionRoughness,0.35)).unwrap();
    // Producer's visible mask starts at x=90.5 and ends at y=124.
    let mask = [90.5,100.0,340.0,124.0];
    let make = |id,a,b,rgb| UiLight::film_band(id,a,b,[w,h],rgb,0.10).unwrap().clipped_to(mask).unwrap();
    let (a,b,c) = ([90.5,118.0,124.0], [130.5,116.0,124.0], [170.5,114.0,124.0]);
    let gold = [1.0,0.45,0.04];
    let blue = [0.04,0.30,1.0];
    let lamps = [make(6150,a,b,gold), make(6151,b,c,gold),
        make(6152,[280.5,116.0,124.0],[312.5,124.0,124.0],blue)];
    assert_eq!(r.set_ui_lights(&lamps), Ok(true));
    let direct = draw(&mut r,"direct");
    let code = |f: &[u8], x, y, c| f[3*(y*W+x) as usize+c];
    let linear = |f: &[u8], x, y, c| oneiron_ui::color::srgb_to_linear(f32::from(code(f,x,y,c))/255.0);
    let core = |x,y,c| linear(&direct,x,y,c)-linear(&base,x,y,c);
    let cover = [core(90,121,0), core(130,121,0), core(311,123,2), core(312,123,2)];
    eprintln!("Film direct: half-edge, join, penultimate, tip = {cover:?}");
    for (actual,expected) in cover.into_iter().zip([0.05,0.10,0.025,0.003125]) {
        assert!((actual-expected).abs() < 0.002, "linear core {actual} vs {expected}");
    }
    for y in 0..H {
        for x in 0..W {
            if !(90..=312).contains(&x) || !(114..124).contains(&y) || (171..280).contains(&x) {
                for c in 0..3 { assert_eq!(code(&direct,x,y,c),code(&base,x,y,c), "escaped direct at {x},{y}"); }
            }
        }
    }
    assert_eq!(r.set_ui_lights(&lamps), Ok(false));
    assert!(!r.needs_frame(false));
    // Split vs unsplit collinear polygon: no additive seam or pixel gap.
    assert_eq!(r.set_ui_lights(&[make(6150,a,c,gold), lamps[2]]), Ok(true));
    let whole = draw(&mut r,"whole");
    assert!(whole.iter().zip(&direct).all(|(a,b)| a.abs_diff(*b) <= 1));
    assert_eq!(r.set_ui_lights(&lamps), Ok(true));
    r.apply_panel_edit(PanelEdit::scalar(ReflectionStrength,0.8)).unwrap();
    let reflected = draw(&mut r,"rough");
    let off_core = [(130,0),(292,2)].map(|(x,c)| {
        i16::from(code(&reflected,x,125,c))-i16::from(code(&rough_base,x,125,c))
    });
    eprintln!("Film off-core rough R (SDR code increments gold/blue): {off_core:?}");
    assert!(off_core.into_iter().all(|r| r >= 4));
    r.apply_panel_edit(PanelEdit::scalar(ReflectionRoughness,0.0)).unwrap();
    let delta = draw(&mut r,"delta");
    for (x,c) in [(130,0),(292,2)] {
        assert_eq!(code(&delta,x,125,c),code(&delta_base,x,125,c),"delta outside the footprint");
        assert!(code(&delta,x,122,c) > code(&direct,x,122,c),"missing finite delta return");
    }
    assert_eq!(r.set_ui_lights(&[]), Ok(true));
    assert!(draw(&mut r,"retired") == delta_base, "stale direct or reflected film");
    assert_eq!(r.set_ui_lights(&[]), Ok(false));
    finish(&r);
}

#[test]
fn gpu_conversion_uses_logical_canvas_and_preserves_index() {
    let empty = GpuUiMaterial::from_snapshot(UiMaterialSnapshot::default(), 17);
    assert_eq!(empty.position, [0.0, 0.0, 0.495, 0.0]);
    assert_eq!(empty.shape, [0.0; 4]);
    assert_eq!(empty.indices, [17, 1.0f32.to_bits(), 1.0f32.to_bits(), 0]);
    let snapshot = UiMaterialSnapshot { glass: None, emission: Some(UiEmission {
        center: [400.0, 300.0], viewport: [800.0, 600.0], rotation: 0.0, scale: [1.0, 1.0],
        size: 100.0, power: 20_000.0,
    }) };
    let gpu = GpuUiMaterial::from_snapshot(snapshot, u32::MAX);
    assert!((gpu.position[0] - (0.8 - 400.0 / 600.0)).abs() < 1e-6);
    assert_eq!(gpu.position[1], 0.0);
    assert_eq!(gpu.position[2], 0.495);
    assert!((gpu.position[3] - 30.0 / 600.0).abs() < 1.0e-6);
    assert_eq!(gpu.shape, [1.0, 0.0, 3.0 / 600.0, 10_000.0]);
    let mut dark = snapshot;
    dark.emission.as_mut().unwrap().power = 0.0;
    let dark_gpu = GpuUiMaterial::from_snapshot(dark, 7);
    assert_eq!(dark_gpu.shape[3], 0.0);
    let mut rotated = snapshot;
    rotated.emission.as_mut().unwrap().rotation = 0.3;
    rotated.emission.as_mut().unwrap().scale = [1.2, 0.8];
    let gpu = GpuUiMaterial::from_snapshot(rotated, 7);
    assert!(gpu.shape[0] > 0.0 && gpu.shape[1] < 0.0, "GPUI and world rotation must share the same geometry");
    assert_eq!(gpu.indices, [7, 1.2f32.to_bits(), 0.8f32.to_bits(), 0]);
    assert_eq!(std::mem::size_of::<GpuUiMaterial>(), 48);
}

#[test]
fn coloured_light_conversion_and_validation() {
    let mut light = UiLight { id: 4, center: [400.0, 300.0], viewport: [800.0, 600.0], color: [0.1, 0.3, 1.0], power: 3.0, shape: UiLightShape::Ring { radius: 30.0, stroke: 4.0 } };
    let gpu = light.gpu().unwrap();
    assert_eq!(std::mem::size_of::<GpuUiLight>(), 64);
    assert_eq!(gpu.shape, [1.0, 30.0 / 600.0, 4.0 / 600.0, 1.0 / 600.0]);
    assert_eq!(gpu.color, [0.1, 0.3, 1.0, 3.0]);
    light.shape = UiLightShape::Disc { radius: 5.0 };
    assert_eq!(light.gpu().unwrap().shape[0], 0.0);
    let end = [420.0, 350.0];
    light.shape = UiLightShape::Segment { end, stroke: 2.0 };
    let uniform = light.gpu().unwrap();
    assert_eq!(uniform.shape, [2.0, 0.0, 2.0 / 600.0, 1.0 / 600.0]);
    light.shape = UiLightShape::FadedSegment { end, stroke: 2.0 };
    let faded = light.gpu().unwrap();
    assert_eq!(faded.shape, [2.0, 1.0, 2.0 / 600.0, 1.0 / 600.0]);
    assert_eq!(faded.position, uniform.position);
    assert_eq!(faded.params, uniform.params);
    assert_eq!(faded.color, uniform.color);
    light.shape = UiLightShape::Segment { end: light.center, stroke: 2.0 };
    assert!(light.gpu().is_err());
    light.shape = UiLightShape::FadedSegment { end: light.center, stroke: 2.0 };
    assert!(light.gpu().is_err());
    light.shape = UiLightShape::Ring { radius: 2.0, stroke: 4.0 };
    assert!(light.gpu().is_err());
    light.shape = UiLightShape::Disc { radius: 5.0 };
    light.color[0] = f32::NAN;
    assert!(light.gpu().is_err());
}

#[test]
fn graded_segment_packs_one_capsule_and_preserves_authored_powers_through_clip() {
    let (a, b, viewport) = ([20.0, 30.0], [80.0, 60.0], [120.0, 100.0]);
    let make = |powers| UiLight::graded_segment(9100, a, b, viewport, [0.2, 0.5, 1.0], 4.0, powers);
    assert_eq!(std::mem::size_of::<GpuUiLight>(), 64);
    let lamp = make([1.0, 4.0]).unwrap();
    let gpu = lamp.gpu().unwrap();
    assert_eq!((lamp.center, lamp.power), (b, 4.0));
    assert_eq!(gpu.shape, [2.0, 0.25, 0.04, 0.01]);
    let cut = lamp.clipped_to([31.0, 0.0, 72.0, 100.0]).unwrap().gpu().unwrap();
    assert_eq!((cut.position, cut.shape, cut.color), (gpu.position, gpu.shape, gpu.color));
    assert!(cut.params[0] > gpu.params[0] && cut.params[2] < gpu.params[2]);
    assert!(lamp.clipped_to([20.0, 50.0, 30.0, 60.0]).is_none());
    assert_eq!(make([4.0, 0.0]).unwrap().gpu().unwrap().shape[1], 2.0);
    assert_eq!(make([4.0, 4.0]).unwrap().gpu().unwrap().shape[1], 0.0);
    for powers in [[0.0; 2], [-1.0, 1.0], [f32::NAN, 1.0], [1.0, f32::INFINITY]] {
        assert!(make(powers).is_none());
    }
    assert!(UiLight::graded_segment(9100, a, a, viewport, [1.0; 3], 4.0, [1.0, 0.0]).is_none());
    assert!(UiLight::graded_segment(9100, a, b, [120.0, 0.0], [1.0; 3], 4.0, [1.0, 0.0]).is_none());
    assert!(UiLight::graded_segment(9100, a, b, viewport, [1.0; 3], 0.0, [1.0, 0.0]).is_none());
}

#[test]
fn clipped_rail_lights_keep_source_and_fade_origin() {
    let light = UiLight { id: 100, center: [58.0, 112.0], viewport: [800.0, 400.0],
        color: [1.0;3], power: 1.0, shape: UiLightShape::Ring { radius: 23.125, stroke: 1.75 } };
    let partial = light.clipped_to([0.0, 24.0, 117.0, 100.0]).unwrap().gpu().unwrap();
    let full = light.gpu().unwrap();
    assert_eq!(partial.position, full.position);
    assert_eq!(partial.shape, full.shape);
    assert_eq!(partial.params[1], 0.5 - 100.0 / 400.0);
    assert!(light.clipped_to([0.0, 24.0, 117.0, 88.0]).is_none());
    assert!(light.clipped_to([57.0, 111.0, 59.0, 113.0]).is_none());
    let tail = UiLight { shape: UiLightShape::FadedSegment { end: [58.0, 144.0], stroke: 0.6 }, ..light };
    let clipped = tail.clipped_to([0.0, 120.0, 117.0, 140.0]).unwrap().gpu().unwrap();
    assert_eq!(clipped.position, tail.gpu().unwrap().position);
    assert_eq!(clipped.shape[1], 1.0);
    assert!(clipped.params[1] > tail.gpu().unwrap().params[1]);
    let diagonal = UiLight { center: [0.0, 0.0], shape: UiLightShape::Segment { end: [100.0, 100.0], stroke: 0.6 }, ..light };
    assert!(diagonal.clipped_to([8.0, 90.0, 10.0, 100.0]).is_none());
    assert!(diagonal.clipped_to([10.0, 10.0, 20.0, 20.0]).is_some());
    assert_eq!(std::mem::size_of::<GpuUiLight>(), 64);
}

#[test]
fn topbar_trapezoid_packs_world_bounds_and_keeps_light_abi() {
    let mut tab = UiLight::topbar_tab(200.0, [0.0, 91.0], [800.0, 800.0], 88.0).unwrap();
    assert_eq!(tab.id, 9000);
    assert_eq!(tab.power, 7.48);
    assert_eq!(tab.trapezoid_corners().unwrap(), [[176.0,85.5], [224.0,85.5], [240.0,91.0], [160.0,91.0]]);
    let gpu = tab.gpu().unwrap();
    assert_eq!(std::mem::size_of::<GpuUiLight>(), 64);
    assert_eq!(tab.trapezoid_corner_radius(), 0.8);
    assert_eq!(gpu.position[2..], [0.05, 0.8 / 800.0]);
    assert_eq!(gpu.shape, [4.0, 0.03, 0.0034375, 0.00125]);
    let [x, y, b, radius] = gpu.position;
    let h = gpu.shape[2];
    assert_eq!(gpu.params, [x-b, y-h, x+b, y+h]);
    let relocated = UiLight { id: 42, ..tab };
    assert_eq!(relocated.trapezoid_corner_radius(), tab.trapezoid_corner_radius());
    assert_eq!(relocated.trapezoid_corners(), tab.trapezoid_corners());
    let unmounted = relocated.gpu().unwrap();
    assert_eq!(unmounted.position, [x, y, b, -radius]);
    assert_eq!(unmounted.shape, gpu.shape);
    assert_eq!(unmounted.params, gpu.params);
    let sharp = UiLight { shape: UiLightShape::Trapezoid { top_width: 48.0, bottom_width: 80.0, height: 5.5 }, ..tab };
    assert_eq!(sharp.trapezoid_corner_radius(), 0.0);
    assert_eq!(sharp.gpu().unwrap().position, [x, y, b, 0.08]);
    assert_eq!(sharp.gpu().unwrap().shape, [3.0, 0.03, 0.0034375, 0.00125]);
    assert_eq!(gpu.color, [0.30, 0.80, 1.0, 7.48]);
    for (top_width, bottom_width, height) in [(0.0,80.0,2.0), (80.0,48.0,2.0), (48.0,80.0,0.0), (48.0,f32::INFINITY,2.0)] {
        tab.shape = UiLightShape::Trapezoid { top_width, bottom_width, height };
        assert!(tab.gpu().is_err());
    }
}

#[test]
fn rounded_tab_radius_shrinks_and_leaves_straight_edges() {
    for (bar_height, slot_width) in [(91.0, 8.0), (2.25, 80.0), (91.0, 0.125), (1.3125, 0.25)] {
        let tab = UiLight::topbar_tab(4.0, [0.0, bar_height], [128.0; 2], slot_width).unwrap();
        let [[tl, ty], [tr, _], [br, by], _] = tab.trapezoid_corners().unwrap();
        let h = by - ty;
        let r = tab.trapezoid_corner_radius();
        let run = br - tr;
        let k = (h.hypot(run) + run) / h;
        assert!(r > 0.0 && r < 0.8 && r <= 0.18*h + 1.0e-6);
        assert!(2.0*r*k < slot_width && 2.0*r/k < tr-tl && 2.0*r < h);
        assert_eq!(tab.gpu().unwrap().position[3], r/128.0);
    }
    let short = UiLight::topbar_tab(4.0, [0.0, 2.25], [128.0; 2], 80.0).unwrap();
    assert_eq!(short.trapezoid_corner_radius(), 0.18 * 2.25);
    let tab = UiLight::topbar_tab(4.0, [0.0, 91.0], [128.0; 2], 80.0).unwrap();
    let narrow = UiLight { shape: UiLightShape::RoundedTrapezoid { top_width: 0.1, bottom_width: 1.0, height: 9.0, radius: 0.8 }, ..tab };
    assert!((0.0..0.03).contains(&narrow.trapezoid_corner_radius()) && narrow.gpu().is_ok());
    let bad = UiLight { shape: UiLightShape::RoundedTrapezoid { top_width: 48.0, bottom_width: 80.0, height: 5.5, radius: f32::NAN }, ..tab };
    assert!(bad.gpu().is_err());
    let disc = UiLight { shape: UiLightShape::Disc { radius: 1.0 }, ..tab };
    assert_eq!(disc.trapezoid_corner_radius(), 0.0);
}

#[test]
fn validates_emission_and_empty_snapshot() {
    assert!(UiMaterialSnapshot::default().validate().is_ok());
    let mut emission = UiEmission { center: [12.0, 30.0], viewport: [800.0, 600.0], rotation: 0.0, scale: [1.0, 1.0], size: 16.0, power: 0.0 };
    assert!(emission.validate().is_ok());
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        emission.scale = [1.0, invalid];
        assert!(emission.validate().is_err());
    }
    emission.scale = [1.0, 1.0];
    emission.power = f32::NAN;
    assert!(emission.validate().is_err());
    emission.power = 1.0;
    emission.viewport[1] = 0.0;
    assert!(emission.validate().is_err());
}
