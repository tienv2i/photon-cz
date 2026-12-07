//! Sparse tile-backed 8-bit RGBA raster surface (`256x256` tiles, `0%` GUI).

use std::collections::BTreeMap;
use std::sync::Arc;

use photon_cz_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;

pub const TILE_SIZE: usize = 256;
pub const TILE_BYTES: usize = TILE_SIZE * TILE_SIZE * 4;

/// Sparse `256x256` RGBA8 tile surface. Empty tiles allocate zero bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TiledSurface {
    tiles: BTreeMap<(i32, i32), Arc<Vec<u8>>>,
}

impl TiledSurface {
    pub fn empty() -> Self {
        Self { tiles: BTreeMap::new() }
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn tiles(&self) -> &BTreeMap<(i32, i32), Arc<Vec<u8>>> {
        &self.tiles
    }

    /// Returns a shared handle to tile `(tx, ty)` if populated.
    pub fn tile(&self, tx: i32, ty: i32) -> Option<&Arc<Vec<u8>>> {
        self.tiles.get(&(tx, ty))
    }

    /// Copy-on-write mutable access to tile `(tx, ty)`, allocating an empty tile if absent.
    /// Other `TiledSurface` clones keep sharing untouched tiles via `Arc`.
    pub fn tile_mut(&mut self, tx: i32, ty: i32) -> &mut Vec<u8> {
        let entry = self.tiles.entry((tx, ty)).or_insert_with(|| Arc::new(vec![0u8; TILE_BYTES]));
        Arc::make_mut(entry)
    }

    /// Inserts or removes a tile handle directly (used for O(1) snapshot restoration).
    pub fn set_tile(&mut self, tx: i32, ty: i32, tile: Option<Arc<Vec<u8>>>) {
        match tile {
            Some(buf) => {
                self.tiles.insert((tx, ty), buf);
            }
            None => {
                self.tiles.remove(&(tx, ty));
            }
        }
    }

    /// Drops tile `(tx, ty)` if every pixel inside it has zero alpha.
    pub fn prune_if_empty(&mut self, tx: i32, ty: i32) {
        let is_empty = self.tiles.get(&(tx, ty)).is_some_and(|buf| !buf.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        if is_empty {
            self.tiles.remove(&(tx, ty));
        }
    }

    /// Reads an arbitrary pixel coordinate (`[0, 0, 0, 0]` outside populated tiles).
    pub fn read_pixel(&self, x: i32, y: i32) -> [u8; 4] {
        let tx = x.div_euclid(TILE_SIZE as i32);
        let ty = y.div_euclid(TILE_SIZE as i32);
        let Some(tile) = self.tiles.get(&(tx, ty)) else {
            return [0, 0, 0, 0];
        };
        let lx = x.rem_euclid(TILE_SIZE as i32) as usize;
        let ly = y.rem_euclid(TILE_SIZE as i32) as usize;
        let off = (ly * TILE_SIZE + lx) * 4;
        [tile[off], tile[off + 1], tile[off + 2], tile[off + 3]]
    }

    /// Writes a single pixel via Copy-on-Write (allocates tile only when `px[3] != 0`).
    pub fn write_pixel(&mut self, x: i32, y: i32, px: [u8; 4]) {
        let tx = x.div_euclid(TILE_SIZE as i32);
        let ty = y.div_euclid(TILE_SIZE as i32);
        if px[3] == 0 && !self.tiles.contains_key(&(tx, ty)) {
            return;
        }
        let tile = self.tile_mut(tx, ty);
        let lx = x.rem_euclid(TILE_SIZE as i32) as usize;
        let ly = y.rem_euclid(TILE_SIZE as i32) as usize;
        let off = (ly * TILE_SIZE + lx) * 4;
        tile[off..off + 4].copy_from_slice(&px);
    }

    /// Builds a uniform solid-color sparse surface covering `rect`.
    pub fn solid_rect(rect: PixelRect, color: Rgba8) -> Self {
        if rect.width() == 0 || rect.height() == 0 || color.a == 0 {
            return Self::empty();
        }
        let mut surface = Self::empty();
        let px = [color.r, color.g, color.b, color.a];
        let x0 = rect.x0;
        let y0 = rect.y0;
        let x1 = rect.x1;
        let y1 = rect.y1;

        let tx0 = x0.div_euclid(TILE_SIZE as i32);
        let ty0 = y0.div_euclid(TILE_SIZE as i32);
        let tx1 = (x1 - 1).div_euclid(TILE_SIZE as i32);
        let ty1 = (y1 - 1).div_euclid(TILE_SIZE as i32);

        let mut full_tile: Option<Arc<Vec<u8>>> = None;
        let tile_side = TILE_SIZE as i32;

        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let tile_left = tx * tile_side;
                let tile_top = ty * tile_side;
                let ix0 = x0.max(tile_left) - tile_left;
                let iy0 = y0.max(tile_top) - tile_top;
                let ix1 = x1.min(tile_left + tile_side) - tile_left;
                let iy1 = y1.min(tile_top + tile_side) - tile_top;

                if ix0 == 0 && iy0 == 0 && ix1 == tile_side && iy1 == tile_side {
                    let shared = full_tile.get_or_insert_with(|| {
                        let mut buf = vec![0u8; TILE_BYTES];
                        for chunk in buf.as_chunks_mut::<4>().0 {
                            chunk.copy_from_slice(&px);
                        }
                        Arc::new(buf)
                    });
                    surface.tiles.insert((tx, ty), Arc::clone(shared));
                } else {
                    let mut buf = vec![0u8; TILE_BYTES];
                    fill_tile_rect(&mut buf, ix0 as usize, iy0 as usize, ix1 as usize, iy1 as usize, px);
                    surface.tiles.insert((tx, ty), Arc::new(buf));
                }
            }
        }
        surface
    }

