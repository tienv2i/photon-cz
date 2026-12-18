//! Multi-layer `.ora` (OpenRaster) and raster image import/export via `photon-painter-codecs` (`L2`, zero GUI).

use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use image::{DynamicImage, RgbaImage, imageops::FilterType};
use photon_painter_codecs::{
    DecodeBudget, decode_rgba8_for_import, encode_png_grayscale8, encode_png_rgba16, encode_rgba_image,
};
use photon_painter_engine_core::{EngineError, Result};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::color::BlendMode;
use crate::compose::flatten_document;
use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::geom::PixelSize;
use crate::mask::LayerMask;
use crate::surface::TiledSurface;

mod ora_channels;

const ORA_MIMETYPE: &[u8] = b"image/openraster";
const MAX_STACK_XML_BYTES: usize = 16 * 1024 * 1024;
const MAX_LAYER_PNG_BYTES: usize = 256 * 1024 * 1024;
const MAX_TOTAL_PIXEL_BYTES: usize = 512 * 1024 * 1024;
const MAX_ORA_LAYERS: usize = 4096;
const MAX_CANVAS_SIDE: u32 = 32_768;

/// Outcome metadata returned after opening `.ora` or flat raster image files.
#[derive(Clone, Debug)]
pub struct ImportDocumentReport {
    pub document: PainterDocument,
    pub format: String,
    pub layer_count: usize,
    pub warnings: Vec<String>,
}

/// Outcome metadata returned after saving `.ora` or exporting flat raster images.
#[derive(Clone, Debug)]
pub struct ExportDocumentReport {
    pub path: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub bytes_written: usize,
    pub warnings: Vec<String>,
}

