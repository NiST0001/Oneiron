//! SDR I420 -> sRGB code values on the GPUI device. One fullscreen triangle writes
//! the dedicated video texture before the GPUI pass samples it.
use crate::video::{ChromaSiting, Yuv420Info, YuvRange, YuvTransfer};
use wgpu::util::DeviceExt;

const SHADER: &str = r#"
struct Varyings {
  @builtin(position) position: vec4<f32>,
  @location(0) uv: vec2<f32>,
}

struct Params {
  range: u32,
  transfer: u32,
  siting: u32,
  pad: u32,
}

@group(0) @binding(0) var t_y: texture_2d<f32>;
@group(0) @binding(1) var t_u: texture_2d<f32>;
@group(0) @binding(2) var t_v: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var<uniform> params: Params;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> Varyings {
  var positions = array<vec2<f32>, 3>(
    vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
  let p = positions[index];
  var out: Varyings;
  out.position = vec4<f32>(p, 0.0, 1.0);
  out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
  return out;
}

fn bt709_decode(v: vec3<f32>) -> vec3<f32> {
  let low = v / 4.5;
  let high = pow((v + vec3<f32>(0.099)) / 1.099, vec3<f32>(1.0 / 0.45));
  return select(high, low, v < vec3<f32>(0.081));
}

fn srgb_encode(v: vec3<f32>) -> vec3<f32> {
  let low = v * 12.92;
  let high = 1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055;
  return select(high, low, v <= vec3<f32>(0.0031308));
}

@fragment
fn fs(input: Varyings) -> @location(0) vec4<f32> {
  let dims = vec2<f32>(textureDimensions(t_y));
  let luma = textureSample(t_y, samp, input.uv).r;
  let shift = select(vec2<f32>(0.0), vec2<f32>(0.5) / dims, params.siting == 1u);
  let chroma_uv = input.uv + shift;
  let u = textureSample(t_u, samp, chroma_uv).r;
  let v = textureSample(t_v, samp, chroma_uv).r;
  var y = luma;
  var cb = u - 128.0 / 255.0;
  var cr = v - 128.0 / 255.0;
  if params.range == 0u {
    y = (luma - 16.0 / 255.0) * (255.0 / 219.0);
    cb = (u - 128.0 / 255.0) * (255.0 / 224.0);
    cr = (v - 128.0 / 255.0) * (255.0 / 224.0);
  }
  let r = y + 1.5748 * cr;
  let g = y - 0.187324 * cb - 0.468124 * cr;
  let b = y + 1.8556 * cb;
  var rgb = clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
  if params.transfer == 0u {
    rgb = srgb_encode(clamp(bt709_decode(rgb), vec3<f32>(0.0), vec3<f32>(1.0)));
  }
  return vec4<f32>(rgb, 1.0);
}
"#;

pub(crate) struct YuvConverter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl YuvConverter {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video_yuv420_shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video_yuv420_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2, multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2, multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2, multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("video_yuv420_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video_yuv420_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module, entry_point: Some("vs"), buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module, entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None, write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video_yuv420_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, layout, sampler }
    }

    pub(crate) fn bind_group(&self, device: &wgpu::Device, queue: &wgpu::Queue,
        y: &wgpu::TextureView, u: &wgpu::TextureView, v: &wgpu::TextureView,
        info: Yuv420Info,
    ) -> (wgpu::Buffer, wgpu::BindGroup) {
        let range = match info.range { YuvRange::Limited => 0u32, YuvRange::Full => 1 };
        let transfer = match info.transfer { YuvTransfer::Bt709 => 0u32, YuvTransfer::Srgb => 1 };
        let siting = match info.siting { ChromaSiting::Center => 0u32, ChromaSiting::LeftTop => 1 };
        let params = [range, transfer, siting, 0u32];
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("video_yuv420_params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("video_yuv420_bind_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(y) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(u) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(v) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: buffer.as_entire_binding() },
            ],
        });
        let _ = queue;
        (buffer, group)
    }

    pub(crate) fn convert(&self, device: &wgpu::Device, queue: &wgpu::Queue,
        target: &wgpu::TextureView, group: &wgpu::BindGroup,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("video_yuv420_encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("video_yuv420_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target, resolve_target: None, depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(Some(encoder.finish()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn device() -> (Arc<wgpu::Device>, Arc<wgpu::Queue>) {
        gpui::block_on(async {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::all(), flags: wgpu::InstanceFlags::default(),
                backend_options: wgpu::BackendOptions::default(),
                memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(), display: None,
            });
            let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower, compatible_surface: None,
                force_fallback_adapter: false, apply_limit_buckets: false,
            }).await.unwrap();
            let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("video_convert_test"), required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()).using_alignment(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage, trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            }).await.unwrap();
            (Arc::new(device), Arc::new(queue))
        })
    }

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
                YuvTransfer::Srgb => return c,
            };
            let out = if linear <= 0.0031308 { linear * 12.92 } else { 1.055 * linear.powf(1. / 2.4) - 0.055 };
            (out * 255.).round()
        })
    }

    fn convert_flat(y: u8, u: u8, v: u8, info: Yuv420Info) -> [u8; 4] {
        let (device, queue) = device();
        let (width, height) = (4u32, 4u32);
        let (cw, ch) = (2u32, 2u32);
        let plane = |value: u8, w: u32, h: u32, usage: wgpu::TextureUsages| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("test_plane"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm, usage: usage | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &vec![value; (w * h) as usize],
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        };
        let (_ty, ty) = plane(y, width, height, wgpu::TextureUsages::TEXTURE_BINDING);
        let (_tu, tu) = plane(u, cw, ch, wgpu::TextureUsages::TEXTURE_BINDING);
        let (_tv, tv) = plane(v, cw, ch, wgpu::TextureUsages::TEXTURE_BINDING);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test_target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let converter = YuvConverter::new(&device);
        let (_buffer, group) = converter.bind_group(&device, &queue, &ty, &tu, &tv, info);
        converter.convert(&device, &queue, &view, &group);
        let padded = 256u32;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("test_readback"), size: padded as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout {
                offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height),
            }},
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let submission = queue.submit(Some(encoder.finish()));
        let (sender, receiver) = std::sync::mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |result| { let _ = sender.send(result); });
        device.poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: Some(std::time::Duration::from_secs(30)) }).unwrap();
        receiver.recv().unwrap().unwrap();
        let data = readback.slice(..).get_mapped_range().unwrap();
        let pixel = [data[0], data[1], data[2], data[3]];
        drop(data);
        readback.unmap();
        pixel
    }

    #[test]
    fn i420_limited_and_full_colors_match_the_sdr_reference() {
        let limited = Yuv420Info { range: YuvRange::Limited, transfer: YuvTransfer::Bt709, siting: ChromaSiting::LeftTop };
        for (y, u, v) in [(16u8, 128u8, 128u8), (235, 128, 128), (63, 102, 240), (128, 128, 128), (35, 210, 146)] {
            let got = convert_flat(y, u, v, limited);
            let expected = reference(y, u, v, limited);
            for channel in 0..3 {
                assert!((got[channel] as f64 - expected[channel]).abs() <= 2., "limited {y}/{u}/{v} got {got:?} want {expected:?}");
            }
            assert_eq!(got[3], 255);
        }
        let full = Yuv420Info { range: YuvRange::Full, transfer: YuvTransfer::Bt709, siting: ChromaSiting::Center };
        for (y, u, v) in [(0u8, 128u8, 128u8), (255, 128, 128), (76, 85, 255), (150, 44, 21)] {
            let got = convert_flat(y, u, v, full);
            let expected = reference(y, u, v, full);
            for channel in 0..3 {
                assert!((got[channel] as f64 - expected[channel]).abs() <= 2., "full {y}/{u}/{v} got {got:?} want {expected:?}");
            }
        }
    }
}
