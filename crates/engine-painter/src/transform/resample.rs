//! Tile-cached & fast-path resampling for [`TiledSurface`] and [`SelectionMask`] (`L2`, zero GUI).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::geom::{PixelRect, PixelSize};
use crate::selection::{MASK_TILE_LEN, SelectionMask};
use crate::surface::{TILE_BYTES, TILE_SIZE, TiledSurface};

use super::math::{Homography, TransformMatrix, TransformResample, is_valid_convex_quad};

const MAX_FLAT_TILE_SLOTS: u64 = 65_536;

/// Fast flat tile pointer cache over a sparse `256x256` tile map (with sparse fallback for huge gaps).
pub(super) struct TileLookup<'a> {
    min_tx: i32,
    min_ty: i32,
    cols: i32,
    rows: i32,
    pub(super) bounds_px: PixelRect,
    flat: Vec<Option<&'a [u8]>>,
    tiles: &'a BTreeMap<(i32, i32), Arc<Vec<u8>>>,
}

impl<'a> TileLookup<'a> {
    pub(super) fn new(tiles: &'a BTreeMap<(i32, i32), Arc<Vec<u8>>>) -> Self {
        let mut min_tx = i32::MAX;
        let mut min_ty = i32::MAX;
        let mut max_tx = i32::MIN;
        let mut max_ty = i32::MIN;
        for &(tx, ty) in tiles.keys() {
            min_tx = min_tx.min(tx);
            min_ty = min_ty.min(ty);
            max_tx = max_tx.max(tx);
            max_ty = max_ty.max(ty);
        }
        if min_tx > max_tx || min_ty > max_ty {
            return Self {
                min_tx: 0,
                min_ty: 0,
                cols: 0,
                rows: 0,
                bounds_px: PixelRect::EMPTY,
                flat: Vec::new(),
                tiles,
            };
        }
        let side = TILE_SIZE as i32;
        let bounds_px = PixelRect::new(
            min_tx.saturating_mul(side),
            min_ty.saturating_mul(side),
            max_tx.saturating_add(1).saturating_mul(side),
            max_ty.saturating_add(1).saturating_mul(side),
        );
        let cols = max_tx.saturating_sub(min_tx).saturating_add(1);
        let rows = max_ty.saturating_sub(min_ty).saturating_add(1);
        let area = (cols.max(0) as u64).saturating_mul(rows.max(0) as u64);
        let mut flat = Vec::new();
        if area > 0 && area <= MAX_FLAT_TILE_SLOTS {
            flat.resize(area as usize, None);
            for (&(tx, ty), buf) in tiles {
                let idx = ((ty - min_ty) * cols + (tx - min_tx)) as usize;
                if let Some(slot) = flat.get_mut(idx) {
                    *slot = Some(buf.as_slice());
                }
            }
        }
        Self { min_tx, min_ty, cols, rows, bounds_px, flat, tiles }
    }

    #[inline]
    fn tile(&self, tx: i32, ty: i32) -> Option<&'a [u8]> {
        if !self.flat.is_empty() {
            let rx = tx - self.min_tx;
            let ry = ty - self.min_ty;
            if rx < 0 || ry < 0 || rx >= self.cols || ry >= self.rows {
                return None;
            }
            return self.flat.get((ry * self.cols + rx) as usize).copied().flatten();
        }
        self.tiles.get(&(tx, ty)).map(|v| v.as_slice())
    }

    #[inline]
    fn rgba_at(&self, x: i32, y: i32) -> [u8; 4] {
        let Some(tile) = self.tile(x >> 8, y >> 8) else {
            return [0, 0, 0, 0];
        };
        let off = (((y & 255) as usize) * TILE_SIZE + ((x & 255) as usize)) * 4;
        [tile[off], tile[off + 1], tile[off + 2], tile[off + 3]]
    }

    #[inline]
    fn mask_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 {
            return 0;
        }
        let Some(tile) = self.tile(x >> 8, y >> 8) else {
            return 0;
        };
        tile[((y & 255) as usize) * TILE_SIZE + ((x & 255) as usize)]
    }
}

/// Inverse mapping representation evaluated along destination scanlines.
#[derive(Clone, Copy)]
enum InverseMapper {
    Affine { a: f64, b: f64, c: f64, d: f64, tx: f64, ty: f64 },
    Projective(Homography),
}