/// Normalizes a CLI or RPC file path (decoding `file://` URIs into a filesystem [`PathBuf`]).
pub fn resolve_startup_path(raw: &Path) -> PathBuf {
    let raw_str = raw.to_string_lossy();
    if let Some(rest) = raw_str.strip_prefix("file://") {
        let stripped = rest.strip_prefix("localhost").unwrap_or(rest);
        let bytes = stripped.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let (Some(h), Some(l)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
            {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        }
        return PathBuf::from(String::from_utf8_lossy(&out).into_owned());
    }
    raw.to_path_buf()
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Imports a `.pcz`, `.ora`, `.psd`, `.svg` multi-layer archive/file or any raster image supported by `photon-painter-codecs`.
pub fn open_document_from_path(path: &Path, doc_id: u64) -> Result<ImportDocumentReport> {
    if !path.is_file() {
        return Err(EngineError::Failed(format!("file not found: `{}`", path.display())));
    }
    if crate::pcz::is_pcz_file(path)? {
        return crate::pcz::open_pcz_file(path, doc_id);
    }
    if is_ora_file(path)? {
        return open_ora_file(path, doc_id);
    }
    if is_psd_file(path) {
        return crate::psd::open_psd_file(path, doc_id);
    }
    if is_svg_file(path) {
        return crate::svg::open_svg_file(path, doc_id);
    }
    open_flat_raster_file(path, doc_id)
}

/// Exports `doc` as native lossless `.pcz`, OpenRaster `.ora`, `.psd`, `.svg`, `.pdf`, or flat raster images.
pub fn save_document_to_path(doc: &PainterDocument, path: &Path, quality: u8) -> Result<ExportDocumentReport> {
    let ext =
        path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_else(|| "png".to_string());

    if ext == "pcz" {
        return crate::pcz::write_pcz_file(doc, path);
    }
    if ext == "ora" {
        return write_ora_file(doc, path);
    }
    if ext == "psd" {
        return crate::psd::write_psd_file(doc, path);
    }
    if ext == "svg" {
        return crate::svg::write_svg_file(doc, path);
    }
    if ext == "pdf" {
        return crate::pdf::write_pdf_file(doc, path);
    }
    let fmt = normalize_flat_export_format(&ext)?;
    let flat = flatten_document(doc);
    let bytes = if fmt == "png" {
        match doc.color_mode {
            crate::doc::ColorMode::Grayscale8 => encode_png_grayscale8(doc.size.width, doc.size.height, &flat)?,
            crate::doc::ColorMode::Rgb16 => encode_png_rgba16(doc.size.width, doc.size.height, &flat)?,
            _ => {
                let img = RgbaImage::from_raw(doc.size.width, doc.size.height, flat)
                    .ok_or_else(|| EngineError::Failed("flattened document buffer size mismatch".to_string()))?;
                encode_rgba_image(&img, fmt, quality)?
            }
        }
    } else {
        let img = RgbaImage::from_raw(doc.size.width, doc.size.height, flat)
            .ok_or_else(|| EngineError::Failed("flattened document buffer size mismatch".to_string()))?;
        encode_rgba_image(&img, fmt, quality)?
    };
    write_bytes_atomic(path, &bytes)?;
    Ok(ExportDocumentReport {
        path: path.to_string_lossy().into_owned(),
        format: fmt.to_string(),
        width: doc.size.width,
        height: doc.size.height,
        bytes_written: bytes.len(),
        warnings: Vec::new(),
    })
}

fn open_flat_raster_file(path: &Path, doc_id: u64) -> Result<ImportDocumentReport> {
    let budget = DecodeBudget::default();
    let decoded = decode_rgba8_for_import(path, &budget)?;
    let size = PixelSize { width: decoded.width.max(1), height: decoded.height.max(1) };
    let surface = TiledSurface::from_rgba8(size.width, size.height, &decoded.rgba8);
    let layer = LayerNode::new(1, "Layer 0", LayerKind::Raster(surface));
    let doc = PainterDocument::from_layers(
        doc_id,
        decoded.name,
        Some(path.to_string_lossy().into_owned()),
        size,
        vec![layer],
    );
    Ok(ImportDocumentReport { document: doc, format: decoded.mime_type, layer_count: 1, warnings: Vec::new() })
}

fn is_psd_file(path: &Path) -> bool {
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("psd")) {
        return true;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    file.read(&mut magic).is_ok_and(|n| n == 4 && &magic == b"8BPS")
}

fn is_svg_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

fn is_ora_file(path: &Path) -> Result<bool> {
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("ora")) {
        return Ok(true);
    }
    let mut file =
        File::open(path).map_err(|e| EngineError::Failed(format!("failed opening `{}`: {e}", path.display())))?;
    let mut magic = [0u8; 4];
    let n = file.read(&mut magic).unwrap_or(0);
    if n < 4 || magic != [b'P', b'K', 0x03, 0x04] {
        return Ok(false);
    }
    let file =
        File::open(path).map_err(|e| EngineError::Failed(format!("failed opening `{}`: {e}", path.display())))?;
    let Ok(mut zip) = ZipArchive::new(BufReader::new(file)) else {
        return Ok(false);
    };
    Ok(zip.by_name("stack.xml").is_ok())
}

struct OraReader<'a> {
    archive: ZipArchive<BufReader<File>>,
    next_id: u64,
    pixel_budget: usize,
    node_count: usize,
    warnings: &'a mut Vec<String>,
}

