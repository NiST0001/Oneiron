// GPUI atlas with Oneiron glyph tags and video slots.
use anyhow::{Context as _, Result};
use etagere::{AtlasAllocator, size2};
use gpui::{
    AtlasBackend, AtlasInvalidationFlag, AtlasKey, AtlasState, AtlasTextureId, AtlasTextureKind,
    AtlasTextureList, AtlasTile, Bounds, DevicePixels, ImageId, PlatformAtlas, Point,
    RenderImageParams, Size, TileId,
};
use gpui_util::collections::FxHashMap;
use parking_lot::Mutex;
use smallvec::SmallVec;
use std::{borrow::Cow, collections::HashMap, ops, sync::{Arc, atomic::Ordering}};

use crate::WgpuContext;
use crate::video::Yuv420Info;
use crate::video_convert::YuvConverter;

fn device_size_to_etagere(size: Size<DevicePixels>) -> etagere::Size {
    size2(size.width.0, size.height.0)
}

fn etagere_point_to_device(point: etagere::Point) -> Point<DevicePixels> {
    Point {
        x: DevicePixels(point.x),
        y: DevicePixels(point.y),
    }
}

pub struct WgpuAtlas {
    state: Mutex<AtlasState<WgpuAtlasTextures>>,
    glyphs_invalidated: AtlasInvalidationFlag,
}

struct PendingUpload {
    bounds: Bounds<DevicePixels>,
    data: Vec<u8>,
}

const VIDEO_TEXTURE_INDEX_BASE: u32 = 1 << 24;
const DEDICATED_TEXTURE_THRESHOLD: i32 = 512;
const MAX_PACKED_TILES_PER_TEXTURE: u32 = 16_384;

