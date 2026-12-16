//! Multi-LOD GPU tiled pixel pyramid with dirty-rect patching and LRU VRAM eviction (`L5`).

use std::collections::BTreeMap;

use iced::widget::image::Handle;

use super::RectPx;

/// Single cached GPU tile handle with logical pixel dimensions and LRU tick.
#[derive(Clone, Debug)]
pub struct GpuTile {
    pub width: u32,
    pub height: u32,
    pub handle: Handle,
    pub last_used: u64,
}

/// Multi-LOD tiled pixel cache `(lod, tx, ty) -> GpuTile` supporting O(dirty) tile patching
/// and bounded LRU eviction for large (4K–16K) canvases.
#[derive(Clone, Debug)]
pub struct TilePyramid {
    tile_size: u32,
    doc_width: u32,
    doc_height: u32,
    max_tiles: usize,
    tick: u64,
    tiles: BTreeMap<(u8, u32, u32), GpuTile>,
}

impl TilePyramid {
    /// Creates an empty pyramid for a document of `(doc_width, doc_height)` with `tile_size`
    /// (typically `256` or `512`) and an LRU budget of `max_tiles`.
    pub fn new(doc_width: u32, doc_height: u32, tile_size: u32, max_tiles: usize) -> Self {
        Self {
            tile_size: tile_size.max(64),
            doc_width,
            doc_height,
            max_tiles: max_tiles.max(16),
            tick: 0,
            tiles: BTreeMap::new(),
        }
    }

    pub const fn doc_width(&self) -> u32 {
        self.doc_width
    }

    pub const fn doc_height(&self) -> u32 {
        self.doc_height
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

    /// Inserts or replaces a single `(lod, tx, ty)` tile and enforces the LRU budget.
    pub fn insert(&mut self, lod: u8, tx: u32, ty: u32, width: u32, height: u32, handle: Handle) {
        self.tick = self.tick.wrapping_add(1);
        self.tiles.insert((lod, tx, ty), GpuTile { width, height, handle, last_used: self.tick });
        self.evict_if_needed();
    }

    /// Looks up a tile and marks it recently used.
    pub fn get_and_touch(&mut self, lod: u8, tx: u32, ty: u32) -> Option<(u32, u32, Handle)> {
        self.tick = self.tick.wrapping_add(1);
        let tile = self.tiles.get_mut(&(lod, tx, ty))?;
        tile.last_used = self.tick;
        Some((tile.width, tile.height, tile.handle.clone()))
    }

    /// Read-only view of all resident tiles.
    pub fn tiles(&self) -> &BTreeMap<(u8, u32, u32), GpuTile> {
        &self.tiles
    }

    /// Re-slices and uploads ONLY the `lod = 0` tiles intersecting `dirty` from a full-document
    /// tightly-packed RGBA8 buffer (`doc_width * doc_height * 4`).
    ///
    /// Returns the number of patched tiles.
    pub fn patch_dirty_rect_rgba8(&mut self, rgba: &[u8], dirty: RectPx) -> usize {
        if self.doc_width == 0 || self.doc_height == 0 {
            return 0;
        }
        let expected = self.doc_width as usize * self.doc_height as usize * 4;
        if rgba.len() < expected {
            return 0;
        }
        let clipped = dirty.intersect(RectPx::new(0, 0, self.doc_width as i32, self.doc_height as i32));
        if clipped.is_empty() {
            return 0;
        }
        let ts = self.tile_size;
        let tx0 = (clipped.x0 as u32) / ts;
        let ty0 = (clipped.y0 as u32) / ts;
        let tx1 = (clipped.x1 as u32).saturating_sub(1) / ts;
        let ty1 = (clipped.y1 as u32).saturating_sub(1) / ts;

        let mut patched = 0usize;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                if let Some((tw, th, handle)) = slice_tile_rgba8(rgba, self.doc_width, self.doc_height, ts, tx, ty) {
                    self.insert(0, tx, ty, tw, th, handle);
                    patched += 1;
                }
            }
        }
        patched
    }

    /// Computes inclusive tile coordinate range `(tx0..=tx1, ty0..=ty1)` at `lod` covering `rect`.
    pub fn tile_range_for_rect(&self, lod: u8, rect: RectPx) -> Option<(u32, u32, u32, u32)> {
        let shift = u32::from(lod.min(8));
        let lod_w = (self.doc_width >> shift).max(1);
        let lod_h = (self.doc_height >> shift).max(1);
        let clipped = rect.intersect(RectPx::new(0, 0, self.doc_width as i32, self.doc_height as i32));
        if clipped.is_empty() {
            return None;
        }
        let scale = 1u32 << shift;
        let lx0 = (clipped.x0 as u32 / scale).min(lod_w.saturating_sub(1));
        let ly0 = (clipped.y0 as u32 / scale).min(lod_h.saturating_sub(1));
        let lx1 = ((clipped.x1 as u32).saturating_sub(1) / scale).min(lod_w.saturating_sub(1));
        let ly1 = ((clipped.y1 as u32).saturating_sub(1) / scale).min(lod_h.saturating_sub(1));
        Some((lx0 / self.tile_size, lx1 / self.tile_size, ly0 / self.tile_size, ly1 / self.tile_size))
    }

    fn evict_if_needed(&mut self) {
        while self.tiles.len() > self.max_tiles {
            let oldest = self.tiles.iter().min_by_key(|(_, t)| t.last_used).map(|(&k, _)| k);
            let Some(key) = oldest else {
                break;
            };
            self.tiles.remove(&key);
        }
    }
}