impl OraReader<'_> {
    fn read_entry_capped(&mut self, name: &str, max_bytes: usize) -> Result<Option<Vec<u8>>> {
        let idx = match self.archive.index_for_name(name) {
            Some(i) => i,
            None => return Ok(None),
        };
        let mut entry =
            self.archive.by_index(idx).map_err(|e| EngineError::Failed(format!("zip entry `{name}`: {e}")))?;
        let mut buf = Vec::with_capacity(entry.size().min(max_bytes as u64) as usize);
        let mut limited = (&mut entry).take((max_bytes + 1) as u64);
        limited.read_to_end(&mut buf).map_err(|e| EngineError::Failed(format!("zip read `{name}`: {e}")))?;
        if buf.len() > max_bytes {
            return Err(EngineError::Failed(format!("zip entry `{name}` exceeds {max_bytes} byte safety limit")));
        }
        Ok(Some(buf))
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn push_warning(&mut self, msg: String) {
        if !self.warnings.contains(&msg) {
            self.warnings.push(msg);
        }
    }

    fn decode_layer_png(&mut self, src: &str, x: i32, y: i32, layer_name: &str) -> Result<TiledSurface> {
        let Some(bytes) = self.read_entry_capped(src, MAX_LAYER_PNG_BYTES)? else {
            self.push_warning(format!("Layer `{layer_name}` references missing archive entry `{src}`"));
            return Ok(TiledSurface::empty());
        };
        let dyn_img: DynamicImage = image::load_from_memory(&bytes)
            .map_err(|e| EngineError::Failed(format!("failed decoding ORA layer `{src}`: {e}")))?;
        let rgba = dyn_img.into_rgba8();
        let (lw, lh) = rgba.dimensions();
        let cost = (lw as usize).saturating_mul(lh as usize).saturating_mul(4);
        if cost > self.pixel_budget {
            return Err(EngineError::Failed("OpenRaster total decoded pixel memory exceeds 512 MiB limit".to_string()));
        }
        self.pixel_budget = self.pixel_budget.saturating_sub(cost);
        Ok(TiledSurface::from_rgba8_offset(x, y, lw, lh, rgba.as_raw()))
    }

    fn decode_mask_png(&mut self, child: roxmltree::Node<'_, '_>, layer_name: &str) -> Result<Option<LayerMask>> {
        let Some(src) = child.attribute("photon-mask-src") else {
            return Ok(None);
        };
        let Some(bytes) = self.read_entry_capped(src, MAX_LAYER_PNG_BYTES)? else {
            self.push_warning(format!("Layer `{layer_name}` references missing mask entry `{src}`"));
            return Ok(None);
        };
        let dyn_img: DynamicImage = image::load_from_memory(&bytes)
            .map_err(|e| EngineError::Failed(format!("failed decoding ORA mask `{src}`: {e}")))?;
        let gray = dyn_img.into_luma8();
        let (mw, mh) = gray.dimensions();
        let default_val = child.attribute("photon-mask-default").and_then(|s| s.parse::<u8>().ok()).unwrap_or(255);
        let mut mask = LayerMask::from_gray_offset(0, 0, mw, mh, gray.as_raw(), default_val);
        mask.enabled = !matches!(child.attribute("photon-mask-enabled"), Some("false" | "0"));
        mask.inverted = matches!(child.attribute("photon-mask-inverted"), Some("true" | "1"));
        mask.density =
            child.attribute("photon-mask-density").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0).clamp(0.0, 1.0);
        mask.linked = !matches!(child.attribute("photon-mask-linked"), Some("false" | "0"));
        Ok(Some(mask))
    }

    fn parse_stack_children(
        &mut self,
        stack_node: roxmltree::Node<'_, '_>,
        explicit_isolation: bool,
    ) -> Result<Vec<LayerNode>> {
        // stack.xml stores topmost child first -> collect and reverse into bottom-to-top stacking order.
        let children: Vec<roxmltree::Node<'_, '_>> = stack_node.children().filter(|n| n.is_element()).collect();
        let mut out = Vec::with_capacity(children.len());
        for child in children.into_iter().rev() {
            self.node_count += 1;
            if self.node_count > MAX_ORA_LAYERS {
                return Err(EngineError::Failed(format!("OpenRaster exceeds {MAX_ORA_LAYERS} layers")));
            }
            let id = self.alloc_id();
            let raw_name = child
                .attribute("name")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("Layer {id}"), str::to_string);
            let visible = !matches!(child.attribute("visibility"), Some("hidden" | "collapse"));
            let opacity = child.attribute("opacity").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0).clamp(0.0, 1.0);
            let locked = matches!(child.attribute("edit-locked"), Some("true" | "1"));
            let clip_to_below = matches!(child.attribute("photon-clip"), Some("true" | "1"));
            let composite_attr = child.attribute("composite-op").unwrap_or("svg:src-over");
            let blend = parse_ora_composite_op(composite_attr, &raw_name, &mut |w| self.push_warning(w));
            let mask = self.decode_mask_png(child, &raw_name)?;

            match child.tag_name().name() {
                "layer" => {
                    let x = child.attribute("x").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                    let y = child.attribute("y").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                    let surface = match child.attribute("src") {
                        Some(src) => self.decode_layer_png(src, x, y, &raw_name)?,
                        None => {
                            self.push_warning(format!("Layer `{raw_name}` has no `src` image attribute"));
                            TiledSurface::empty()
                        }
                    };
                    let mut ln = LayerNode::new(id, raw_name, LayerKind::Raster(surface));
                    ln.visible = visible;
                    ln.locked = locked;
                    ln.opacity = opacity;
                    ln.blend = blend;
                    ln.mask = mask;
                    ln.clip_to_below = clip_to_below;
                    out.push(ln);
                }
                "stack" => {
                    let iso = child.attribute("isolation");
                    let pass_through = if explicit_isolation {
                        iso == Some("auto")
                    } else {
                        iso != Some("isolate") && blend == BlendMode::Normal
                    };
                    let nested = self.parse_stack_children(child, explicit_isolation)?;
                    let mut ln = LayerNode::new(
                        id,
                        raw_name,
                        LayerKind::Group { children: nested, pass_through, vector_layer: false },
                    );
                    ln.visible = visible;
                    ln.locked = locked;
                    ln.opacity = opacity;
                    ln.blend = if pass_through { BlendMode::PassThrough } else { blend };
                    ln.mask = mask;
                    ln.clip_to_below = clip_to_below;
                    out.push(ln);
                }
                other => {
                    self.push_warning(format!("Skipped unsupported OpenRaster element `<{other}>`"));
                }
            }
        }
        Ok(out)
    }
}

