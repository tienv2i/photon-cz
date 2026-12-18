//! Native lossless Photon Painter project format (`.pcz`, ZIP archive, `L2`, zero GUI).
//!
//! Layout inside `.pcz`:
//! - `mimetype` (uncompressed): `application/x-photon-painter`
//! - `manifest.json` (deflated): full `PainterDocument` metadata, vector/text/blend/adjustment trees,
//!   masks, guides, symmetry, alpha channels, and bounding-box index for raster layer PNGs.
//! - `surfaces/layer_<id>.png` (stored PNG): cropped lossless RGBA8 surface per non-empty raster layer.
//! - `mergedimage.png` (stored PNG): flattened composite preview for quick external thumbnails.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Write};
use std::path::Path;

use image::RgbaImage;
use photon_painter_codecs::{decode_png_rgba8, encode_rgba_image};
use photon_painter_engine_core::{EngineError, Result};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::compose::flatten_document;
use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::geom::PixelRect;
use crate::io::{ExportDocumentReport, ImportDocumentReport, write_bytes_atomic};
use crate::surface::TiledSurface;

const PCZ_MIMETYPE: &[u8] = b"application/x-photon-painter";
const PCZ_FORMAT_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;
const MAX_SURFACE_PNG_BYTES: usize = 256 * 1024 * 1024;
const MAX_CANVAS_SIDE: u32 = 32_768;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PczRasterRef {
    entry: String,
    x0: i32,
    y0: i32,
    width: u32,
    height: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PczManifest {
    version: u32,
    document: PainterDocument,
    #[serde(default)]
    raster_surfaces: BTreeMap<u64, PczRasterRef>,
}

/// Returns `true` when `path` has `.pcz` extension or ZIP `mimetype == application/x-photon-painter`.
pub fn is_pcz_file(path: &Path) -> Result<bool> {
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pcz")) {
        return Ok(true);
    }
    let Ok(file) = File::open(path) else {
        return Ok(false);
    };
    let Ok(mut zip) = ZipArchive::new(BufReader::new(file)) else {
        return Ok(false);
    };
    let Ok(mt) = zip.by_name("mimetype") else {
        return Ok(false);
    };
    let mut buf = Vec::with_capacity(PCZ_MIMETYPE.len() + 8);
    let _ = mt.take((PCZ_MIMETYPE.len() + 8) as u64).read_to_end(&mut buf);
    Ok(buf.trim_ascii() == PCZ_MIMETYPE)
}

/// Writes `doc` losslessly to a `.pcz` ZIP project archive.
pub fn write_pcz_file(doc: &PainterDocument, path: &Path) -> Result<ExportDocumentReport> {
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let mut manifest_doc = doc.clone();
    manifest_doc.dirty = false;
    manifest_doc.selection = None;

    let mut raster_surfaces = BTreeMap::new();
    let mut surface_pngs: Vec<(String, Vec<u8>)> = Vec::new();
    strip_and_collect_surfaces(&mut manifest_doc.layers, &mut raster_surfaces, &mut surface_pngs)?;

    let manifest = PczManifest { version: PCZ_FORMAT_VERSION, document: manifest_doc, raster_surfaces };
    let manifest_bytes = serde_json::to_vec(&manifest)
        .map_err(|e| EngineError::Failed(format!("failed serializing `.pcz` manifest: {e}")))?;

    let flat = flatten_document(doc);
    let merged_img = RgbaImage::from_raw(w, h, flat)
        .ok_or_else(|| EngineError::Failed("flattened document buffer size mismatch".to_string()))?;
    let merged_png = encode_rgba_image(&merged_img, "png", 95)?;

    let mut cursor = Cursor::new(Vec::with_capacity(manifest_bytes.len() + merged_png.len() + 4096));
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        write_zip_entry(&mut zip, "mimetype", stored, PCZ_MIMETYPE)?;
        write_zip_entry(&mut zip, "manifest.json", deflated, &manifest_bytes)?;
        for (entry, png_bytes) in &surface_pngs {
            write_zip_entry(&mut zip, entry, stored, png_bytes)?;
        }
        write_zip_entry(&mut zip, "mergedimage.png", stored, &merged_png)?;
        zip.finish().map_err(|e| EngineError::Failed(format!("failed finalizing `.pcz` archive: {e}")))?;
    }

    let bytes = cursor.into_inner();
    write_bytes_atomic(path, &bytes)?;
    Ok(ExportDocumentReport {
        path: path.to_string_lossy().into_owned(),
        format: "pcz".to_string(),
        width: w,
        height: h,
        bytes_written: bytes.len(),
        warnings: Vec::new(),
    })
}

/// Opens a lossless `.pcz` project archive and rebuilds all derived vector/text/blend/gradient caches.
pub fn open_pcz_file(path: &Path, doc_id: u64) -> Result<ImportDocumentReport> {
    open_pcz_file_with_title_mode(path, doc_id, false)
}

