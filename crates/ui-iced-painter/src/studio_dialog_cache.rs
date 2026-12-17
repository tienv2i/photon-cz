//! Dedicated GPU tiled preview cache for interactive 5-region Canvas Studio Dialogs (`L6`).
//!
//! Keeps `before_tiles`, `after_tiles`, and `mask_overlay` completely isolated from the main
//! document `gpu_cache` and `Mutex<Session>` so interactive brush/warp/slider hot-paths run at
//! 60 fps without full `refresh_snapshot()` rebuilds, and Cancel is zero-cost (`clear()`).

use iced::Size;
use iced::widget::image::Handle;
use photon_painter_engine::StudioViewMode;
use photon_painter_ui_iced_kit::{
    ImageStage, RectPx, SparseTileOverlay, StageLayerQuad, StageSplitView, TilePyramid, TileQuad,
};

/// Default GPU tile size (`256×256` px) matching `engine-painter::TiledSurface`.
pub const STUDIO_GPU_TILE_SIZE: u32 = 256;
/// Default LRU tile budget per pyramid (`512` tiles = up to 128 MB uncompressed RGBA8).
pub const STUDIO_GPU_MAX_TILES: usize = 512;

/// Ready-to-draw GPU stage payload generated from [`StudioDialogGpuCache`] for [`ImageStage`].
pub struct StudioStageFrame {
    pub stage: ImageStage,
    pub doc_width: u32,
    pub doc_height: u32,
}

/// Isolated GPU tiled cache (`before_tiles` + `after_tiles` + `mask_overlay`) for a Canvas Studio Dialog.
pub struct StudioDialogGpuCache {
    doc_width: u32,
    doc_height: u32,
    tile_size: u32,
    before_overview: Handle,
    after_overview: Handle,
    before_tiles: TilePyramid,
    after_tiles: TilePyramid,
    mask_overlay: SparseTileOverlay,
    pub zoom: f32,
    pub pan: [f32; 2],
    revision: u64,
}

impl StudioDialogGpuCache {
    /// Initializes both `before` and `after` GPU pyramids from the starting RGBA8 snapshot.
    pub fn from_rgba8(doc_width: u32, doc_height: u32, rgba: &[u8]) -> Self {
        let w = doc_width.max(1);
        let h = doc_height.max(1);
        let expected = w as usize * h as usize * 4;
        let overview = if rgba.len() >= expected {
            Handle::from_rgba(w, h, rgba[..expected].to_vec())
        } else {
            Handle::from_rgba(1, 1, vec![0, 0, 0, 0])
        };
        let mut before_tiles = TilePyramid::new(w, h, STUDIO_GPU_TILE_SIZE, STUDIO_GPU_MAX_TILES);
        let mut after_tiles = TilePyramid::new(w, h, STUDIO_GPU_TILE_SIZE, STUDIO_GPU_MAX_TILES);
        let full_rect = RectPx::new(0, 0, w as i32, h as i32);
        if rgba.len() >= expected {
            let _ = before_tiles.patch_dirty_rect_rgba8(rgba, full_rect);
            let _ = after_tiles.patch_dirty_rect_rgba8(rgba, full_rect);
        }
        Self {
            doc_width: w,
            doc_height: h,
            tile_size: STUDIO_GPU_TILE_SIZE,
            before_overview: overview.clone(),
            after_overview: overview,
            before_tiles,
            after_tiles,
            mask_overlay: SparseTileOverlay::new(STUDIO_GPU_TILE_SIZE),
            zoom: 1.0,
            pan: [0.0, 0.0],
            revision: 1,
        }
    }

    pub const fn doc_width(&self) -> u32 {
        self.doc_width
    }