fn open_ora_file(path: &Path, doc_id: u64) -> Result<ImportDocumentReport> {
    let file =
        File::open(path).map_err(|e| EngineError::Failed(format!("failed opening `{}`: {e}", path.display())))?;
    let archive = ZipArchive::new(BufReader::new(file))
        .map_err(|e| EngineError::Failed(format!("invalid OpenRaster ZIP `{}`: {e}", path.display())))?;
    let mut warnings = Vec::new();
    let mut reader =
        OraReader { archive, next_id: 1, pixel_budget: MAX_TOTAL_PIXEL_BYTES, node_count: 0, warnings: &mut warnings };

    if let Some(mime) = reader.read_entry_capped("mimetype", 256)?
        && mime.trim_ascii() != ORA_MIMETYPE
    {
        reader.push_warning("Unexpected `mimetype` entry inside OpenRaster archive".to_string());
    }

    let xml_bytes = reader
        .read_entry_capped("stack.xml", MAX_STACK_XML_BYTES)?
        .ok_or_else(|| EngineError::Failed("OpenRaster archive is missing `stack.xml`".to_string()))?;
    let xml_text = std::str::from_utf8(&xml_bytes)
        .map_err(|_| EngineError::Failed("`stack.xml` is not valid UTF-8".to_string()))?;
    let parsed =
        roxmltree::Document::parse(xml_text).map_err(|e| EngineError::Failed(format!("malformed `stack.xml`: {e}")))?;

    let root = parsed.root_element();
    if root.tag_name().name() != "image" {
        return Err(EngineError::Failed("`stack.xml` root element must be `<image>`".to_string()));
    }
    let width = root
        .attribute("w")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&v| v > 0 && v <= MAX_CANVAS_SIDE)
        .ok_or_else(|| EngineError::Failed("missing or invalid `<image w=\"...\">`".to_string()))?;
    let height = root
        .attribute("h")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&v| v > 0 && v <= MAX_CANVAS_SIDE)
        .ok_or_else(|| EngineError::Failed("missing or invalid `<image h=\"...\">`".to_string()))?;
    let explicit_iso = uses_explicit_group_isolation(root.attribute("version"));

    let top_stack = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "stack")
        .ok_or_else(|| EngineError::Failed("`stack.xml` has no `<stack>` element".to_string()))?;

    let layers = reader.parse_stack_children(top_stack, explicit_iso)?;
    if layers.is_empty() {
        return Err(EngineError::Failed("OpenRaster document contains 0 layers".to_string()));
    }
    let layer_count = layers.len();
    let title =
        path.file_name().map_or_else(|| "OpenRaster Document".to_string(), |n| n.to_string_lossy().into_owned());
    let mut doc = PainterDocument::from_layers(
        doc_id,
        title,
        Some(path.to_string_lossy().into_owned()),
        PixelSize { width, height },
        layers,
    );
    ora_channels::read(&mut reader, &mut doc)?;
    Ok(ImportDocumentReport { document: doc, format: "image/openraster".to_string(), layer_count, warnings })
}