    /// Creates a tiled surface from top-left aligned `(width x height)` RGBA8 pixels.
    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8]) -> Self {
        Self::from_rgba8_offset(0, 0, width, height, rgba)
    }

    /// Creates a tiled surface placing `(width x height)` RGBA8 pixels at `(offset_x, offset_y)`.
    pub fn from_rgba8_offset(offset_x: i32, offset_y: i32, width: u32, height: u32, rgba: &[u8]) -> Self {
        let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if width == 0 || height == 0 || rgba.len() < expected {
            return Self::empty();
        }
        let tile_side = TILE_SIZE as i32;
        let x0 = offset_x;
        let y0 = offset_y;
        let x1 = offset_x.saturating_add(width as i32);
        let y1 = offset_y.saturating_add(height as i32);

        let tx0 = x0.div_euclid(tile_side);
        let ty0 = y0.div_euclid(tile_side);
        let tx1 = (x1 - 1).div_euclid(tile_side);
        let ty1 = (y1 - 1).div_euclid(tile_side);

        let mut surface = Self::empty();
        let src_stride = (width as usize) * 4;

        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let tile_left = tx * tile_side;
                let tile_top = ty * tile_side;
                let ix0 = x0.max(tile_left);
                let iy0 = y0.max(tile_top);
                let ix1 = x1.min(tile_left + tile_side);
                let iy1 = y1.min(tile_top + tile_side);
                let cols = (ix1 - ix0) as usize;
                let rows = (iy1 - iy0) as usize;
                if cols == 0 || rows == 0 {
                    continue;
                }

                let mut buf = vec![0u8; TILE_BYTES];
                let mut has_alpha = false;
                for row in 0..rows {
                    let wy = iy0 + row as i32;
                    let sy = (wy - y0) as usize;
                    let sx = (ix0 - x0) as usize;
                    let ly = (wy - tile_top) as usize;
                    let lx = (ix0 - tile_left) as usize;

                    let src_slice = &rgba[sy * src_stride + sx * 4..sy * src_stride + (sx + cols) * 4];
                    let dst_slice = &mut buf[(ly * TILE_SIZE + lx) * 4..(ly * TILE_SIZE + lx + cols) * 4];
                    dst_slice.copy_from_slice(src_slice);
                    if !has_alpha && src_slice.as_chunks::<4>().0.iter().any(|p| p[3] != 0) {
                        has_alpha = true;
                    }
                }
                if has_alpha {
                    surface.tiles.insert((tx, ty), Arc::new(buf));
                }
            }
        }
        surface
    }

    /// Exports canvas region `0..width x 0..height` to tightly packed RGBA8 bytes.
    pub fn to_rgba8(&self, width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![0u8; (width as usize).saturating_mul(height as usize).saturating_mul(4)];
        let dst_stride = (width as usize) * 4;
        let tile_side = TILE_SIZE as i32;
        for (&(tx, ty), tile) in &self.tiles {
            let tile_left = tx * tile_side;
            let tile_top = ty * tile_side;
            let ix0 = tile_left.max(0);
            let iy0 = tile_top.max(0);
            let ix1 = (tile_left + tile_side).min(width as i32);
            let iy1 = (tile_top + tile_side).min(height as i32);
            if ix0 >= ix1 || iy0 >= iy1 {
                continue;
            }
            let cols = (ix1 - ix0) as usize;
            let rows = (iy1 - iy0) as usize;
            let sx = (ix0 - tile_left) as usize;
            let sy = (iy0 - tile_top) as usize;
            for r in 0..rows {
                let src_off = ((sy + r) * TILE_SIZE + sx) * 4;
                let dst_off = ((iy0 as usize + r) * dst_stride) + (ix0 as usize) * 4;
                out[dst_off..dst_off + cols * 4].copy_from_slice(&tile[src_off..src_off + cols * 4]);
            }
        }
        out
    }

    /// Translates populated pixels by `(dx, dy)` and optionally clips to `clip` (post-shift coords).
    pub fn translated(&self, dx: i32, dy: i32, clip: Option<PixelRect>) -> Self {
        if self.is_empty() {
            return Self::empty();
        }
        let side = TILE_SIZE as i32;
        if dx % side == 0 && dy % side == 0 && clip.is_none() {
            let td_x = dx.div_euclid(side);
            let td_y = dy.div_euclid(side);
            let tiles = self.tiles.iter().map(|(&(tx, ty), buf)| ((tx + td_x, ty + td_y), Arc::clone(buf))).collect();
            return Self { tiles };
        }
        let mut out = Self::empty();
        for (&(tx, ty), tile) in &self.tiles {
            let left = tx * side + dx;
            let top = ty * side + dy;
            let tile_rect = PixelRect::new(left, top, left + side, top + side);
            if let Some(bounds) = clip
                && tile_rect.intersect(&bounds).is_empty()
            {
                continue;
            }
            for ly in 0..TILE_SIZE {
                let wy = top + ly as i32;
                if let Some(bounds) = clip
                    && (wy < bounds.y0 || wy >= bounds.y1)
                {
                    continue;
                }
                for lx in 0..TILE_SIZE {
                    let wx = left + lx as i32;
                    if let Some(bounds) = clip
                        && (wx < bounds.x0 || wx >= bounds.x1)
                    {
                        continue;
                    }
                    let off = (ly * TILE_SIZE + lx) * 4;
                    if tile[off + 3] != 0 {
                        out.write_pixel(wx, wy, [tile[off], tile[off + 1], tile[off + 2], tile[off + 3]]);
                    }
                }
            }
        }
        out
    }

    /// Reads tight RGBA8 pixels across `rect`, modulating alpha by `mask` when present.
    pub fn copy_rect_rgba8(&self, rect: PixelRect, mask: Option<&SelectionMask>) -> Vec<u8> {
        let w = rect.width() as usize;
        let h = rect.height() as usize;
        let mut out = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
        if w == 0 || h == 0 {
            return out;
        }
        for wy in rect.y0..rect.y1 {
            let dy = (wy - rect.y0) as usize;
            for wx in rect.x0..rect.x1 {
                let cov = mask.map_or(255u8, |m| m.byte_at(wx, wy));
                if cov == 0 {
                    continue;
                }
                let mut px = self.read_pixel(wx, wy);
                if px[3] == 0 {
                    continue;
                }
                if cov < 255 {
                    px[3] = ((u16::from(px[3]) * u16::from(cov) + 127) / 255) as u8;
                }
                let idx = (dy * w + (wx - rect.x0) as usize) * 4;
                out[idx..idx + 4].copy_from_slice(&px);
            }
        }
        out
    }

    /// Resamples this sparse surface cleanly from `old_size` to `new_size` using bilinear filtering.
    pub fn resized_bilinear(&self, old_size: PixelSize, new_size: PixelSize) -> Self {
        if self.is_empty() || old_size.width == 0 || old_size.height == 0 || new_size.width == 0 || new_size.height == 0
        {
            return Self::empty();
        }
        let mut out = Self::empty();
        let max_sx = (old_size.width - 1) as i32;
        let max_sy = (old_size.height - 1) as i32;
        let sx_scale = old_size.width as f32 / new_size.width as f32;
        let sy_scale = old_size.height as f32 / new_size.height as f32;

        for y in 0..new_size.height {
            let fy = ((y as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, max_sy as f32);
            let y0 = (fy.floor() as i32).clamp(0, max_sy);
            let y1 = (y0 + 1).clamp(0, max_sy);
            let ty = fy - (y0 as f32);

            for x in 0..new_size.width {
                let fx = ((x as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, max_sx as f32);
                let x0 = (fx.floor() as i32).clamp(0, max_sx);
                let x1 = (x0 + 1).clamp(0, max_sx);
                let tx = fx - (x0 as f32);

                let px = sample_bilinear_rgba(self, x0, y0, x1, y1, tx, ty);
                if px[3] != 0 {
                    out.write_pixel(x as i32, y as i32, px);
                }
            }
        }
        out
    }

    /// Clears (erases alpha of) pixels inside `domain` modulated by optional `mask`.
    pub fn clear_masked(&mut self, domain: PixelRect, mask: Option<&SelectionMask>) -> PixelRect {
        if domain.is_empty() || self.is_empty() {
            return PixelRect::EMPTY;
        }
        let side = TILE_SIZE as i32;
        let tx0 = domain.x0.div_euclid(side);
        let ty0 = domain.y0.div_euclid(side);
        let tx1 = (domain.x1 - 1).div_euclid(side);
        let ty1 = (domain.y1 - 1).div_euclid(side);
        let mut dirty = PixelRect::EMPTY;

        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                if !self.tiles.contains_key(&(tx, ty)) {
                    continue;
                }
                let left = tx * side;
                let top = ty * side;
                let ix0 = domain.x0.max(left);
                let iy0 = domain.y0.max(top);
                let ix1 = domain.x1.min(left + side);
                let iy1 = domain.y1.min(top + side);
                let buf = self.tile_mut(tx, ty);
                for wy in iy0..iy1 {
                    let ly = (wy - top) as usize;
                    for wx in ix0..ix1 {
                        let cov = mask.map_or(255u8, |m| m.byte_at(wx, wy));
                        if cov == 0 {
                            continue;
                        }
                        let off = (ly * TILE_SIZE + (wx - left) as usize) * 4;
                        if buf[off + 3] == 0 {
                            continue;
                        }
                        if cov == 255 {
                            buf[off..off + 4].copy_from_slice(&[0, 0, 0, 0]);
                        } else {
                            let inv = 255 - u16::from(cov);
                            buf[off + 3] = ((u16::from(buf[off + 3]) * inv + 127) / 255) as u8;
                        }
                        dirty = dirty.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
                    }
                }
                self.prune_if_empty(tx, ty);
            }
        }
        dirty
    }
}

