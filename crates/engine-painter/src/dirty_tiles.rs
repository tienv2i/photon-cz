//! Dirty-tile (`256x256`) incremental compositing & mip-pyramid updates (`L2`, zero GUI).
//!
//! Instead of re-flattening an entire large (`4K–16K`) document on every brush dab or local
//! edit, callers compute the affected `256x256` tile grid cells via [`dirty_tiles_for_rect`]
//! and re-composite only those tiles into the existing RGBA8 backdrop via
//! [`update_composite_dirty_tiles`] or [`update_document_composite_incremental`].

use std::sync::Arc;

use photon_painter_codecs::{DecodeBudget, build_mip_pyramid};

use crate::compose::{CompositeOutput, build_document_composite, flatten_document_region};
use crate::doc::PainterDocument;
use crate::geom::{PixelRect, PixelSize};
use crate::surface::TILE_SIZE;

/// Edge length of a single dirty-compositing tile in pixels (`256x256`).
pub const DIRTY_TILE_SIZE: u32 = TILE_SIZE as u32;

/// A single `256x256` tile cell (clamped to document edges) on the compositing grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileRect {
    /// Zero-based horizontal tile index (`0..ceil(width / 256)`).
    pub tx: u32,
    /// Zero-based vertical tile index (`0..ceil(height / 256)`).
    pub ty: u32,
    /// Pixel bounds of this tile within the document (`x0..x1`, `y0..y1`).
    pub bounds: PixelRect,
}

/// Returns all `256x256` document tiles intersecting `rect`, clipped to `size`.
///
/// Returns an empty `Vec` when `rect` does not intersect `[0, 0, size.width, size.height)`
/// or when `size` has zero area.
pub fn dirty_tiles_for_rect(rect: PixelRect, size: PixelSize) -> Vec<TileRect> {
    if size.width == 0 || size.height == 0 {
        return Vec::new();
    }
    let doc_bounds = PixelRect { x0: 0, y0: 0, x1: size.width as i32, y1: size.height as i32 };
    let clipped = rect.intersect(&doc_bounds);
    if clipped.is_empty() {
        return Vec::new();
    }

    let tx0 = (clipped.x0 as u32) / DIRTY_TILE_SIZE;
    let ty0 = (clipped.y0 as u32) / DIRTY_TILE_SIZE;
    let tx1 = ((clipped.x1 - 1) as u32) / DIRTY_TILE_SIZE;
    let ty1 = ((clipped.y1 - 1) as u32) / DIRTY_TILE_SIZE;

    let count = ((tx1 - tx0 + 1) as usize).saturating_mul((ty1 - ty0 + 1) as usize);
    let mut tiles = Vec::with_capacity(count);
    for ty in ty0..=ty1 {
        let y0 = ty.saturating_mul(DIRTY_TILE_SIZE);
        let y1 = y0.saturating_add(DIRTY_TILE_SIZE).min(size.height);
        for tx in tx0..=tx1 {
            let x0 = tx.saturating_mul(DIRTY_TILE_SIZE);
            let x1 = x0.saturating_add(DIRTY_TILE_SIZE).min(size.width);
            tiles.push(TileRect {
                tx,
                ty,
                bounds: PixelRect { x0: x0 as i32, y0: y0 as i32, x1: x1 as i32, y1: y1 as i32 },
            });
        }
    }
    tiles
}

/// Re-composites ONLY the `256x256` tiles overlapping `dirty_rect` into an existing
/// full-document straight-alpha `rgba_buf` (`doc.size.width * doc.size.height * 4` bytes).
///
/// Returns the list of updated [`TileRect`]s (empty when `dirty_rect` is out of bounds or
/// `rgba_buf` is too small).
pub fn update_composite_dirty_tiles(
    doc: &PainterDocument,
    dirty_rect: PixelRect,
    rgba_buf: &mut [u8],
) -> Vec<TileRect> {
    let expected = (doc.size.width as usize).saturating_mul(doc.size.height as usize).saturating_mul(4);
    if expected == 0 || rgba_buf.len() < expected {
        return Vec::new();
    }
    let tiles = dirty_tiles_for_rect(dirty_rect, doc.size);
    for tile in &tiles {
        flatten_document_region(doc, tile.bounds, rgba_buf);
    }
    tiles
}

/// Incrementally updates `prev` by re-compositing ONLY the `256x256` tiles covered by
/// `dirty_rect`, rebuilding the `codecs` (`L1`) mip pyramid when the document exceeds
/// `DecodeBudget` single-texture limits.
///
/// Falls back cleanly to [`build_document_composite`] if `prev` does not match `doc.size`.
pub fn update_document_composite_incremental(
    doc: &PainterDocument,
    dirty_rect: PixelRect,
    prev: &CompositeOutput,
) -> CompositeOutput {
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if prev.width != w || prev.height != h || prev.rgba8.len() != expected {
        return build_document_composite(doc);
    }

    let tiles = dirty_tiles_for_rect(dirty_rect, doc.size);
    if tiles.is_empty() {
        return prev.clone();
    }

    let mut rgba = prev.rgba8.as_ref().clone();
    for tile in &tiles {
        flatten_document_region(doc, tile.bounds, &mut rgba);
    }

    let flat = Arc::new(rgba);
    let budget = DecodeBudget::default();
    let total_bytes = (w as u64).saturating_mul(h as u64).saturating_mul(4);

    if w > budget.single_tex_max_edge || h > budget.single_tex_max_edge || total_bytes > budget.single_tex_max_bytes {
        let levels = build_mip_pyramid(w, h, Arc::clone(&flat), budget.overview_max_edge);
        let ov = levels.last().map_or_else(|| (w, h, Arc::clone(&flat)), |m| (m.width, m.height, Arc::clone(&m.rgba8)));
        CompositeOutput {
            width: w,
            height: h,
            rgba8: flat,
            overview_width: ov.0,
            overview_height: ov.1,
            overview_rgba8: ov.2,
            pyramid: Some(Arc::new(levels)),
        }
    } else {
        CompositeOutput {
            width: w,
            height: h,
            rgba8: Arc::clone(&flat),
            overview_width: w,
            overview_height: h,
            overview_rgba8: flat,
            pyramid: None,
        }
    }
}
