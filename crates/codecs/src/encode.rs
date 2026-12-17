//! RGBA8 image encoding and 90-degree rotation helpers (`L1`, zero GUI).

use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use image::codecs::bmp::BmpEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::WebPEncoder;
use image::imageops::{rotate90, rotate180, rotate270};
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use photon_painter_engine_core::{EngineError, Result};

pub const EXPORT_FORMATS: &[&str] = &["png", "jpeg", "webp", "bmp", "tiff"];

/// Writes raw straight-alpha RGBA8 pixels to a PNG file (creating parent directories if absent).
pub fn save_rgba8_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<usize> {
    let img = RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| EngineError::Failed("screenshot RGBA8 buffer dimension mismatch".to_string()))?;
    let bytes = encode_rgba_image(&img, "png", 100)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| EngineError::Failed(format!("failed creating `{}`: {e}", parent.display())))?;
    }
    let tmp = path.with_extension("png.tmp");
    {
        let mut f = fs::File::create(&tmp)
            .map_err(|e| EngineError::Failed(format!("failed creating `{}`: {e}", tmp.display())))?;
        f.write_all(&bytes)
            .and_then(|()| f.flush())
            .map_err(|e| EngineError::Failed(format!("failed writing `{}`: {e}", tmp.display())))?;
    }
    fs::rename(&tmp, path)
        .map_err(|e| EngineError::Failed(format!("failed moving `{}` into place: {e}", path.display())))?;
    Ok(bytes.len())
}

/// Rotates an [`RgbaImage`] clockwise by `quadrant * 90` degrees (`quadrant % 4`).
pub fn rotate_rgba_quadrant(img: RgbaImage, quadrant: u32) -> RgbaImage {
    match quadrant % 4 {
        1 => rotate90(&img),
        2 => rotate180(&img),
        3 => rotate270(&img),
        _ => img,
    }
}

/// Rotates a raw RGBA8 buffer by `quadrant * 90` degrees and encodes it into `fmt`, returning `(w, h, encoded_bytes)`.
pub fn rotate_and_encode_rgba(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    quadrant: u32,
    fmt: &str,
    quality: u8,
) -> Result<(u32, u32, Vec<u8>)> {
    let mut img = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| EngineError::Failed("invalid image buffer dimensions".to_string()))?;
    img = rotate_rgba_quadrant(img, quadrant);
    let (w, h) = img.dimensions();
    let encoded = encode_rgba_image(&img, fmt, quality)?;
    Ok((w, h, encoded))
}

/// Encodes an [`RgbaImage`] to `png`, `jpeg`, `webp`, `bmp`, or `tiff` bytes.
pub fn encode_rgba_image(img: &RgbaImage, fmt: &str, quality: u8) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    let (w, h) = (img.width(), img.height());
    match fmt {
        "png" => {
            PngEncoder::new(&mut out)
                .write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                .map_err(|e| EngineError::Failed(format!("PNG encode failed: {e}")))?;
        }
        "jpeg" => {
            let mut rgb = Vec::with_capacity((w as usize).saturating_mul(h as usize).saturating_mul(3));
            for px in img.pixels() {
                rgb.extend_from_slice(&[px[0], px[1], px[2]]);
            }
            JpegEncoder::new_with_quality(&mut out, quality)
                .write_image(&rgb, w, h, ExtendedColorType::Rgb8)
                .map_err(|e| EngineError::Failed(format!("JPEG encode failed: {e}")))?;
        }
        "webp" => {
            WebPEncoder::new_lossless(&mut out)
                .write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                .map_err(|e| EngineError::Failed(format!("WebP encode failed: {e}")))?;
        }
        "bmp" => {
            BmpEncoder::new(&mut out)
                .write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                .map_err(|e| EngineError::Failed(format!("BMP encode failed: {e}")))?;
        }
        "tiff" => {
            TiffEncoder::new(&mut out)
                .write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                .map_err(|e| EngineError::Failed(format!("TIFF encode failed: {e}")))?;
        }
        other => return Err(EngineError::Failed(format!("unsupported export format `{other}`"))),
    }
    Ok(out.into_inner())
}

/// Encodes straight-RGBA8 pixels as a true 8-bit grayscale+alpha (`LA8`) PNG.
pub fn encode_png_grayscale8(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if rgba.len() != expected {
        return Err(EngineError::Failed("grayscale PNG buffer dimension mismatch".to_string()));
    }
    let mut la = Vec::with_capacity((width as usize).saturating_mul(height as usize).saturating_mul(2));
    for px in rgba.as_chunks::<4>().0 {
        let luma = (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
            .round()
            .clamp(0.0, 255.0) as u8;
        la.push(luma);
        la.push(px[3]);
    }
    let mut out = Cursor::new(Vec::new());
    PngEncoder::new(&mut out)
        .write_image(&la, width, height, ExtendedColorType::La8)
        .map_err(|e| EngineError::Failed(format!("Grayscale PNG encode failed: {e}")))?;
    Ok(out.into_inner())
}

/// Encodes straight-RGBA8 pixels as a 16-bit-per-channel (`RGBA16`, big-endian) PNG.
pub fn encode_png_rgba16(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if rgba.len() != expected {
        return Err(EngineError::Failed("16-bit PNG buffer dimension mismatch".to_string()));
    }
    let mut buf16 = Vec::with_capacity(expected.saturating_mul(2));
    for &byte in rgba {
        let v16 = u16::from(byte) * 257;
        buf16.extend_from_slice(&v16.to_be_bytes());
    }
    let mut out = Cursor::new(Vec::new());
    PngEncoder::new(&mut out)
        .write_image(&buf16, width, height, ExtendedColorType::Rgba16)
        .map_err(|e| EngineError::Failed(format!("16-bit PNG encode failed: {e}")))?;
    Ok(out.into_inner())
}
