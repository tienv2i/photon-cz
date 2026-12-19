//! Sparse tile-backed 8-bit selection coverage mask & scanline polygon rasterizer (`L2`, zero GUI).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::geom::{PixelRect, PixelSize};
use crate::surface::TILE_SIZE;

mod polygon;

pub(crate) const MASK_TILE_LEN: usize = TILE_SIZE * TILE_SIZE;

/// Boolean combination mode for sequential marquee/lasso operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectOp {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

impl SelectOp {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Add => "add",
            Self::Subtract => "subtract",
            Self::Intersect => "intersect",
        }
    }

    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("add" | "union") => Self::Add,
            Some("subtract" | "diff") => Self::Subtract,
            Some("intersect") => Self::Intersect,
            _ => Self::Replace,
        }
    }
}

/// Sparse `256x256` 8-bit coverage mask (`255` = fully selected, `0` = unselected).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SelectionMask {
    pub(crate) tiles: BTreeMap<(i32, i32), Arc<Vec<u8>>>,
    pub(crate) bounds: Option<PixelRect>,
    #[serde(skip)]
    pub(crate) contour: OnceLock<(PixelSize, Arc<OutlineRuns>)>,
}

pub type OutlineRuns = Vec<([f32; 2], [f32; 2])>;

impl PartialEq for SelectionMask {
    fn eq(&self, other: &Self) -> bool {
        self.bounds == other.bounds && self.tiles == other.tiles
    }
}

impl Eq for SelectionMask {}

impl SelectionMask {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    pub fn bounds(&self) -> Option<PixelRect> {
        self.bounds
    }

