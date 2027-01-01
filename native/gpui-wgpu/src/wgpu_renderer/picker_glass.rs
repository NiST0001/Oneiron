// SPDX-License-Identifier: MITNC-1.0
use super::WgpuRendererCore;
use wgpu::util::DeviceExt;

pub(super) struct PickerGlass {
    color: wgpu::Texture,
    view: wgpu::TextureView,
    snapshot: wgpu::Texture,
    glass: wgpu::RenderPipeline,
    samples: wgpu::BindGroup,
    copy: wgpu::RenderPipeline,
    output: wgpu::BindGroup,
}

// Bounds, visible clip, corner radii, pointer/origin and material, in vertex attribute order.
type Pane = [[f32; 4]; 9];

fn pane(quad: &gpui::Quad, size: wgpu::Extent3d, optics: [[f32; 4]; 3]) -> Option<Pane> {
    let [mx, my, x, y, scale, lift, material, opacity] = quad.background.picker_glass_params()?;
    let b = quad.bounds;
    let c = quad.content_mask.bounds;
    let r = quad.corner_radii;
    let left = b.origin.x.0;
    let top = b.origin.y.0;
    let right = left + b.size.width.0;
    let bottom = top + b.size.height.0;
    let clip = [
        left.max(c.origin.x.0).max(0.0),
        top.max(c.origin.y.0).max(0.0),
        right.min(c.origin.x.0 + c.size.width.0).min(size.width as f32),
        bottom.min(c.origin.y.0 + c.size.height.0).min(size.height as f32),
    ];
    (clip[0] < clip[2] && clip[1] < clip[3] && opacity > 0.0).then_some([
        [left, top, right, bottom],
        clip,
        [r.top_left.0, r.top_right.0, r.bottom_right.0, r.bottom_left.0],
        [mx, my, x, y],
        [scale, lift, material, opacity],
        [size.width as f32, size.height as f32, quad.background.picker_light(), 0.],
        optics[0], optics[1], optics[2],
    ])
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    (0..2).all(|i| a[i].floor() < b[i + 2].ceil() && b[i].floor() < a[i + 2].ceil())
}

#[test]
fn picker_snapshot_splits_panes_sharing_an_aa_pixel() {
    let left = [0.0, 1.0, 10.2, 20.0];
    assert!(overlaps(left, [10.7, 1.0, 15.0, 20.0]));
    assert!(!overlaps(left, [11.0, 1.0, 15.0, 20.0]));
    assert!(!overlaps(left, [0.0, 20.0, 10.2, 25.0]));
}

impl PickerGlass {
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, size: wgpu::Extent3d) -> Self {
        let texture = |label, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                format,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let color =
            texture("picker color", wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let view = color.create_view(&Default::default());
        let snapshot = texture("picker backdrop", wgpu::TextureUsages::COPY_DST);
        let shader = device.create_shader_module(wgpu::include_wgsl!("picker_glass.wgsl"));
        let pipeline = |vs, fs, buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let glass = pipeline(
            "vs_glass",
            "fs_glass",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Pane>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4],
            })],
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let samples = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picker samples"),
            layout: &glass.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&snapshot.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let copy = pipeline("vs_present", "fs_present", &[]);
        let output = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picker output"),
            layout: &copy.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
        });
        Self { color, view, snapshot, glass, samples, copy, output }
    }

    pub(super) fn matches(&self, format: wgpu::TextureFormat, size: wgpu::Extent3d) -> bool {
        self.color.format() == format && self.color.size() == size
    }

    pub(super) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub(super) fn paint(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, quads: &[gpui::Quad], optics: Option<[[f32; 4]; 3]>) {
        let size = self.color.size();
        let optics = optics.unwrap_or([[1.; 4], [1., 1., 1., 120.], [1., 0.48, 0.1, 1.]]);
        let panes: Vec<_> = quads.iter().filter_map(|q| pane(q, size, optics)).collect();
        if panes.is_empty() {
            return;
        }
        let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("picker panes"),
            contents: bytemuck::cast_slice(&panes),
            usage: wgpu::BufferUsages::VERTEX,
        });
        // Siblings share one backdrop. Overlays take a fresh snapshot after lower panes draw.
        let mut start = 0;
        while start < panes.len() {
            let mut end = start;
            while let Some(p) = panes.get(end) {
                if panes[start..end].iter().any(|other| overlaps(other[1], p[1])) {
                    break;
                }
                // Maximum shader excursion: frost disc + chromatic bend, or mirror offset.
                let frost = if p[4][2] > 0.5 { 21.0 } else { 5.0 * p[6][0] };
                let pad = (frost + 6.0 * p[6][2]).max(12.0) * p[4][0] + 1.0;
                let [l, t, r, b] = p[1];
                let origin = wgpu::Origin3d { x: (l - pad).floor() as u32, y: (t - pad).floor() as u32, z: 0 };
                let extent = wgpu::Extent3d {
                    width: ((r + pad).ceil() as u32).min(size.width) - origin.x,
                    height: ((b + pad).ceil() as u32).min(size.height) - origin.y,
                    depth_or_array_layers: 1,
                };
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo { origin, ..self.color.as_image_copy() },
                    wgpu::TexelCopyTextureInfo { origin, ..self.snapshot.as_image_copy() },
                    extent,
                );
                end += 1;
            }
            let mut pass = WgpuRendererCore::main_pass(encoder, &self.view, wgpu::LoadOp::Load);
            pass.set_pipeline(&self.glass);
            pass.set_bind_group(0, &self.samples, &[]);
            pass.set_vertex_buffer(0, instances.slice(..));
            pass.draw(0..4, start as u32..end as u32);
            start = end;
        }
    }

    pub(super) fn present(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = WgpuRendererCore::main_pass(encoder, target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
        pass.set_pipeline(&self.copy);
        pass.set_bind_group(0, &self.output, &[]);
        pass.draw(0..4, 0..1);
    }
}
