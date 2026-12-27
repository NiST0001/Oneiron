//! Private bytes-only image helper, dispatched before application/GPUI setup.
//! stdin: BE u32 source length + image bytes + EOF.
//! stdout: PJP1 + BE u32 source length/width/height/PNG length + PNG + EOF.
//! The parent owns process/stdio completion. Original bytes stay private.
//! Decode and EXIF handling use the existing image crate, with its normal codec
//! compatibility. No custom JPEG entropy parser or source dimension ceiling.
use std::io::{Read, Write};
use image::{ImageDecoder, ImageEncoder};

const SOURCE_BYTES: usize = u32::MAX as usize;
const SIDE: u32 = 512;
type Result<T> = std::result::Result<T, &'static str>;

fn svg_image(bytes: &[u8]) -> Result<image::DynamicImage> {
    let source = std::str::from_utf8(bytes).map_err(|_| "unsupported image format")?;
    crate::svg_source::validate_svg(source).map_err(|_| "SVG resource")?;
    let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(()));
    let parsed = renderer.parse_svg(bytes).map_err(|_| "SVG parser")?;
    let raster = renderer.render_parsed(&parsed, gpui::SvgSize::Size(gpui::size(
        gpui::DevicePixels(SIDE as i32), gpui::DevicePixels(SIDE as i32),
    ))).map_err(|_| "SVG raster")?;
    let size = raster.size(0);
    let mut rgba = raster.as_bytes(0).ok_or("SVG pixels")?.to_vec();
    for pixel in rgba.chunks_exact_mut(4) { pixel.swap(0, 2); }
    let image = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, rgba).ok_or("SVG pixels")?;
    Ok(image::DynamicImage::ImageRgba8(image))
}

#[path = "heif_preview.rs"]
mod heif;

fn source_image(bytes: &[u8]) -> Result<image::DynamicImage> {
    if bytes.is_empty() || bytes.len() > SOURCE_BYTES { return Err("input budget"); }
    if bytes.get(4..8) == Some(b"ftyp") { heif::decode(bytes) } else { decode_still(bytes) }
}

fn thumbnail(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    encode_thumbnail(source_image(bytes)?)
}

const AVATAR: u32 = 160;

pub fn avatar_png(source: &image::DynamicImage, x: u32, y: u32, side: u32) -> Result<Vec<u8>> {
    let square = source.crop_imm(x, y, side, side);
    let mut png = std::io::Cursor::new(Vec::new());
    square.resize_exact(AVATAR, AVATAR, image::imageops::FilterType::Triangle).into_rgba8()
        .write_to(&mut png, image::ImageFormat::Png).map_err(|_| "PNG encode")?;
    Ok(png.into_inner())
}

fn avatar(bytes: &[u8], [x, y, zoom]: [u32; 3]) -> Result<(u32, u32, Vec<u8>)> {
    let source = source_image(bytes)?;
    let side = (source.width().min(source.height()) as f32 * 100. / zoom as f32).round().max(1.) as u32;
    let offset = |size: u32, at: u32| ((size - side) as f32 * at as f32 / 100.).round() as u32;
    let png = avatar_png(&source, offset(source.width(), x), offset(source.height(), y), side)?;
    Ok((AVATAR, AVATAR, png))
}

/// First frame shared by the picker and the bytes-only worker. Native HEIF stays in the worker.
pub fn decode_still(bytes: &[u8]) -> Result<image::DynamicImage> {
    match image::guess_format(bytes) {
        Ok(format) => decode_raster(bytes, format),
        Err(_) => svg_image(bytes),
    }
}

fn decode_raster(bytes: &[u8], format: image::ImageFormat) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    // Accept source sizes supported by the codec; the helper owns actual allocation.
    reader.no_limits();
    let mut decoder = reader.into_decoder().map_err(|_| "image decoder")?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    // Animated rasters use the decoder's first/default frame; TIFF uses its
    // first image, and ICO follows the existing decoder's entry selection.
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|_| "image decode")?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn encode_thumbnail(image: image::DynamicImage) -> Result<(u32, u32, Vec<u8>)> {
    let width = image.width(); let height = image.height();
    if width == 0 || height == 0 { return Err("dimensions"); }
    let largest = width.max(height);
    let (w, h) = if largest <= SIDE { (width, height) }
        else { (((u64::from(width) * u64::from(SIDE) / u64::from(largest)) as u32).max(1),
            ((u64::from(height) * u64::from(SIDE) / u64::from(largest)) as u32).max(1)) };
    // Independent RGBA8 projection, with no source metadata or ICC transform.
    let source = image.to_rgba8();
    let mut rgba = vec![0; w as usize * h as usize * 4];
    for y in 0..h { for x in 0..w {
        let sx = (u64::from(x) * u64::from(width) / u64::from(w)) as u32;
        let sy = (u64::from(y) * u64::from(height) / u64::from(h)) as u32;
        let offset = ((y * w + x) * 4) as usize;
        rgba[offset..offset + 4].copy_from_slice(&source.get_pixel(sx, sy).0);
    } }
    encode_rgba(&rgba, w, h)
}

fn encode_rgba(rgba: &[u8], w: u32, h: u32) -> Result<(u32, u32, Vec<u8>)> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(rgba, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|_| "PNG encode")?;
    Ok((w, h, png))
}