impl InverseMapper {
    fn from_matrix(matrix: TransformMatrix) -> Option<Self> {
        match matrix {
            TransformMatrix::Affine(affine) => {
                if affine.determinant().abs() < 1e-9 {
                    return None;
                }
                let coeffs = affine.inverse().as_coeffs();
                Some(Self::Affine {
                    a: coeffs[0],
                    b: coeffs[1],
                    c: coeffs[2],
                    d: coeffs[3],
                    tx: coeffs[4],
                    ty: coeffs[5],
                })
            }
            TransformMatrix::Projective(homography) => homography.invert().map(Self::Projective),
        }
    }

    #[inline]
    fn row_cursor(&self, dx0: f64, dy: f64) -> RowCursor {
        match *self {
            Self::Affine { a, b, c, d, tx, ty } => {
                RowCursor::Affine { sx: a * dx0 + c * dy + tx, sy: b * dx0 + d * dy + ty, step_x: a, step_y: b }
            }
            Self::Projective(h) => {
                let m = h.m;
                RowCursor::Projective {
                    hx: m[0] * dx0 + m[1] * dy + m[2],
                    hy: m[3] * dx0 + m[4] * dy + m[5],
                    hw: m[6] * dx0 + m[7] * dy + m[8],
                    step_x: m[0],
                    step_y: m[3],
                    step_w: m[6],
                }
            }
        }
    }
}

enum RowCursor {
    Affine { sx: f64, sy: f64, step_x: f64, step_y: f64 },
    Projective { hx: f64, hy: f64, hw: f64, step_x: f64, step_y: f64, step_w: f64 },
}

impl RowCursor {
    #[inline]
    fn next_sample_point(&mut self) -> Option<[f64; 2]> {
        match self {
            Self::Affine { sx, sy, step_x, step_y } => {
                let pt = [*sx, *sy];
                *sx += *step_x;
                *sy += *step_y;
                Some(pt)
            }
            Self::Projective { hx, hy, hw, step_x, step_y, step_w } => {
                let w = *hw;
                let x = *hx;
                let y = *hy;
                *hx += *step_x;
                *hy += *step_y;
                *hw += *step_w;
                if w <= 1e-9 || !w.is_finite() {
                    return None;
                }
                let sx = x / w;
                let sy = y / w;
                (sx.is_finite() && sy.is_finite()).then_some([sx, sy])
            }
        }
    }
}

/// Computes the destination corners and clipped integer bounding rect for `matrix` applied to `src_bounds`.
fn prepare_dest_and_inverse(
    src_bounds: [f64; 4],
    matrix: TransformMatrix,
    pad: i32,
    clip: PixelRect,
) -> Option<(PixelRect, InverseMapper)> {
    let [x0, y0, x1, y1] = src_bounds;
    let src_corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let mut dst_corners = [[0.0; 2]; 4];
    for (dst, &p) in dst_corners.iter_mut().zip(&src_corners) {
        *dst = matrix.apply_point(p)?;
    }
    if matches!(matrix, TransformMatrix::Projective(_)) && !is_valid_convex_quad(dst_corners) {
        return None;
    }

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for [cx, cy] in dst_corners {
        min_x = min_x.min(cx);
        min_y = min_y.min(cy);
        max_x = max_x.max(cx);
        max_y = max_y.max(cy);
    }
    let rect = PixelRect::new(
        (min_x.floor() as i32).saturating_sub(pad),
        (min_y.floor() as i32).saturating_sub(pad),
        (max_x.ceil() as i32).saturating_add(pad),
        (max_y.ceil() as i32).saturating_add(pad),
    );
    let dest = rect.intersect(&clip);
    if dest.is_empty() {
        return None;
    }
    let inv = InverseMapper::from_matrix(matrix)?;
    Some((dest, inv))
}

#[inline]
pub(super) const fn resample_pad(resample: TransformResample) -> i32 {
    match resample {
        TransformResample::Nearest => 1,
        TransformResample::Bilinear => 1,
        TransformResample::Bicubic => 2,
    }
}