pub fn open_pcz_file_with_title_mode(
    path: &Path,
    doc_id: u64,
    preserve_manifest_title: bool,
) -> Result<ImportDocumentReport> {
    let file =
        File::open(path).map_err(|e| EngineError::Failed(format!("failed opening `{}`: {e}", path.display())))?;
    let mut zip = ZipArchive::new(BufReader::new(file))
        .map_err(|e| EngineError::Failed(format!("invalid `.pcz` archive `{}`: {e}", path.display())))?;

    let manifest_bytes = read_zip_entry_capped(&mut zip, "manifest.json", MAX_MANIFEST_BYTES)?;
    let manifest: PczManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| EngineError::Failed(format!("corrupt `.pcz` manifest: {e}")))?;
    if manifest.version != PCZ_FORMAT_VERSION {
        return Err(EngineError::Failed(format!(
            "unsupported `.pcz` version {} (expected {PCZ_FORMAT_VERSION})",
            manifest.version
        )));
    }
    let mut doc = manifest.document;
    if doc.size.width == 0
        || doc.size.height == 0
        || doc.size.width > MAX_CANVAS_SIDE
        || doc.size.height > MAX_CANVAS_SIDE
    {
        return Err(EngineError::Failed(format!("invalid `.pcz` canvas size {}x{}", doc.size.width, doc.size.height)));
    }

    let bounds = PixelRect::from_size(doc.size);
    restore_surfaces_and_caches(&mut doc.layers, &manifest.raster_surfaces, &mut zip, bounds, doc.dpi)?;

    let layer_count = count_layers(&doc.layers);
    doc.id = doc_id;
    doc.file_path = Some(path.to_string_lossy().into_owned());
    if (!preserve_manifest_title || doc.title.trim().is_empty())
        && let Some(name) = path.file_name().and_then(|n| n.to_str())
    {
        doc.title = name.to_string();
    }
    doc.dirty = false;
    doc.move_layer_selection.clear();
    if doc.active_layer_id.is_none_or(|aid| doc.layer(aid).is_none()) {
        doc.active_layer_id = doc.layers.last().map(|l| l.id);
    }

    Ok(ImportDocumentReport {
        document: doc,
        format: "application/x-photon-painter".to_string(),
        layer_count,
        warnings: Vec::new(),
    })
}

fn write_zip_entry<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    name: &str,
    options: SimpleFileOptions,
    data: &[u8],
) -> Result<()> {
    zip.start_file(name, options)
        .map_err(|e| EngineError::Failed(format!("failed creating `.pcz` entry `{name}`: {e}")))?;
    zip.write_all(data).map_err(|e| EngineError::Failed(format!("failed writing `.pcz` entry `{name}`: {e}")))
}

fn read_zip_entry_capped<R: Read + std::io::Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let entry = zip.by_name(name).map_err(|e| EngineError::Failed(format!("missing `.pcz` entry `{name}`: {e}")))?;
    let mut buf = Vec::new();
    entry
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| EngineError::Failed(format!("failed reading `.pcz` entry `{name}`: {e}")))?;
    if buf.len() > max_bytes {
        return Err(EngineError::Failed(format!("`.pcz` entry `{name}` exceeds size limit")));
    }
    Ok(buf)
}

fn strip_and_collect_surfaces(
    layers: &mut [LayerNode],
    refs: &mut BTreeMap<u64, PczRasterRef>,
    pngs: &mut Vec<(String, Vec<u8>)>,
) -> Result<()> {
    for layer in layers {
        match &mut layer.kind {
            LayerKind::Raster(surf) | LayerKind::File(crate::doc::FileLayerData { surface: surf, .. }) => {
                if let Some(bounds) = surf.content_bounds() {
                    let w = bounds.width().max(1);
                    let h = bounds.height().max(1);
                    let rgba = surf.copy_rect_rgba8(bounds, None);
                    let img = RgbaImage::from_raw(w, h, rgba)
                        .ok_or_else(|| EngineError::Failed("raster surface size mismatch".to_string()))?;
                    let png_bytes = encode_rgba_image(&img, "png", 95)?;
                    let entry = format!("surfaces/layer_{}.png", layer.id);
                    refs.insert(
                        layer.id,
                        PczRasterRef { entry: entry.clone(), x0: bounds.x0, y0: bounds.y0, width: w, height: h },
                    );
                    pngs.push((entry, png_bytes));
                }
                *surf = TiledSurface::empty();
            }
            LayerKind::Vector(v) => {
                v.cache = TiledSurface::empty();
            }
            LayerKind::Text(t) => {
                t.cache = TiledSurface::empty();
            }
            LayerKind::Blend(b) => {
                b.cache = TiledSurface::empty();
                strip_and_collect_surfaces(&mut b.keys, refs, pngs)?;
            }
            LayerKind::GradientFill(g) => {
                g.cache = TiledSurface::empty();
            }
            LayerKind::Group { children, .. } => {
                strip_and_collect_surfaces(children, refs, pngs)?;
            }
            LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {}
        }
    }
    Ok(())
}