    /// Reads 8-bit selection coverage `[0..=255]` at document coordinate `(x, y)`.
    pub fn byte_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 {
            return 0;
        }
        let tx = x.div_euclid(TILE_SIZE as i32);
        let ty = y.div_euclid(TILE_SIZE as i32);
        let Some(tile) = self.tiles.get(&(tx, ty)) else {
            return 0;
        };
        let lx = x.rem_euclid(TILE_SIZE as i32) as usize;
        let ly = y.rem_euclid(TILE_SIZE as i32) as usize;
        tile[ly * TILE_SIZE + lx]
    }

    /// Normalized coverage `0.0..=1.0` at document coordinate `(x, y)`.
    #[inline]
    pub fn coverage_at(&self, x: i32, y: i32) -> f32 {
        f32::from(self.byte_at(x, y)) / 255.0
    }

    /// Selects the entire canvas (`0..width x 0..height`).
    pub fn select_all(size: PixelSize) -> Self {
        Self::rect(PixelRect::from_size(size), size)
    }

    /// Rectangular selection clipped to canvas bounds `size`.
    pub fn rect(rect: PixelRect, size: PixelSize) -> Self {
        let clipped = rect.intersect(&PixelRect::from_size(size));
        if clipped.is_empty() {
            return Self::empty();
        }
        let side = TILE_SIZE as i32;
        let tx0 = clipped.x0.div_euclid(side);
        let ty0 = clipped.y0.div_euclid(side);
        let tx1 = (clipped.x1 - 1).div_euclid(side);
        let ty1 = (clipped.y1 - 1).div_euclid(side);

        let mut full_tile: Option<Arc<Vec<u8>>> = None;
        let mut tiles = BTreeMap::new();
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let left = tx * side;
                let top = ty * side;
                let ix0 = (clipped.x0.max(left) - left) as usize;
                let iy0 = (clipped.y0.max(top) - top) as usize;
                let ix1 = (clipped.x1.min(left + side) - left) as usize;
                let iy1 = (clipped.y1.min(top + side) - top) as usize;
                if ix0 == 0 && iy0 == 0 && ix1 == TILE_SIZE && iy1 == TILE_SIZE {
                    let shared = full_tile.get_or_insert_with(|| Arc::new(vec![255u8; MASK_TILE_LEN]));
                    tiles.insert((tx, ty), Arc::clone(shared));
                } else {
                    let mut buf = vec![0u8; MASK_TILE_LEN];
                    for y in iy0..iy1 {
                        buf[y * TILE_SIZE + ix0..y * TILE_SIZE + ix1].fill(255);
                    }
                    tiles.insert((tx, ty), Arc::new(buf));
                }
            }
        }
        Self { tiles, bounds: Some(clipped), ..Self::default() }
    }

    /// Elliptical selection inscribed in `rect`, clipped to canvas bounds `size`.
    pub fn ellipse(rect: PixelRect, size: PixelSize) -> Self {
        Self::ellipse_ex(rect, size, true)
    }

    pub fn ellipse_ex(rect: PixelRect, size: PixelSize, anti_alias: bool) -> Self {
        let clipped = rect.intersect(&PixelRect::from_size(size));
        if clipped.is_empty() {
            return Self::empty();
        }
        let cx = (f64::from(rect.x0) + f64::from(rect.x1)) * 0.5;
        let cy = (f64::from(rect.y0) + f64::from(rect.y1)) * 0.5;
        let rx = (f64::from(rect.width()) * 0.5).max(0.5);
        let ry = (f64::from(rect.height()) * 0.5).max(0.5);
        let inv_rx = 1.0 / rx;
        let inv_ry = 1.0 / ry;
        let side = TILE_SIZE as i32;
        let tx0 = clipped.x0.div_euclid(side);
        let ty0 = clipped.y0.div_euclid(side);
        let tx1 = (clipped.x1 - 1).div_euclid(side);
        let ty1 = (clipped.y1 - 1).div_euclid(side);

        let mut tiles = BTreeMap::new();
        let mut tight = PixelRect::EMPTY;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let left = tx * side;
                let top = ty * side;
                let ix0 = (clipped.x0.max(left) - left) as usize;
                let iy0 = (clipped.y0.max(top) - top) as usize;
                let ix1 = (clipped.x1.min(left + side) - left) as usize;
                let iy1 = (clipped.y1.min(top + side) - top) as usize;
                let mut buf = vec![0u8; MASK_TILE_LEN];
                let mut any = false;
                for ly in iy0..iy1 {
                    let wy = top + ly as i32;
                    for lx in ix0..ix1 {
                        let wx = left + lx as i32;
                        let a = ellipse_pixel_coverage(wx, wy, cx, cy, inv_rx, inv_ry, anti_alias);
                        if a > 0 {
                            buf[ly * TILE_SIZE + lx] = a;
                            tight = tight.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
                            any = true;
                        }
                    }
                }
                if any {
                    tiles.insert((tx, ty), Arc::new(buf));
                }
            }
        }
        Self { tiles, bounds: (!tight.is_empty()).then_some(tight), ..Default::default() }
    }

    /// Translates this selection mask by `(dx, dy)` and clips to canvas `size`.
    pub fn translated(&self, dx: i32, dy: i32, size: PixelSize) -> Self {
        if self.is_empty() || size.width == 0 || size.height == 0 {
            return Self::empty();
        }
        let canvas = PixelRect::from_size(size);
        if dx == 0
            && dy == 0
            && self
                .bounds
                .is_some_and(|b| canvas.x0 <= b.x0 && canvas.y0 <= b.y0 && b.x1 <= canvas.x1 && b.y1 <= canvas.y1)
        {
            return self.clone();
        }
        let side = TILE_SIZE as i32;
        let td_x = dx.div_euclid(side);
        let td_y = dy.div_euclid(side);
        let ox = dx.rem_euclid(side) as usize;
        let oy = dy.rem_euclid(side) as usize;

        let mut dst_coords = BTreeSet::new();
        for &(tx, ty) in self.tiles.keys() {
            for dy_t in 0..=usize::from(oy != 0) {
                for dx_t in 0..=usize::from(ox != 0) {
                    let dtx = tx + td_x + dx_t as i32;
                    let dty = ty + td_y + dy_t as i32;
                    let r = PixelRect::new(dtx * side, dty * side, (dtx + 1) * side, (dty + 1) * side);
                    if !r.intersect(&canvas).is_empty() {
                        dst_coords.insert((dtx, dty));
                    }
                }
            }
        }

        let mut out = BTreeMap::new();
        let mut tight = PixelRect::EMPTY;
        for (dtx, dty) in dst_coords {
            let mut buf = vec![0u8; MASK_TILE_LEN];
            blit_shifted_sel_tile(&self.tiles, &mut buf, (dtx, dty), (td_x, td_y), (ox, oy));
            let clipped = PixelRect::new(dtx * side, dty * side, (dtx + 1) * side, (dty + 1) * side).intersect(&canvas);
            if let Some(tile_tight) = clip_sel_tile(&mut buf, dtx * side, dty * side, clipped) {
                tight = tight.union(&tile_tight);
                out.insert((dtx, dty), Arc::new(buf));
            }
        }
        Self { tiles: out, bounds: (!tight.is_empty()).then_some(tight), ..Default::default() }
    }

    /// Builds a coverage mask from normalized `0.0..=1.0` row-major canvas values (`size`).
    pub fn from_coverage(cov: &[f32], size: PixelSize) -> Self {
        let w = size.width as usize;
        let h = size.height as usize;
        if w == 0 || h == 0 || cov.len() < w * h {
            return Self::empty();
        }
        let mut tiles = BTreeMap::new();
        let mut tight = PixelRect::EMPTY;
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let a = (cov[row + x].clamp(0.0, 1.0) * 255.0).round() as u8;
                if a == 0 {
                    continue;
                }
                let wx = x as i32;
                let wy = y as i32;
                let tx = wx.div_euclid(TILE_SIZE as i32);
                let ty = wy.div_euclid(TILE_SIZE as i32);
                let lx = wx.rem_euclid(TILE_SIZE as i32) as usize;
                let ly = wy.rem_euclid(TILE_SIZE as i32) as usize;
                let entry = tiles.entry((tx, ty)).or_insert_with(|| Arc::new(vec![0u8; MASK_TILE_LEN]));
                Arc::make_mut(entry)[ly * TILE_SIZE + lx] = a;
                tight = tight.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
            }
        }
        Self { tiles, bounds: (!tight.is_empty()).then_some(tight), ..Default::default() }
    }

    /// Inverts selection coverage across `0..size.width x 0..size.height`.
    pub fn invert(&self, size: PixelSize) -> Self {
        let w = size.width as i32;
        let h = size.height as i32;
        let side = TILE_SIZE as i32;
        let tx1 = (w - 1).max(0).div_euclid(side);
        let ty1 = (h - 1).max(0).div_euclid(side);

        let mut out_tiles = BTreeMap::new();
        let mut tight = PixelRect::EMPTY;
        for ty in 0..=ty1 {
            for tx in 0..=tx1 {
                let left = tx * side;
                let top = ty * side;
                let ix1 = (left + side).min(w);
                let iy1 = (top + side).min(h);
                if left >= ix1 || top >= iy1 {
                    continue;
                }
                let src_tile = self.tiles.get(&(tx, ty));
                let mut buf = vec![0u8; MASK_TILE_LEN];
                let mut tile_rect = PixelRect::EMPTY;
                for wy in top..iy1 {
                    let ly = (wy - top) as usize;
                    for wx in left..ix1 {
                        let lx = (wx - left) as usize;
                        let cur = src_tile.map_or(0, |t| t[ly * TILE_SIZE + lx]);
                        let inv = 255u8.saturating_sub(cur);
                        if inv > 0 {
                            buf[ly * TILE_SIZE + lx] = inv;
                            tile_rect = tile_rect.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
                        }
                    }
                }
                if !tile_rect.is_empty() {
                    tight = tight.union(&tile_rect);
                    out_tiles.insert((tx, ty), Arc::new(buf));
                }
            }
        }
        Self { tiles: out_tiles, bounds: (!tight.is_empty()).then_some(tight), ..Default::default() }
    }

    /// Combines two masks using `op` (`Replace`, `Add`, `Subtract`).
    pub fn combine(&self, incoming: &Self, op: SelectOp, size: PixelSize) -> Self {
        match op {
            SelectOp::Replace => incoming.clone(),
            SelectOp::Add => combine_masks(self, incoming, size, false),
            SelectOp::Subtract => combine_masks(self, incoming, size, true),
            SelectOp::Intersect => self.intersect_with(incoming, size),
        }
    }

    /// Returns shared normalized contours for rendering until selection coverage changes.
    pub fn outline_uv(&self, size: PixelSize) -> Arc<OutlineRuns> {
        let build = || {
            let width = size.width.max(1) as f32;
            let height = size.height.max(1) as f32;
            let mut runs = self.outline_runs(size, usize::MAX).unwrap_or_default();
            for (a, b) in &mut runs {
                *a = [a[0] / width, a[1] / height];
                *b = [b[0] / width, b[1] / height];
            }
            Arc::new(runs)
        };
        let (cached_size, runs) = self.contour.get_or_init(|| (size, build()));
        if *cached_size == size { Arc::clone(runs) } else { build() }
    }

    /// Extracts coalesced horizontal/vertical document-space boundary edge segments (`([x0, y0], [x1, y1])`)
    /// for crisp zoom-invariant marching-ants rendering. Returns `None` if empty or too fragmented (`> 8192` runs).
    pub fn extract_outline_runs(&self, size: PixelSize) -> Option<Vec<([f32; 2], [f32; 2])>> {
        self.outline_runs(size, 8_192)
    }

    pub(crate) fn outline_runs(&self, size: PixelSize, max_runs: usize) -> Option<Vec<([f32; 2], [f32; 2])>> {
        let bounds = self.bounds?.intersect(&PixelRect::from_size(size));
        if bounds.is_empty() {
            return None;
        }
        // Copy the sparse mask into a dense, row-major coverage buffer over `bounds`
        // (with a 1 px zero border) so the inner edge scan performs a single contiguous
        // byte load instead of six `BTreeMap` lookups per pixel. The buffer is assembled
        // once per `256x256` tile with row-slice copies.
        let stride = bounds.width() as usize + 2;
        let mut coverage = vec![0u8; stride * (bounds.height() as usize + 2)];
        let side = TILE_SIZE as i32;
        let tx0 = bounds.x0.div_euclid(side);
        let ty0 = bounds.y0.div_euclid(side);
        let tx1 = (bounds.x1 - 1).div_euclid(side);
        let ty1 = (bounds.y1 - 1).div_euclid(side);
        for ty in ty0..=ty1 {
            let tile_top = ty * side;
            for tx in tx0..=tx1 {
                let Some(tile) = self.tiles.get(&(tx, ty)) else {
                    continue;
                };
                let tile_left = tx * side;
                let x0 = tile_left.max(bounds.x0);
                let x1 = (tile_left + side).min(bounds.x1);
                let y0 = tile_top.max(bounds.y0);
                let y1 = (tile_top + side).min(bounds.y1);
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let cols = (x1 - x0) as usize;
                let src_x = (x0 - tile_left) as usize;
                let dst_x = (x0 - bounds.x0) as usize + 1;
                for wy in y0..y1 {
                    let src = (wy - tile_top) as usize * TILE_SIZE + src_x;
                    let dst = (wy - bounds.y0 + 1) as usize * stride + dst_x;
                    coverage[dst..dst + cols].copy_from_slice(&tile[src..src + cols]);
                }
            }
        }
        let covered = |wx: i32, wy: i32| -> bool {
            let lx = (wx - bounds.x0 + 1) as usize;
            let ly = (wy - bounds.y0 + 1) as usize;
            coverage[ly * stride + lx] > 0
        };
        let mut runs = Vec::new();

        // Coalesce horizontal top & bottom edges row by row.
        for wy in bounds.y0..bounds.y1 {
            let mut top_start: Option<i32> = None;
            let mut bot_start: Option<i32> = None;
            for wx in bounds.x0..=bounds.x1 {
                let inside = wx < bounds.x1 && covered(wx, wy);
                let top_edge = inside && (wy == 0 || !covered(wx, wy - 1));
                let bot_edge = inside && (wy + 1 == size.height as i32 || !covered(wx, wy + 1));

                if top_edge {
                    if top_start.is_none() {
                        top_start = Some(wx);
                    }
                } else if let Some(x0) = top_start.take() {
                    runs.push(([x0 as f32, wy as f32], [wx as f32, wy as f32]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }

                if bot_edge {
                    if bot_start.is_none() {
                        bot_start = Some(wx);
                    }
                } else if let Some(x0) = bot_start.take() {
                    let y1 = (wy + 1) as f32;
                    runs.push(([x0 as f32, y1], [wx as f32, y1]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }
            }
        }

        // Coalesce vertical left & right edges column by column.
        for wx in bounds.x0..bounds.x1 {
            let mut left_start: Option<i32> = None;
            let mut right_start: Option<i32> = None;
            for wy in bounds.y0..=bounds.y1 {
                let inside = wy < bounds.y1 && covered(wx, wy);
                let left_edge = inside && (wx == 0 || !covered(wx - 1, wy));
                let right_edge = inside && (wx + 1 == size.width as i32 || !covered(wx + 1, wy));

                if left_edge {
                    if left_start.is_none() {
                        left_start = Some(wy);
                    }
                } else if let Some(y0) = left_start.take() {
                    runs.push(([wx as f32, y0 as f32], [wx as f32, wy as f32]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }

                if right_edge {
                    if right_start.is_none() {
                        right_start = Some(wy);
                    }
                } else if let Some(y0) = right_start.take() {
                    let x1 = (wx + 1) as f32;
                    runs.push(([x1, y0 as f32], [x1, wy as f32]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }
            }
        }

        (!runs.is_empty()).then_some(runs)
    }

    /// Builds an alternating light/dark border contour overlay (`width x height` RGBA8) for GUI preview.
    pub fn build_outline_rgba8(&self, size: PixelSize) -> Option<Vec<u8>> {
        let bounds = self.bounds?.intersect(&PixelRect::from_size(size));
        if bounds.is_empty() {
            return None;
        }
        let w = size.width as usize;
        let h = size.height as usize;
        let mut rgba = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
        let y0 = (bounds.y0 - 1).max(0);
        let y1 = (bounds.y1 + 1).min(size.height as i32);
        let x0 = (bounds.x0 - 1).max(0);
        let x1 = (bounds.x1 + 1).min(size.width as i32);

        for wy in y0..y1 {
            for wx in x0..x1 {
                let inside = self.byte_at(wx, wy) > 0;
                if !inside {
                    continue;
                }
                let is_edge = wx == 0
                    || wy == 0
                    || wx + 1 == size.width as i32
                    || wy + 1 == size.height as i32
                    || self.byte_at(wx - 1, wy) == 0
                    || self.byte_at(wx + 1, wy) == 0
                    || self.byte_at(wx, wy - 1) == 0
                    || self.byte_at(wx, wy + 1) == 0;
                if is_edge {
                    let stripe = ((wx + wy).div_euclid(4) & 1) == 0;
                    let px = if stripe { [255, 255, 255, 240] } else { [18, 20, 26, 240] };
                    let off = (wy as usize * w + wx as usize) * 4;
                    rgba[off..off + 4].copy_from_slice(&px);
                }
            }
        }
        Some(rgba)
    }
}

fn write_mask_span(tiles: &mut BTreeMap<(i32, i32), Arc<Vec<u8>>>, wy: i32, x0: i32, x1: i32, val: u8) {
    let side = TILE_SIZE as i32;
    let ty = wy.div_euclid(side);
    let ly = wy.rem_euclid(side) as usize;
    let tx0 = x0.div_euclid(side);
    let tx1 = (x1 - 1).div_euclid(side);
    for tx in tx0..=tx1 {
        let left = tx * side;
        let ix0 = (x0.max(left) - left) as usize;
        let ix1 = (x1.min(left + side) - left) as usize;
        let entry = tiles.entry((tx, ty)).or_insert_with(|| Arc::new(vec![0u8; MASK_TILE_LEN]));
        let buf = Arc::make_mut(entry);
        buf[ly * TILE_SIZE + ix0..ly * TILE_SIZE + ix1].fill(val);
    }
}

fn combine_masks(a: &SelectionMask, b: &SelectionMask, size: PixelSize, subtract: bool) -> SelectionMask {
    let domain = match (a.bounds, b.bounds) {
        (Some(ba), Some(bb)) if !subtract => ba.union(&bb),
        (Some(ba), _) => ba,
        (None, Some(bb)) if !subtract => bb,
        _ => return SelectionMask::empty(),
    }
    .intersect(&PixelRect::from_size(size));

    if domain.is_empty() {
        return SelectionMask::empty();
    }
    let mut tiles = BTreeMap::new();
    let mut tight = PixelRect::EMPTY;
    for wy in domain.y0..domain.y1 {
        for wx in domain.x0..domain.x1 {
            let va = a.byte_at(wx, wy);
            let vb = b.byte_at(wx, wy);
            let next = if subtract { va.saturating_sub(vb) } else { va.max(vb) };
            if next > 0 {
                write_mask_span(&mut tiles, wy, wx, wx + 1, next);
                tight = tight.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
            }
        }
    }
    SelectionMask { tiles, bounds: (!tight.is_empty()).then_some(tight), ..Default::default() }
}

fn blit_shifted_sel_tile(
    tiles: &BTreeMap<(i32, i32), Arc<Vec<u8>>>,
    dst: &mut [u8],
    dst_tile: (i32, i32),
    tile_delta: (i32, i32),
    sub_off: (usize, usize),
) {
    let (dtx, dty) = dst_tile;
    let (td_x, td_y) = tile_delta;
    let (ox, oy) = sub_off;
    let x_quads: [(i32, usize, usize, usize); 2] =
        [(dtx - td_x - 1, TILE_SIZE - ox, 0, ox), (dtx - td_x, 0, ox, TILE_SIZE - ox)];
    let y_quads: [(i32, usize, usize, usize); 2] =
        [(dty - td_y - 1, TILE_SIZE - oy, 0, oy), (dty - td_y, 0, oy, TILE_SIZE - oy)];
    for &(stx, sx, dx, w) in &x_quads {
        if w == 0 {
            continue;
        }
        for &(sty, sy, dy, h) in &y_quads {
            if h == 0 {
                continue;
            }
            let Some(st) = tiles.get(&(stx, sty)) else {
                continue;
            };
            for r in 0..h {
                let s_off = (sy + r) * TILE_SIZE + sx;
                let d_off = (dy + r) * TILE_SIZE + dx;
                dst[d_off..d_off + w].copy_from_slice(&st[s_off..s_off + w]);
            }
        }
    }
}

fn clip_sel_tile(buf: &mut [u8], tile_left: i32, tile_top: i32, clip: PixelRect) -> Option<PixelRect> {
    let side = TILE_SIZE as i32;
    let ix0 = (clip.x0 - tile_left).clamp(0, side) as usize;
    let iy0 = (clip.y0 - tile_top).clamp(0, side) as usize;
    let ix1 = (clip.x1 - tile_left).clamp(0, side) as usize;
    let iy1 = (clip.y1 - tile_top).clamp(0, side) as usize;
    let mut tight = PixelRect::EMPTY;
    for ly in 0..TILE_SIZE {
        let row_off = ly * TILE_SIZE;
        if ly < iy0 || ly >= iy1 {
            buf[row_off..row_off + TILE_SIZE].fill(0);
            continue;
        }
        if ix0 > 0 {
            buf[row_off..row_off + ix0].fill(0);
        }
        if ix1 < TILE_SIZE {
            buf[row_off + ix1..row_off + TILE_SIZE].fill(0);
        }
        let row = &buf[row_off + ix0..row_off + ix1];
        if let (Some(a), Some(b)) = (row.iter().position(|&v| v > 0), row.iter().rposition(|&v| v > 0)) {
            let wy = tile_top + ly as i32;
            tight = tight.union(&PixelRect::new(
                tile_left + (ix0 + a) as i32,
                wy,
                tile_left + (ix0 + b) as i32 + 1,
                wy + 1,
            ));
        }
    }
    (!tight.is_empty()).then_some(tight)
}

fn ellipse_pixel_coverage(wx: i32, wy: i32, cx: f64, cy: f64, inv_rx: f64, inv_ry: f64, anti_alias: bool) -> u8 {
    if !anti_alias {
        let dx = (f64::from(wx) + 0.5 - cx) * inv_rx;
        let dy = (f64::from(wy) + 0.5 - cy) * inv_ry;
        return if dx * dx + dy * dy <= 1.0 { 255 } else { 0 };
    }
    let mut hits = 0u32;
    for sy in 0..4 {
        let dy = (f64::from(wy) + (f64::from(sy) + 0.5) * 0.25 - cy) * inv_ry;
        let dy2 = dy * dy;
        for sx in 0..4 {
            let dx = (f64::from(wx) + (f64::from(sx) + 0.5) * 0.25 - cx) * inv_rx;
            if dx * dx + dy2 <= 1.0 {
                hits += 1;
            }
        }
    }
    ((hits * 255 + 8) / 16) as u8
}

#[cfg(test)]
mod tests {
    use super::{PixelRect, PixelSize, SelectOp, SelectionMask};

    #[test]
    fn selection_rect_invert_polygon_and_outline_work() {
        let size = PixelSize { width: 64, height: 64 };
        let rect = SelectionMask::rect(PixelRect::new(10, 10, 30, 30), size);
        assert_eq!(rect.byte_at(15, 15), 255);
        assert_eq!(rect.byte_at(5, 5), 0);

        let ell = SelectionMask::ellipse(PixelRect::new(10, 10, 30, 30), size);
        assert_eq!(ell.byte_at(20, 20), 255);
        assert_eq!(ell.byte_at(10, 10), 0);

        let inv = rect.invert(size);
        assert_eq!(inv.byte_at(15, 15), 0);
        assert_eq!(inv.byte_at(5, 5), 255);

        let extra = SelectionMask::rect(PixelRect::new(25, 25, 45, 45), size);
        let added = rect.combine(&extra, SelectOp::Add, size);
        assert_eq!(added.byte_at(40, 40), 255);
        assert_eq!(added.byte_at(15, 15), 255);

        let tri = SelectionMask::polygon(&[[8.0, 8.0], [50.0, 8.0], [30.0, 48.0]], size);
        assert_eq!(tri.byte_at(28, 16), 255);
        assert_eq!(tri.byte_at(4, 4), 0);
        assert!(tri.build_outline_rgba8(size).is_some());
        assert_eq!(rect.extract_outline_runs(size).map(|r| r.len()), Some(4));
        assert!(tri.extract_outline_runs(size).is_some_and(|r| r.len() >= 6));
    }

    /// Original per-pixel `byte_at` scan, kept as the bit-for-bit reference for the
    /// dense tile-based fast path.
    fn reference_outline_runs(
        mask: &SelectionMask,
        size: PixelSize,
        max_runs: usize,
    ) -> Option<Vec<([f32; 2], [f32; 2])>> {
        let bounds = mask.bounds?.intersect(&PixelRect::from_size(size));
        if bounds.is_empty() {
            return None;
        }
        let mut runs = Vec::new();
        for wy in bounds.y0..bounds.y1 {
            let mut top_start: Option<i32> = None;
            let mut bot_start: Option<i32> = None;
            for wx in bounds.x0..=bounds.x1 {
                let inside = wx < bounds.x1 && mask.byte_at(wx, wy) > 0;
                let top_edge = inside && (wy == 0 || mask.byte_at(wx, wy - 1) == 0);
                let bot_edge = inside && (wy + 1 == size.height as i32 || mask.byte_at(wx, wy + 1) == 0);
                if top_edge {
                    if top_start.is_none() {
                        top_start = Some(wx);
                    }
                } else if let Some(x0) = top_start.take() {
                    runs.push(([x0 as f32, wy as f32], [wx as f32, wy as f32]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }
                if bot_edge {
                    if bot_start.is_none() {
                        bot_start = Some(wx);
                    }
                } else if let Some(x0) = bot_start.take() {
                    let y1 = (wy + 1) as f32;
                    runs.push(([x0 as f32, y1], [wx as f32, y1]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }
            }
        }
        for wx in bounds.x0..bounds.x1 {
            let mut left_start: Option<i32> = None;
            let mut right_start: Option<i32> = None;
            for wy in bounds.y0..=bounds.y1 {
                let inside = wy < bounds.y1 && mask.byte_at(wx, wy) > 0;
                let left_edge = inside && (wx == 0 || mask.byte_at(wx - 1, wy) == 0);
                let right_edge = inside && (wx + 1 == size.width as i32 || mask.byte_at(wx + 1, wy) == 0);
                if left_edge {
                    if left_start.is_none() {
                        left_start = Some(wy);
                    }
                } else if let Some(y0) = left_start.take() {
                    runs.push(([wx as f32, y0 as f32], [wx as f32, wy as f32]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }
                if right_edge {
                    if right_start.is_none() {
                        right_start = Some(wy);
                    }
                } else if let Some(y0) = right_start.take() {
                    let x1 = (wx + 1) as f32;
                    runs.push(([x1, y0 as f32], [x1, wy as f32]));
                    if runs.len() > max_runs {
                        return None;
                    }
                }
            }
        }
        (!runs.is_empty()).then_some(runs)
    }

    #[test]
    fn tile_based_outline_runs_matches_byte_at_reference() {
        let size = PixelSize { width: 640, height: 512 };
        let rect = SelectionMask::rect(PixelRect::new(10, 10, 300, 200), size);
        let multi_tile = SelectionMask::rect(PixelRect::new(100, 80, 500, 400), size);
        let ellipse = SelectionMask::ellipse(PixelRect::new(30, 20, 400, 380), size);
        let triangle = SelectionMask::polygon(&[[8.0, 8.0], [600.0, 40.0], [120.0, 480.0]], size);
        let hole = SelectionMask::rect(PixelRect::new(0, 0, 640, 512), size).combine(
            &SelectionMask::rect(PixelRect::new(64, 64, 200, 180), size),
            SelectOp::Subtract,
            size,
        );
        let edge = SelectionMask::rect(PixelRect::new(0, 0, 640, 512), size).combine(
            &SelectionMask::rect(PixelRect::new(500, 400, 640, 512), size),
            SelectOp::Subtract,
            size,
        );
        let irregular = SelectionMask::polygon(
            &[[5.0, 5.0], [320.0, 3.0], [330.0, 120.0], [200.0, 130.0], [210.0, 300.0], [2.0, 290.0]],
            size,
        );

        for mask in [rect, multi_tile, ellipse, triangle, hole, edge, irregular] {
            let fast = mask.outline_runs(size, usize::MAX);
            let reference = reference_outline_runs(&mask, size, usize::MAX);
            assert_eq!(fast, reference);
            assert_eq!(mask.outline_runs(size, 8_192), mask.extract_outline_runs(size));
        }

        let fragmented = SelectionMask::polygon(&[[8.0, 8.0], [600.0, 40.0], [120.0, 480.0]], size);
        assert_eq!(fragmented.outline_runs(size, 2), reference_outline_runs(&fragmented, size, 2));
    }
}