/// Transforms a [`TiledSurface`] by [`TransformMatrix`] using Nearest, Bilinear, or Bicubic resampling.
pub fn transform_surface_matrix(
    src: &TiledSurface,
    src_bounds: [f64; 4],
    matrix: TransformMatrix,
    clip: PixelRect,
    resample: TransformResample,
) -> TiledSurface {
    if src.is_empty() || clip.is_empty() {
        return TiledSurface::empty();
    }
    if let Some((dx, dy)) = matrix.integer_translation() {
        return src.translated(dx, dy, Some(clip));
    }
    let pad = resample_pad(resample);
    let Some((dest, inv)) = prepare_dest_and_inverse(src_bounds, matrix, pad, clip) else {
        return TiledSurface::empty();
    };

    let grid = TileLookup::new(src.tiles());
    let sx_min = f64::from(grid.bounds_px.x0 - pad);
    let sy_min = f64::from(grid.bounds_px.y0 - pad);
    let sx_max = f64::from(grid.bounds_px.x1 + pad);
    let sy_max = f64::from(grid.bounds_px.y1 + pad);

    let side = TILE_SIZE as i32;
    let tx0 = dest.x0.div_euclid(side);
    let ty0 = dest.y0.div_euclid(side);
    let tx1 = (dest.x1 - 1).div_euclid(side);
    let ty1 = (dest.y1 - 1).div_euclid(side);

    let mut out = TiledSurface::empty();
    let mut scratch = vec![0u8; TILE_BYTES];

    for dty in ty0..=ty1 {
        let tile_top = dty * side;
        let wy0 = dest.y0.max(tile_top);
        let wy1 = dest.y1.min(tile_top + side);
        for dtx in tx0..=tx1 {
            let tile_left = dtx * side;
            let wx0 = dest.x0.max(tile_left);
            let wx1 = dest.x1.min(tile_left + side);
            let dx0 = f64::from(wx0) + 0.5;
            let lx0 = (wx0 - tile_left) as usize;
            let cols = (wx1 - wx0) as usize;
            let mut any_nonzero = false;

            for wy in wy0..wy1 {
                let ly = (wy - tile_top) as usize;
                let row_base = (ly * TILE_SIZE + lx0) * 4;
                let mut cursor = inv.row_cursor(dx0, f64::from(wy) + 0.5);
                for lx_off in 0..cols {
                    let Some([spx, spy]) = cursor.next_sample_point() else {
                        continue;
                    };
                    if spx < sx_min || spx > sx_max || spy < sy_min || spy > sy_max {
                        continue;
                    }
                    let px = sample_rgba(&grid, spx, spy, resample);
                    if px[3] != 0 {
                        let off = row_base + lx_off * 4;
                        scratch[off..off + 4].copy_from_slice(&px);
                        any_nonzero = true;
                    }
                }
            }
            if any_nonzero {
                let filled = std::mem::replace(&mut scratch, vec![0u8; TILE_BYTES]);
                out.set_tile(dtx, dty, Some(Arc::new(filled)));
            }
        }
    }
    out
}