pub fn run_stdio() -> Result<()> { run(thumbnail) }

fn viewer_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let pixels = source_image(bytes)?.into_rgba8();
    encode_rgba(&pixels, pixels.width(), pixels.height())
}

pub fn run_viewer() -> Result<()> { run(viewer_png) }

pub fn run_avatar(args: &[std::ffi::OsString]) -> Result<()> {
    let [x, y, zoom] = args else { return Err("avatar crop"); };
    let number = |s: &std::ffi::OsString| s.to_string_lossy().parse::<u32>().map_err(|_| "avatar crop");
    let crop = [number(x)?, number(y)?, number(zoom)?];
    run(|bytes| avatar(bytes, crop))
}

fn run(render: impl FnOnce(&[u8]) -> Result<(u32, u32, Vec<u8>)>) -> Result<()> {
    let mut input = std::io::stdin().lock();
    let mut size = [0; 4];
    input.read_exact(&mut size).map_err(|_| "input length")?;
    let size = u32::from_be_bytes(size) as usize;
    if size == 0 || size > SOURCE_BYTES { return Err("input budget"); }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes).map_err(|_| "input")?;
    let mut suffix = [0];
    if input.read(&mut suffix).map_err(|_| "input EOF")? != 0 { return Err("input suffix"); }
    let (width, height, png) = render(&bytes)?;
    let mut output = std::io::stdout().lock();
    output.write_all(b"PJP1").map_err(|_| "output")?;
    for field in [size as u32, width, height, png.len() as u32] {
        output.write_all(&field.to_be_bytes()).map_err(|_| "output")?;
    }
    output.write_all(&png).map_err(|_| "output")?;
    output.flush().map_err(|_| "output")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_worker_uses_the_editor_square_and_selected_edge() {
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(12, 8, |x, y|
            image::Rgba([x as u8, y as u8, 0, 255])));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        for (crop, rect) in [([50, 50, 100], (2, 0, 8)), ([100, 0, 200], (8, 0, 4))] {
            let (w, h, png) = avatar(bytes.get_ref(), crop).unwrap();
            assert_eq!((w, h), (160, 160));
            assert_eq!(png, avatar_png(&image, rect.0, rect.1, rect.2).unwrap());
        }
    }

    #[test]
    fn standalone_svg_uses_existing_renderer_and_keeps_resources_private() {
        let source = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><defs><path id="shape" d="M0 0H40V20H0Z"/></defs><use href="#shape" fill="#4080ff"/></svg>"##;
        let (width, height, png) = thumbnail(source).expect("standalone SVG preview");
        assert_eq!((width, height), (512, 256));
        assert!(!png.is_empty());
        assert!(thumbnail(br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><style>rect { animation: pulse 1s; }</style><rect width="10" height="10"/></svg>"#).is_ok());
    }

    #[test]
    fn existing_raster_codecs_share_the_private_png_wire_format() {
        let source = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4, 2, image::Rgba([20, 80, 160, 255])));
        for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg,
            image::ImageFormat::Bmp, image::ImageFormat::Gif, image::ImageFormat::Ico,
            image::ImageFormat::Tiff, image::ImageFormat::WebP] {
            let mut bytes = std::io::Cursor::new(Vec::new());
            // ICO embeds a PNG; its decoder requires that PNG to be RGBA8.
            let encoded = if format == image::ImageFormat::Ico {
                source.write_to(&mut bytes, format)
            } else {
                source.to_rgb8().write_to(&mut bytes, format)
            };
            encoded.unwrap_or_else(|err| panic!("{format:?} fixture encoder: {err}"));
            let (width, height, png) = thumbnail(bytes.get_ref())
                .unwrap_or_else(|err| panic!("{format:?} raster preview: {err}"));
            assert_eq!((width, height), (4, 2), "{format:?} preview dimensions");
            assert!(!png.is_empty(), "{format:?} preview PNG");
            let decoded = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .unwrap_or_else(|err| panic!("{format:?} derived PNG decode: {err}"));
            assert_eq!((decoded.width(), decoded.height()), (width, height), "{format:?} derived PNG dimensions");
        }
    }

    #[test]
    fn fullscreen_preserves_pixels_beyond_the_thumbnail_edge() {
        let pixels = image::RgbaImage::from_fn(1280, 6, |x, _| image::Rgba([(x % 2) as u8 * 255, 80, 20, 255]));
        let (_, _, source) = encode_rgba(&pixels, 1280, 6).unwrap();
        assert_eq!(thumbnail(&source).unwrap().0, SIDE);
        let (w, h, png) = viewer_png(&source).unwrap();
        assert_eq!((w, h), (1280, 6));
        assert_eq!(image::load_from_memory(&png).unwrap().into_rgba8(), pixels);
    }

    #[test]
    fn original_attachment_dimensions_are_scaled_without_migration_ceilings() {
        for (width, height) in [(5000, 1), (4097, 4097)] {
            let source = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                width, height, image::Rgba([20, 80, 160, 255])));
            let mut bytes = std::io::Cursor::new(Vec::new());
            source.write_to(&mut bytes, image::ImageFormat::Png).expect("source PNG");
            assert!(bytes.get_ref().len() <= SOURCE_BYTES);
            let (w, h, _) = thumbnail(bytes.get_ref()).expect("large source preview");
            assert_eq!(w.max(h), SIDE);
        }
    }
}
