//! Adobe Photoshop `.psd` (v1) multi-layer import & export (`L2`, zero GUI).
//!
//! Preserves raster layers, nested `Group` stacks (`lsct`), 28 `BlendMode`s, opacity,
//! visibility, layer lock (`lspf`), Unicode layer names (`luni`), and document DPI (`1005`).

use std::io::{Cursor, Read};
use std::path::Path;

use flate2::read::ZlibDecoder;
use photon_painter_engine_core::{EngineError, Result};

use crate::adjustment_layer::AdjustmentData;
use crate::alpha_channels::{AlphaChannel, ChannelIndicates, SpotInk};
use crate::color::BlendMode;
use crate::compose::flatten_document;
use crate::doc::{ColorMode, LayerKind, LayerNode, PainterDocument};
use crate::geom::{PixelRect, PixelSize};
use crate::io::{ExportDocumentReport, ImportDocumentReport, write_bytes_atomic};
use crate::mask::LayerMask;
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
    let res_info = parse_image_resources(&bytes[r.pos..res_end.min(bytes.len())]);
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

    let base_planes = psd_base_channel_count(color_mode, channels, &res_info);
    let has_extra = (channels as usize) > base_planes;
    let mut alpha_channels = Vec::new();
    if layers.is_empty() || (has_extra && r.remaining() >= 2) {
        let planes = decode_merged_planes(&mut r, width, height, channels, depth)?;
        if layers.is_empty() {
            let base = assemble_merged_rgba(width, height, color_mode, &planes[..base_planes.min(planes.len())]);
            let surf = TiledSurface::from_rgba8(width, height, &base);
            layers.push(LayerNode::new(1, "Background", LayerKind::Raster(surf)));
        }
        if planes.len() > base_planes {
            alpha_channels = build_alpha_channels_from_psd(&planes[base_planes..], width, height, &res_info);
        }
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
    doc.dpi = res_info.dpi;
    for ch in alpha_channels {
        let id = doc.alloc_alpha_channel_id();
        let mut ch = ch;
        ch.id = id;
        doc.alpha_channels.push(ch);
    }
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
    let total_channels = 4usize.saturating_add(doc.alpha_channels.len()).min(u16::MAX as usize) as u16;
    push_u16(&mut out, total_channels); // RGBA + persistent Alpha/Spot channels
    push_u32(&mut out, h);
    push_u32(&mut out, w);
    push_u16(&mut out, 8); // 8-bit
    push_u16(&mut out, 3); // RGB

    // Color Mode Data (empty)
    push_u32(&mut out, 0);

    // Image Resources (ResolutionInfo 1005 + Alpha Unicode Names 1045 + DisplayInfo 1077)
    let res_block = build_image_resources(doc.dpi, &doc.alpha_channels);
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

    // Merged composite image + extra alpha planes (PackBits RLE)
    let merged = flatten_document(doc);
    write_merged_rle(&mut out, &merged, &doc.alpha_channels, w, h);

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

#[derive(Clone, Copy)]
struct PsdDisplayInfo {
    color: photon_painter_engine_ui::Rgba8,
    opacity: f32,
    kind: u8,
}

struct PsdImageResources {
    dpi: u16,
    alpha_names: Vec<String>,
    display_info: Vec<PsdDisplayInfo>,
}

fn parse_image_resources(buf: &[u8]) -> PsdImageResources {
    let mut out = PsdImageResources { dpi: 72, alpha_names: Vec::new(), display_info: Vec::new() };
    let mut ascii_names = Vec::new();
    let mut r = PsdCursor::new(buf);
    while r.remaining() >= 12 {
        let Ok(sig) = r.read_bytes(4) else { break };
        if sig != b"8BIM" {
            break;
        }
        let Ok(id) = r.read_u16() else { break };
        let Ok(name_len) = r.read_u8() else { break };
        let pad_name = (1 + name_len as usize).div_ceil(2) * 2 - 1;
        if r.skip(pad_name).is_err() {
            break;
        }
        let Ok(size) = r.read_u32() else { break };
        let Ok(data) = r.read_bytes(size as usize) else { break };
        if (size as usize) % 2 == 1 && r.remaining() > 0 {
            let _ = r.skip(1);
        }
        match id {
            1005 if data.len() >= 4 => {
                let fixed = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                out.dpi = (fixed >> 16).clamp(1, 2400) as u16;
            }
            1006 => parse_pascal_alpha_names(data, &mut ascii_names),
            1045 => parse_unicode_alpha_names(data, &mut out.alpha_names),
            1077 => parse_display_info_resource(data, &mut out.display_info),
            _ => {}
        }
    }
    if out.alpha_names.is_empty() {
        out.alpha_names = ascii_names;
    }
    out
}

fn parse_pascal_alpha_names(data: &[u8], out: &mut Vec<String>) {
    let mut pos = 0usize;
    while pos < data.len() {
        let n = data[pos] as usize;
        pos += 1;
        if pos + n > data.len() {
            break;
        }
        out.push(String::from_utf8_lossy(&data[pos..pos + n]).into_owned());
        pos += n;
    }
}

fn parse_unicode_alpha_names(data: &[u8], out: &mut Vec<String>) {
    let mut pos = 0usize;
    while pos + 4 <= data.len() {
        let count = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        let bytes_len = count.saturating_mul(2);
        if pos + bytes_len > data.len() {
            break;
        }
        let mut units = Vec::with_capacity(count);
        for pair in data[pos..pos + bytes_len].as_chunks::<2>().0 {
            let u = u16::from_be_bytes([pair[0], pair[1]]);
            if u != 0 {
                units.push(u);
            }
        }
        if let Ok(name) = String::from_utf16(&units) {
            out.push(name);
        }
        pos += bytes_len;
    }
}

fn parse_display_info_resource(data: &[u8], out: &mut Vec<PsdDisplayInfo>) {
    let mut pos =
        if data.len() >= 4 && u32::from_be_bytes([data[0], data[1], data[2], data[3]]) == 1 { 4usize } else { 0usize };
    while pos + 13 <= data.len() {
        let cs = u16::from_be_bytes([data[pos], data[pos + 1]]);
        let c0 = u16::from_be_bytes([data[pos + 2], data[pos + 3]]);
        let c1 = u16::from_be_bytes([data[pos + 4], data[pos + 5]]);
        let c2 = u16::from_be_bytes([data[pos + 6], data[pos + 7]]);
        let op = u16::from_be_bytes([data[pos + 10], data[pos + 11]]);
        let kind = data[pos + 12];
        pos += 13;
        let color = if cs == 0 {
            photon_painter_engine_ui::Rgba8::rgb((c0 >> 8) as u8, (c1 >> 8) as u8, (c2 >> 8) as u8)
        } else {
            AlphaChannel::default_color()
        };
        out.push(PsdDisplayInfo { color, opacity: (f32::from(op) / 100.0).clamp(0.0, 1.0), kind });
    }
}

fn psd_base_channel_count(color_mode: u16, channels: u16, res: &PsdImageResources) -> usize {
    let alpha_hint = res.alpha_names.len().max(res.display_info.len());
    let mode_base = match color_mode {
        1 => 1usize,
        4 => 4usize,
        _ => 3usize,
    };
    if alpha_hint > 0 && (channels as usize) >= mode_base + alpha_hint {
        return (channels as usize) - alpha_hint;
    }
    match color_mode {
        1 => (channels as usize).min(2),
        4 => (channels as usize).min(5),
        _ => (channels as usize).min(4),
    }
}

fn build_alpha_channels_from_psd(
    extra_planes: &[Vec<u8>],
    w: u32,
    h: u32,
    res: &PsdImageResources,
) -> Vec<AlphaChannel> {
    let mut channels = Vec::with_capacity(extra_planes.len());
    for (idx, plane) in extra_planes.iter().enumerate() {
        let name =
            res.alpha_names.get(idx).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Alpha {}", idx + 1));
        let mask = LayerMask::from_gray_offset(0, 0, w, h, plane, 0);
        let mut ch = AlphaChannel::new(0, name, mask);
        if let Some(info) = res.display_info.get(idx) {
            ch.color = info.color;
            ch.opacity = info.opacity;
            match info.kind {
                0 => ch.indicates = ChannelIndicates::SelectedAreas,
                2 => ch.spot = Some(SpotInk { color: info.color, solidity: info.opacity }),
                _ => ch.indicates = ChannelIndicates::MaskedAreas,
            }
        }
        channels.push(ch);
    }
    channels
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
    linked: bool,
}

struct ParsedLayerRecord {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    channels: Vec<ParsedChannelInfo>,
    blend: BlendMode,
    opacity: f32,
    clip_to_below: bool,
    visible: bool,
    locked: bool,
    name: String,
    user_mask: Option<ParsedUserMask>,
    section_divider: Option<(u32, Option<BlendMode>)>,
    adjustment: Option<AdjustmentData>,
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

        let parsed_mask = rec.user_mask.map(|um| {
            let mw = um.right.saturating_sub(um.left).max(0) as u32;
            let mh = um.bottom.saturating_sub(um.top).max(0) as u32;
            let mut m = if let Some(mask_bytes) = ch_data.iter().find(|(cid, _)| *cid == -2).map(|(_, d)| d.as_slice())
            {
                LayerMask::from_gray_offset(um.left, um.top, mw, mh, mask_bytes, um.default_color)
            } else {
                LayerMask { default_value: um.default_color, ..LayerMask::reveal_all() }
            };
            m.enabled = !um.disabled;
            m.inverted = um.inverted;
            m.linked = um.linked;
            m
        });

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
                    let mut ln =
                        LayerNode::new(id, rec.name, LayerKind::Group { children, pass_through, vector_layer: false });
                    ln.visible = rec.visible;
                    ln.locked = rec.locked;
                    ln.opacity = rec.opacity;
                    ln.blend = effective_blend;
                    ln.mask = parsed_mask;
                    ln.clip_to_below = rec.clip_to_below;
                    top_frame.push(ln);
                }
            }
            _ => {
                if rec.blend == BlendMode::PassThrough {
                    warnings.push(format!("Leaf layer `{}` used PassThrough blend; opened as Normal", rec.name));
                }
                let kind = if let Some(adj) = rec.adjustment {
                    LayerKind::Adjustment(adj)
                } else {
                    let surface = if lw == 0 || lh == 0 {
                        TiledSurface::empty()
                    } else {
                        let rgba = assemble_layer_rgba(lw, lh, color_mode, &ch_data);
                        TiledSurface::from_rgba8_offset(rec.left, rec.top, lw, lh, &rgba)
                    };
                    LayerKind::Raster(surface)
                };
                if let Some(top_frame) = stack.last_mut() {
                    let mut ln = LayerNode::new(id, rec.name, kind);
                    ln.visible = rec.visible;
                    ln.locked = rec.locked;
                    ln.opacity = rec.opacity;
                    ln.blend = if rec.blend == BlendMode::PassThrough { BlendMode::Normal } else { rec.blend };
                    ln.mask = parsed_mask;
                    ln.clip_to_below = rec.clip_to_below;
                    top_frame.push(ln);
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
    let clip_to_below = r.read_u8()? != 0;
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
            linked: (m_flags & 0x01) == 0,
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
    let mut adjustment = None;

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
        } else if let Some(adj) = decode_psd_adjustment_block(key, data) {
            adjustment = Some(adj);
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
        clip_to_below,
        visible,
        locked,
        name,
        user_mask,
        section_divider,
        adjustment,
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

fn decode_psd_adjustment_block(key: &[u8], data: &[u8]) -> Option<AdjustmentData> {
    match key {
        b"brit" if data.len() >= 4 => {
            let b = i16::from_be_bytes([data[0], data[1]]) as f32;
            let c = i16::from_be_bytes([data[2], data[3]]) as f32;
            Some(AdjustmentData::BrightnessContrast {
                brightness: b.clamp(-100.0, 100.0),
                contrast: c.clamp(-100.0, 100.0),
            })
        }
        b"levl" if data.len() >= 12 => {
            let in_black = u16::from_be_bytes([data[2], data[3]]) as f32;
            let in_white = u16::from_be_bytes([data[4], data[5]]) as f32;
            let out_black = u16::from_be_bytes([data[6], data[7]]) as f32;
            let out_white = u16::from_be_bytes([data[8], data[9]]) as f32;
            let gamma = (u16::from_be_bytes([data[10], data[11]]) as f32 / 100.0).clamp(0.1, 5.0);
            Some(AdjustmentData::Levels {
                black_in: in_black.clamp(0.0, 253.0),
                gamma,
                white_in: in_white.clamp(2.0, 255.0),
                black_out: out_black.clamp(0.0, 255.0),
                white_out: out_white.clamp(0.0, 255.0),
                red: None,
                green: None,
                blue: None,
            })
        }
        b"hue2" if data.len() >= 10 => {
            // version(2), colorize(1), pad(1), colorize_hsl(6), master_hsl(6)
            let off = if data.len() >= 16 { 10 } else { 4 };
            let hue = i16::from_be_bytes([data[off], data[off + 1]]) as f32;
            let sat = i16::from_be_bytes([data[off + 2], data[off + 3]]) as f32;
            let light = i16::from_be_bytes([data[off + 4], data[off + 5]]) as f32;
            Some(AdjustmentData::HueSaturation {
                hue: hue.clamp(-180.0, 180.0),
                saturation: sat.clamp(-100.0, 100.0),
                lightness: light.clamp(-100.0, 100.0),
            })
        }
        b"curv" if data.len() >= 10 => {
            // Byte 0: is_map(0=points), Bytes 1..3: version, Bytes 3..7: bitmask, Bytes 7..9: point_count
            let count = u16::from_be_bytes([data[7], data[8]]) as usize;
            let mut points = Vec::with_capacity(count);
            let mut pos = 9;
            for _ in 0..count {
                if pos + 4 > data.len() {
                    break;
                }
                let out_v = u16::from_be_bytes([data[pos], data[pos + 1]]) as f32 / 255.0;
                let in_v = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as f32 / 255.0;
                points.push([in_v.clamp(0.0, 1.0), out_v.clamp(0.0, 1.0)]);
                pos += 4;
            }
            if points.len() < 2 {
                points = vec![[0.0, 0.0], [1.0, 1.0]];
            }
            Some(AdjustmentData::Curves { points, pencil: false, red: None, green: None, blue: None })
        }
        b"expA" if data.len() >= 14 => {
            let exposure = f32::from_be_bytes([data[2], data[3], data[4], data[5]]).clamp(-20.0, 20.0);
            let offset = f32::from_be_bytes([data[6], data[7], data[8], data[9]]).clamp(-0.5, 0.5);
            let gamma = f32::from_be_bytes([data[10], data[11], data[12], data[13]]).clamp(0.01, 9.99);
            Some(AdjustmentData::Exposure { exposure, offset, gamma })
        }
        b"blnc" if data.len() >= 19 => {
            let r16 = |o: usize| f32::from(i16::from_be_bytes([data[o], data[o + 1]])).clamp(-100.0, 100.0);
            Some(AdjustmentData::ColorBalance {
                shadows: [r16(0), r16(2), r16(4)],
                midtones: [r16(6), r16(8), r16(10)],
                highlights: [r16(12), r16(14), r16(16)],
                preserve_luminosity: data[18] != 0,
            })
        }
        b"post" if data.len() >= 2 => {
            let levels = u32::from(u16::from_be_bytes([data[0], data[1]])).clamp(2, 255);
            Some(AdjustmentData::Posterize { levels })
        }
        b"thrs" if data.len() >= 2 => {
            let level = u16::from_be_bytes([data[0], data[1]]).clamp(1, 255) as u8;
            Some(AdjustmentData::Threshold { level })
        }
        b"nvrt" => Some(AdjustmentData::Invert),
        _ => None,
    }
}

fn encode_psd_adjustment_block(adj: &AdjustmentData) -> (&'static [u8; 4], Vec<u8>) {
    match adj {
        AdjustmentData::BrightnessContrast { brightness, contrast } => {
            let mut d = Vec::with_capacity(8);
            push_i16(&mut d, brightness.round().clamp(-100.0, 100.0) as i16);
            push_i16(&mut d, contrast.round().clamp(-100.0, 100.0) as i16);
            push_u16(&mut d, 128);
            d.push(0);
            d.push(0);
            (b"brit", d)
        }
        AdjustmentData::Levels { black_in, gamma, white_in, black_out, white_out, .. } => {
            let mut d = Vec::with_capacity(2 + 29 * 10);
            push_u16(&mut d, 2); // version
            push_u16(&mut d, black_in.round().clamp(0.0, 253.0) as u16);
            push_u16(&mut d, white_in.round().clamp(2.0, 255.0) as u16);
            push_u16(&mut d, black_out.round().clamp(0.0, 255.0) as u16);
            push_u16(&mut d, white_out.round().clamp(0.0, 255.0) as u16);
            push_u16(&mut d, (gamma.clamp(0.1, 5.0) * 100.0).round() as u16);
            for _ in 1..29 {
                push_u16(&mut d, 0);
                push_u16(&mut d, 255);
                push_u16(&mut d, 0);
                push_u16(&mut d, 255);
                push_u16(&mut d, 100);
            }
            (b"levl", d)
        }
        AdjustmentData::HueSaturation { hue, saturation, lightness } => {
            let mut d = Vec::with_capacity(16);
            push_u16(&mut d, 2); // version
            d.push(0); // colorize
            d.push(0); // pad
            push_i16(&mut d, 0);
            push_i16(&mut d, 0);
            push_i16(&mut d, 0);
            push_i16(&mut d, hue.round().clamp(-180.0, 180.0) as i16);
            push_i16(&mut d, saturation.round().clamp(-100.0, 100.0) as i16);
            push_i16(&mut d, lightness.round().clamp(-100.0, 100.0) as i16);
            (b"hue2", d)
        }
        AdjustmentData::Curves { points, .. } => {
            let count = points.len().min(19);
            let write_points = |out: &mut Vec<u8>| {
                push_u16(out, count as u16);
                for p in points.iter().take(count) {
                    push_u16(out, (p[1].clamp(0.0, 1.0) * 255.0).round() as u16);
                    push_u16(out, (p[0].clamp(0.0, 1.0) * 255.0).round() as u16);
                }
            };
            let mut d = Vec::with_capacity(9 + count * 4 + 12 + count * 4);
            d.push(0); // points mode
            push_u16(&mut d, 1); // legacy version
            push_u32(&mut d, 1); // master channel bitmask
            write_points(&mut d);
            // Photoshop follows legacy point lists with a `Crv ` extra section (version 4)
            // repeating each curve after its channel index; strict readers require it.
            d.extend_from_slice(b"Crv ");
            push_u16(&mut d, 4);
            push_u32(&mut d, 1); // channel count (master)
            push_u16(&mut d, 0); // channel index (master)
            write_points(&mut d);
            (b"curv", d)
        }
        AdjustmentData::Vibrance { vibrance, saturation, .. } => {
            let mut d = Vec::with_capacity(8);
            push_i16(&mut d, vibrance.round().clamp(-100.0, 100.0) as i16);
            push_i16(&mut d, saturation.round().clamp(-100.0, 100.0) as i16);
            (b"vibA", d)
        }
        AdjustmentData::Exposure { exposure, offset, gamma } => {
            let mut d = Vec::with_capacity(14);
            push_u16(&mut d, 1); // version
            d.extend_from_slice(&exposure.clamp(-20.0, 20.0).to_be_bytes());
            d.extend_from_slice(&offset.clamp(-0.5, 0.5).to_be_bytes());
            d.extend_from_slice(&gamma.clamp(0.01, 9.99).to_be_bytes());
            (b"expA", d)
        }
        AdjustmentData::ColorBalance { shadows, midtones, highlights, preserve_luminosity } => {
            let mut d = Vec::with_capacity(20);
            for triple in [shadows, midtones, highlights] {
                for &v in triple {
                    push_i16(&mut d, v.round().clamp(-100.0, 100.0) as i16);
                }
            }
            d.push(u8::from(*preserve_luminosity));
            d.push(0);
            (b"blnc", d)
        }
        AdjustmentData::Posterize { levels } => {
            let mut d = Vec::with_capacity(4);
            push_u16(&mut d, (*levels).clamp(2, 255) as u16);
            push_u16(&mut d, 0);
            (b"post", d)
        }
        AdjustmentData::Threshold { level } => {
            let mut d = Vec::with_capacity(4);
            push_u16(&mut d, u16::from((*level).max(1)));
            push_u16(&mut d, 0);
            (b"thrs", d)
        }
        AdjustmentData::BlackAndWhite { .. } => (b"blwh", Vec::new()),
        AdjustmentData::PhotoFilter { .. } => (b"phfl", Vec::new()),
        AdjustmentData::GradientMap { .. } => (b"grdm", Vec::new()),
        AdjustmentData::ChannelMixer { .. } => (b"mixr", Vec::new()),
        AdjustmentData::ShadowsHighlights { .. } => (b"shhi", Vec::new()),
        AdjustmentData::GaussianBlur { .. } => (b"gblr", Vec::new()),
        AdjustmentData::Sharpen { .. } => (b"shrp", Vec::new()),
        AdjustmentData::Pixelate { .. } => (b"pixl", Vec::new()),
        AdjustmentData::Invert => (b"nvrt", Vec::new()),
    }
}

fn decode_merged_planes(r: &mut PsdCursor<'_>, w: u32, h: u32, channels: u16, depth: u16) -> Result<Vec<Vec<u8>>> {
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
    Ok(planes)
}

fn assemble_merged_rgba(w: u32, h: u32, color_mode: u16, base_planes: &[Vec<u8>]) -> Vec<u8> {
    let mut indexed = Vec::with_capacity(base_planes.len());
    for (i, p) in base_planes.iter().enumerate() {
        let cid = if (color_mode == 1 && i == 1) || (color_mode == 3 && i == 3) || (color_mode == 4 && i == 4) {
            -1
        } else {
            i as i16
        };
        indexed.push((cid, p.clone()));
    }
    assemble_layer_rgba(w, h, color_mode, &indexed)
}

struct FlatPsdMask {
    rect: PixelRect,
    default_color: u8,
    flags: u8,
    gray: Vec<u8>,
}

struct FlatPsdRecord {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    blend: BlendMode,
    opacity: u8,
    clip_to_below: bool,
    visible: bool,
    locked: bool,
    name: String,
    section_divider: Option<(u32, Option<BlendMode>)>,
    mask: Option<FlatPsdMask>,
    adjustment: Option<AdjustmentData>,
    rgba: Vec<u8>,
}

fn build_flat_psd_mask(mask: &Option<LayerMask>, canvas: PixelSize) -> Option<FlatPsdMask> {
    let m = mask.as_ref()?;
    let gray = m.to_raw_gray(canvas.width, canvas.height);
    let mut flags = 0u8;
    if !m.linked {
        flags |= 0x01;
    }
    if !m.enabled {
        flags |= 0x02;
    }
    if m.inverted {
        flags |= 0x04;
    }
    Some(FlatPsdMask { rect: PixelRect::from_size(canvas), default_color: m.default_value, flags, gray })
}

fn flatten_layers_for_psd(layers: &[LayerNode], canvas: PixelSize, out: &mut Vec<FlatPsdRecord>) -> Result<()> {
    for layer in layers {
        let op_u8 = (layer.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        let psd_mask = build_flat_psd_mask(&layer.mask, canvas);
        match &layer.kind {
            LayerKind::Group { children, pass_through, .. } => {
                out.push(FlatPsdRecord {
                    top: 0,
                    left: 0,
                    bottom: 0,
                    right: 0,
                    blend: BlendMode::Normal,
                    opacity: 255,
                    clip_to_below: false,
                    visible: true,
                    locked: false,
                    name: "</Layer group>".to_string(),
                    section_divider: Some((3, None)),
                    mask: None,
                    adjustment: None,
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
                    clip_to_below: layer.clip_to_below,
                    visible: layer.visible,
                    locked: layer.locked,
                    name: layer.name.clone(),
                    section_divider: Some((1, Some(group_blend))),
                    mask: psd_mask,
                    adjustment: None,
                    rgba: Vec::new(),
                });
            }
            LayerKind::Adjustment(adj) => {
                out.push(FlatPsdRecord {
                    top: 0,
                    left: 0,
                    bottom: 0,
                    right: 0,
                    blend: if layer.blend == BlendMode::PassThrough { BlendMode::Normal } else { layer.blend },
                    opacity: op_u8,
                    clip_to_below: layer.clip_to_below,
                    visible: layer.visible,
                    locked: layer.locked,
                    name: layer.name.clone(),
                    section_divider: None,
                    mask: psd_mask,
                    adjustment: Some(adj.clone()),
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
                    clip_to_below: layer.clip_to_below,
                    visible: layer.visible,
                    locked: layer.locked,
                    name: layer.name.clone(),
                    section_divider: None,
                    mask: psd_mask,
                    adjustment: None,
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
        LayerKind::File(f) => f.surface.to_rgba8(canvas.width, canvas.height),
        LayerKind::Vector(v) => v.cache.to_rgba8(canvas.width, canvas.height),
        LayerKind::Blend(b) => b.cache.to_rgba8(canvas.width, canvas.height),
        LayerKind::Text(t) => t.cache.to_rgba8(canvas.width, canvas.height),
        LayerKind::GradientFill(g) => g.cache.to_rgba8(canvas.width, canvas.height),
        LayerKind::SolidFill { color } => {
            TiledSurface::solid_rect(PixelRect::from_size(canvas), *color).to_rgba8(canvas.width, canvas.height)
        }
        LayerKind::Group { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {
            return (PixelRect::EMPTY, Vec::new());
        }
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
        let mut planes: Vec<(i16, Vec<u8>)> = encode_layer_channel_planes(&rec.rgba, lw, lh).into_iter().collect();
        if let Some(ref m) = rec.mask {
            let mw = m.rect.width() as usize;
            let mh = m.rect.height() as usize;
            planes.push((-2, encode_single_gray_plane(&m.gray, mw, mh)));
        }
        push_i32(&mut buf, rec.top);
        push_i32(&mut buf, rec.left);
        push_i32(&mut buf, rec.bottom);
        push_i32(&mut buf, rec.right);
        push_u16(&mut buf, planes.len() as u16);
        for (cid, blob) in planes {
            push_i16(&mut buf, cid);
            push_u32(&mut buf, blob.len() as u32);
            channel_blobs.push(blob);
        }
        buf.extend_from_slice(b"8BIM");
        buf.extend_from_slice(blend_to_psd_key(rec.blend));
        buf.push(rec.opacity);
        buf.push(u8::from(rec.clip_to_below));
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

fn encode_single_gray_plane(gray: &[u8], w: usize, h: usize) -> Vec<u8> {
    if w == 0 || h == 0 || gray.len() < w * h {
        return vec![0, 0];
    }
    let mut blob = Vec::with_capacity(2 + h * 2 + w * h);
    push_u16(&mut blob, 1); // PackBits RLE
    let counts_pos = blob.len();
    blob.resize(counts_pos + h * 2, 0);
    for y in 0..h {
        let row = &gray[y * w..(y + 1) * w];
        let before = blob.len();
        packbits_encode_row(row, &mut blob);
        let rlen = (blob.len() - before) as u16;
        let [hi, lo] = rlen.to_be_bytes();
        blob[counts_pos + y * 2] = hi;
        blob[counts_pos + y * 2 + 1] = lo;
    }
    blob
}

fn build_layer_extra(rec: &FlatPsdRecord) -> Vec<u8> {
    let mut extra = Vec::new();
    if let Some(ref m) = rec.mask {
        push_u32(&mut extra, 20); // layer mask data length
        push_i32(&mut extra, m.rect.y0);
        push_i32(&mut extra, m.rect.x0);
        push_i32(&mut extra, m.rect.y1);
        push_i32(&mut extra, m.rect.x1);
        extra.push(m.default_color);
        extra.push(m.flags);
        extra.extend_from_slice(&[0u8; 2]); // padding
    } else {
        push_u32(&mut extra, 0); // layer mask data
    }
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

    if let Some(ref adj) = rec.adjustment {
        let (key, data) = encode_psd_adjustment_block(adj);
        push_tagged_block(&mut extra, key, &data);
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

fn build_image_resources(dpi: u16, alphas: &[AlphaChannel]) -> Vec<u8> {
    let mut res = Vec::with_capacity(64);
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

    if !alphas.is_empty() {
        let mut names_data = Vec::new();
        for ch in alphas {
            let utf16: Vec<u16> = ch.name.encode_utf16().chain(std::iter::once(0)).collect();
            push_u32(&mut names_data, utf16.len() as u32);
            for u in utf16 {
                push_u16(&mut names_data, u);
            }
        }
        push_image_resource_block(&mut res, 1045, &names_data);

        let mut disp_data = Vec::with_capacity(4 + alphas.len() * 13);
        push_u32(&mut disp_data, 1); // DisplayInfo version 1
        for ch in alphas {
            push_u16(&mut disp_data, 0); // RGB
            let col = ch.spot.map_or(ch.color, |s| s.color);
            push_u16(&mut disp_data, u16::from(col.r) * 257);
            push_u16(&mut disp_data, u16::from(col.g) * 257);
            push_u16(&mut disp_data, u16::from(col.b) * 257);
            push_u16(&mut disp_data, 0);
            let op_pct = if let Some(s) = ch.spot { s.solidity } else { ch.opacity };
            push_u16(&mut disp_data, (op_pct.clamp(0.0, 1.0) * 100.0).round() as u16);
            let kind = if ch.spot.is_some() {
                2u8
            } else if matches!(ch.indicates, ChannelIndicates::SelectedAreas) {
                0u8
            } else {
                1u8
            };
            disp_data.push(kind);
        }
        push_image_resource_block(&mut res, 1077, &disp_data);
    }
    res
}

fn push_image_resource_block(dst: &mut Vec<u8>, id: u16, data: &[u8]) {
    dst.extend_from_slice(b"8BIM");
    push_u16(dst, id);
    push_u16(dst, 0); // empty Pascal name + pad
    push_u32(dst, data.len() as u32);
    dst.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        dst.push(0);
    }
}

fn write_merged_rle(out: &mut Vec<u8>, rgba: &[u8], alphas: &[AlphaChannel], w: u32, h: u32) {
    let wu = w as usize;
    let hu = h as usize;
    let total_ch = 4usize + alphas.len();
    push_u16(out, 1); // PackBits RLE
    let counts_pos = out.len();
    out.resize(counts_pos + total_ch * hu * 2, 0);
    let mut row_buf = vec![0u8; wu];
    for ch in 0..total_ch {
        for y in 0..hu {
            if ch < 4 {
                for x in 0..wu {
                    row_buf[x] = rgba[(y * wu + x) * 4 + ch];
                }
            } else {
                let alpha = &alphas[ch - 4];
                for (x, dst_b) in row_buf.iter_mut().enumerate() {
                    *dst_b = alpha.surface.raw_byte_at(x as i32, y as i32);
                }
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
    use photon_painter_engine_ui::Rgba8;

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
            corner_radii: None,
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
        let mut red_layer = LayerNode::new(3, "Red Paint", LayerKind::Raster(red_surf));
        red_layer.opacity = 0.75;
        red_layer.blend = BlendMode::Multiply;
        let mut blue_layer = LayerNode::new(4, "Blue Circle", LayerKind::Vector(vec_layer));
        blue_layer.visible = false;
        blue_layer.blend = BlendMode::Screen;
        let mut group_layer = LayerNode::new(
            2,
            "Nhóm Ánh Sáng",
            LayerKind::Group { pass_through: true, children: vec![red_layer, blue_layer], vector_layer: false },
        );
        group_layer.locked = true;
        group_layer.opacity = 0.8;
        group_layer.blend = BlendMode::PassThrough;
        doc.layers.push(group_layer);

        let dir = std::env::temp_dir().join(format!("photon_painter_psd_test_{}", std::process::id()));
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
        let LayerKind::Group { children, pass_through, .. } = &reopened.document.layers[1].kind else {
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

    #[test]
    fn psd_alpha_and_spot_channels_roundtrip() -> Result<()> {
        let size = PixelSize { width: 12, height: 12 };
        let mut doc = PainterDocument::new(1, "Alpha PSD", size, 72, Rgba8::rgb(255, 255, 255));
        let mut m1 = LayerMask::hide_all();
        m1.write_raw_byte(2, 2, 200);
        m1.write_raw_byte(5, 5, 255);
        let mut alpha = AlphaChannel::new(1, "Kênh Mặt Nạ", m1);
        alpha.color = Rgba8::rgb(10, 140, 255);
        alpha.opacity = 0.65;
        alpha.indicates = ChannelIndicates::SelectedAreas;

        let mut m2 = LayerMask::hide_all();
        m2.write_raw_byte(7, 8, 180);
        let mut spot = AlphaChannel::new(2, "Pantone Cyan", m2);
        spot.spot = Some(SpotInk { color: Rgba8::rgb(0, 180, 220), solidity: 0.8 });

        doc.alpha_channels.push(alpha);
        doc.alpha_channels.push(spot);

        let dir = std::env::temp_dir().join(format!("photon_painter_psd_alpha_test_{}", std::process::id()));
        let psd_path = dir.join("alpha.psd");
        write_psd_file(&doc, &psd_path)?;

        let reopened = open_psd_file(&psd_path, 2)?;
        assert_eq!(reopened.document.alpha_channels.len(), 2);
        let c0 = &reopened.document.alpha_channels[0];
        assert_eq!(c0.name, "Kênh Mặt Nạ");
        assert_eq!(c0.indicates, ChannelIndicates::SelectedAreas);
        assert_eq!(c0.surface.raw_byte_at(2, 2), 200);
        assert_eq!(c0.surface.raw_byte_at(5, 5), 255);
        assert!((c0.opacity - 0.65).abs() < 0.02);

        let c1 = &reopened.document.alpha_channels[1];
        assert_eq!(c1.name, "Pantone Cyan");
        assert!(c1.spot.is_some());
        assert_eq!(c1.surface.raw_byte_at(7, 8), 180);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn curves_psd_block_writes_crv_extra_section_and_round_trips() -> Result<()> {
        let adj = AdjustmentData::Curves {
            points: vec![[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]],
            pencil: false,
            red: None,
            green: None,
            blue: None,
        };
        let (key, data) = encode_psd_adjustment_block(&adj);
        assert_eq!(key, b"curv");
        let crv_pos = 9 + 3 * 4;
        assert_eq!(&data[crv_pos..crv_pos + 4], b"Crv ");
        assert_eq!(u16::from_be_bytes([data[crv_pos + 4], data[crv_pos + 5]]), 4);
        assert_eq!(u32::from_be_bytes([data[crv_pos + 6], data[crv_pos + 7], data[crv_pos + 8], data[crv_pos + 9]]), 1);
        assert_eq!(u16::from_be_bytes([data[crv_pos + 10], data[crv_pos + 11]]), 0);
        assert_eq!(u16::from_be_bytes([data[crv_pos + 12], data[crv_pos + 13]]), 3);
        let decoded =
            decode_psd_adjustment_block(key, &data).ok_or_else(|| EngineError::Failed("decode failed".to_string()))?;
        if let AdjustmentData::Curves { points, .. } = decoded {
            assert_eq!(points.len(), 3);
            assert!((points[1][0] - 0.5).abs() < 0.01);
            assert!((points[1][1] - 0.75).abs() < 0.01);
        } else {
            return Err(EngineError::Failed("expected Curves".to_string()));
        }
        Ok(())
    }
}