/// Transforms a [`SelectionMask`] by [`TransformMatrix`] using Nearest, Bilinear, or Bicubic resampling.
pub fn transform_selection_mask_matrix(
    src: &SelectionMask,
    src_bounds: [f64; 4],
    matrix: TransformMatrix,
    doc_size: PixelSize,
    resample: TransformResample,
) -> SelectionMask {
    let clip = PixelRect::from_size(doc_size);
    if src.is_empty() || clip.is_empty() {
        return SelectionMask::empty();
    }
    if let Some((dx, dy)) = matrix.integer_translation() {
        return translate_selection_mask_fast(src, dx, dy, clip);
    }
    let pad = resample_pad(resample);
    let Some((dest, inv)) = prepare_dest_and_inverse(src_bounds, matrix, pad, clip) else {
        return SelectionMask::empty();
    };

    let grid = TileLookup::new(&src.tiles);
    let sx_min = f64::from(grid.bounds_px.x0 - pad);
    let sy_min = f64::from(grid.bounds_px.y0 - pad);
    let sx_max = f64::from(grid.bounds_px.x1 + pad);
    let sy_max = f64::from(grid.bounds_px.y1 + pad);

    let side = TILE_SIZE as i32;
    let tx0 = dest.x0.div_euclid(side);
    let ty0 = dest.y0.div_euclid(side);
    let tx1 = (dest.x1 - 1).div_euclid(side);
    let ty1 = (dest.y1 - 1).div_euclid(side);

    let mut tiles: BTreeMap<(i32, i32), Arc<Vec<u8>>> = BTreeMap::new();
    let mut scratch = vec![0u8; MASK_TILE_LEN];
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    for dty in ty0..=ty1 {
        let tile_top = dty * side;
        let wy0 = dest.y0.max(tile_top);
        let wy1 = dest.y1.min(tile_top + side);
        for dtx in tx0..=tx1 {
            let tile_left = dtx * side;
            let wx0 = dest.x0.max(tile_left);
            let wx1 = dest.x1.min(tile_left + side);
            let dx0 = f64::from(wx0) + 0.5;
            let lx0 = (wx0 - tile_left) as usize;
            let cols = (wx1 - wx0) as usize;
            let mut any_nonzero = false;

            for wy in wy0..wy1 {
                let ly = (wy - tile_top) as usize;
                let row_base = ly * TILE_SIZE + lx0;
                let mut cursor = inv.row_cursor(dx0, f64::from(wy) + 0.5);
                for lx_off in 0..cols {
                    let Some([spx, spy]) = cursor.next_sample_point() else {
                        continue;
                    };
                    if spx < sx_min || spx > sx_max || spy < sy_min || spy > sy_max {
                        continue;
                    }
                    let val = sample_mask(&grid, spx, spy, resample);
                    if val != 0 {
                        scratch[row_base + lx_off] = val;
                        let wx = wx0 + lx_off as i32;
                        min_x = min_x.min(wx);
                        min_y = min_y.min(wy);
                        max_x = max_x.max(wx + 1);
                        max_y = max_y.max(wy + 1);
                        any_nonzero = true;
                    }
                }
            }
            if any_nonzero {
                let filled = std::mem::replace(&mut scratch, vec![0u8; MASK_TILE_LEN]);
                tiles.insert((dtx, dty), Arc::new(filled));
            }
        }
    }
    let bounds = (min_x < max_x && min_y < max_y).then(|| PixelRect::new(min_x, min_y, max_x, max_y));
    SelectionMask { tiles, bounds, ..Default::default() }
}

/// Fast O(tiles) integer translation for [`SelectionMask`] clipped to `clip`.
fn translate_selection_mask_fast(src: &SelectionMask, dx: i32, dy: i32, clip: PixelRect) -> SelectionMask {
    let side = TILE_SIZE as i32;
    let td_x = dx.div_euclid(side);
    let td_y = dy.div_euclid(side);
    let ox = dx.rem_euclid(side) as usize;
    let oy = dy.rem_euclid(side) as usize;

    let mut dst_coords = BTreeSet::new();
    for &(tx, ty) in src.tiles.keys() {
        let x_span = if ox == 0 { 0..=0 } else { 0..=1 };
        let y_span = if oy == 0 { 0..=0 } else { 0..=1 };
        for dy_t in y_span {
            for dx_t in x_span.clone() {
                let dtx = tx + td_x + dx_t;
                let dty = ty + td_y + dy_t;
                let r = PixelRect::new(dtx * side, dty * side, (dtx + 1) * side, (dty + 1) * side);
                if !r.intersect(&clip).is_empty() {
                    dst_coords.insert((dtx, dty));
                }
            }
        }
    }

    let mut out = BTreeMap::new();
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let x_quads: [(i32, usize, usize, usize); 2] = [(td_x + 1, TILE_SIZE - ox, 0, ox), (td_x, 0, ox, TILE_SIZE - ox)];
    let y_quads: [(i32, usize, usize, usize); 2] = [(td_y + 1, TILE_SIZE - oy, 0, oy), (td_y, 0, oy, TILE_SIZE - oy)];

    for (dtx, dty) in dst_coords {
        let mut buf = vec![0u8; MASK_TILE_LEN];
        for &(tx_off, sx, dx_l, w) in &x_quads {
            if w == 0 {
                continue;
            }
            for &(ty_off, sy, dy_l, h) in &y_quads {
                if h == 0 {
                    continue;
                }
                let Some(st) = src.tiles.get(&(dtx - tx_off, dty - ty_off)) else {
                    continue;
                };
                for r in 0..h {
                    let s_off = (sy + r) * TILE_SIZE + sx;
                    let d_off = (dy_l + r) * TILE_SIZE + dx_l;
                    buf[d_off..d_off + w].copy_from_slice(&st[s_off..s_off + w]);
                }
            }
        }
        if let Some(tile_tight) = clip_and_measure_mask_tile(&mut buf, dtx * side, dty * side, clip) {
            min_x = min_x.min(tile_tight.x0);
            min_y = min_y.min(tile_tight.y0);
            max_x = max_x.max(tile_tight.x1);
            max_y = max_y.max(tile_tight.y1);
            out.insert((dtx, dty), Arc::new(buf));
        }
    }
    let bounds = (min_x < max_x && min_y < max_y).then(|| PixelRect::new(min_x, min_y, max_x, max_y));
    SelectionMask { tiles: out, bounds, ..Default::default() }
}