// Every atlas texture here has one mip and one layer, in R8 or RGBA/BGRA8.
fn texture_bytes(texture: &wgpu::Texture) -> usize {
    let bpp = match texture.format() {
        wgpu::TextureFormat::R8Unorm => 1,
        _ => 4,
    };
    texture.width() as usize * texture.height() as usize * bpp
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VideoFormat { Rgba, I420 }

struct YuvPlanesGpu {
    u: wgpu::Texture, u_view: wgpu::TextureView,
    v: wgpu::Texture, v_view: wgpu::TextureView,
    binding: Option<(Yuv420Info, wgpu::BindGroup)>,
}

struct VideoTextureGpu {
    // Packed RGBA or the full-resolution luma plane.
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    generation: u64,
    planes: Option<YuvPlanesGpu>,
}

struct VideoSlotGpu {
    owner: std::sync::Weak<crate::video::VideoSlot>,
    texture_id: AtlasTextureId,
    width: u32,
    height: u32,
    format: VideoFormat,
    uploaded_version: u64,
}

fn plane_texture(device: &wgpu::Device, width: u32, height: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("video_yuv_plane"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

struct WgpuAtlasTextures {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    max_texture_size: u32,
    color_texture_format: wgpu::TextureFormat,
    storage: WgpuAtlasStorage,
    pending_uploads: FxHashMap<(AtlasTextureId, u32), PendingUpload>,
    next_texture_generation: u64,
    video_textures: HashMap<AtlasTextureId, VideoTextureGpu>,
    video_slots: HashMap<ImageId, VideoSlotGpu>,
    next_video_index: u32,
    pending_video_retries: Vec<ImageId>,
    yuv_converter: Option<YuvConverter>,
}

pub struct WgpuTextureInfo {
    pub view: wgpu::TextureView,
    pub(crate) video_binding: Option<wgpu::BindGroup>,
    /// Distinguishes new textures that reuse an [`AtlasTextureId`].
    pub generation: u64,
}

struct TextureRef<'a> {
    view: &'a wgpu::TextureView,
    video_binding: Option<&'a wgpu::BindGroup>,
    generation: u64,
}

impl TextureRef<'_> {
    fn snapshot(self) -> WgpuTextureInfo {
        WgpuTextureInfo {
            view: self.view.clone(),
            video_binding: self.video_binding.cloned(),
            generation: self.generation,
        }
    }
}

impl WgpuAtlas {
    pub fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        color_texture_format: wgpu::TextureFormat,
    ) -> Self {
        let max_texture_size = device.limits().max_texture_dimension_2d;
        let state = AtlasState::new(WgpuAtlasTextures {
            device,
            queue,
            max_texture_size,
            color_texture_format,
            storage: WgpuAtlasStorage::default(),
            pending_uploads: FxHashMap::default(),
            next_texture_generation: 0,
            video_textures: HashMap::new(),
            video_slots: HashMap::new(),
            next_video_index: 0,
            pending_video_retries: Vec::new(),
            yuv_converter: None,
        });
        WgpuAtlas {
            glyphs_invalidated: state.glyphs_invalidated_flag(),
            state: Mutex::new(state),
        }
    }

    pub fn from_context(context: &WgpuContext) -> Self {
        Self::new(
            context.device.clone(),
            context.queue.clone(),
            context.color_texture_format(),
        )
    }

    pub(crate) fn invalidate_video_uploads(&self, mut retire: impl FnMut(AtlasTextureId)) {
        let mut lock = self.state.lock();
        let backend = &mut lock.backend;
        backend.yuv_converter = None;
        backend.pending_video_retries.clear();
        for (&image_id, entry) in &mut backend.video_slots {
            let id = entry.texture_id;
            if let Some(planes) = backend.video_textures.get_mut(&id).and_then(|v| v.planes.as_mut()) {
                planes.binding = None;
                entry.uploaded_version = 0;
                backend.pending_video_retries.push(image_id);
                retire(id);
            }
        }
    }

    pub fn before_frame(&self) {
        let mut lock = self.state.lock();
        let backend = &mut lock.backend;
        backend.prune_videos();
        // Cached scenes can replay the tile without another get_or_insert_with.
        while let Some(id) = backend.pending_video_retries.pop() {
            if let Some(entry) = backend.video_slots.get(&id)
                && entry.uploaded_version == 0
                && let Some(slot) = entry.owner.upgrade()
            {
                backend.video_tile(&slot);
            }
        }
        backend.flush_uploads();
    }

    /// Returns the view backing `id`, or `None` once every tile in it has been
    /// removed. A scene can still reference such a texture when a cached view
    /// replays a paint from before the image was dropped, so callers must skip
    /// those sprites rather than assume the texture exists.
    pub fn get_texture_info(&self, id: AtlasTextureId) -> Option<WgpuTextureInfo> {
        self.state.lock().backend.texture_ref(id).map(TextureRef::snapshot)
    }

    /// Snapshot only changed bindings under one lock. Build GPU groups after releasing it.
    pub(crate) fn texture_updates(
        &self,
        ids: impl Iterator<Item = (AtlasTextureId, Option<u64>)>,
    ) -> SmallVec<[(AtlasTextureId, Option<WgpuTextureInfo>); 4]> {
        let lock = self.state.lock();
        ids.filter_map(|(id, cached)| {
            let texture = lock.backend.texture_ref(id);
            (texture.as_ref().map(|t| t.generation) != cached)
                .then(|| (id, texture.map(TextureRef::snapshot)))
        }).collect()
    }

    /// Clears all cached textures and tiles, forcing them to be recreated.
    /// Use this for incremental recovery when the device is still valid.
    pub fn clear(&self) {
        self.state.lock().clear(|textures| {
            textures.clear_textures();
        });
    }

    /// Handles device lost by clearing all textures and cached tiles.
    /// The atlas will lazily recreate textures as needed on subsequent frames.
    pub fn handle_device_lost(&self, context: &WgpuContext) {
        self.state.lock().clear(|textures| {
            textures.max_texture_size = context.device.limits().max_texture_dimension_2d;
            textures.device = context.device.clone();
            textures.queue = context.queue.clone();
            textures.color_texture_format = context.color_texture_format();
            textures.clear_textures();
        });
    }
}

