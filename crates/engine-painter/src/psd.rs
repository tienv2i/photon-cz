//! Adobe Photoshop `.psd` (v1) multi-layer import & export (`L2`, zero GUI).
//!
//! Preserves raster layers, nested `Group` stacks (`lsct`), 28 `BlendMode`s, opacity,
//! visibility, layer lock (`lspf`), Unicode layer names (`luni`), and document DPI (`1005`).

use std::io::{Cursor, Read};
use std::path::Path;

use flate2::read::ZlibDecoder;
use photon_cz_engine_core::{EngineError, Result};

use crate::color::BlendMode;
use crate::compose::flatten_document;
use crate::doc::{ColorMode, LayerKind, LayerNode, PainterDocument};
use crate::geom::{PixelRect, PixelSize};
use crate::io::{ExportDocumentReport, ImportDocumentReport, write_bytes_atomic};
use crate::surface::TiledSurface;

const MAX_CANVAS_SIDE: u32 = 30_000;
const MAX_PSD_LAYERS: usize = 4_096;
const MAX_TOTAL_PIXEL_BYTES: usize = 512 * 1024 * 1024;
const MAX_CHANNEL_BYTES: usize = 256 * 1024 * 1024;

/// Imports an Adobe Photoshop `.psd` file into a layered [`PainterDocument`].
pub fn open_psd_file(path: &Path, doc_id: u64) -> Result<ImportDocumentReport> {
    let bytes =
        std::fs::read(path).map_err(|e| EngineError::Failed(format!("failed reading `{}`: {e}", path.display())))?;
    let mut r = PsdCursor::new(&bytes);

    let sig = r.read_bytes(4)?;
    if sig != b"8BPS" {
        return Err(EngineError::Failed("invalid PSD signature (expected `8BPS`)".to_string()));
    }
    let version = r.read_u16()?;
    if version != 1 {
        return Err(EngineError::Failed(format!("unsupported PSD version {version} (only PSD v1 is supported)")));
    }
    r.skip(6)?; // reserved
    let channels = r.read_u16()?;
    let height = r.read_u32()?;
    let width = r.read_u32()?;
    let depth = r.read_u16()?;
    let color_mode = r.read_u16()?;

    if width == 0 || height == 0 || width > MAX_CANVAS_SIDE || height > MAX_CANVAS_SIDE {
        return Err(EngineError::Failed(format!("invalid PSD dimensions {width}x{height}")));
    }
    if !matches!(depth, 8 | 16) {
        return Err(EngineError::Failed(format!("unsupported PSD bit depth {depth} (expected 8 or 16)")));
    }
    if !matches!(color_mode, 1 | 3 | 4) {
        return Err(EngineError::Failed(format!(
            "unsupported PSD color mode {color_mode} (expected Grayscale=1, RGB=3, or CMYK=4)"
        )));
    }

    let color_data_len = r.read_u32()? as usize;
    r.skip(color_data_len)?;

    let res_len = r.read_u32()? as usize;
    let res_end = r.pos.checked_add(res_len).ok_or_else(|| EngineError::Failed("PSD resource overflow".to_string()))?;
    let dpi = parse_image_resources(&bytes[r.pos..res_end.min(bytes.len())]).unwrap_or(72);
    r.seek(res_end)?;

    let layer_mask_len = r.read_u32()? as usize;
    let layer_mask_end =
        r.pos.checked_add(layer_mask_len).ok_or_else(|| EngineError::Failed("PSD layer mask overflow".to_string()))?;

    let mut warnings = Vec::new();
    let mut layers = if layer_mask_len >= 4 {
        let parsed = parse_layer_section(&mut r, layer_mask_end, color_mode, depth, &mut warnings)?;
        r.seek(layer_mask_end)?;
        parsed
    } else {
        r.seek(layer_mask_end)?;
        Vec::new()
    };

    if layers.is_empty() {
        let merged = decode_merged_image(&mut r, width, height, channels, depth, color_mode)?;
        let surf = TiledSurface::from_rgba8(width, height, &merged);
        layers.push(LayerNode {
            id: 1,
            name: "Background".to_string(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            kind: LayerKind::Raster(surf),
        });
    }

    let layer_count = count_all_layers(&layers);
    let title = path.file_name().map_or_else(|| "PSD Document".to_string(), |n| n.to_string_lossy().into_owned());
    let mut doc = PainterDocument::from_layers(
        doc_id,
        title,
        Some(path.to_string_lossy().into_owned()),
        PixelSize { width, height },
        layers,
    );
    doc.dpi = dpi;
    doc.color_mode = if color_mode == 1 {
        ColorMode::Grayscale8
    } else if color_mode == 4 {
        ColorMode::Cmyk8
    } else if depth == 16 {
        ColorMode::Rgb16
    } else {
        ColorMode::Rgb8
    };
    Ok(ImportDocumentReport { document: doc, format: "image/vnd.adobe.photoshop".to_string(), layer_count, warnings })
}

/// Exports `doc` as an uncompressed/PackBits RLE multi-layer Adobe Photoshop `.psd` (v1) file.
pub fn write_psd_file(doc: &PainterDocument, path: &Path) -> Result<ExportDocumentReport> {
    let w = doc.size.width;
    let h = doc.size.height;
    if w == 0 || h == 0 || w > MAX_CANVAS_SIDE || h > MAX_CANVAS_SIDE {
        return Err(EngineError::Failed(format!("canvas {w}x{h} out of PSD v1 bounds")));
    }

    let mut out = Vec::with_capacity(4096);
    out.extend_from_slice(b"8BPS");
    push_u16(&mut out, 1); // version 1
    out.extend_from_slice(&[0u8; 6]);
    push_u16(&mut out, 4); // RGBA
    push_u32(&mut out, h);
    push_u32(&mut out, w);
    push_u16(&mut out, 8); // 8-bit
    push_u16(&mut out, 3); // RGB

    // Color Mode Data (empty)
    push_u32(&mut out, 0);

    // Image Resources (ResolutionInfo 1005)
    let res_block = build_resolution_resource(doc.dpi);
    push_u32(&mut out, res_block.len() as u32);
    out.extend_from_slice(&res_block);

    // Layer and Mask Information
    let mut records = Vec::new();
    flatten_layers_for_psd(&doc.layers, doc.size, &mut records)?;
    let layer_info = encode_layer_info(&records)?;
    let layer_mask_section_len = 4 + layer_info.len() + 4; // layer_info_len(u32) + layer_info + global_mask(u32=0)
    push_u32(&mut out, layer_mask_section_len as u32);
    push_u32(&mut out, layer_info.len() as u32);
    out.extend_from_slice(&layer_info);
    push_u32(&mut out, 0); // Global layer mask info

    // Merged composite image (PackBits RLE)
    let merged = flatten_document(doc);
    write_merged_rle(&mut out, &merged, w, h);

    write_bytes_atomic(path, &out)?;
    Ok(ExportDocumentReport {
        path: path.to_string_lossy().into_owned(),
        format: "psd".to_string(),
        width: w,
        height: h,
        bytes_written: out.len(),
        warnings: Vec::new(),
    })
}

struct PsdCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> PsdCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn seek(&mut self, pos: usize) -> Result<()> {
        if pos > self.data.len() {
            return Err(EngineError::Failed("unexpected EOF while seeking PSD".to_string()));
        }
        self.pos = pos;
        Ok(())
    }

    fn skip(&mut self, n: usize) -> Result<()> {
        let next = self.pos.checked_add(n).ok_or_else(|| EngineError::Failed("PSD offset overflow".to_string()))?;
        self.seek(next)
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(|| EngineError::Failed("PSD offset overflow".to_string()))?;
        if end > self.data.len() {
            return Err(EngineError::Failed("unexpected EOF in PSD stream".to_string()));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn parse_image_resources(buf: &[u8]) -> Option<u16> {
    let mut r = PsdCursor::new(buf);
    while r.remaining() >= 12 {
        let sig = r.read_bytes(4).ok()?;
        if sig != b"8BIM" {
            break;
        }
        let id = r.read_u16().ok()?;
        let name_len = r.read_u8().ok()? as usize;
        let pad_name = (1 + name_len).div_ceil(2) * 2 - 1;
        r.skip(pad_name).ok()?;
        let size = r.read_u32().ok()? as usize;
        let data = r.read_bytes(size).ok()?;
        if size % 2 == 1 && r.remaining() > 0 {
            let _ = r.skip(1);
        }
        if id == 1005 && data.len() >= 4 {
            let fixed = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
            let dpi = (fixed >> 16).clamp(1, 2400) as u16;
            return Some(dpi);
        }
    }
    None
}

struct ParsedChannelInfo {
    id: i16,
    data_len: usize,
}

#[derive(Clone, Copy)]
struct ParsedUserMask {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    default_color: u8,
    disabled: bool,
    inverted: bool,
}

struct ParsedLayerRecord {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    channels: Vec<ParsedChannelInfo>,
    blend: BlendMode,
    opacity: f32,
    visible: bool,
    locked: bool,
    name: String,
    user_mask: Option<ParsedUserMask>,
    section_divider: Option<(u32, Option<BlendMode>)>,
}

fn parse_layer_section(
    r: &mut PsdCursor<'_>,
    section_end: usize,
    color_mode: u16,
    depth: u16,
    warnings: &mut Vec<String>,
) -> Result<Vec<LayerNode>> {
    let layer_info_len = r.read_u32()? as usize;
    if layer_info_len == 0 || r.pos >= section_end {
        return Ok(Vec::new());
    }
    let layer_count_raw = r.read_i16()?;
    let count = layer_count_raw.unsigned_abs() as usize;
    if count > MAX_PSD_LAYERS {
        return Err(EngineError::Failed(format!("PSD exceeds {MAX_PSD_LAYERS} layer safety limit")));
    }

    let mut records = Vec::with_capacity(count);
    for idx in 0..count {
        records.push(read_layer_record(r, idx)?);
    }

    let mut pixel_budget = MAX_TOTAL_PIXEL_BYTES;
    let mut stack: Vec<Vec<LayerNode>> = vec![Vec::new()];
    let mut next_id = 1u64;

    for rec in records {
        let lw = rec.right.saturating_sub(rec.left).max(0) as u32;
        let lh = rec.bottom.saturating_sub(rec.top).max(0) as u32;
        let ch_data = read_layer_channels(r, &rec.channels, lw, lh, rec.user_mask, depth, &mut pixel_budget)?;

        let id = next_id;
        next_id = next_id.saturating_add(1);

        match rec.section_divider {
            Some((3, _)) => {
                // Bottom bounding divider in bottom-to-top order opens a group scope.
                stack.push(Vec::new());
            }
            Some((1 | 2, div_blend)) => {
                let children = if stack.len() > 1 { stack.pop().unwrap_or_default() } else { Vec::new() };
                let effective_blend = div_blend.unwrap_or(rec.blend);
                let pass_through = effective_blend == BlendMode::PassThrough;
                if let Some(top_frame) = stack.last_mut() {
                    top_frame.push(LayerNode {
                        id,
                        name: rec.name,
                        visible: rec.visible,
                        locked: rec.locked,
                        opacity: rec.opacity,
                        blend: effective_blend,
                        kind: LayerKind::Group { children, pass_through },
                    });
                }
            }
            _ => {
                let surface = if lw == 0 || lh == 0 {
                    TiledSurface::empty()
                } else {
                    let mut rgba = assemble_layer_rgba(lw, lh, color_mode, &ch_data);
                    if let Some(um) = rec.user_mask.filter(|m| !m.disabled)
                        && let Some(mask_bytes) = ch_data.iter().find(|(cid, _)| *cid == -2).map(|(_, d)| d.as_slice())
                    {
                        apply_psd_user_mask(&mut rgba, rec.left, rec.top, lw, lh, um, mask_bytes);
                    }
                    TiledSurface::from_rgba8_offset(rec.left, rec.top, lw, lh, &rgba)
                };
                if rec.blend == BlendMode::PassThrough {
                    warnings.push(format!("Leaf layer `{}` used PassThrough blend; opened as Normal", rec.name));
                }
                if let Some(top_frame) = stack.last_mut() {
                    top_frame.push(LayerNode {
                        id,
                        name: rec.name,
                        visible: rec.visible,
                        locked: rec.locked,
                        opacity: rec.opacity,
                        blend: if rec.blend == BlendMode::PassThrough { BlendMode::Normal } else { rec.blend },
                        kind: LayerKind::Raster(surface),
                    });
                }
            }
        }
    }

    let mut root = stack.remove(0);
    for mut orphan in stack {
        root.append(&mut orphan);
    }
    Ok(root)
}

fn read_layer_record(r: &mut PsdCursor<'_>, idx: usize) -> Result<ParsedLayerRecord> {
    let top = r.read_i32()?;
    let left = r.read_i32()?;
    let bottom = r.read_i32()?;
    let right = r.read_i32()?;
    let ch_count = r.read_u16()? as usize;
    let mut channels = Vec::with_capacity(ch_count);
    for _ in 0..ch_count {
        let id = r.read_i16()?;
        let data_len = r.read_u32()? as usize;
        channels.push(ParsedChannelInfo { id, data_len });
    }
    let blend_sig = r.read_bytes(4)?;
    if blend_sig != b"8BIM" {
        return Err(EngineError::Failed("invalid PSD layer blend signature".to_string()));
    }
    let blend_key = r.read_bytes(4)?;
    let blend = psd_key_to_blend(blend_key);
    let opacity = f32::from(r.read_u8()?) / 255.0;
    let _clipping = r.read_u8()?;
    let flags = r.read_u8()?;
    let visible = (flags & 0x02) == 0;
    let _filler = r.read_u8()?;

    let extra_len = r.read_u32()? as usize;
    let extra_end =
        r.pos.checked_add(extra_len).ok_or_else(|| EngineError::Failed("PSD extra overflow".to_string()))?;

    let mask_len = r.read_u32()? as usize;
    let user_mask = if mask_len >= 20 {
        let m_top = r.read_i32()?;
        let m_left = r.read_i32()?;
        let m_bottom = r.read_i32()?;
        let m_right = r.read_i32()?;
        let default_color = r.read_u8()?;
        let m_flags = r.read_u8()?;
        r.skip(mask_len - 18)?;
        Some(ParsedUserMask {
            top: m_top,
            left: m_left,
            bottom: m_bottom,
            right: m_right,
            default_color,
            disabled: (m_flags & 0x02) != 0,
            inverted: (m_flags & 0x04) != 0,
        })
    } else {
        r.skip(mask_len)?;
        None
    };
    let ranges_len = r.read_u32()? as usize;
    r.skip(ranges_len)?;

    let pascal_len = r.read_u8()? as usize;
    let pascal_bytes = r.read_bytes(pascal_len)?;
    let mut name = String::from_utf8_lossy(pascal_bytes).into_owned();
    let total_pascal = 1 + pascal_len;
    let pad = (4 - (total_pascal % 4)) % 4;
    r.skip(pad)?;

    let mut locked = false;
    let mut section_divider = None;

    while r.pos + 12 <= extra_end {
        let sig = r.read_bytes(4)?;
        if sig != b"8BIM" && sig != b"8B64" {
            break;
        }
        let key = r.read_bytes(4)?;
        let len = r.read_u32()? as usize;
        let data = r.read_bytes(len)?;
        if key == b"luni" && data.len() >= 4 {
            if let Some(u) = decode_utf16be_psd(data) {
                name = u;
            }
        } else if (key == b"lsct" || key == b"lsdk") && data.len() >= 4 {
            let kind = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
            let div_blend =
                if data.len() >= 12 && &data[4..8] == b"8BIM" { Some(psd_key_to_blend(&data[8..12])) } else { None };
            section_divider = Some((kind, div_blend));
        } else if key == b"lspf" && data.len() >= 4 {
            let bits = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
            locked = (bits & 0x8000_0007) != 0;
        }
        let pad4 = (4 - (len % 4)) % 4;
        if pad4 > 0 && r.pos + pad4 <= extra_end {
            let at_pad4 =
                r.pos + pad4 + 4 <= extra_end && matches!(&r.data[r.pos + pad4..r.pos + pad4 + 4], b"8BIM" | b"8B64");
            let at_pad2 = !len.is_multiple_of(2)
                && r.pos + 5 <= extra_end
                && matches!(&r.data[r.pos + 1..r.pos + 5], b"8BIM" | b"8B64");
            if at_pad4 || r.pos + pad4 == extra_end || !at_pad2 {
                r.skip(pad4)?;
            } else {
                r.skip(1)?;
            }
        }
    }

    r.seek(extra_end)?;
    if name.trim().is_empty() {
        name = format!("Layer {}", idx + 1);
    }
    Ok(ParsedLayerRecord {
        top,
        left,
        bottom,
        right,
        channels,
        blend,
        opacity,
        visible,
        locked,
        name,
        user_mask,
        section_divider,
    })
}

fn read_layer_channels(
    r: &mut PsdCursor<'_>,
    channels: &[ParsedChannelInfo],
    w: u32,
    h: u32,
    user_mask: Option<ParsedUserMask>,
    depth: u16,
    pixel_budget: &mut usize,
) -> Result<Vec<(i16, Vec<u8>)>> {
    let mut out = Vec::with_capacity(channels.len());
    for ch in channels {
        if ch.data_len > MAX_CHANNEL_BYTES {
            return Err(EngineError::Failed("PSD channel exceeds 256 MiB limit".to_string()));
        }
        let (cw, ch_h) = if ch.id == -2 {
            user_mask.map_or((0, 0), |m| {
                (m.right.saturating_sub(m.left).max(0) as u32, m.bottom.saturating_sub(m.top).max(0) as u32)
            })
        } else {
            (w, h)
        };
        let plane_bytes = (cw as usize).saturating_mul(ch_h as usize);
        if plane_bytes > *pixel_budget {
            return Err(EngineError::Failed("PSD layer pixel memory exceeds 512 MiB limit".to_string()));
        }
        *pixel_budget = pixel_budget.saturating_sub(plane_bytes);

        let raw = r.read_bytes(ch.data_len)?;
        if cw == 0 || ch_h == 0 || raw.len() < 2 {
            out.push((ch.id, vec![0u8; plane_bytes]));
            continue;
        }
        let comp = u16::from_be_bytes([raw[0], raw[1]]);
        let payload = &raw[2..];
        let decoded = decode_channel_plane(comp, payload, cw, ch_h, depth)?;
        out.push((ch.id, decoded));
    }
    Ok(out)
}

fn decode_channel_plane(comp: u16, payload: &[u8], w: u32, h: u32, depth: u16) -> Result<Vec<u8>> {
    let bps = if depth == 16 { 2usize } else { 1usize };
    let row_bytes = (w as usize).saturating_mul(bps);
    let expected = row_bytes.saturating_mul(h as usize);
    let mut raw_samples = match comp {
        0 => {
            if payload.len() < expected {
                let mut padded = payload.to_vec();
                padded.resize(expected, 0);
                padded
            } else {
                payload[..expected].to_vec()
            }
        }
        1 => decode_packbits_plane(payload, row_bytes, h as usize)?,
        2 | 3 => {
            let mut dec = ZlibDecoder::new(Cursor::new(payload));
            let mut buf = Vec::with_capacity(expected);
            dec.read_to_end(&mut buf).map_err(|e| EngineError::Failed(format!("PSD ZIP channel error: {e}")))?;
            buf.resize(expected, 0);
            if comp == 3 {
                undo_psd_zip_prediction(&mut buf, w as usize, h as usize, depth);
            }
            buf
        }
        other => return Err(EngineError::Failed(format!("unsupported PSD compression {other}"))),
    };

    if depth == 16 {
        let mut out8 = Vec::with_capacity((w as usize).saturating_mul(h as usize));
        for pair in raw_samples.as_chunks::<2>().0 {
            out8.push(pair[0]);
        }
        return Ok(out8);
    }
    raw_samples.truncate((w as usize).saturating_mul(h as usize));
    Ok(raw_samples)
}

fn decode_packbits_plane(payload: &[u8], row_bytes: usize, rows: usize) -> Result<Vec<u8>> {
    let counts_bytes = rows.saturating_mul(2);
    if payload.len() < counts_bytes {
        return Err(EngineError::Failed("truncated PSD PackBits row counts".to_string()));
    }
    let mut out = Vec::with_capacity(row_bytes.saturating_mul(rows));
    let mut pos = counts_bytes;
    for r_idx in 0..rows {
        let c_hi = payload[r_idx * 2];
        let c_lo = payload[r_idx * 2 + 1];
        let row_len = u16::from_be_bytes([c_hi, c_lo]) as usize;
        if pos + row_len > payload.len() {
            return Err(EngineError::Failed("truncated PSD PackBits row data".to_string()));
        }
        decode_packbits_row(&payload[pos..pos + row_len], row_bytes, &mut out);
        pos += row_len;
    }
    Ok(out)
}

fn decode_packbits_row(src: &[u8], expected_len: usize, dst: &mut Vec<u8>) {
    let start = dst.len();
    let mut i = 0usize;
    while i < src.len() && dst.len() - start < expected_len {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let count = (n as usize) + 1;
            let take = count.min(src.len() - i).min(expected_len - (dst.len() - start));
            dst.extend_from_slice(&src[i..i + take]);
            i += count.min(src.len() - i);
        } else if n != -128 {
            let count = (1 - i32::from(n)) as usize;
            if i >= src.len() {
                break;
            }
            let val = src[i];
            i += 1;
            let fill = count.min(expected_len - (dst.len() - start));
            dst.resize(dst.len() + fill, val);
        }
    }
    if dst.len() - start < expected_len {
        dst.resize(start + expected_len, 0);
    }
}

fn undo_psd_zip_prediction(buf: &mut [u8], w: usize, h: usize, depth: u16) {
    if depth == 8 {
        for y in 0..h {
            let row = &mut buf[y * w..(y + 1) * w];
            for x in 1..w {
                row[x] = row[x].wrapping_add(row[x - 1]);
            }
        }
    } else if depth == 16 {
        let row_bytes = w * 2;
        for y in 0..h {
            let row = &mut buf[y * row_bytes..(y + 1) * row_bytes];
            for x in 2..row_bytes {
                row[x] = row[x].wrapping_add(row[x - 2]);
            }
        }
    }
}

fn assemble_layer_rgba(w: u32, h: u32, color_mode: u16, channels: &[(i16, Vec<u8>)]) -> Vec<u8> {
    let n = (w as usize).saturating_mul(h as usize);
    let find_ch = |id: i16| channels.iter().find(|(cid, _)| *cid == id).map(|(_, d)| d.as_slice());
    let ch_0 = find_ch(0);
    let ch_1 = find_ch(1);
    let ch_2 = find_ch(2);
    let ch_3 = find_ch(3);
    let ch_a = find_ch(-1);

    let mut rgba = vec![0u8; n * 4];
    for i in 0..n {
        let (r, g, b) = if color_mode == 1 {
            let lum = ch_0.and_then(|c| c.get(i)).copied().unwrap_or(255);
            (lum, lum, lum)
        } else if color_mode == 4 {
            // PSD stores CMYK channels inverted (255 = 0% ink, 0 = 100% ink).
            let c = u16::from(ch_0.and_then(|d| d.get(i)).copied().unwrap_or(255));
            let m = u16::from(ch_1.and_then(|d| d.get(i)).copied().unwrap_or(255));
            let y = u16::from(ch_2.and_then(|d| d.get(i)).copied().unwrap_or(255));
            let k = u16::from(ch_3.and_then(|d| d.get(i)).copied().unwrap_or(255));
            (((c * k + 127) / 255) as u8, ((m * k + 127) / 255) as u8, ((y * k + 127) / 255) as u8)
        } else {
            (
                ch_0.and_then(|c| c.get(i)).copied().unwrap_or(0),
                ch_1.and_then(|c| c.get(i)).copied().unwrap_or(0),
                ch_2.and_then(|c| c.get(i)).copied().unwrap_or(0),
            )
        };
        let a = ch_a.and_then(|c| c.get(i)).copied().unwrap_or(255);
        rgba[i * 4] = r;
        rgba[i * 4 + 1] = g;
        rgba[i * 4 + 2] = b;
        rgba[i * 4 + 3] = a;
    }
    rgba
}

fn apply_psd_user_mask(
    rgba: &mut [u8],
    layer_left: i32,
    layer_top: i32,
    lw: u32,
    lh: u32,
    um: ParsedUserMask,
    mask_bytes: &[u8],
) {
    let mw = um.right.saturating_sub(um.left).max(0) as usize;
    let mh = um.bottom.saturating_sub(um.top).max(0) as usize;
    for ly in 0..lh as usize {
        let wy = layer_top + ly as i32;
        for lx in 0..lw as usize {
            let wx = layer_left + lx as i32;
            let raw_m = if wx >= um.left && wx < um.right && wy >= um.top && wy < um.bottom && mw > 0 && mh > 0 {
                let mx = (wx - um.left) as usize;
                let my = (wy - um.top) as usize;
                mask_bytes.get(my * mw + mx).copied().unwrap_or(um.default_color)
            } else {
                um.default_color
            };
            let m = if um.inverted { 255 - raw_m } else { raw_m };
            let idx = (ly * lw as usize + lx) * 4 + 3;
            rgba[idx] = ((u16::from(rgba[idx]) * u16::from(m) + 127) / 255) as u8;
        }
    }
}

fn decode_merged_image(
    r: &mut PsdCursor<'_>,
    w: u32,
    h: u32,
    channels: u16,
    depth: u16,
    color_mode: u16,
) -> Result<Vec<u8>> {
    let ch_count = channels.max(1) as usize;
    let plane_px = (w as usize).saturating_mul(h as usize);
    if plane_px.saturating_mul(ch_count) > MAX_TOTAL_PIXEL_BYTES {
        return Err(EngineError::Failed("PSD composite exceeds memory limit".to_string()));
    }
    let comp = r.read_u16()?;
    let bps = if depth == 16 { 2usize } else { 1usize };
    let row_bytes = (w as usize).saturating_mul(bps);

    let mut planes = Vec::with_capacity(ch_count);
    match comp {
        0 => {
            let plane_bytes = row_bytes.saturating_mul(h as usize);
            for _ in 0..ch_count {
                let slice = r.read_bytes(plane_bytes.min(r.remaining()))?;
                planes.push(decode_channel_plane(0, slice, w, h, depth)?);
            }
        }
        1 => {
            let total_rows = ch_count.saturating_mul(h as usize);
            let counts = r.read_bytes(total_rows.saturating_mul(2))?;
            for c in 0..ch_count {
                let mut plane = Vec::with_capacity(row_bytes.saturating_mul(h as usize));
                for y in 0..h as usize {
                    let idx = (c * h as usize + y) * 2;
                    let row_len = u16::from_be_bytes([counts[idx], counts[idx + 1]]) as usize;
                    let row_src = r.read_bytes(row_len)?;
                    decode_packbits_row(row_src, row_bytes, &mut plane);
                }
                if depth == 16 {
                    let mut p8 = Vec::with_capacity(plane_px);
                    for pair in plane.as_chunks::<2>().0 {
                        p8.push(pair[0]);
                    }
                    planes.push(p8);
                } else {
                    planes.push(plane);
                }
            }
        }
        other => return Err(EngineError::Failed(format!("unsupported PSD merged compression {other}"))),
    }

    let mut indexed = Vec::with_capacity(ch_count);
    for (i, p) in planes.into_iter().enumerate() {
        let cid = if (color_mode == 1 && i == 1) || (color_mode == 3 && i == 3) || (color_mode == 4 && i == 4) {
            -1
        } else {
            i as i16
        };
        indexed.push((cid, p));
    }
    Ok(assemble_layer_rgba(w, h, color_mode, &indexed))
}

struct FlatPsdRecord {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    blend: BlendMode,
    opacity: u8,
    visible: bool,
    locked: bool,
    name: String,
    section_divider: Option<(u32, Option<BlendMode>)>,
    rgba: Vec<u8>,
}

fn flatten_layers_for_psd(layers: &[LayerNode], canvas: PixelSize, out: &mut Vec<FlatPsdRecord>) -> Result<()> {
    for layer in layers {
        let op_u8 = (layer.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        match &layer.kind {
            LayerKind::Group { children, pass_through } => {
                out.push(FlatPsdRecord {
                    top: 0,
                    left: 0,
                    bottom: 0,
                    right: 0,
                    blend: BlendMode::Normal,
                    opacity: 255,
                    visible: true,
                    locked: false,
                    name: "</Layer group>".to_string(),
                    section_divider: Some((3, None)),
                    rgba: Vec::new(),
                });
                flatten_layers_for_psd(children, canvas, out)?;
                let group_blend = if *pass_through || layer.blend == BlendMode::PassThrough {
                    BlendMode::PassThrough
                } else {
                    layer.blend
                };
                out.push(FlatPsdRecord {
                    top: 0,
                    left: 0,
                    bottom: 0,
                    right: 0,
                    blend: if group_blend == BlendMode::PassThrough { BlendMode::Normal } else { group_blend },
                    opacity: op_u8,
                    visible: layer.visible,
                    locked: layer.locked,
                    name: layer.name.clone(),
                    section_divider: Some((1, Some(group_blend))),
                    rgba: Vec::new(),
                });
            }
            other => {
                let (rect, rgba) = extract_tight_layer_rgba(other, canvas);
                out.push(FlatPsdRecord {
                    top: rect.y0,
                    left: rect.x0,
                    bottom: rect.y1,
                    right: rect.x1,
                    blend: if layer.blend == BlendMode::PassThrough { BlendMode::Normal } else { layer.blend },
                    opacity: op_u8,
                    visible: layer.visible,
                    locked: layer.locked,
                    name: layer.name.clone(),
                    section_divider: None,
                    rgba,
                });
            }
        }
    }
    Ok(())
}

fn extract_tight_layer_rgba(kind: &LayerKind, canvas: PixelSize) -> (PixelRect, Vec<u8>) {
    let full = match kind {
        LayerKind::Raster(s) => s.to_rgba8(canvas.width, canvas.height),
        LayerKind::Vector(v) => v.cache.to_rgba8(canvas.width, canvas.height),
        LayerKind::Text(t) => t.cache.to_rgba8(canvas.width, canvas.height),
        LayerKind::SolidFill { color } => {
            TiledSurface::solid_rect(PixelRect::from_size(canvas), *color).to_rgba8(canvas.width, canvas.height)
        }
        LayerKind::Group { .. } => return (PixelRect::EMPTY, Vec::new()),
    };
    let w = canvas.width as usize;
    let h = canvas.height as usize;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if full[(y * w + x) * 4 + 3] > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return (PixelRect::EMPTY, Vec::new());
    }
    let tw = max_x - min_x;
    let th = max_y - min_y;
    let mut cropped = Vec::with_capacity(tw * th * 4);
    for y in min_y..max_y {
        let row_start = (y * w + min_x) * 4;
        cropped.extend_from_slice(&full[row_start..row_start + tw * 4]);
    }
    (PixelRect::new(min_x as i32, min_y as i32, max_x as i32, max_y as i32), cropped)
}

fn encode_layer_info(records: &[FlatPsdRecord]) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let count = i16::try_from(records.len())
        .map_err(|_| EngineError::Failed("layer count exceeds PSD i16 limit".to_string()))?;
    // Negative layer count indicates the merged image contains a transparency alpha channel.
    push_i16(&mut buf, -count);

    let mut channel_blobs = Vec::with_capacity(records.len() * 4);
    for rec in records {
        let lw = rec.right.saturating_sub(rec.left).max(0) as usize;
        let lh = rec.bottom.saturating_sub(rec.top).max(0) as usize;
        let planes = encode_layer_channel_planes(&rec.rgba, lw, lh);
        push_i32(&mut buf, rec.top);
        push_i32(&mut buf, rec.left);
        push_i32(&mut buf, rec.bottom);
        push_i32(&mut buf, rec.right);
        push_u16(&mut buf, 4);
        for (cid, blob) in planes {
            push_i16(&mut buf, cid);
            push_u32(&mut buf, blob.len() as u32);
            channel_blobs.push(blob);
        }
        buf.extend_from_slice(b"8BIM");
        buf.extend_from_slice(blend_to_psd_key(rec.blend));
        buf.push(rec.opacity);
        buf.push(0); // clipping: base
        buf.push(if rec.visible { 0 } else { 0x02 });
        buf.push(0); // filler

        let extra = build_layer_extra(rec);
        push_u32(&mut buf, extra.len() as u32);
        buf.extend_from_slice(&extra);
    }

    for blob in channel_blobs {
        buf.extend_from_slice(&blob);
    }
    if buf.len() % 2 == 1 {
        buf.push(0);
    }
    Ok(buf)
}

fn encode_layer_channel_planes(rgba: &[u8], w: usize, h: usize) -> [(i16, Vec<u8>); 4] {
    if w == 0 || h == 0 || rgba.is_empty() {
        return [(-1, vec![0, 0]), (0, vec![0, 0]), (1, vec![0, 0]), (2, vec![0, 0])];
    }
    let ids = [(-1i16, 3usize), (0i16, 0usize), (1i16, 1usize), (2i16, 2usize)];
    ids.map(|(cid, ch_off)| {
        let mut blob = Vec::with_capacity(2 + h * 2 + w * h);
        push_u16(&mut blob, 1); // PackBits RLE
        let counts_pos = blob.len();
        blob.resize(counts_pos + h * 2, 0);
        let mut row_buf = vec![0u8; w];
        for y in 0..h {
            for x in 0..w {
                row_buf[x] = rgba[(y * w + x) * 4 + ch_off];
            }
            let before = blob.len();
            packbits_encode_row(&row_buf, &mut blob);
            let rlen = (blob.len() - before) as u16;
            let [hi, lo] = rlen.to_be_bytes();
            blob[counts_pos + y * 2] = hi;
            blob[counts_pos + y * 2 + 1] = lo;
        }
        (cid, blob)
    })
}

fn build_layer_extra(rec: &FlatPsdRecord) -> Vec<u8> {
    let mut extra = Vec::new();
    push_u32(&mut extra, 0); // layer mask data
    push_u32(&mut extra, 0); // blending ranges

    // Pascal name (padded to 4-byte boundary)
    let ascii: Vec<u8> = rec.name.chars().take(255).map(|c| if c.is_ascii() { c as u8 } else { b'?' }).collect();
    extra.push(ascii.len() as u8);
    extra.extend_from_slice(&ascii);
    let pascal_total = 1 + ascii.len();
    let pad = (4 - (pascal_total % 4)) % 4;
    extra.resize(extra.len() + pad, 0);

    // Tagged block: `luni` (UTF-16BE layer name)
    let utf16: Vec<u16> = rec.name.encode_utf16().collect();
    let mut luni = Vec::with_capacity(4 + utf16.len() * 2);
    push_u32(&mut luni, utf16.len() as u32);
    for u in utf16 {
        push_u16(&mut luni, u);
    }
    push_tagged_block(&mut extra, b"luni", &luni);

    if rec.locked {
        push_tagged_block(&mut extra, b"lspf", &0x8000_0000u32.to_be_bytes());
    }

    if let Some((kind, div_blend)) = rec.section_divider {
        let mut lsct = Vec::with_capacity(12);
        push_u32(&mut lsct, kind);
        if let Some(b) = div_blend {
            lsct.extend_from_slice(b"8BIM");
            lsct.extend_from_slice(blend_to_psd_key(b));
        }
        push_tagged_block(&mut extra, b"lsct", &lsct);
    }
    extra
}

fn push_tagged_block(dst: &mut Vec<u8>, key: &[u8; 4], data: &[u8]) {
    dst.extend_from_slice(b"8BIM");
    dst.extend_from_slice(key);
    push_u32(dst, data.len() as u32);
    dst.extend_from_slice(data);
    while !dst.len().is_multiple_of(4) {
        dst.push(0);
    }
}

fn build_resolution_resource(dpi: u16) -> Vec<u8> {
    let mut res = Vec::with_capacity(28);
    res.extend_from_slice(b"8BIM");
    push_u16(&mut res, 1005);
    push_u16(&mut res, 0); // empty Pascal name + even pad
    push_u32(&mut res, 16);
    let fixed = u32::from(dpi.max(1)) << 16;
    push_u32(&mut res, fixed);
    push_u16(&mut res, 1); // px/inch
    push_u16(&mut res, 1); // inch
    push_u32(&mut res, fixed);
    push_u16(&mut res, 1);
    push_u16(&mut res, 1);
    res
}

fn write_merged_rle(out: &mut Vec<u8>, rgba: &[u8], w: u32, h: u32) {
    let wu = w as usize;
    let hu = h as usize;
    push_u16(out, 1); // PackBits RLE
    let counts_pos = out.len();
    out.resize(counts_pos + 4 * hu * 2, 0);
    let mut row_buf = vec![0u8; wu];
    for ch in 0..4usize {
        for y in 0..hu {
            for x in 0..wu {
                row_buf[x] = rgba[(y * wu + x) * 4 + ch];
            }
            let before = out.len();
            packbits_encode_row(&row_buf, out);
            let rlen = (out.len() - before) as u16;
            let [hi, lo] = rlen.to_be_bytes();
            let idx = (ch * hu + y) * 2;
            out[counts_pos + idx] = hi;
            out[counts_pos + idx + 1] = lo;
        }
    }
}

fn packbits_encode_row(src: &[u8], dst: &mut Vec<u8>) {
    let mut i = 0usize;
    while i < src.len() {
        let mut run = 1usize;
        while i + run < src.len() && run < 128 && src[i + run] == src[i] {
            run += 1;
        }
        if run >= 3 {
            dst.push(((1 - run as isize) as i8) as u8);
            dst.push(src[i]);
            i += run;
            continue;
        }
        let lit_start = i;
        let mut lit_len = 0usize;
        while i + lit_len < src.len() && lit_len < 128 {
            let mut ahead = 1usize;
            while i + lit_len + ahead < src.len() && ahead < 3 && src[i + lit_len + ahead] == src[i + lit_len] {
                ahead += 1;
            }
            if ahead == 3 && lit_len > 0 {
                break;
            }
            lit_len += 1;
        }
        dst.push((lit_len - 1) as u8);
        dst.extend_from_slice(&src[lit_start..lit_start + lit_len]);
        i += lit_len;
    }
}

fn decode_utf16be_psd(data: &[u8]) -> Option<String> {
    if data.len() < 4 {
        return None;
    }
    let char_count = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let units_bytes = char_count.saturating_mul(2).min(data.len() - 4);
    let mut units = Vec::with_capacity(units_bytes / 2);
    for pair in data[4..4 + units_bytes].as_chunks::<2>().0 {
        let u = u16::from_be_bytes([pair[0], pair[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16(&units).ok()
}

fn count_all_layers(layers: &[LayerNode]) -> usize {
    layers
        .iter()
        .map(|l| match &l.kind {
            LayerKind::Group { children, .. } => 1 + count_all_layers(children),
            _ => 1,
        })
        .sum()
}

fn psd_key_to_blend(key: &[u8]) -> BlendMode {
    match key {
        b"norm" => BlendMode::Normal,
        b"diss" => BlendMode::Dissolve,
        b"dark" => BlendMode::Darken,
        b"mul " => BlendMode::Multiply,
        b"idiv" => BlendMode::ColorBurn,
        b"lbrn" => BlendMode::LinearBurn,
        b"dkCl" => BlendMode::DarkerColor,
        b"lite" => BlendMode::Lighten,
        b"scrn" => BlendMode::Screen,
        b"div " => BlendMode::ColorDodge,
        b"lddg" => BlendMode::LinearDodge,
        b"lgCl" => BlendMode::LighterColor,
        b"over" => BlendMode::Overlay,
        b"sLit" => BlendMode::SoftLight,
        b"hLit" => BlendMode::HardLight,
        b"vLit" => BlendMode::VividLight,
        b"lLit" => BlendMode::LinearLight,
        b"pLit" => BlendMode::PinLight,
        b"hMix" => BlendMode::HardMix,
        b"diff" => BlendMode::Difference,
        b"smud" => BlendMode::Exclusion,
        b"fsub" => BlendMode::Subtract,
        b"fdiv" => BlendMode::Divide,
        b"hue " => BlendMode::Hue,
        b"sat " => BlendMode::Saturation,
        b"colr" => BlendMode::Color,
        b"lum " => BlendMode::Luminosity,
        b"pass" => BlendMode::PassThrough,
        _ => BlendMode::Normal,
    }
}

fn blend_to_psd_key(mode: BlendMode) -> &'static [u8; 4] {
    match mode {
        BlendMode::Normal => b"norm",
        BlendMode::Dissolve => b"diss",
        BlendMode::Darken => b"dark",
        BlendMode::Multiply => b"mul ",
        BlendMode::ColorBurn => b"idiv",
        BlendMode::LinearBurn => b"lbrn",
        BlendMode::DarkerColor => b"dkCl",
        BlendMode::Lighten => b"lite",
        BlendMode::Screen => b"scrn",
        BlendMode::ColorDodge => b"div ",
        BlendMode::LinearDodge => b"lddg",
        BlendMode::LighterColor => b"lgCl",
        BlendMode::Overlay => b"over",
        BlendMode::SoftLight => b"sLit",
        BlendMode::HardLight => b"hLit",
        BlendMode::VividLight => b"vLit",
        BlendMode::LinearLight => b"lLit",
        BlendMode::PinLight => b"pLit",
        BlendMode::HardMix => b"hMix",
        BlendMode::Difference => b"diff",
        BlendMode::Exclusion => b"smud",
        BlendMode::Subtract => b"fsub",
        BlendMode::Divide => b"fdiv",
        BlendMode::Hue => b"hue ",
        BlendMode::Saturation => b"sat ",
        BlendMode::Color => b"colr",
        BlendMode::Luminosity => b"lum ",
        BlendMode::PassThrough => b"pass",
    }
}

fn push_u16(dst: &mut Vec<u8>, v: u16) {
    dst.extend_from_slice(&v.to_be_bytes());
}

fn push_i16(dst: &mut Vec<u8>, v: i16) {
    dst.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(dst: &mut Vec<u8>, v: u32) {
    dst.extend_from_slice(&v.to_be_bytes());
}

fn push_i32(dst: &mut Vec<u8>, v: i32) {
    dst.extend_from_slice(&v.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::{ShapeBuildSpec, ShapeKind, VectorLayerData, VectorPath, build_shape_subpath};
    use crate::vector::{FillRule, PathOp};
    use photon_cz_engine_ui::Rgba8;

    #[test]
    fn psd_multilayer_groups_and_blend_roundtrip() -> Result<()> {
        let size = PixelSize { width: 16, height: 16 };
        let mut doc = PainterDocument::new(1, "PSD Test", size, 150, Rgba8::rgb(255, 255, 255));
        let red_surf = TiledSurface::solid_rect(PixelRect::new(2, 2, 10, 10), Rgba8::rgb(220, 40, 40));
        let shape_sub = build_shape_subpath(ShapeBuildSpec {
            kind: ShapeKind::Ellipse,
            x0: 4.0,
            y0: 4.0,
            x1: 14.0,
            y1: 14.0,
            corner_radius: 0.0,
            sides: 5,
            star_ratio: 0.45,
            op: PathOp::Combine,
        });
        let vec_layer = VectorLayerData::new(
            VectorPath { subpaths: vec![shape_sub], fill_rule: FillRule::NonZero, inverted: false },
            Some(Rgba8::rgb(30, 120, 240)),
            None,
            PixelRect::from_size(size),
        );
        doc.layers.push(LayerNode {
            id: 2,
            name: "Nhóm Ánh Sáng".to_string(),
            visible: true,
            locked: true,
            opacity: 0.8,
            blend: BlendMode::PassThrough,
            kind: LayerKind::Group {
                pass_through: true,
                children: vec![
                    LayerNode {
                        id: 3,
                        name: "Red Paint".to_string(),
                        visible: true,
                        locked: false,
                        opacity: 0.75,
                        blend: BlendMode::Multiply,
                        kind: LayerKind::Raster(red_surf),
                    },
                    LayerNode {
                        id: 4,
                        name: "Blue Circle".to_string(),
                        visible: false,
                        locked: false,
                        opacity: 1.0,
                        blend: BlendMode::Screen,
                        kind: LayerKind::Vector(vec_layer),
                    },
                ],
            },
        });

        let dir = std::env::temp_dir().join(format!("photon_cz_psd_test_{}", std::process::id()));
        let psd_path = dir.join("art.psd");
        let saved = write_psd_file(&doc, &psd_path)?;
        assert!(saved.bytes_written > 0);

        let reopened = open_psd_file(&psd_path, 9)?;
        assert_eq!(reopened.document.dpi, 150);
        assert_eq!(reopened.document.size, size);
        assert_eq!(reopened.document.layers.len(), 2);
        assert_eq!(reopened.document.layers[1].name, "Nhóm Ánh Sáng");
        assert!(reopened.document.layers[1].locked);
        assert_eq!(reopened.document.layers[1].blend, BlendMode::PassThrough);
        let LayerKind::Group { children, pass_through } = &reopened.document.layers[1].kind else {
            return Err(EngineError::Failed("expected Group layer".to_string()));
        };
        assert!(*pass_through);
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].blend, BlendMode::Multiply);
        assert!((children[0].opacity - 0.75).abs() < 0.02);
        assert!(!children[1].visible);
        assert_eq!(children[1].blend, BlendMode::Screen);

        assert_eq!(flatten_document(&doc), flatten_document(&reopened.document));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