fn clip_and_measure_mask_tile(buf: &mut [u8], tile_left: i32, tile_top: i32, clip: PixelRect) -> Option<PixelRect> {
    let side = TILE_SIZE as i32;
    let ix0 = (clip.x0 - tile_left).clamp(0, side) as usize;
    let iy0 = (clip.y0 - tile_top).clamp(0, side) as usize;
    let ix1 = (clip.x1 - tile_left).clamp(0, side) as usize;
    let iy1 = (clip.y1 - tile_top).clamp(0, side) as usize;
    let mut min_lx = TILE_SIZE;
    let mut min_ly = TILE_SIZE;
    let mut max_lx = 0usize;
    let mut max_ly = 0usize;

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
        if let Some(first) = row.iter().position(|&v| v != 0)
            && let Some(last) = row.iter().rposition(|&v| v != 0)
        {
            min_lx = min_lx.min(ix0 + first);
            max_lx = max_lx.max(ix0 + last + 1);
            min_ly = min_ly.min(ly);
            max_ly = max_ly.max(ly + 1);
        }
    }
    (min_lx < max_lx && min_ly < max_ly).then(|| {
        PixelRect::new(
            tile_left + min_lx as i32,
            tile_top + min_ly as i32,
            tile_left + max_lx as i32,
            tile_top + max_ly as i32,
        )
    })
}

#[inline]
pub(super) fn sample_rgba(grid: &TileLookup<'_>, spx: f64, spy: f64, resample: TransformResample) -> [u8; 4] {
    match resample {
        TransformResample::Nearest => sample_rgba_nearest(grid, spx, spy),
        TransformResample::Bilinear => sample_rgba_bilinear(grid, spx - 0.5, spy - 0.5),
        TransformResample::Bicubic => sample_rgba_bicubic(grid, spx - 0.5, spy - 0.5),
    }
}

#[inline]
pub(super) fn sample_mask(grid: &TileLookup<'_>, spx: f64, spy: f64, resample: TransformResample) -> u8 {
    match resample {
        TransformResample::Nearest => grid.mask_at(spx.floor() as i32, spy.floor() as i32),
        TransformResample::Bilinear => sample_mask_bilinear(grid, spx - 0.5, spy - 0.5),
        TransformResample::Bicubic => sample_mask_bicubic(grid, spx - 0.5, spy - 0.5),
    }
}

#[inline]
fn sample_rgba_nearest(grid: &TileLookup<'_>, spx: f64, spy: f64) -> [u8; 4] {
    grid.rgba_at(spx.floor() as i32, spy.floor() as i32)
}

#[inline]
fn read_tile_rgba(tile: &[u8], off: usize) -> [u8; 4] {
    [tile[off], tile[off + 1], tile[off + 2], tile[off + 3]]
}