fn layer_is_lossy_in_ora(layer: &LayerNode) -> bool {
    if layer.mask.is_some() || layer.effects.has_any_enabled() || layer.clip_to_below {
        return true;
    }
    match &layer.kind {
        LayerKind::Raster(_) => false,
        LayerKind::Group { children, .. } => children.iter().any(layer_is_lossy_in_ora),
        LayerKind::Vector(_)
        | LayerKind::Blend(_)
        | LayerKind::Text(_)
        | LayerKind::Adjustment(_)
        | LayerKind::GradientFill(_)
        | LayerKind::SolidFill { .. }
        | LayerKind::Clone { .. }
        | LayerKind::File(_) => true,
    }
}

/// Returns `true` if exporting `doc` to OpenRaster (`.ora`) flattens non-raster layers, masks,
/// clipping masks, or layer effects (matching PhotoCraft `#24675`).
pub fn ora_export_is_lossy(doc: &PainterDocument) -> bool {
    doc.layers.iter().any(layer_is_lossy_in_ora)
}

fn write_ora_file(doc: &PainterDocument, path: &Path) -> Result<ExportDocumentReport> {
    let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
    let mut warnings = Vec::new();
    if ora_export_is_lossy(doc) {
        warnings.push(
            "OpenRaster (.ora) flattened non-raster layers, masks, or effects; document remains marked unsaved."
                .to_string(),
        );
    }
    let layer_count;
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        // OpenRaster spec: `mimetype` must be the very first stored uncompressed entry.
        zip.start_file("mimetype", stored)
            .map_err(|e| EngineError::Failed(format!("failed writing ORA mimetype: {e}")))?;
        zip.write_all(ORA_MIMETYPE)
            .map_err(|e| EngineError::Failed(format!("failed writing ORA mimetype bytes: {e}")))?;

        let mut stack_xml = String::new();
        stack_xml.push_str("<?xml version='1.0' encoding='UTF-8'?>\n");
        stack_xml.push_str(&format!("<image version=\"0.0.6\" w=\"{}\" h=\"{}\">\n", doc.size.width, doc.size.height));
        stack_xml.push_str("  <stack>\n");

        let mut layer_seq = 0usize;
        // Write XML top-to-bottom (reversed from `doc.layers` bottom-to-top).
        write_stack_nodes(&doc.layers, doc.size, &mut zip, deflated, &mut stack_xml, 4, &mut layer_seq)?;
        layer_count = layer_seq;

        stack_xml.push_str("  </stack>\n");
        stack_xml.push_str("</image>\n");

        zip.start_file("stack.xml", deflated)
            .map_err(|e| EngineError::Failed(format!("failed writing `stack.xml`: {e}")))?;
        zip.write_all(stack_xml.as_bytes())
            .map_err(|e| EngineError::Failed(format!("failed writing `stack.xml`: {e}")))?;

        ora_channels::write(doc, &mut zip, deflated)?;

        let merged = flatten_document(doc);
        let merged_img = RgbaImage::from_raw(doc.size.width, doc.size.height, merged)
            .ok_or_else(|| EngineError::Failed("ORA mergedimage buffer size mismatch".to_string()))?;
        let merged_png = encode_rgba_image(&merged_img, "png", 100)?;
        zip.start_file("mergedimage.png", deflated)
            .map_err(|e| EngineError::Failed(format!("failed writing `mergedimage.png`: {e}")))?;
        zip.write_all(&merged_png)
            .map_err(|e| EngineError::Failed(format!("failed writing `mergedimage.png`: {e}")))?;

        let thumb_png = make_ora_thumbnail(&merged_img)?;
        zip.start_file("Thumbnails/thumbnail.png", deflated)
            .map_err(|e| EngineError::Failed(format!("failed writing ORA thumbnail: {e}")))?;
        zip.write_all(&thumb_png).map_err(|e| EngineError::Failed(format!("failed writing ORA thumbnail: {e}")))?;

        zip.finish().map_err(|e| EngineError::Failed(format!("failed finalizing ORA archive: {e}")))?;
    }
    let bytes = cursor.into_inner();
    write_bytes_atomic(path, &bytes)?;
    if layer_count == 0 {
        warnings.push("Saved empty OpenRaster archive".to_string());
    }
    Ok(ExportDocumentReport {
        path: path.to_string_lossy().into_owned(),
        format: "ora".to_string(),
        width: doc.size.width,
        height: doc.size.height,
        bytes_written: bytes.len(),
        warnings,
    })
}

