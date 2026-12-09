//! Selection coverage algebra: region extraction, intersect, Quick Mask painting & overlay (`L2`, zero GUI).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::geom::{PixelRect, PixelSize};
use crate::selection::{MASK_TILE_LEN, SelectionMask};
use crate::surface::TILE_SIZE;

impl SelectionMask {
    /// Dense normalized coverage of `region` (row-major, `region.width x region.height`).
    pub fn region_coverage(&self, region: PixelRect) -> Vec<f32> {
        if region.is_empty() {
            return Vec::new();
        }
        let w = region.width() as usize;
        let h = region.height() as usize;
        let mut out = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                out[y * w + x] = self.coverage_at(region.x0 + x as i32, region.y0 + y as i32);
            }
        }
        out
    }

    /// Builds a mask from dense coverage located at `region` (values clamped to `0..=1`).
    pub fn from_region_coverage(cov: &[f32], region: PixelRect) -> Self {
        if region.is_empty() || cov.len() < (region.width() as usize) * (region.height() as usize) {
            return Self::empty();
        }
        let w = region.width() as usize;
        let h = region.height() as usize;
        let side = TILE_SIZE as i32;
        let mut tiles: BTreeMap<(i32, i32), Arc<Vec<u8>>> = BTreeMap::new();
        let mut tight = PixelRect::EMPTY;
        for y in 0..h {
            for x in 0..w {
                let a = (cov[y * w + x].clamp(0.0, 1.0) * 255.0).round() as u8;
                if a == 0 {
                    continue;
                }
                let wx = region.x0 + x as i32;
                let wy = region.y0 + y as i32;
                let entry = tiles
                    .entry((wx.div_euclid(side), wy.div_euclid(side)))
                    .or_insert_with(|| Arc::new(vec![0u8; MASK_TILE_LEN]));
                let lx = wx.rem_euclid(side) as usize;
                let ly = wy.rem_euclid(side) as usize;
                Arc::make_mut(entry)[ly * TILE_SIZE + lx] = a;
                tight = tight.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
            }
        }
        Self { tiles, bounds: (!tight.is_empty()).then_some(tight), ..Default::default() }
    }

    /// Per-pixel minimum (`Intersect`) of two masks.
    pub fn intersect_with(&self, other: &Self, size: PixelSize) -> Self {
        let (Some(a), Some(b)) = (self.bounds, other.bounds) else {
            return Self::empty();
        };
        let domain = a.intersect(&b).intersect(&PixelRect::from_size(size));
        if domain.is_empty() {
            return Self::empty();
        }
        let w = domain.width() as usize;
        let mut cov = vec![0.0f32; w * domain.height() as usize];
        for y in domain.y0..domain.y1 {
            for x in domain.x0..domain.x1 {
                let v = self.byte_at(x, y).min(other.byte_at(x, y));
                cov[(y - domain.y0) as usize * w + (x - domain.x0) as usize] = f32::from(v) / 255.0;
            }
        }
        Self::from_region_coverage(&cov, domain)
    }

    /// Drops all-zero tiles and recomputes tight bounds.
    pub fn normalize(&mut self) {
        self.contour.take();
        self.tiles.retain(|_, t| t.iter().any(|&v| v != 0));
        let side = TILE_SIZE as i32;
        let mut tight = PixelRect::EMPTY;
        for ((tx, ty), tile) in &self.tiles {
            for ly in 0..TILE_SIZE {
                let row = &tile[ly * TILE_SIZE..(ly + 1) * TILE_SIZE];
                let first = row.iter().position(|&v| v != 0);
                let last = row.iter().rposition(|&v| v != 0);
                if let (Some(f), Some(l)) = (first, last) {
                    let y = ty * side + ly as i32;
                    tight = tight.union(&PixelRect::new(tx * side + f as i32, y, tx * side + l as i32 + 1, y + 1));
                }
            }
        }
        self.bounds = (!tight.is_empty()).then_some(tight);
    }

    /// Writes a single coverage byte at `(x, y)` (Copy-on-Write per tile).
    pub fn write_byte(&mut self, x: i32, y: i32, value: u8) {
        self.contour.take();
        let side = TILE_SIZE as i32;
        let tx = x.div_euclid(side);
        let ty = y.div_euclid(side);
        let idx = y.rem_euclid(side) as usize * TILE_SIZE + x.rem_euclid(side) as usize;
        let entry = self.tiles.entry((tx, ty)).or_insert_with(|| Arc::new(vec![0u8; MASK_TILE_LEN]));
        Arc::make_mut(entry)[idx] = value;
    }

    /// Returns a mutable slice for one mask tile `(tx, ty)`, performing `contour.take()` and CoW once per tile.
    pub(crate) fn tile_bytes_mut(&mut self, coord: (i32, i32), fill: u8) -> &mut [u8] {
        self.contour.take();
        let entry = self.tiles.entry(coord).or_insert_with(|| Arc::new(vec![fill; MASK_TILE_LEN]));
        Arc::make_mut(entry).as_mut_slice()
    }

    /// Drops all-zero tiles strictly inside `rect` in `O(dirty_tiles)` (skips full-canvas scans mid-stroke).
    pub fn prune_empty_tiles_in_rect(&mut self, rect: PixelRect, size: PixelSize) {
        self.contour.take();
        let clipped = rect.intersect(&PixelRect::from_size(size));
        if clipped.is_empty() {
            if self.tiles.is_empty() {
                self.bounds = None;
            }
            return;
        }
        let side = TILE_SIZE as i32;
        let tx0 = clipped.x0.div_euclid(side);
        let ty0 = clipped.y0.div_euclid(side);
        let tx1 = (clipped.x1 - 1).div_euclid(side);
        let ty1 = (clipped.y1 - 1).div_euclid(side);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                if self.tiles.get(&(tx, ty)).is_some_and(|t| t.iter().all(|&v| v == 0)) {
                    self.tiles.remove(&(tx, ty));
                }
            }
        }
        if self.tiles.is_empty() {
            self.bounds = None;
        }
    }

    /// Expands tracked mask bounds to include `area` clipped to `size`.
    pub fn expand_bounds(&mut self, area: PixelRect, size: PixelSize) {
        self.contour.take();
        let clipped = area.intersect(&PixelRect::from_size(size));
        if clipped.is_empty() {
            return;
        }
        self.bounds = Some(self.bounds.map_or(clipped, |b| b.union(&clipped)));
    }

    /// Paints one soft round dab into the mask. `select == true` raises coverage toward `255`,
    /// otherwise lowers it toward `0`. `strength` is `0..=1`; `hardness` is `0..=1`.
    pub fn paint_dab(
        &mut self,
        center: [f32; 2],
        radius: f32,
        hardness: f32,
        strength: f32,
        select: bool,
        size: PixelSize,
    ) {
        let r = radius.max(0.5);
        let canvas = PixelRect::from_size(size);
        let area = PixelRect::new(
            (center[0] - r).floor() as i32,
            (center[1] - r).floor() as i32,
            (center[0] + r).ceil() as i32 + 1,
            (center[1] + r).ceil() as i32 + 1,
        )
        .intersect(&canvas);
        if area.is_empty() {
            return;
        }
        let side = TILE_SIZE as i32;
        let core = r * hardness.clamp(0.0, 1.0);
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let d = ((x as f32 + 0.5 - center[0]).powi(2) + (y as f32 + 0.5 - center[1]).powi(2)).sqrt();
                let falloff = if d <= core {
                    1.0
                } else if d >= r {
                    0.0
                } else {
                    (r - d) / (r - core).max(1e-3)
                };
                let a = (falloff * strength).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let cur = f32::from(self.byte_at(x, y));
                let next = if select { cur + (255.0 - cur) * a } else { cur * (1.0 - a) };
                let next = next.round() as u8;
                if next == cur as u8 {
                    continue;
                }
                let entry = self
                    .tiles
                    .entry((x.div_euclid(side), y.div_euclid(side)))
                    .or_insert_with(|| Arc::new(vec![0u8; MASK_TILE_LEN]));
                Arc::make_mut(entry)[y.rem_euclid(side) as usize * TILE_SIZE + x.rem_euclid(side) as usize] = next;
            }
        }
        self.contour.take();
        let touched = self.bounds.map_or(area, |b| b.union(&area));
        self.bounds = Some(touched.intersect(&canvas));
    }

    /// Coordinates and bytes of allocated selection tiles, in document order.
    pub fn tiles(&self) -> impl Iterator<Item = ((i32, i32), &[u8])> {
        self.tiles.iter().map(|(&coord, tile)| (coord, tile.as_slice()))
    }

    /// Returns a selection tile without allocating implicit zero coverage.
    pub fn tile_bytes(&self, tx: i32, ty: i32) -> Option<&[u8]> {
        self.tiles.get(&(tx, ty)).map(|tile| tile.as_slice())
    }

    /// Rubylith Quick Mask overlay (`width x height` RGBA8): `[255, 0, 0, round(0.5 * (1 - cov) * 255)]`
    /// so unselected regions show a 50% red tint and selected regions stay clear.
    pub fn build_quick_mask_rgba8(&self, size: PixelSize) -> Vec<u8> {
        let w = size.width as usize;
        let h = size.height as usize;
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let cov = self.coverage_at(x as i32, y as i32);
                let alpha = (0.5 * (1.0 - cov) * 255.0).round() as u8;
                let off = (y * w + x) * 4;
                rgba[off] = 255;
                rgba[off + 3] = alpha;
            }
        }
        rgba
    }

    /// Like [`Self::build_quick_mask_rgba8`] but treats `None` (no selection) as fully unmasked (clear overlay).
    pub fn quick_mask_overlay_rgba8(sel: Option<&Self>, size: PixelSize) -> Vec<u8> {
        match sel {
            Some(mask) => mask.build_quick_mask_rgba8(size),
            None => {
                let mut rgba = vec![0u8; (size.width as usize) * (size.height as usize) * 4];
                for px in rgba.as_chunks_mut::<4>().0 {
                    px[0] = 255;
                }
                rgba
            }
        }
    }
}