    pub const fn doc_height(&self) -> u32 {
        self.doc_height
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn before_tile_count(&self) -> usize {
        self.before_tiles.len()
    }

    pub fn after_tile_count(&self) -> usize {
        self.after_tiles.len()
    }

    pub fn mask_tile_count(&self) -> usize {
        self.mask_overlay.len()
    }

    /// Re-uploads ONLY the `after_tiles` intersecting `dirty` from `rgba` (`O(dirty)`).
    ///
    /// Leaves `before_tiles` untouched so Before/After split comparisons stay exact.
    pub fn patch_after_dirty_rect(&mut self, rgba: &[u8], dirty: RectPx) -> usize {
        let patched = self.after_tiles.patch_dirty_rect_rgba8(rgba, dirty);
        if patched > 0 {
            self.revision = self.revision.saturating_add(1);
        }
        patched
    }

    /// Updates a single sparse `256×256` mask overlay tile (`O(1)`).
    pub fn patch_mask_tile(&mut self, tx: i32, ty: i32, width: u32, height: u32, rgba: Vec<u8>) {
        self.mask_overlay.patch_tile(tx, ty, width, height, rgba);
        self.revision = self.revision.saturating_add(1);
    }

    /// Removes an empty sparse mask overlay tile.
    pub fn remove_mask_tile(&mut self, tx: i32, ty: i32) {
        self.mask_overlay.remove_tile(tx, ty);
        self.revision = self.revision.saturating_add(1);
    }

    /// Resets `after_tiles` back to `before_tiles` and clears the mask overlay.
    pub fn reset_to_before(&mut self) {
        self.after_tiles = self.before_tiles.clone();
        self.after_overview = self.before_overview.clone();
        self.mask_overlay.clear();
        self.revision = self.revision.saturating_add(1);
    }

    /// Releases all GPU tiles & mask overlays immediately (zero-cost Cancel).
    pub fn clear(&mut self) {
        self.before_tiles.clear();
        self.after_tiles.clear();
        self.mask_overlay.clear();
        self.revision = self.revision.saturating_add(1);
    }

    /// Fits the document inside `stage_size` with a `24 px` breathing margin and resets pan.
    pub fn zoom_to_fit(&mut self, stage_size: Size) {
        let avail_w = (stage_size.width - 24.0).max(32.0);
        let avail_h = (stage_size.height - 24.0).max(32.0);
        let fit = (avail_w / self.doc_width as f32).min(avail_h / self.doc_height as f32).clamp(0.05, 32.0);
        self.zoom = fit;
        self.pan = [0.0, 0.0];
    }

    /// Projects resident GPU tiles + optional Before/After split + mask overlay into an [`ImageStage`].
    pub fn build_stage_frame(
        &self,
        stage_size: Size,
        view_mode: StudioViewMode,
        split_ratio: f32,
        mask_opacity: f32,
    ) -> StudioStageFrame {
        let zoom = self.zoom.clamp(0.05, 32.0);
        let draw_w = self.doc_width as f32 * zoom;
        let draw_h = self.doc_height as f32 * zoom;
        let img_x = (stage_size.width - draw_w) * 0.5 + self.pan[0];
        let img_y = (stage_size.height - draw_h) * 0.5 + self.pan[1];

        let before_quads = project_pyramid_tiles(&self.before_tiles, self.tile_size, zoom, img_x, img_y);
        let after_quads = project_pyramid_tiles(&self.after_tiles, self.tile_size, zoom, img_x, img_y);

        let (overview, tiles, split_view) = match view_mode {
            StudioViewMode::Before => (self.before_overview.clone(), before_quads, None),
            StudioViewMode::SplitHorizontal | StudioViewMode::SplitVertical => (
                self.after_overview.clone(),
                after_quads,
                Some(StageSplitView {
                    side_by_side: view_mode == StudioViewMode::SplitHorizontal,
                    ratio: split_ratio,
                    before_overview: Some(self.before_overview.clone()),
                    before_tiles: before_quads,
                }),
            ),
            StudioViewMode::Result | StudioViewMode::MaskOverlay => (self.after_overview.clone(), after_quads, None),
        };

        let above_quads: Vec<StageLayerQuad> = if view_mode.shows_mask_overlay() {
            self.mask_overlay.to_stage_quads(self.doc_width, self.doc_height, mask_opacity)
        } else {
            Vec::new()
        };

        StudioStageFrame {
            stage: ImageStage {
                overview,
                draw_w,
                draw_h,
                pan: self.pan,
                rad: 0.0,
                mirror_h: false,
                tiles,
                move_quads: Vec::new(),
                above_quads,
                split_view,
            },
            doc_width: self.doc_width,
            doc_height: self.doc_height,
        }
    }
}

fn project_pyramid_tiles(pyramid: &TilePyramid, tile_size: u32, zoom: f32, img_x: f32, img_y: f32) -> Vec<TileQuad> {
    let ts = tile_size as f32 * zoom;
    pyramid
        .tiles()
        .iter()
        .filter(|&(&(lod, _, _), _)| lod == 0)
        .map(|(&(_, tx, ty), tile)| TileQuad {
            handle: tile.handle.clone(),
            rel_x: img_x + tx as f32 * ts,
            rel_y: img_y + ty as f32 * ts,
            width: tile.width as f32 * zoom,
            height: tile.height as f32 * zoom,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_rect_patch_updates_only_after_tiles_and_clear_is_zero_cost() {
        let w = 512u32;
        let h = 512u32;
        let rgba = vec![100u8; (w * h * 4) as usize];
        let mut cache = StudioDialogGpuCache::from_rgba8(w, h, &rgba);
        assert_eq!(cache.before_tile_count(), 4);
        assert_eq!(cache.after_tile_count(), 4);
        let rev0 = cache.revision();

        // Patching a small rect inside tile (0, 0) touches exactly 1 tile and bumps revision.
        let modified = vec![200u8; (w * h * 4) as usize];
        let patched = cache.patch_after_dirty_rect(&modified, RectPx::new(8, 8, 64, 64));
        assert_eq!(patched, 1);
        assert!(cache.revision() > rev0);
        assert_eq!(cache.before_tile_count(), 4);

        // Sparse mask tile upload & removal.
        cache.patch_mask_tile(1, 0, 256, 256, vec![255; 256 * 256 * 4]);
        assert_eq!(cache.mask_tile_count(), 1);

        let stage_size = Size::new(800.0, 600.0);
        let mask_frame = cache.build_stage_frame(stage_size, StudioViewMode::MaskOverlay, 0.5, 0.65);
        assert_eq!(mask_frame.stage.above_quads.len(), 1);
        assert!(mask_frame.stage.split_view.is_none());

        let split_frame = cache.build_stage_frame(stage_size, StudioViewMode::SplitHorizontal, 0.4, 0.65);
        assert!(split_frame.stage.split_view.is_some());
        if let Some(split) = split_frame.stage.split_view.as_ref() {
            assert!(split.side_by_side);
            assert_eq!(split.before_tiles.len(), 4);
        }
        assert_eq!(split_frame.stage.tiles.len(), 4);

        // Zero-cost cancel releases all GPU tiles.
        cache.clear();
        assert_eq!(cache.before_tile_count(), 0);
        assert_eq!(cache.after_tile_count(), 0);
        assert_eq!(cache.mask_tile_count(), 0);
    }
}