fn write_stack_nodes(
    layers: &[LayerNode],
    canvas: PixelSize,
    zip: &mut ZipWriter<&mut std::io::Cursor<Vec<u8>>>,
    opts: SimpleFileOptions,
    xml: &mut String,
    indent: usize,
    layer_seq: &mut usize,
) -> Result<()> {
    let pad = " ".repeat(indent);
    for layer in layers.iter().rev() {
        let vis = if layer.visible { "visible" } else { "hidden" };
        let op = format_ora_composite_op(layer.blend);
        let locked_attr = if layer.locked { " edit-locked=\"true\"" } else { "" };
        let clip_attr = if layer.clip_to_below { " photon-clip=\"true\"" } else { "" };
        let mask_attr = if let Some(ref mask) = layer.mask {
            *layer_seq += 1;
            let mask_entry = format!("data/mask_{}.png", *layer_seq);
            let gray = mask.to_raw_gray(canvas.width, canvas.height);
            let mut rgba = Vec::with_capacity(gray.len() * 4);
            for g in gray {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
            let img = RgbaImage::from_raw(canvas.width, canvas.height, rgba)
                .ok_or_else(|| EngineError::Failed("mask export buffer size mismatch".to_string()))?;
            let png_bytes = encode_rgba_image(&img, "png", 100)?;
            zip.start_file(&mask_entry, opts)
                .map_err(|e| EngineError::Failed(format!("failed writing `{mask_entry}`: {e}")))?;
            zip.write_all(&png_bytes)
                .map_err(|e| EngineError::Failed(format!("failed writing `{mask_entry}`: {e}")))?;
            format!(
                " photon-mask-src=\"{mask_entry}\" photon-mask-enabled=\"{}\" photon-mask-inverted=\"{}\" photon-mask-density=\"{:.4}\" photon-mask-default=\"{}\" photon-mask-linked=\"{}\"",
                mask.enabled, mask.inverted, mask.density, mask.default_value, mask.linked
            )
        } else {
            String::new()
        };
        let name_esc = xml_escape(&layer.name);
        match &layer.kind {
            LayerKind::Group { children, pass_through, .. } => {
                let iso = if *pass_through || layer.blend == BlendMode::PassThrough { "auto" } else { "isolate" };
                xml.push_str(&format!(
                    "{pad}<stack name=\"{name_esc}\" composite-op=\"{op}\" opacity=\"{:.4}\" visibility=\"{vis}\" isolation=\"{iso}\"{locked_attr}{clip_attr}{mask_attr}>\n",
                    layer.opacity.clamp(0.0, 1.0)
                ));
                write_stack_nodes(children, canvas, zip, opts, xml, indent + 2, layer_seq)?;
                xml.push_str(&format!("{pad}</stack>\n"));
            }
            LayerKind::Adjustment(_) => {}
            other => {
                *layer_seq += 1;
                let entry_name = format!("data/layer_{}.png", *layer_seq);
                let rgba = match other {
                    LayerKind::Raster(surface) => surface.to_rgba8(canvas.width, canvas.height),
                    LayerKind::File(f) => f.surface.to_rgba8(canvas.width, canvas.height),
                    LayerKind::Clone { .. } => vec![0u8; (canvas.width as usize) * (canvas.height as usize) * 4],
                    LayerKind::Vector(vec_data) => vec_data.cache.to_rgba8(canvas.width, canvas.height),
                    LayerKind::Blend(blend_data) => blend_data.cache.to_rgba8(canvas.width, canvas.height),
                    LayerKind::Text(text_data) => text_data.cache.to_rgba8(canvas.width, canvas.height),
                    LayerKind::GradientFill(grad) => grad.cache.to_rgba8(canvas.width, canvas.height),
                    LayerKind::SolidFill { color } => TiledSurface::solid_rect(
                        crate::geom::PixelRect { x0: 0, y0: 0, x1: canvas.width as i32, y1: canvas.height as i32 },
                        *color,
                    )
                    .to_rgba8(canvas.width, canvas.height),
                    LayerKind::Group { .. } | LayerKind::Adjustment(_) => unreachable_guard(),
                };
                let img = RgbaImage::from_raw(canvas.width, canvas.height, rgba)
                    .ok_or_else(|| EngineError::Failed("layer export buffer size mismatch".to_string()))?;
                let png_bytes = encode_rgba_image(&img, "png", 100)?;
                zip.start_file(&entry_name, opts)
                    .map_err(|e| EngineError::Failed(format!("failed writing `{entry_name}`: {e}")))?;
                zip.write_all(&png_bytes)
                    .map_err(|e| EngineError::Failed(format!("failed writing `{entry_name}`: {e}")))?;

                xml.push_str(&format!(
                    "{pad}<layer name=\"{name_esc}\" src=\"{entry_name}\" x=\"0\" y=\"0\" composite-op=\"{op}\" opacity=\"{:.4}\" visibility=\"{vis}\"{locked_attr}{clip_attr}{mask_attr}/>\n",
                    layer.opacity.clamp(0.0, 1.0)
                ));
            }
        }
    }
    Ok(())
}

fn unreachable_guard() -> Vec<u8> {
    Vec::new()
}

fn make_ora_thumbnail(img: &RgbaImage) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    if w <= 256 && h <= 256 {
        return encode_rgba_image(img, "png", 100);
    }
    let scale = (256.0 / w as f32).min(256.0 / h as f32);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    let thumb = image::imageops::resize(img, tw, th, FilterType::Triangle);
    encode_rgba_image(&thumb, "png", 100)
}

