//! Safe, bounded parsers for GIMP brush tips (`.gbr` v1/v2) and image hoses (`.gih`).
//!
//! Grayscale brush masks (`bpp == 1`, where `255` = full ink, `0` = empty) are converted
//! to `photon-painter`'s stamp convention (`black` = full ink, `white` = empty, opaque alpha).

use std::io::Read;
use std::path::Path;

use image::{DynamicImage, RgbaImage};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SIDE_PX: u32 = 4096;
const MAX_STAMP_PX: u32 = 256;

fn read_be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Decodes a GIMP `.gbr` brush (v1 or v2, 1-bpp grayscale or 4-bpp RGBA) from raw bytes.
/// Returns `(width, height, rgba8, consumed_bytes)`.
pub fn parse_gbr(data: &[u8]) -> Option<(u32, u32, Vec<u8>, usize)> {
    let header_size = usize::try_from(read_be_u32(data, 0)?).ok()?;
    let version = read_be_u32(data, 4)?;
    let width = read_be_u32(data, 8)?;
    let height = read_be_u32(data, 12)?;
    let bpp = read_be_u32(data, 16)?;
    let min_header = match version {
        1 => 20,
        2 => {
            if data.get(20..24)? != b"GIMP" {
                return None;
            }
            28
        }
        _ => return None,
    };
    if header_size < min_header || header_size > data.len() {
        return None;
    }
    if width == 0 || height == 0 || width.max(height) > MAX_SIDE_PX || (bpp != 1 && bpp != 4) {
        return None;
    }
    let pixel_count = usize::try_from(width.checked_mul(height)?).ok()?;
    let payload_len = pixel_count.checked_mul(bpp as usize)?;
    let end = header_size.checked_add(payload_len)?;
    let payload = data.get(header_size..end)?;
    let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
    if bpp == 1 {
        for &ink in payload {
            let v = 255 - ink;
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    } else {
        rgba.extend_from_slice(payload);
    }
    Some((width, height, rgba, end))
}

/// Decodes the first (or requested 0-based `cell`) `.gbr` cell from a GIMP `.gih` brush pipe.
pub fn parse_gih_cell(data: &[u8], cell: usize) -> Option<(u32, u32, Vec<u8>)> {
    let nl1 = data.iter().position(|&b| b == b'\n')?;
    let rest1 = data.get(nl1 + 1..)?;
    let nl2 = rest1.iter().position(|&b| b == b'\n')?;
    let header_line = std::str::from_utf8(rest1.get(..nl2)?).ok()?.trim();
    let ncells: usize = header_line.split_whitespace().next()?.parse().ok()?;
    if ncells == 0 || cell >= ncells {
        return None;
    }
    let mut cursor = rest1.get(nl2 + 1..)?;
    for idx in 0..=cell {
        let (w, h, rgba, consumed) = parse_gbr(cursor)?;
        if idx == cell {
            return Some((w, h, rgba));
        }
        cursor = cursor.get(consumed..)?;
    }
    None
}

fn fit_stamp(w: u32, h: u32, rgba: Vec<u8>) -> Option<(u32, u32, Vec<u8>)> {
    if w.max(h) <= MAX_STAMP_PX {
        return Some((w, h, rgba));
    }
    let img = RgbaImage::from_raw(w, h, rgba)?;
    let thumb = DynamicImage::ImageRgba8(img).thumbnail(MAX_STAMP_PX, MAX_STAMP_PX).to_rgba8();
    Some((thumb.width(), thumb.height(), thumb.into_raw()))
}

fn read_bounded(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    Some(data)
}

/// Decodes a bounded brush stamp from `.gbr`, `.gih`, `.abr`, or PNG, downscaling to `<= 256 px` per side.
pub fn load_stamp_image(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("gbr") => {
            let data = read_bounded(path)?;
            let (w, h, rgba, _) = parse_gbr(&data)?;
            fit_stamp(w, h, rgba)
        }
        Some("gih") => {
            let data = read_bounded(path)?;
            let (w, h, rgba) = parse_gih_cell(&data, 0)?;
            fit_stamp(w, h, rgba)
        }
        Some("abr") => {
            let data = read_bounded(path)?;
            let (w, h, rgba) = crate::abr::parse_abr_sample(&data, 0)?;
            fit_stamp(w, h, rgba)
        }
        _ => crate::decode::load_stamp_png(path),
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_gbr, parse_gih_cell};

    fn make_gbr_v2_gray(w: u32, h: u32, name: &str, pixels: &[u8]) -> Vec<u8> {
        let mut name_bytes = name.as_bytes().to_vec();
        name_bytes.push(0);
        let header_size = (28 + name_bytes.len()) as u32;
        let mut out = Vec::with_capacity(header_size as usize + pixels.len());
        out.extend_from_slice(&header_size.to_be_bytes());
        out.extend_from_slice(&2u32.to_be_bytes());
        out.extend_from_slice(&w.to_be_bytes());
        out.extend_from_slice(&h.to_be_bytes());
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(b"GIMP");
        out.extend_from_slice(&25u32.to_be_bytes());
        out.extend_from_slice(&name_bytes);
        out.extend_from_slice(pixels);
        out
    }

    #[test]
    fn parses_gbr_v2_grayscale_and_inverts_to_black_ink() {
        let raw = make_gbr_v2_gray(2, 1, "Round", &[255, 0]);
        let parsed = parse_gbr(&raw);
        assert_eq!(parsed, Some((2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255], raw.len())));
    }

    #[test]
    fn parses_gih_cells_and_rejects_bad_headers() {
        let c0 = make_gbr_v2_gray(1, 1, "A", &[200]);
        let c1 = make_gbr_v2_gray(1, 1, "B", &[50]);
        let mut gih = b"Hose\n2 ncells:2\n".to_vec();
        gih.extend_from_slice(&c0);
        gih.extend_from_slice(&c1);
        assert_eq!(parse_gih_cell(&gih, 0), Some((1, 1, vec![55, 55, 55, 255])));
        assert_eq!(parse_gih_cell(&gih, 1), Some((1, 1, vec![205, 205, 205, 255])));
        assert_eq!(parse_gih_cell(&gih, 2), None);
        assert_eq!(parse_gbr(b"not-a-gbr"), None);
    }
}