/// Premultiplied-alpha bilinear sampling at continuous pixel coordinate `(sx, sy)`.
fn sample_rgba_bilinear(grid: &TileLookup<'_>, sx: f64, sy: f64) -> [u8; 4] {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let tx = sx - f64::from(x0);
    let ty = sy - f64::from(y0);

    let (c00, c10, c01, c11) = if (x0 >> 8) == ((x0 + 1) >> 8) && (y0 >> 8) == ((y0 + 1) >> 8) {
        let Some(tile) = grid.tile(x0 >> 8, y0 >> 8) else {
            return [0, 0, 0, 0];
        };
        let lx = (x0 & 255) as usize;
        let ly = (y0 & 255) as usize;
        let off0 = (ly * TILE_SIZE + lx) * 4;
        let off1 = off0 + TILE_SIZE * 4;
        (
            read_tile_rgba(tile, off0),
            read_tile_rgba(tile, off0 + 4),
            read_tile_rgba(tile, off1),
            read_tile_rgba(tile, off1 + 4),
        )
    } else {
        (grid.rgba_at(x0, y0), grid.rgba_at(x0 + 1, y0), grid.rgba_at(x0, y0 + 1), grid.rgba_at(x0 + 1, y0 + 1))
    };
    if (c00[3] | c10[3] | c01[3] | c11[3]) == 0 {
        return [0, 0, 0, 0];
    }

    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;

    let mut pr = 0.0;
    let mut pg = 0.0;
    let mut pb = 0.0;
    let mut pa = 0.0;
    for (c, w) in [(c00, w00), (c10, w10), (c01, w01), (c11, w11)] {
        if c[3] != 0 {
            let a = f64::from(c[3]) / 255.0;
            let wa = w * a;
            pr += f64::from(c[0]) * wa;
            pg += f64::from(c[1]) * wa;
            pb += f64::from(c[2]) * wa;
            pa += wa;
        }
    }
    unpremultiply_rgba(pr, pg, pb, pa)
}