fn fill_tile_rect(buf: &mut [u8], x0: usize, y0: usize, x1: usize, y1: usize, px: [u8; 4]) {
    for y in y0..y1 {
        let row_start = (y * TILE_SIZE + x0) * 4;
        let row_end = (y * TILE_SIZE + x1) * 4;
        for chunk in buf[row_start..row_end].as_chunks_mut::<4>().0 {
            chunk.copy_from_slice(&px);
        }
    }
}

fn sample_bilinear_rgba(surf: &TiledSurface, x0: i32, y0: i32, x1: i32, y1: i32, tx: f32, ty: f32) -> [u8; 4] {
    let c00 = surf.read_pixel(x0, y0);
    let c10 = surf.read_pixel(x1, y0);
    let c01 = surf.read_pixel(x0, y1);
    let c11 = surf.read_pixel(x1, y1);
    let mut out = [0u8; 4];
    for ch in 0..4 {
        let top = f32::from(c00[ch]) * (1.0 - tx) + f32::from(c10[ch]) * tx;
        let bot = f32::from(c01[ch]) * (1.0 - tx) + f32::from(c11[ch]) * tx;
        out[ch] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{PixelRect, Rgba8, TiledSurface};

    #[test]
    fn sparse_tiles_skip_transparent_regions() {
        let empty = vec![0u8; 600 * 600 * 4];
        let surf = TiledSurface::from_rgba8(600, 600, &empty);
        assert_eq!(surf.tile_count(), 0);
    }

    #[test]
    fn solid_rect_roundtrip_offset() {
        let surf = TiledSurface::solid_rect(PixelRect { x0: 250, y0: 10, x1: 266, y1: 26 }, Rgba8::rgb(12, 34, 56));
        assert_eq!(surf.read_pixel(250, 10), [12, 34, 56, 255]);
        assert_eq!(surf.read_pixel(265, 25), [12, 34, 56, 255]);
        assert_eq!(surf.read_pixel(249, 10), [0, 0, 0, 0]);
        assert!(surf.tile_count() >= 2);
    }

    #[test]
    fn cow_tile_mut_preserves_snapshot_and_untouched_arc() {
        let base = TiledSurface::solid_rect(PixelRect { x0: 0, y0: 0, x1: 512, y1: 256 }, Rgba8::rgb(10, 20, 30));
        let mut edited = base.clone();
        edited.write_pixel(10, 10, [200, 100, 50, 255]);

        // Pre-stroke snapshot remains completely intact.
        assert_eq!(base.read_pixel(10, 10), [10, 20, 30, 255]);
        assert_eq!(edited.read_pixel(10, 10), [200, 100, 50, 255]);

        // Tile (0, 0) was copied on write, while untouched tile (1, 0) still shares memory.
        assert_ne!(base.tile(0, 0).map(Arc::as_ptr), edited.tile(0, 0).map(Arc::as_ptr));
        assert!(base.tile(1, 0).is_some());
        assert_eq!(base.tile(1, 0).map(Arc::as_ptr), edited.tile(1, 0).map(Arc::as_ptr));
    }
}
