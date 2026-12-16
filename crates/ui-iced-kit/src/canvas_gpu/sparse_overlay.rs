//! Sparse `256×256` GPU tile overlay map for masks, rubylith, selection tints, and clipping views (`L5`).

use std::collections::BTreeMap;

use iced::widget::image::Handle;

use crate::image_stage::StageLayerQuad;

/// Single resident sparse overlay tile in document pixel space.
#[derive(Clone, Debug)]
pub struct SparseGpuTile {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub handle: Handle,
}

/// Sparse `tile_size × tile_size` GPU tile overlay storing only non-empty tiles.
///
/// Shared across Quick Mask (Rubylith), Selection Brush tint, Refine Edge, Color Range,
/// and Levels Alt-Clipping overlays.
#[derive(Clone, Debug, Default)]
pub struct SparseTileOverlay {
    tile_size: u32,
    tiles: BTreeMap<(i32, i32), SparseGpuTile>,
}

impl SparseTileOverlay {
    pub fn new(tile_size: u32) -> Self {
        Self { tile_size: tile_size.max(64), tiles: BTreeMap::new() }
    }

    pub const fn tile_size(&self) -> u32 {
        self.tile_size
    }

    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn clear(&mut self) {
        self.tiles.clear();
    }

    /// Inserts or replaces a sparse tile at tile coordinates `(tx, ty)`.
    pub fn patch_tile(&mut self, tx: i32, ty: i32, width: u32, height: u32, rgba: Vec<u8>) {
        if width == 0 || height == 0 || rgba.len() < width as usize * height as usize * 4 {
            self.tiles.remove(&(tx, ty));
            return;
        }
        let x = tx.saturating_mul(self.tile_size as i32);
        let y = ty.saturating_mul(self.tile_size as i32);
        self.tiles
            .insert((tx, ty), SparseGpuTile { x, y, width, height, handle: Handle::from_rgba(width, height, rgba) });
    }

    /// Removes a sparse tile when it becomes empty.
    pub fn remove_tile(&mut self, tx: i32, ty: i32) {
        self.tiles.remove(&(tx, ty));
    }

    /// Projects all resident sparse tiles into UV-space [`StageLayerQuad`]s for direct GPU drawing.
    pub fn to_stage_quads(&self, doc_w: u32, doc_h: u32, opacity: f32) -> Vec<StageLayerQuad> {
        let dw = doc_w.max(1) as f32;
        let dh = doc_h.max(1) as f32;
        self.tiles
            .values()
            .map(|t| StageLayerQuad {
                handle: t.handle.clone(),
                rect_uv: [
                    t.x as f32 / dw,
                    t.y as f32 / dh,
                    (t.x + t.width as i32) as f32 / dw,
                    (t.y + t.height as i32) as f32 / dh,
                ],
                opacity: opacity.clamp(0.0, 1.0),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_overlay_patches_removes_and_projects_uv_quads() {
        let mut ov = SparseTileOverlay::new(256);
        assert!(ov.is_empty());
        ov.patch_tile(1, 0, 256, 256, vec![255; 256 * 256 * 4]);
        assert_eq!(ov.len(), 1);

        let quads = ov.to_stage_quads(512, 256, 0.5);
        assert_eq!(quads.len(), 1);
        assert!((quads[0].rect_uv[0] - 0.5).abs() < 1e-5);
        assert!((quads[0].rect_uv[2] - 1.0).abs() < 1e-5);
        assert!((quads[0].opacity - 0.5).abs() < 1e-5);

        ov.remove_tile(1, 0);
        assert!(ov.is_empty());
    }
}
