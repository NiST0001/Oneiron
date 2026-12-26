//! GPUI polychrome sprites sample the luma/chroma planes in the same pass.
use crate::video::{ChromaSiting, Yuv420Info, YuvRange, YuvTransfer};
use wgpu::util::DeviceExt;

pub(crate) struct YuvConverter {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl YuvConverter {
    pub(crate) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        use wgpu::{BindGroupLayoutEntry as Entry, BindingType, ShaderStages as Stage};
        let plane = |binding, visibility| Entry {
            binding, visibility,
            ty: BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2, multisampled: false,
            },
            count: None,
        };
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video_yuv420_layout"),
            entries: &[
                plane(0, Stage::VERTEX_FRAGMENT),
                Entry {
                    binding: 1, visibility: Stage::FRAGMENT,
                    ty: BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None,
                },
                plane(2, Stage::FRAGMENT),
                plane(3, Stage::FRAGMENT),
                Entry {
                    binding: 4, visibility: Stage::FRAGMENT, count: None,
                    ty: BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                },
            ],
        })
    }

    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let layout = Self::layout(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video_yuv420_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { layout, sampler }
    }

    pub(crate) fn bind_group(&self, device: &wgpu::Device,
        y: &wgpu::TextureView, u: &wgpu::TextureView, v: &wgpu::TextureView,
        info: Yuv420Info,
    ) -> wgpu::BindGroup {
        let range = match info.range { YuvRange::Limited => 0u32, YuvRange::Full => 1 };
        let transfer = match info.transfer { YuvTransfer::Bt709 => 0u32, YuvTransfer::Srgb => 1 };
        let siting = match info.siting { ChromaSiting::Center => 0u32, ChromaSiting::Left => 1, ChromaSiting::LeftTop => 2 };
        let params = [range, transfer, siting, 0u32];
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("video_yuv420_params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("video_yuv420_bind_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(y) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(u) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(v) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: buffer.as_entire_binding() },
            ],
        })
    }
}