impl PlatformAtlas for WgpuAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        if let AtlasKey::Image(params) = &key
            && params.frame_index == 0
            && let Some(slot) = crate::video::lookup(params.image_id)
        {
            let tile = { self.state.lock().backend.video_tile(&slot) };
            if let Some(tile) = tile { return Ok(Some(tile)); }
        }
        // SVGs share the mono atlas. Keep provenance on the returned tile so
        // cached scene sprites need no key lookup or extra instance upload.
        let mono_glyph = matches!(&key, AtlasKey::Glyph(_))
            && key.texture_kind() == AtlasTextureKind::Monochrome;
        self.state.lock().get_or_insert_with(key, build).map(|tile| {
            tile.map(|mut tile| {
                if mono_glyph {
                    tile.padding |= crate::text_outline::MONO_GLYPH_TAG;
                }
                tile
            })
        })
    }

    fn remove(&self, key: &AtlasKey) {
        let mut lock = self.state.lock();
        if let AtlasKey::Image(params) = key
            && params.frame_index == 0
            && lock.backend.remove_video(params.image_id)
        {
            return;
        }
        lock.remove(key);
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        let mut lock = self.state.lock();
        lock.remove_where(&mut *predicate);
        // Video uses a single-frame placeholder outside AtlasState's tile cache.
        let backend = &mut lock.backend;
        backend.video_slots.retain(|&image_id, entry| {
            if predicate(&AtlasKey::Image(RenderImageParams { image_id, frame_index: 0 })) {
                backend.video_textures.remove(&entry.texture_id);
                return false;
            }
            true
        });
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.state.lock().texture_bytes(texture_id)
    }

    fn take_glyphs_invalidated(&self) -> bool {
        self.glyphs_invalidated.take()
    }

    #[cfg(any(feature = "test-support", feature = "bench-support"))]
    fn contains(&self, key: &AtlasKey) -> bool {
        let lock = self.state.lock();
        lock.contains(key) || matches!(key, AtlasKey::Image(params)
            if params.frame_index == 0 && lock.backend.video_slots.contains_key(&params.image_id))
    }
}

impl AtlasBackend for WgpuAtlasTextures {
    fn insert(
        &mut self,
        kind: AtlasTextureKind,
        is_image: bool,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> Result<AtlasTile> {
        let tile = self.allocate(size, kind, is_image).context("failed to allocate")?;
        self.upload_texture(tile, bytes);
        Ok(tile)
    }

    fn remove(&mut self, tile: AtlasTile) {
        let id = tile.texture_id;
        let Some(texture_slot) = self.storage[id.kind].textures.get_mut(id.index as usize) else {
            return;
        };

        if let Some(mut texture) = texture_slot.take() {
            self.pending_uploads.remove(&(id, tile.tile_id.0));
            texture.allocator.deallocate(tile.tile_id.into());
            texture.decrement_ref_count();
            if texture.is_unreferenced() {
                self.storage[id.kind]
                    .free_list
                    .push(texture.id.index as usize);
            } else {
                *texture_slot = Some(texture);
            }
        }
    }

    fn texture_bytes(&self, id: AtlasTextureId) -> usize {
        if let Some(video) = self.video_textures.get(&id) {
            return texture_bytes(&video.texture)
                + video.planes.as_ref().map_or(0, |planes| {
                    texture_bytes(&planes.u) + texture_bytes(&planes.v)
                });
        }
        self.storage.get(id).map_or(0, |page| texture_bytes(&page.texture))
    }
}

impl WgpuAtlasTextures {
    fn clear_textures(&mut self) {
        self.storage = WgpuAtlasStorage::default();
        self.pending_uploads.clear();
        self.video_textures.clear();
        self.video_slots.clear();
        self.pending_video_retries.clear();
        self.yuv_converter = None;
    }

    fn texture_ref(&self, id: AtlasTextureId) -> Option<TextureRef<'_>> {
        if let Some(texture) = self.video_textures.get(&id) {
            return Some(TextureRef {
                view: &texture.view, generation: texture.generation,
                video_binding: match &texture.planes {
                    Some(planes) => Some(&planes.binding.as_ref()?.1),
                    None => None,
                },
            });
        }
        let texture = self.storage.get(id)?;
        Some(TextureRef { view: &texture.view, generation: texture.generation, video_binding: None })
    }

    fn prune_videos(&mut self) {
        self.video_slots.retain(|_, entry| {
            let live = entry.owner.strong_count() > 0;
            if !live { self.video_textures.remove(&entry.texture_id); }
            live
        });
    }