fn restore_surfaces_and_caches<R: Read + std::io::Seek>(
    layers: &mut [LayerNode],
    refs: &BTreeMap<u64, PczRasterRef>,
    zip: &mut ZipArchive<R>,
    bounds: PixelRect,
    dpi: u16,
) -> Result<()> {
    for layer in layers {
        match &mut layer.kind {
            LayerKind::Raster(surf) | LayerKind::File(crate::doc::FileLayerData { surface: surf, .. }) => {
                if let Some(r) = refs.get(&layer.id) {
                    let png_bytes = read_zip_entry_capped(zip, &r.entry, MAX_SURFACE_PNG_BYTES)?;
                    let (w, h, rgba) = decode_png_rgba8(&png_bytes).ok_or_else(|| {
                        EngineError::Failed(format!("failed decoding `.pcz` PNG surface `{}`", r.entry))
                    })?;
                    if w != r.width || h != r.height {
                        return Err(EngineError::Failed(format!("`.pcz` surface `{}` dimensions mismatch", r.entry)));
                    }
                    *surf = TiledSurface::from_rgba8_offset(r.x0, r.y0, w, h, &rgba);
                }
            }
            LayerKind::Vector(v) => v.rebuild_cache(bounds),
            LayerKind::Text(t) => t.rebuild_cache(bounds, dpi, false),
            LayerKind::Blend(b) => {
                restore_surfaces_and_caches(&mut b.keys, refs, zip, bounds, dpi)?;
                b.rebuild_cache(bounds);
            }
            LayerKind::GradientFill(g) => {
                g.rebuild_cache(crate::geom::PixelSize { width: bounds.width(), height: bounds.height() });
            }
            LayerKind::Group { children, .. } => restore_surfaces_and_caches(children, refs, zip, bounds, dpi)?,
            LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {}
        }
    }
    Ok(())
}

fn count_layers(layers: &[LayerNode]) -> usize {
    layers
        .iter()
        .map(|l| match &l.kind {
            LayerKind::Group { children, .. } => 1 + count_layers(children),
            _ => 1,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_painter_engine_core::{CommandInvocation, Install, Session};
    use serde_json::json;

    #[test]
    fn pcz_roundtrip_preserves_raster_vector_layer_text_brush_guides_and_symmetry() -> Result<()> {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = Session::from_install(install);

        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 96 })))?;
        session.execute(CommandInvocation::new(
            "painter.colors.set",
            json!({ "target": "fg", "color": [20, 180, 90, 255] }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.stroke.apply",
            json!({ "points": [[16.0, 16.0], [48.0, 16.0]], "size": 12.0 }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({ "kind": "rectangle", "x0": 20.0, "y0": 30.0, "x1": 70.0, "y1": 70.0, "fill_color": [220, 50, 50, 255] }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.text.create",
            json!({ "body": "PCZ", "x": 40.0, "y": 24.0, "size_pt": 20.0 }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.vectorBrush.commit",
            json!({ "points": [[10.0, 80.0, 1.0], [60.0, 82.0, 1.0], [110.0, 76.0, 1.0]] }),
        ))?;
        session.execute(CommandInvocation::new("painter.symmetry.set", json!({ "mode": "vertical" })))?;
        if let Some(doc) = session.slot_mut::<crate::PainterDocumentSlot>()?.active_doc_mut() {
            doc.guides.push(crate::sidebar_ops::Guide { id: 1, horizontal: true, pos_px: 48.0 });
        }

        let dir = std::env::temp_dir().join(format!("photon_painter_pcz_test_{}", std::process::id()));
        let path = dir.join("project.pcz");
        let (orig_flat, orig_layers) = {
            let slot = session.slot::<crate::PainterDocumentSlot>()?;
            let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
            write_pcz_file(doc, &path)?;
            (flatten_document(doc), doc.layers.len())
        };

        assert!(is_pcz_file(&path)?);
        let opened = open_pcz_file(&path, 99)?;
        assert_eq!(opened.document.id, 99);
        assert_eq!(opened.document.layers.len(), orig_layers);
        assert_eq!(opened.document.symmetry_mode, crate::SymmetryMode::Vertical);
        assert_eq!(opened.document.guides.len(), 1);
        let LayerKind::Group { children, vector_layer, .. } = &opened.document.layers[1].kind else {
            return Err(EngineError::Failed("expected Vector Layer container".into()));
        };
        assert!(*vector_layer);
        assert_eq!(children.len(), 3, "expected Shape + Text + VectorBrush preserved losslessly");
        assert!(matches!(children[0].kind, LayerKind::Vector(_)));
        assert!(matches!(children[1].kind, LayerKind::Text(_)));
        assert!(matches!(children[2].kind, LayerKind::Vector(ref v) if v.brush_stroke.is_some()));
        assert_eq!(flatten_document(&opened.document), orig_flat, "flattened pixels must match bit-for-bit");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