/// Slices tile `(tx, ty)` of size `tile_size` from a full-canvas RGBA8 buffer into an `iced` [`Handle`].
pub fn slice_tile_rgba8(
    rgba: &[u8],
    doc_w: u32,
    doc_h: u32,
    tile_size: u32,
    tx: u32,
    ty: u32,
) -> Option<(u32, u32, Handle)> {
    let x0 = tx.checked_mul(tile_size)?;
    let y0 = ty.checked_mul(tile_size)?;
    if x0 >= doc_w || y0 >= doc_h {
        return None;
    }
    let tw = tile_size.min(doc_w - x0);
    let th = tile_size.min(doc_h - y0);
    let mut out = vec![0u8; tw as usize * th as usize * 4];
    let src_stride = doc_w as usize * 4;
    let dst_stride = tw as usize * 4;
    for row in 0..th as usize {
        let src_off = (y0 as usize + row) * src_stride + x0 as usize * 4;
        let dst_off = row * dst_stride;
        out[dst_off..dst_off + dst_stride].copy_from_slice(&rgba[src_off..src_off + dst_stride]);
    }
    Some((tw, th, Handle::from_rgba(tw, th, out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_rect_patches_only_intersecting_tiles_and_lru_evicts_oldest() {
        let w = 512u32;
        let h = 512u32;
        let rgba = vec![128u8; (w * h * 4) as usize];
        let mut pyr = TilePyramid::new(w, h, 256, 16);

        // Dirty rect inside tile (0, 0) only -> patches exactly 1 tile.
        let n1 = pyr.patch_dirty_rect_rgba8(&rgba, RectPx::new(10, 10, 60, 60));
        assert_eq!(n1, 1);
        assert_eq!(pyr.len(), 1);

        // Dirty rect straddling all 4 tiles -> patches 4 tiles.
        let n4 = pyr.patch_dirty_rect_rgba8(&rgba, RectPx::new(200, 200, 300, 300));
        assert_eq!(n4, 4);
        assert_eq!(pyr.len(), 4);

        // Enforce LRU budget (min 16): inserting 20 tiles retains only 16 most recent.
        let mut bounded = TilePyramid::new(2048, 2048, 256, 16);
        for i in 0..20u32 {
            bounded.insert(0, i % 8, i / 8, 256, 256, Handle::from_rgba(1, 1, vec![0, 0, 0, 255]));
        }
        assert_eq!(bounded.len(), 16);
        assert!(bounded.tiles().get(&(0, 0, 0)).is_none(), "oldest tile (0,0) must be evicted");
        assert!(bounded.tiles().get(&(0, 3, 2)).is_some(), "newest tile must remain resident");
    }
}