fn normalize_flat_export_format(ext: &str) -> Result<&'static str> {
    match ext {
        "png" => Ok("png"),
        "jpg" | "jpeg" => Ok("jpeg"),
        "webp" => Ok("webp"),
        "bmp" => Ok("bmp"),
        "tif" | "tiff" => Ok("tiff"),
        other => Err(EngineError::Failed(format!(
            "unsupported export extension `.{other}` (use .ora, .psd, .svg, .pdf, .png, .jpg, .webp, .bmp, or .tiff)"
        ))),
    }
}

pub(crate) fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| EngineError::Failed(format!("failed creating `{}`: {e}", parent.display())))?;
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp_name = format!(".{file_name}.{}.{nanos}.tmp", std::process::id());
    let tmp_path = path.with_file_name(tmp_name);
    if let Err(e) = fs::write(&tmp_path, bytes) {
        let _ = fs::remove_file(&tmp_path);
        return Err(EngineError::Failed(format!("failed writing `{}`: {e}", path.display())));
    }
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(EngineError::Failed(format!("failed committing `{}`: {e}", path.display())));
    }
    Ok(())
}

pub(crate) fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn uses_explicit_group_isolation(version: Option<&str>) -> bool {
    let Some(core) = version.and_then(|v| v.trim().split(['-', '+']).next()) else {
        return false;
    };
    let mut parts = core.split('.');
    let mut num = || parts.next().and_then(|s| s.parse::<u32>().ok());
    match (num(), num(), num(), parts.next()) {
        (Some(maj), Some(min), Some(patch), None) => [maj, min, patch] >= [0, 0, 6],
        _ => false,
    }
}

fn parse_ora_composite_op(op: &str, layer_name: &str, warn: &mut impl FnMut(String)) -> BlendMode {
    match op {
        "svg:src-over" => BlendMode::Normal,
        "svg:multiply" => BlendMode::Multiply,
        "svg:screen" => BlendMode::Screen,
        "svg:overlay" => BlendMode::Overlay,
        "svg:darken" => BlendMode::Darken,
        "svg:lighten" => BlendMode::Lighten,
        "svg:color-dodge" => BlendMode::ColorDodge,
        "svg:color-burn" => BlendMode::ColorBurn,
        "svg:hard-light" => BlendMode::HardLight,
        "svg:soft-light" => BlendMode::SoftLight,
        "svg:difference" => BlendMode::Difference,
        "svg:color" => BlendMode::Color,
        "svg:luminosity" => BlendMode::Luminosity,
        "svg:hue" => BlendMode::Hue,
        "svg:saturation" => BlendMode::Saturation,
        "svg:plus" => BlendMode::LinearDodge,
        "svg:exclusion" => BlendMode::Exclusion,
        _ => {
            if let Some(id) = op.strip_prefix("krita:")
                && let Some(mode) = BlendMode::parse(id)
            {
                return mode;
            }
            warn(format!("Unsupported composite-op `{op}` on layer `{layer_name}`, opened as Normal"));
            BlendMode::Normal
        }
    }
}

