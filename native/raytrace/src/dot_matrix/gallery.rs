//! One set of stills for Appearance. Record on the background executor with
//! mapped-at-creation uploads, so leaving the window can discard *unsubmitted* work.
use super::{DotMatrix, DotSource, Landscape, Print, half_to_linear, landscape};
use oneiron_ui::color::linear_to_srgb;
use wgpu::util::DeviceExt;

pub struct WallpaperGallery {
    commands: wgpu::CommandBuffer,
    pixels: wgpu::Buffer,
}

impl WallpaperGallery {
    pub const SIZE: (u32, u32) = (512, 288);
    pub const FRAME_BYTES: usize = (Self::SIZE.0 * Self::SIZE.1 * 4) as usize;

    /// BGRA8 sRGB: Dawn, the original city plates, then the bundled prints.
    pub const BUILTINS: usize = 1 + Landscape::ALL.len() + landscape::PRINTS.len();

    pub fn prepare(device: &wgpu::Device, seed: u32) -> Result<Self, String> {
        Self::record(device, Some(seed), landscape::PRINTS.map(|(_, text)| text).into_iter())
    }

    pub fn imported(device: &wgpu::Device, text: &str) -> Result<Self, String> {
        Self::record(device, None, std::iter::once(text))
    }

    fn record<'a>(device: &wgpu::Device, seed: Option<u32>, prints: impl ExactSizeIterator<Item = &'a str>) -> Result<Self, String> {
        let count = prints.len() + seed.map_or(0, |_| 1 + Landscape::ALL.len());
        let (width, height) = Self::SIZE;
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let label = Some("appearance wallpaper gallery");
        // Match the live target: encoding between translucent layers accumulates rounding errors.
        let row_bytes = width * 8; // RGBA16Float
        let frame_bytes = u64::from(row_bytes) * u64::from(height);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DotMatrix::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = target.create_view(&Default::default());
        let pixels = device.create_buffer(&wgpu::BufferDescriptor {
            label,
            size: frame_bytes * count as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let upload = |contents: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label,
                contents,
                usage: wgpu::BufferUsages::COPY_SRC,
            })
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label });
        let mut i = 0;
        let mut capture = |dots: &DotMatrix, data: &[[u8; 4]]| {
            if let DotSource::Print { canvas, .. } | DotSource::Landscape { canvas, .. } = &dots.source {
                let plate = upload(bytemuck::cast_slice(data));
                let layout = wgpu::TexelCopyBufferLayout {
                    offset: 0, bytes_per_row: Some(canvas.width() * 4), rows_per_image: None,
                };
                encoder.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo { buffer: &plate, layout }, canvas.as_image_copy(), canvas.size(),
                );
            }
            let params = upload(dots.payload(Self::SIZE, 0.).uniform_bytes());
            encoder.copy_buffer_to_buffer(&params, 0, &dots.uniform, 0, params.size());
            dots.draw(&mut encoder, &view, None);
            let layout = wgpu::TexelCopyBufferLayout {
                offset: i * frame_bytes,
                bytes_per_row: Some(row_bytes),
                rows_per_image: None,
            };
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &pixels, layout },
                size,
            );
            i += 1;
        };
        if let Some(seed) = seed {
            capture(&DotMatrix::new_dawn_procedural(device, seed), &[]);
            let canvas = DotMatrix::empty_canvas(device, landscape::STRIDE as u32, landscape::H as u32,
                wgpu::TextureFormat::Rgba8Unorm);
            let mut city = DotMatrix::new_fullscreen(device, DotSource::Landscape { canvas, scene: Landscape::Trail });
            for next in Landscape::ALL {
                let DotSource::Landscape { scene, .. } = &mut city.source else { unreachable!() };
                *scene = next;
                capture(&city, &next.plate());
            }
        }
        for text in prints {
            let print = Print::parse(text)?;
            let source = DotMatrix::print_source(device, &print)?;
            capture(&DotMatrix::new_fullscreen(device, source), &print.pixels);
        }
        Ok(Self { commands: encoder.finish(), pixels })
    }

    /// The caller submits on the owner thread and runs the returned wait on its executor.
    pub(crate) fn submit<W>(
        self,
        queue: &wgpu::Queue,
        wait: W,
    ) -> impl FnOnce() -> Result<Vec<u8>, String> + Send + use<W>
    where
        W: FnOnce(wgpu::SubmissionIndex) -> Result<(), String> + Send + 'static,
    {
        let submission = queue.submit([self.commands]);
        let pixels = self.pixels;
        let (tx, rx) = std::sync::mpsc::channel();
        pixels.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = tx.send(result);
        });
        move || {
            wait(submission.ok_or("wallpaper gallery: submission failed")?)?;
            rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
            let data = {
                let mapped = pixels.get_mapped_range(..).map_err(|e| e.to_string())?;
                let rgba: &[[u16; 4]] = bytemuck::cast_slice(&mapped);
                let srgb = |v| (255. * linear_to_srgb(half_to_linear(v))).round() as u8;
                rgba.iter()
                    .flat_map(|&[r, g, b, a]| [srgb(b), srgb(g), srgb(r), (half_to_linear(a) * 255.).round() as u8])
                    .collect()
            };
            pixels.unmap();
            Ok(data)
        }
    }
}