    fn video_tile(&mut self, slot: &Arc<crate::video::VideoSlot>) -> Option<AtlasTile> {
        let state = slot.state.lock().unwrap();
        let (width, height, version, image_id) = (state.width, state.height, state.version, slot.image_id);
        if width == 0 || height == 0 || width > self.max_texture_size || height > self.max_texture_size {
            return None;
        }
        let format = if state.yuv.is_some() { VideoFormat::I420 } else { VideoFormat::Rgba };
        let recreate = self.video_slots.get(&image_id).is_none_or(|entry|
            entry.width != width || entry.height != height || entry.format != format
                || entry.owner.as_ptr() != Arc::as_ptr(slot));
        if recreate {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("video_texture"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
                format: match format {
                    VideoFormat::Rgba => wgpu::TextureFormat::Rgba8Unorm,
                    VideoFormat::I420 => wgpu::TextureFormat::R8Unorm,
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let planes = (format == VideoFormat::I420).then(|| {
                let cw = width.div_ceil(2);
                let ch = height.div_ceil(2);
                let (u, u_view) = plane_texture(&self.device, cw, ch);
                let (v, v_view) = plane_texture(&self.device, cw, ch);
                YuvPlanesGpu { u, u_view, v, v_view, binding: None }
            });
            let generation = self.next_texture_generation;
            self.next_texture_generation = self.next_texture_generation.wrapping_add(1);
            let texture_id = AtlasTextureId {
                index: VIDEO_TEXTURE_INDEX_BASE.wrapping_add(self.next_video_index),
                kind: AtlasTextureKind::Polychrome,
            };
            self.next_video_index = self.next_video_index.wrapping_add(1);
            if let Some(old) = self.video_slots.get(&image_id) {
                self.video_textures.remove(&old.texture_id);
            }
            self.video_textures.insert(texture_id, VideoTextureGpu { texture, view, generation, planes });
            self.video_slots.insert(image_id, VideoSlotGpu {
                owner: Arc::downgrade(slot), texture_id, width, height, format, uploaded_version: 0,
            });
        }
        let entry = self.video_slots.get_mut(&image_id)?;
        let video = self.video_textures.get_mut(&entry.texture_id)?;
        if let Some(layout) = state.yuv {
            let planes = video.planes.as_mut()?;
            if planes.binding.as_ref().is_none_or(|(info, _)| *info != layout.info) {
                let converter = self.yuv_converter.get_or_insert_with(|| YuvConverter::new(&self.device));
                let group = converter.bind_group(&self.device,
                    &video.view, &planes.u_view, &planes.v_view, layout.info);
                planes.binding = Some((layout.info, group));
                video.generation = self.next_texture_generation;
                self.next_texture_generation = self.next_texture_generation.wrapping_add(1);
            }
        }
        if entry.uploaded_version != version {
            let pixels = state.pixels.as_ref().as_ref();
            match state.yuv {
                None => {
                    let texture = &video.texture;
                    self.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All,
                        },
                        pixels,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height),
                        },
                        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                    );
                }
                Some(layout) => {
                    let cw = width.div_ceil(2);
                    let ch = height.div_ceil(2);
                    let planes = video.planes.as_ref()?;
                    let write = |texture: &wgpu::Texture, data: &[u8], stride: usize, w: u32, h: u32| {
                        self.queue.write_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All,
                            },
                            data,
                            wgpu::TexelCopyBufferLayout {
                                offset: 0, bytes_per_row: Some(stride as u32), rows_per_image: Some(h),
                            },
                            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                        );
                    };
                    write(&video.texture, &pixels[..layout.u_offset], layout.y_stride, width, height);
                    write(&planes.u, &pixels[layout.u_offset..layout.v_offset], layout.u_stride, cw, ch);
                    write(&planes.v, &pixels[layout.v_offset..], layout.v_stride, cw, ch);
                }
            }
            entry.uploaded_version = version;
            slot.uploads.fetch_add(1, Ordering::Relaxed);
            slot.uploaded_bytes.fetch_add(pixels.len() as u64, Ordering::Relaxed);
        }
        Some(AtlasTile {
            texture_id: entry.texture_id,
            tile_id: TileId(0),
            padding: 0,
            bounds: Bounds {
                origin: Point { x: DevicePixels(0), y: DevicePixels(0) },
                size: Size { width: DevicePixels(width as i32), height: DevicePixels(height as i32) },
            },
        })
    }

    fn remove_video(&mut self, image_id: ImageId) -> bool {
        let Some(entry) = self.video_slots.remove(&image_id) else { return false; };
        self.video_textures.remove(&entry.texture_id);
        true
    }

    fn allocate(
        &mut self,
        size: Size<DevicePixels>,
        texture_kind: AtlasTextureKind,
        is_image: bool,
    ) -> Option<AtlasTile> {
        let max = self.max_texture_size as i32;
        if !(1..=max).contains(&size.width.0) || !(1..=max).contains(&size.height.0) {
            return None;
        }
        let dedicated = size.width.0.max(size.height.0) > DEDICATED_TEXTURE_THRESHOLD;
        if !dedicated {
            let textures = &mut self.storage[texture_kind];

            if let Some(tile) = textures
                .iter_mut()
                .rev()
                .filter(|texture| !texture.dedicated && texture.is_image == is_image)
                .find_map(|texture| texture.allocate(size))
            {
                return Some(tile);
            }
        }

        let texture = self.push_texture(size, texture_kind, dedicated, is_image);
        texture.allocate(size)
    }

    fn push_texture(
        &mut self,
        min_size: Size<DevicePixels>,
        kind: AtlasTextureKind,
        dedicated: bool,
        is_image: bool,
    ) -> &mut WgpuAtlasTexture {
        const DEFAULT_ATLAS_SIZE: Size<DevicePixels> = Size {
            width: DevicePixels(1024),
            height: DevicePixels(1024),
        };
        let max_texture_size = self.max_texture_size as i32;
        let max_atlas_size = Size {
            width: DevicePixels(max_texture_size),
            height: DevicePixels(max_texture_size),
        };

        let size = if dedicated { min_size } else { DEFAULT_ATLAS_SIZE.min(&max_atlas_size) };
        let format = match kind {
            AtlasTextureKind::Monochrome => wgpu::TextureFormat::R8Unorm,
            AtlasTextureKind::Subpixel | AtlasTextureKind::Polychrome => self.color_texture_format,
        };

        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d {
                width: size.width.0 as u32,
                height: size.height.0 as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let texture_list = &mut self.storage[kind];
        let index = texture_list.free_list.pop();
        let generation = self.next_texture_generation;
        self.next_texture_generation = self.next_texture_generation.wrapping_add(1);

        let atlas_texture = WgpuAtlasTexture {
            id: AtlasTextureId {
                index: index.unwrap_or(texture_list.textures.len()) as u32,
                kind,
            },
            generation,
            dedicated,
            is_image,
            allocator: AtlasAllocator::new(device_size_to_etagere(size)),
            format,
            texture,
            view,
            live_atlas_keys: 0,
        };

        if let Some(ix) = index {
            texture_list.textures[ix] = Some(atlas_texture);
            texture_list
                .textures
                .get_mut(ix)
                .and_then(|t| t.as_mut())
                .expect("texture must exist")
        } else {
            texture_list.textures.push(Some(atlas_texture));
            texture_list
                .textures
                .last_mut()
                .and_then(|t| t.as_mut())
                .expect("texture must exist")
        }
    }

    fn upload_texture(&mut self, tile: AtlasTile, bytes: &[u8]) {
        let data = self
            .storage
            .get(tile.texture_id)
            .map(|texture| swizzle_upload_data(bytes, texture.format))
            .unwrap_or_else(|| bytes.to_vec());

        self.pending_uploads
            .insert((tile.texture_id, tile.tile_id.0), PendingUpload { bounds: tile.bounds, data });
    }

    fn flush_uploads(&mut self) {
        for ((id, _), upload) in self.pending_uploads.drain() {
            let Some(texture) = self.storage.get(id) else {
                continue;
            };
            let bytes_per_pixel = texture.bytes_per_pixel();

            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: upload.bounds.origin.x.0 as u32,
                        y: upload.bounds.origin.y.0 as u32,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &upload.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(upload.bounds.size.width.0 as u32 * bytes_per_pixel as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: upload.bounds.size.width.0 as u32,
                    height: upload.bounds.size.height.0 as u32,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

#[derive(Default)]
struct WgpuAtlasStorage {
    monochrome_textures: AtlasTextureList<WgpuAtlasTexture>,
    subpixel_textures: AtlasTextureList<WgpuAtlasTexture>,
    polychrome_textures: AtlasTextureList<WgpuAtlasTexture>,
}

impl ops::Index<AtlasTextureKind> for WgpuAtlasStorage {
    type Output = AtlasTextureList<WgpuAtlasTexture>;
    fn index(&self, kind: AtlasTextureKind) -> &Self::Output {
        match kind {
            AtlasTextureKind::Monochrome => &self.monochrome_textures,
            AtlasTextureKind::Subpixel => &self.subpixel_textures,
            AtlasTextureKind::Polychrome => &self.polychrome_textures,
        }
    }
}

impl ops::IndexMut<AtlasTextureKind> for WgpuAtlasStorage {
    fn index_mut(&mut self, kind: AtlasTextureKind) -> &mut Self::Output {
        match kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Subpixel => &mut self.subpixel_textures,
            AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
        }
    }
}

impl WgpuAtlasStorage {
    fn get(&self, id: AtlasTextureId) -> Option<&WgpuAtlasTexture> {
        self[id.kind]
            .textures
            .get(id.index as usize)
            .and_then(|t| t.as_ref())
    }
}

struct WgpuAtlasTexture {
    id: AtlasTextureId,
    generation: u64,
    dedicated: bool,
    is_image: bool,
    allocator: AtlasAllocator,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    live_atlas_keys: u32,
}

impl WgpuAtlasTexture {
    fn allocate(&mut self, size: Size<DevicePixels>) -> Option<AtlasTile> {
        if !self.dedicated && self.live_atlas_keys >= MAX_PACKED_TILES_PER_TEXTURE {
            return None;
        }
        let allocation = self.allocator.allocate(device_size_to_etagere(size))?;
        let tile = AtlasTile {
            texture_id: self.id,
            tile_id: allocation.id.into(),
            padding: 0,
            bounds: Bounds {
                origin: etagere_point_to_device(allocation.rectangle.min),
                size,
            },
        };
        self.live_atlas_keys += 1;
        Some(tile)
    }

    fn bytes_per_pixel(&self) -> u8 {
        match self.format {
            wgpu::TextureFormat::R8Unorm => 1,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm => 4,
            _ => 4,
        }
    }

    fn decrement_ref_count(&mut self) {
        self.live_atlas_keys -= 1;
    }

    fn is_unreferenced(&self) -> bool {
        self.live_atlas_keys == 0
    }
}

fn swizzle_upload_data(bytes: &[u8], format: wgpu::TextureFormat) -> Vec<u8> {
    match format {
        wgpu::TextureFormat::Rgba8Unorm => {
            let mut data = bytes.to_vec();
            for pixel in data.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            data
        }
        _ => bytes.to_vec(),
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui::block_on;
    use std::sync::Arc;

    fn test_device_and_queue() -> anyhow::Result<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
        block_on(async {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::all(),
                flags: wgpu::InstanceFlags::default(),
                backend_options: wgpu::BackendOptions::default(),
                memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
                display: None,
            });
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                })
                .await
                .map_err(|error| anyhow::anyhow!("failed to request adapter: {error}"))?;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("wgpu_atlas_test_device"),
                    default_queue: Default::default(),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits())
                        .using_alignment(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    trace: wgpu::Trace::Off,
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                })
                .await
                .map_err(|error| anyhow::anyhow!("failed to request device: {error}"))?;
            Ok((Arc::new(device), Arc::new(queue)))
        })
    }

    #[test]
    fn clear_reports_glyphs_invalidated_once() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        assert!(!atlas.take_glyphs_invalidated());
        atlas.clear();
        assert!(atlas.take_glyphs_invalidated());
        assert!(!atlas.take_glyphs_invalidated());
        Ok(())
    }

    #[test]
    fn before_frame_skips_uploads_for_removed_texture() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;

        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let key = AtlasKey::Image(RenderImageParams {
            image_id: ImageId(1),
            frame_index: 0,
        });
        let size = Size {
            width: DevicePixels(1),
            height: DevicePixels(1),
        };
        let mut build = || Ok(Some((size, Cow::Owned(vec![0, 0, 0, 255]))));

        // Regression test: before the fix, this panicked in flush_uploads
        atlas
            .get_or_insert_with(key.clone(), &mut build)?
            .expect("tile should be created");
        atlas.remove(&key);
        atlas.before_frame();
        Ok(())
    }

    #[test]
    fn remove_deallocates_tile_space_for_reuse() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        let small = Size {
            width: DevicePixels(64),
            height: DevicePixels(64),
        };
        let big = Size {
            width: DevicePixels(512),
            height: DevicePixels(512),
        };

        let make_key = |image_id: usize| {
            AtlasKey::Image(RenderImageParams {
                image_id: ImageId(image_id),
                frame_index: 0,
            })
        };
        let insert = |key: AtlasKey, size: Size<DevicePixels>| {
            let byte_count = (size.width.0 as usize) * (size.height.0 as usize) * 4;
            atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
                })
                .expect("allocation should succeed")
                .expect("callback returns Some")
        };

        let keeper_key = make_key(1);
        let big_key_a = make_key(2);
        let big_key_b = make_key(3);

        let keeper_tile = insert(keeper_key, small);
        let tile_a = insert(big_key_a.clone(), big);
        assert_eq!(keeper_tile.texture_id, tile_a.texture_id);

        atlas.remove_where(&mut |key| key == &big_key_a);
        assert_eq!(atlas.state.lock().backend.pending_uploads.len(), 1);
        let tile_b = insert(big_key_b, big);
        assert_eq!(tile_b.texture_id, keeper_tile.texture_id);
        Ok(())
    }

    #[test]
    fn reused_texture_id_has_new_generation() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let size = Size {
            width: DevicePixels(700),
            height: DevicePixels(700),
        };
        let make_key = |image_id| {
            AtlasKey::Image(RenderImageParams {
                image_id: ImageId(image_id),
                frame_index: 0,
            })
        };
        let insert = |key: AtlasKey| {
            atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((
                        size,
                        Cow::Owned(vec![0; size.width.0 as usize * size.height.0 as usize * 4]),
                    )))
                })
                .expect("allocation should succeed")
                .expect("callback returns Some")
        };

        let first_key = make_key(1);
        let first_tile = insert(first_key.clone());
        assert_eq!(atlas.texture_bytes(first_tile.texture_id), 700 * 700 * 4);
        let first_generation = atlas
            .get_texture_info(first_tile.texture_id)
            .context("first texture should exist")?
            .generation;
        atlas.remove(&first_key);
        assert!(atlas.get_texture_info(first_tile.texture_id).is_none());

        let second_tile = insert(make_key(2));
        let second_generation = atlas
            .get_texture_info(second_tile.texture_id)
            .context("second texture should exist")?
            .generation;

        assert_eq!(second_tile.texture_id, first_tile.texture_id);
        assert_ne!(second_generation, first_generation);
        Ok(())
    }

    #[test]
    fn video_texture_accepts_i420_with_row_padding_and_reuses_the_upload() -> anyhow::Result<()> {
        use crate::video::{ChromaSiting, Yuv420Info, YuvRange, YuvTransfer};
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let image = ImageId(9002);
        let video = crate::video::VideoTexture::new(image, 4, 4);
        let info = Yuv420Info { range: YuvRange::Limited, transfer: YuvTransfer::Bt709, siting: ChromaSiting::LeftTop };
        let layout = crate::video::Yuv420Layout {
            y_stride: 6, u_offset: 24, u_stride: 4, v_offset: 32, v_stride: 4, info,
        };
        let frame = Arc::new([&[63u8; 24][..], &[102u8; 8], &[240u8; 8]].concat());
        assert!(video.update(4, 4, frame.clone(), Some(layout)));
        let key = AtlasKey::Image(RenderImageParams { image_id: image, frame_index: 0 });
        let mut empty = || Ok(None);
        let tile = atlas.get_or_insert_with(key.clone(), &mut empty)?.expect("video tile");
        assert_eq!((tile.bounds.size.width.0, tile.bounds.size.height.0), (4, 4));
        assert_eq!(atlas.texture_bytes(tile.texture_id), 4 * 4 + 2 * 2 * 2);
        assert_eq!(video.upload_count(), 1);
        assert!(video.update(4, 4, frame.clone(), Some(layout)));
        atlas.get_or_insert_with(key.clone(), &mut empty)?.expect("video tile");
        assert_eq!(video.upload_count(), 1);
        assert_eq!(video.uploaded_bytes(), 40);
        let binding = || atlas.state.lock().backend.video_textures[&tile.texture_id].planes.as_ref().unwrap()
            .binding.as_ref().unwrap().1.clone();
        let original = binding();
        let cached = Some(atlas.get_texture_info(tile.texture_id).unwrap().generation);
        let updates = || atlas.texture_updates(std::iter::once((tile.texture_id, cached)));
        assert!(video.update(4, 4, Arc::new([128u8; 40]), Some(layout)));
        atlas.get_or_insert_with(key.clone(), &mut empty)?.unwrap();
        assert_eq!(binding(), original);
        assert!(updates().is_empty());
        let full = crate::video::Yuv420Layout { info: Yuv420Info { range: YuvRange::Full, ..info }, ..layout };
        assert!(video.update(4, 4, frame.clone(), Some(full)));
        atlas.get_or_insert_with(key.clone(), &mut empty)?.unwrap();
        assert_ne!(binding(), original);
        assert_eq!(video.upload_count(), 3);
        assert_eq!(updates().len(), 1);
        assert!(video.update(4, 4, frame, Some(layout)));
        atlas.get_or_insert_with(key.clone(), &mut empty)?.unwrap();
        assert_eq!(video.upload_count(), 3);
        assert_eq!(video.uploaded_bytes(), 120);
        assert_eq!(atlas.state.lock().backend.video_textures[&tile.texture_id].planes.as_ref().unwrap().binding.as_ref().unwrap().0, info);
        assert!(!video.update(4, 4, Arc::new([0u8; 39]), Some(layout)));
        atlas.remove_where(&mut |candidate| candidate == &key);
        assert_eq!(atlas.texture_bytes(tile.texture_id), 0);
        assert!(atlas.get_texture_info(tile.texture_id).is_none());
        assert!(matches!(updates().as_slice(), [(_, None)]));
        let restored = atlas.get_or_insert_with(key, &mut empty)?.expect("restored video tile");
        assert_eq!(video.upload_count(), 4);
        let id = restored.texture_id;
        let prior = atlas.get_texture_info(id).unwrap();
        atlas.invalidate_video_uploads(|retired| assert_eq!(retired, id));
        assert!(atlas.get_texture_info(id).is_none());
        atlas.before_frame();
        let rebuilt = atlas.get_texture_info(id).unwrap();
        assert_ne!(rebuilt.generation, prior.generation);
        assert_ne!(rebuilt.video_binding.unwrap(), prior.video_binding.unwrap());
        atlas.before_frame();
        assert_eq!(video.upload_count(), 5);
        drop(video);
        atlas.before_frame();
        assert!(atlas.get_texture_info(restored.texture_id).is_none());
        Ok(())
    }

    #[test]
    fn swizzle_upload_data_preserves_bgra_uploads() {
        let input = vec![0x10, 0x20, 0x30, 0x40];
        assert_eq!(
            swizzle_upload_data(&input, wgpu::TextureFormat::Bgra8Unorm),
            input
        );
    }

    #[test]
    fn video_texture_uploads_only_changed_versions_and_reuses_tile() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let image = ImageId(9001);
        let video = crate::video::VideoTexture::new(image, 2, 2);
        assert!(video.update(2, 2, Arc::new([255, 0, 0, 255].repeat(4)), None));
        let key = AtlasKey::Image(RenderImageParams { image_id: image, frame_index: 0 });
        let mut empty = || Ok(None);
        let first = atlas.get_or_insert_with(key.clone(), &mut empty)?.expect("video tile");
        assert_eq!((first.bounds.size.width.0, first.bounds.size.height.0), (2, 2));
        assert_eq!(video.upload_count(), 1);
        atlas.invalidate_video_uploads(|_| panic!("RGBA binding retired"));
        atlas.before_frame();
        let repeat = atlas.get_or_insert_with(key.clone(), &mut empty)?.expect("video tile");
        assert_eq!(repeat.texture_id, first.texture_id);
        assert_eq!(video.upload_count(), 1);
        assert!(video.update(2, 2, Arc::new([0, 0, 255, 255].repeat(4)), None));
        let blue = atlas.get_or_insert_with(key.clone(), &mut empty)?.expect("video tile");
        assert_eq!(blue.texture_id, first.texture_id);
        assert_eq!(video.upload_count(), 2);
        let generation = atlas.get_texture_info(first.texture_id).expect("video texture").generation;
        assert!(video.update(4, 2, Arc::new([0u8; 32]), None));
        let resized = atlas.get_or_insert_with(key.clone(), &mut empty)?.expect("video tile");
        assert_ne!(resized.texture_id, first.texture_id);
        assert!(atlas.get_texture_info(first.texture_id).is_none());
        assert_ne!(atlas.get_texture_info(resized.texture_id).expect("resized texture").generation, generation);
        assert_eq!(video.upload_count(), 3);
        drop(video);
        // A replacement can arrive before pruning and reuse both dimensions and frame version.
        let replacement = crate::video::VideoTexture::new(image, 4, 2);
        for shade in 0u8..3 { assert!(replacement.update(4, 2, Arc::new([shade; 32]), None)); }
        let next = atlas.get_or_insert_with(key, &mut empty)?.unwrap();
        assert_eq!(replacement.upload_count(), 1);
        assert_ne!(next.texture_id, resized.texture_id);
        assert!(atlas.get_texture_info(resized.texture_id).is_none());
        drop(replacement);
        atlas.before_frame();
        assert!(atlas.get_texture_info(next.texture_id).is_none());
        Ok(())
    }

    #[test]
    fn swizzle_upload_data_converts_bgra_to_rgba() {
        let input = vec![0x10, 0x20, 0x30, 0x40, 0xAA, 0xBB, 0xCC, 0xDD];
        assert_eq!(
            swizzle_upload_data(&input, wgpu::TextureFormat::Rgba8Unorm),
            vec![0x30, 0x20, 0x10, 0x40, 0xCC, 0xBB, 0xAA, 0xDD]
        );
    }
}