fn format_ora_composite_op(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal | BlendMode::PassThrough => "svg:src-over",
        BlendMode::Multiply => "svg:multiply",
        BlendMode::Screen => "svg:screen",
        BlendMode::Overlay => "svg:overlay",
        BlendMode::Darken => "svg:darken",
        BlendMode::Lighten => "svg:lighten",
        BlendMode::ColorDodge => "svg:color-dodge",
        BlendMode::ColorBurn => "svg:color-burn",
        BlendMode::HardLight => "svg:hard-light",
        BlendMode::SoftLight => "svg:soft-light",
        BlendMode::Difference => "svg:difference",
        BlendMode::Color => "svg:color",
        BlendMode::Luminosity => "svg:luminosity",
        BlendMode::Hue => "svg:hue",
        BlendMode::Saturation => "svg:saturation",
        BlendMode::LinearDodge => "svg:plus",
        BlendMode::Exclusion => "svg:exclusion",
        BlendMode::LinearBurn => "krita:linear_burn",
        BlendMode::DarkerColor => "krita:darker color",
        BlendMode::LighterColor => "krita:lighter color",
        BlendMode::VividLight => "krita:vivid_light",
        BlendMode::LinearLight => "krita:linear light",
        BlendMode::PinLight => "krita:pin_light",
        BlendMode::HardMix => "krita:hard_mix_photoshop",
        BlendMode::Subtract => "krita:subtract",
        BlendMode::Divide => "krita:divide",
        BlendMode::Dissolve => "krita:dissolve",
    }
}

#[cfg(test)]
mod tests {
    use super::{open_document_from_path, save_document_to_path};
    use crate::color::BlendMode;
    use crate::compose::flatten_document;
    use crate::doc::{LayerKind, LayerNode, PainterDocument};
    use crate::geom::{PixelRect, PixelSize};
    use crate::surface::TiledSurface;
    use photon_painter_engine_ui::Rgba8;

    #[test]
    fn ora_multilayer_and_png_roundtrip() -> photon_painter_engine_core::Result<()> {
        let mut doc =
            PainterDocument::new(1, "Layered", PixelSize { width: 8, height: 8 }, 72, Rgba8::rgb(255, 255, 255));
        let overlay = TiledSurface::solid_rect(PixelRect { x0: 2, y0: 2, x1: 6, y1: 6 }, Rgba8::rgb(0, 128, 255));
        let mut blue_layer = LayerNode::new(2, "Blue Paint", LayerKind::Raster(overlay));
        blue_layer.opacity = 0.5;
        blue_layer.blend = BlendMode::Multiply;
        doc.layers.push(blue_layer);

        let dir = std::env::temp_dir().join(format!("photon_painter_ora_test_{}", std::process::id()));
        let ora_path = dir.join("project.ora");
        let png_path = dir.join("flattened.png");

        let saved_ora = save_document_to_path(&doc, &ora_path, 92)?;
        assert!(saved_ora.bytes_written > 0);
        let reopened = open_document_from_path(&ora_path, 2)?;
        assert_eq!(reopened.layer_count, 2);
        assert_eq!(reopened.document.layers[0].name, "Background");
        assert_eq!(reopened.document.layers[1].name, "Blue Paint");
        assert_eq!(reopened.document.layers[1].blend, BlendMode::Multiply);
        assert!((reopened.document.layers[1].opacity - 0.5).abs() < 1e-3);

        let _saved_png = save_document_to_path(&reopened.document, &png_path, 92)?;
        let opened_png = open_document_from_path(&png_path, 3)?;
        let flat_orig = flatten_document(&doc);
        let flat_png = flatten_document(&opened_png.document);
        assert_eq!(flat_orig, flat_png);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