/// Catmull-Rom (`a = -0.5`) cubic interpolation kernel weight.
#[inline]
fn catmull_rom_weight(t: f64) -> f64 {
    let x = t.abs();
    if x <= 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

/// Premultiplied-alpha bicubic (Catmull-Rom 4x4) sampling with same-tile fast path.
fn sample_rgba_bicubic(grid: &TileLookup<'_>, sx: f64, sy: f64) -> [u8; 4] {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let same_tile = ((x0 - 1) >> 8) == ((x0 + 2) >> 8) && ((y0 - 1) >> 8) == ((y0 + 2) >> 8);
    let fast_tile = if same_tile {
        match grid.tile(x0 >> 8, y0 >> 8) {
            Some(t) => Some(t),
            None => return [0, 0, 0, 0],
        }
    } else {
        None
    };

    let fx = sx - f64::from(x0);
    let fy = sy - f64::from(y0);
    let wx = [
        catmull_rom_weight(fx + 1.0),
        catmull_rom_weight(fx),
        catmull_rom_weight(fx - 1.0),
        catmull_rom_weight(fx - 2.0),
    ];
    let wy = [
        catmull_rom_weight(fy + 1.0),
        catmull_rom_weight(fy),
        catmull_rom_weight(fy - 1.0),
        catmull_rom_weight(fy - 2.0),
    ];

    let mut pr = 0.0;
    let mut pg = 0.0;
    let mut pb = 0.0;
    let mut pa = 0.0;

    if let Some(tile) = fast_tile {
        let base_lx = ((x0 - 1) & 255) as usize;
        let base_ly = ((y0 - 1) & 255) as usize;
        for (j, &wj) in wy.iter().enumerate() {
            let row_off = ((base_ly + j) * TILE_SIZE + base_lx) * 4;
            for (i, &wi) in wx.iter().enumerate() {
                let off = row_off + i * 4;
                let a_u8 = tile[off + 3];
                if a_u8 != 0 {
                    let wa = wi * wj * (f64::from(a_u8) / 255.0);
                    pr += f64::from(tile[off]) * wa;
                    pg += f64::from(tile[off + 1]) * wa;
                    pb += f64::from(tile[off + 2]) * wa;
                    pa += wa;
                }
            }
        }
    } else {
        for (j, &wj) in wy.iter().enumerate() {
            let py = y0 + (j as i32) - 1;
            for (i, &wi) in wx.iter().enumerate() {
                let c = grid.rgba_at(x0 + (i as i32) - 1, py);
                if c[3] != 0 {
                    let wa = wi * wj * (f64::from(c[3]) / 255.0);
                    pr += f64::from(c[0]) * wa;
                    pg += f64::from(c[1]) * wa;
                    pb += f64::from(c[2]) * wa;
                    pa += wa;
                }
            }
        }
    }
    unpremultiply_rgba(pr, pg, pb, pa)
}

#[inline]
fn unpremultiply_rgba(pr: f64, pg: f64, pb: f64, pa: f64) -> [u8; 4] {
    let a_clamped = pa.clamp(0.0, 1.0);
    let a_u8 = (a_clamped * 255.0).round().clamp(0.0, 255.0) as u8;
    if a_u8 == 0 || pa <= 1e-6 {
        return [0, 0, 0, 0];
    }
    let inv_a = 1.0 / pa;
    [
        (pr * inv_a).round().clamp(0.0, 255.0) as u8,
        (pg * inv_a).round().clamp(0.0, 255.0) as u8,
        (pb * inv_a).round().clamp(0.0, 255.0) as u8,
        a_u8,
    ]
}

fn sample_mask_bilinear(grid: &TileLookup<'_>, sx: f64, sy: f64) -> u8 {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let tx = sx - f64::from(x0);
    let ty = sy - f64::from(y0);

    let (v00, v10, v01, v11) = if x0 >= 0 && y0 >= 0 && (x0 >> 8) == ((x0 + 1) >> 8) && (y0 >> 8) == ((y0 + 1) >> 8) {
        let Some(tile) = grid.tile(x0 >> 8, y0 >> 8) else {
            return 0;
        };
        let off0 = ((y0 & 255) as usize) * TILE_SIZE + ((x0 & 255) as usize);
        let off1 = off0 + TILE_SIZE;
        (tile[off0], tile[off0 + 1], tile[off1], tile[off1 + 1])
    } else {
        (grid.mask_at(x0, y0), grid.mask_at(x0 + 1, y0), grid.mask_at(x0, y0 + 1), grid.mask_at(x0 + 1, y0 + 1))
    };
    if (v00 | v10 | v01 | v11) == 0 {
        return 0;
    }
    let top = f64::from(v00) * (1.0 - tx) + f64::from(v10) * tx;
    let bot = f64::from(v01) * (1.0 - tx) + f64::from(v11) * tx;
    (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8
}

fn sample_mask_bicubic(grid: &TileLookup<'_>, sx: f64, sy: f64) -> u8 {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let same_tile = x0 >= 1 && y0 >= 1 && ((x0 - 1) >> 8) == ((x0 + 2) >> 8) && ((y0 - 1) >> 8) == ((y0 + 2) >> 8);
    let fast_tile = if same_tile {
        match grid.tile(x0 >> 8, y0 >> 8) {
            Some(t) => Some(t),
            None => return 0,
        }
    } else {
        None
    };

    let fx = sx - f64::from(x0);
    let fy = sy - f64::from(y0);
    let wx = [
        catmull_rom_weight(fx + 1.0),
        catmull_rom_weight(fx),
        catmull_rom_weight(fx - 1.0),
        catmull_rom_weight(fx - 2.0),
    ];
    let wy = [
        catmull_rom_weight(fy + 1.0),
        catmull_rom_weight(fy),
        catmull_rom_weight(fy - 1.0),
        catmull_rom_weight(fy - 2.0),
    ];

    let mut sum = 0.0;
    if let Some(tile) = fast_tile {
        let base_lx = ((x0 - 1) & 255) as usize;
        let base_ly = ((y0 - 1) & 255) as usize;
        for (j, &wj) in wy.iter().enumerate() {
            let row_off = (base_ly + j) * TILE_SIZE + base_lx;
            for (i, &wi) in wx.iter().enumerate() {
                let v = tile[row_off + i];
                if v != 0 {
                    sum += f64::from(v) * wi * wj;
                }
            }
        }
    } else {
        for (j, &wj) in wy.iter().enumerate() {
            let py = y0 + (j as i32) - 1;
            for (i, &wi) in wx.iter().enumerate() {
                let v = grid.mask_at(x0 + (i as i32) - 1, py);
                if v != 0 {
                    sum += f64::from(v) * wi * wj;
                }
            }
        }
    }
    sum.round().clamp(0.0, 255.0) as u8
}
