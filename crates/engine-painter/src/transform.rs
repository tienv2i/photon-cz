//! Free Transform (`Ctrl+T`) geometry, resampling & live session state (`L2`, zero GUI).
//!
//! Supports Scale, Rotate, Flip H/V, Skew, custom Pivot, and Bilinear/Bicubic resampling
//! across Raster, Vector, Text, and Selection targets.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::geom::{Affine, PixelRect, PixelSize, Point};
use crate::selection::{MASK_TILE_LEN, SelectionMask};
use crate::shapes::VectorLayerData;
use crate::surface::{TILE_SIZE, TiledSurface};
use crate::text::TextLayerData;

/// Resampling filter used when rasterizing transformed pixels or selection masks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformResample {
    #[default]
    Bilinear,
    Bicubic,
}

impl TransformResample {
    pub const ALL: &'static [Self] = &[Self::Bilinear, Self::Bicubic];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Bilinear => "bilinear",
            Self::Bicubic => "bicubic",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Bilinear => "Bilinear",
            Self::Bicubic => "Bicubic",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bilinear" | "linear" => Some(Self::Bilinear),
            "bicubic" | "cubic" => Some(Self::Bicubic),
            _ => None,
        }
    }
}

/// Interactive Free Transform parameters evaluated around `pivot` in document pixel space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformParams {
    pub tx: f64,
    pub ty: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub rotation_deg: f64,
    pub skew_x_deg: f64,
    pub skew_y_deg: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub pivot: [f64; 2],
    pub resample: TransformResample,
}

impl TransformParams {
    /// Identity transform centered at `pivot`.
    pub const fn identity(pivot: [f64; 2]) -> Self {
        Self {
            tx: 0.0,
            ty: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            skew_x_deg: 0.0,
            skew_y_deg: 0.0,
            flip_h: false,
            flip_v: false,
            pivot,
            resample: TransformResample::Bilinear,
        }
    }

    /// Returns `true` when the transform is effectively a no-op.
    pub fn is_identity(&self) -> bool {
        self.tx.abs() < 1e-6
            && self.ty.abs() < 1e-6
            && (self.scale_x - 1.0).abs() < 1e-6
            && (self.scale_y - 1.0).abs() < 1e-6
            && self.rotation_deg.abs() < 1e-6
            && self.skew_x_deg.abs() < 1e-6
            && self.skew_y_deg.abs() < 1e-6
            && !self.flip_h
            && !self.flip_v
    }

    /// Builds the forward document-space affine matrix:
    /// `T(pivot + t) * R(rot) * Skew(kx, ky) * Scale(sx * flip_h, sy * flip_v) * T(-pivot)`.
    pub fn to_affine(&self) -> Affine {
        let px = self.pivot[0];
        let py = self.pivot[1];
        let sx = self.scale_x.clamp(0.01, 100.0) * if self.flip_h { -1.0 } else { 1.0 };
        let sy = self.scale_y.clamp(0.01, 100.0) * if self.flip_v { -1.0 } else { 1.0 };
        let kx = self.skew_x_deg.clamp(-85.0, 85.0).to_radians().tan();
        let ky = self.skew_y_deg.clamp(-85.0, 85.0).to_radians().tan();
        let rad = self.rotation_deg.to_radians();

        let t_to_origin = Affine::translate((-px, -py));
        let scale = Affine::scale_non_uniform(sx, sy);
        let skew = Affine::new([1.0, ky, kx, 1.0, 0.0, 0.0]);
        let rot = Affine::rotate(rad);
        let t_back = Affine::translate((px + self.tx, py + self.ty));
        t_back * rot * skew * scale * t_to_origin
    }

    /// Returns the world-space position of the pivot point (`pivot + translation`).
    pub fn pivot_world(&self) -> [f64; 2] {
        [self.pivot[0] + self.tx, self.pivot[1] + self.ty]
    }
}

/// Kind of content targeted by an [`ActiveTransformSession`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformTargetKind {
    Raster,
    RasterSelection,
    Vector,
    Text,
    Selection,
}

impl TransformTargetKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raster => "raster",
            Self::RasterSelection => "raster_selection",
            Self::Vector => "vector",
            Self::Text => "text",
            Self::Selection => "selection",
        }
    }
}

/// Pristine pre-transform snapshot owned by an [`ActiveTransformSession`].
#[derive(Clone, Debug, PartialEq)]
pub enum TransformTarget {
    RasterLayer {
        layer_id: u64,
        base: TiledSurface,
    },
    RasterSelection {
        layer_id: u64,
        start_surface: TiledSurface,
        cleared_base: TiledSurface,
        floating: TiledSurface,
        start_selection: SelectionMask,
    },
    VectorLayer {
        layer_id: u64,
        base: VectorLayerData,
    },
    TextLayer {
        layer_id: u64,
        base: TextLayerData,
    },
    SelectionOnly {
        base: SelectionMask,
    },
}

impl TransformTarget {
    pub const fn kind(&self) -> TransformTargetKind {
        match self {
            Self::RasterLayer { .. } => TransformTargetKind::Raster,
            Self::RasterSelection { .. } => TransformTargetKind::RasterSelection,
            Self::VectorLayer { .. } => TransformTargetKind::Vector,
            Self::TextLayer { .. } => TransformTargetKind::Text,
            Self::SelectionOnly { .. } => TransformTargetKind::Selection,
        }
    }

    pub const fn layer_id(&self) -> Option<u64> {
        match self {
            Self::RasterLayer { layer_id, .. }
            | Self::RasterSelection { layer_id, .. }
            | Self::VectorLayer { layer_id, .. }
            | Self::TextLayer { layer_id, .. } => Some(*layer_id),
            Self::SelectionOnly { .. } => None,
        }
    }
}

/// Live in-progress Free Transform session stored on [`crate::tools::PainterState`].
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveTransformSession {
    pub doc_id: u64,
    pub target: TransformTarget,
    /// Original axis-aligned source bounds `[x0, y0, x1, y1]` in document pixels.
    pub src_bounds: [f64; 4],
    pub params: TransformParams,
}

impl ActiveTransformSession {
    /// Returns the 4 transformed bounding-box corners `[TL, TR, BR, BL]` in document pixels.
    pub fn transformed_corners(&self) -> [[f64; 2]; 4] {
        let [x0, y0, x1, y1] = self.src_bounds;
        let m = self.params.to_affine();
        [apply_affine(m, [x0, y0]), apply_affine(m, [x1, y0]), apply_affine(m, [x1, y1]), apply_affine(m, [x0, y1])]
    }

    /// Returns the 8 transform handles `[TL, T, TR, R, BR, B, BL, L]` in document pixels.
    pub fn transformed_handles(&self) -> [[f64; 2]; 8] {
        let [tl, tr, br, bl] = self.transformed_corners();
        [tl, midpoint(tl, tr), tr, midpoint(tr, br), br, midpoint(br, bl), bl, midpoint(bl, tl)]
    }

    /// Returns the rotation handle position offset outward from the top-center handle.
    pub fn rotation_handle_pos(&self, offset_px: f64) -> [f64; 2] {
        let [tl, tr, br, bl] = self.transformed_corners();
        let top_mid = midpoint(tl, tr);
        let bot_mid = midpoint(bl, br);
        let dx = top_mid[0] - bot_mid[0];
        let dy = top_mid[1] - bot_mid[1];
        let len = dx.hypot(dy);
        if len > 1e-4 {
            [top_mid[0] + (dx / len) * offset_px, top_mid[1] + (dy / len) * offset_px]
        } else {
            [top_mid[0], top_mid[1] - offset_px]
        }
    }
}

#[inline]
fn midpoint(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

#[inline]
pub fn apply_affine(m: Affine, p: [f64; 2]) -> [f64; 2] {
    let pt = m * Point::new(p[0], p[1]);
    [pt.x, pt.y]
}

/// Computes the tight non-transparent pixel bounding box of a [`TiledSurface`].
pub fn compute_surface_bounds(surf: &TiledSurface) -> Option<[f64; 4]> {
    if surf.is_empty() {
        return None;
    }
    let side = TILE_SIZE as i32;
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    for (&(tx, ty), tile) in surf.tiles() {
        let left = tx * side;
        let top = ty * side;
        for ly in 0..TILE_SIZE {
            let row_off = ly * TILE_SIZE * 4;
            for lx in 0..TILE_SIZE {
                if tile[row_off + lx * 4 + 3] != 0 {
                    let wx = left + lx as i32;
                    let wy = top + ly as i32;
                    min_x = min_x.min(wx);
                    min_y = min_y.min(wy);
                    max_x = max_x.max(wx);
                    max_y = max_y.max(wy);
                }
            }
        }
    }
    if min_x <= max_x && min_y <= max_y {
        Some([f64::from(min_x), f64::from(min_y), f64::from(max_x + 1), f64::from(max_y + 1)])
    } else {
        None
    }
}

/// Computes the bounding box of a [`VectorLayerData`] from its knots (falling back to cache bounds).
pub fn compute_vector_bounds(data: &VectorLayerData) -> Option<[f64; 4]> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for sub in &data.path.subpaths {
        for k in &sub.knots {
            for p in [k.anchor, k.in_ctrl, k.out_ctrl] {
                min_x = min_x.min(p[0]);
                min_y = min_y.min(p[1]);
                max_x = max_x.max(p[0]);
                max_y = max_y.max(p[1]);
            }
        }
    }
    if min_x.is_finite() && max_x > min_x && max_y > min_y {
        Some([min_x, min_y, max_x, max_y])
    } else {
        compute_surface_bounds(&data.cache)
    }
}

/// Computes the bounding box of a [`TextLayerData`] from its rasterized cache or fallback size.
pub fn compute_text_bounds(data: &TextLayerData) -> [f64; 4] {
    if let Some(b) = compute_surface_bounds(&data.cache) {
        return b;
    }
    let w = (f64::from(data.size_pt) * (data.body.chars().count().max(1) as f64) * 0.6).max(24.0);
    let h = f64::from(data.size_pt).max(16.0) * 1.4;
    [data.origin[0], data.origin[1], data.origin[0] + w, data.origin[1] + h]
}

/// Computes destination integer bounding rect of transformed `src_bounds`, expanded by `pad` and clipped to `clip`.
fn transformed_dest_rect(src_bounds: [f64; 4], affine: Affine, pad: i32, clip: PixelRect) -> PixelRect {
    let [x0, y0, x1, y1] = src_bounds;
    let corners = [
        apply_affine(affine, [x0, y0]),
        apply_affine(affine, [x1, y0]),
        apply_affine(affine, [x1, y1]),
        apply_affine(affine, [x0, y1]),
    ];
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for [cx, cy] in corners {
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
    rect.intersect(&clip)
}

/// Transforms a [`TiledSurface`] by `affine` using bilinear or bicubic (Catmull-Rom) resampling.
pub fn transform_surface(
    src: &TiledSurface,
    src_bounds: [f64; 4],
    affine: Affine,
    clip: PixelRect,
    resample: TransformResample,
) -> TiledSurface {
    if src.is_empty() || affine.determinant().abs() < 1e-9 || clip.is_empty() {
        return TiledSurface::empty();
    }
    let pad = match resample {
        TransformResample::Bilinear => 1,
        TransformResample::Bicubic => 2,
    };
    let dest = transformed_dest_rect(src_bounds, affine, pad, clip);
    if dest.is_empty() {
        return TiledSurface::empty();
    }
    let inv = affine.inverse();
    let mut out = TiledSurface::empty();

    for wy in dest.y0..dest.y1 {
        let dy = f64::from(wy) + 0.5;
        for wx in dest.x0..dest.x1 {
            let dx = f64::from(wx) + 0.5;
            let sp = inv * Point::new(dx, dy);
            let sx = sp.x - 0.5;
            let sy = sp.y - 0.5;
            let px = match resample {
                TransformResample::Bilinear => sample_surface_bilinear(src, sx, sy),
                TransformResample::Bicubic => sample_surface_bicubic(src, sx, sy),
            };
            if px[3] != 0 {
                out.write_pixel(wx, wy, px);
            }
        }
    }
    out
}

/// Premultiplied-alpha bilinear sampling of a [`TiledSurface`] at continuous pixel coordinate `(sx, sy)`.
fn sample_surface_bilinear(surf: &TiledSurface, sx: f64, sy: f64) -> [u8; 4] {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let tx = sx - f64::from(x0);
    let ty = sy - f64::from(y0);

    let c00 = surf.read_pixel(x0, y0);
    let c10 = surf.read_pixel(x0 + 1, y0);
    let c01 = surf.read_pixel(x0, y0 + 1);
    let c11 = surf.read_pixel(x0 + 1, y0 + 1);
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
        let a = f64::from(c[3]) / 255.0;
        let wa = w * a;
        pr += f64::from(c[0]) * wa;
        pg += f64::from(c[1]) * wa;
        pb += f64::from(c[2]) * wa;
        pa += wa;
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

/// Premultiplied-alpha bicubic (Catmull-Rom 4x4) sampling of a [`TiledSurface`].
fn sample_surface_bicubic(surf: &TiledSurface, sx: f64, sy: f64) -> [u8; 4] {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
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

    for (j, &wj) in wy.iter().enumerate() {
        let py = y0 + (j as i32) - 1;
        for (i, &wi) in wx.iter().enumerate() {
            let px = x0 + (i as i32) - 1;
            let c = surf.read_pixel(px, py);
            if c[3] == 0 {
                continue;
            }
            let w = wi * wj;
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

/// Transforms a [`SelectionMask`] by `affine` using bilinear or bicubic resampling.
pub fn transform_selection_mask(
    src: &SelectionMask,
    src_bounds: [f64; 4],
    affine: Affine,
    doc_size: PixelSize,
    resample: TransformResample,
) -> SelectionMask {
    if src.is_empty() || affine.determinant().abs() < 1e-9 || doc_size.is_empty() {
        return SelectionMask::empty();
    }
    let pad = match resample {
        TransformResample::Bilinear => 1,
        TransformResample::Bicubic => 2,
    };
    let dest = transformed_dest_rect(src_bounds, affine, pad, PixelRect::from_size(doc_size));
    if dest.is_empty() {
        return SelectionMask::empty();
    }
    let inv = affine.inverse();
    let mut tiles: BTreeMap<(i32, i32), Arc<Vec<u8>>> = BTreeMap::new();
    let mut tight = PixelRect::EMPTY;
    let side = TILE_SIZE as i32;

    for wy in dest.y0..dest.y1 {
        let dy = f64::from(wy) + 0.5;
        for wx in dest.x0..dest.x1 {
            let dx = f64::from(wx) + 0.5;
            let sp = inv * Point::new(dx, dy);
            let sx = sp.x - 0.5;
            let sy = sp.y - 0.5;
            let val = match resample {
                TransformResample::Bilinear => sample_mask_bilinear(src, sx, sy),
                TransformResample::Bicubic => sample_mask_bicubic(src, sx, sy),
            };
            if val == 0 {
                continue;
            }
            let tx = wx.div_euclid(side);
            let ty = wy.div_euclid(side);
            let lx = wx.rem_euclid(side) as usize;
            let ly = wy.rem_euclid(side) as usize;
            let entry = tiles.entry((tx, ty)).or_insert_with(|| Arc::new(vec![0u8; MASK_TILE_LEN]));
            Arc::make_mut(entry)[ly * TILE_SIZE + lx] = val;
            tight = tight.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
        }
    }
    SelectionMask { tiles, bounds: (!tight.is_empty()).then_some(tight) }
}

fn sample_mask_bilinear(mask: &SelectionMask, sx: f64, sy: f64) -> u8 {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
    let tx = sx - f64::from(x0);
    let ty = sy - f64::from(y0);
    let v00 = f64::from(mask.byte_at(x0, y0));
    let v10 = f64::from(mask.byte_at(x0 + 1, y0));
    let v01 = f64::from(mask.byte_at(x0, y0 + 1));
    let v11 = f64::from(mask.byte_at(x0 + 1, y0 + 1));
    let top = v00 * (1.0 - tx) + v10 * tx;
    let bot = v01 * (1.0 - tx) + v11 * tx;
    (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8
}

fn sample_mask_bicubic(mask: &SelectionMask, sx: f64, sy: f64) -> u8 {
    let x0 = sx.floor() as i32;
    let y0 = sy.floor() as i32;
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
    for (j, &wj) in wy.iter().enumerate() {
        let py = y0 + (j as i32) - 1;
        for (i, &wi) in wx.iter().enumerate() {
            let px = x0 + (i as i32) - 1;
            let v = mask.byte_at(px, py);
            if v != 0 {
                sum += f64::from(v) * wi * wj;
            }
        }
    }
    sum.round().clamp(0.0, 255.0) as u8
}

/// Transforms a [`VectorLayerData`] losslessly by applying `affine` to every Bézier knot and handle.
pub fn transform_vector_data(base: &VectorLayerData, affine: Affine, doc_bounds: PixelRect) -> VectorLayerData {
    let mut next = base.clone();
    for sub in &mut next.path.subpaths {
        for knot in &mut sub.knots {
            knot.anchor = apply_affine(affine, knot.anchor);
            knot.in_ctrl = apply_affine(affine, knot.in_ctrl);
            knot.out_ctrl = apply_affine(affine, knot.out_ctrl);
        }
    }
    next.rebuild_cache(doc_bounds);
    next
}

/// Transforms a [`TextLayerData`] by updating `origin`/`size_pt` and re-rasterizing or resampling its cache.
pub fn transform_text_data(
    base: &TextLayerData,
    params: &TransformParams,
    src_bounds: [f64; 4],
    doc_bounds: PixelRect,
    dpi: u16,
    system_fonts_loaded: bool,
) -> TextLayerData {
    let affine = params.to_affine();
    let mut next = base.clone();
    next.origin = apply_affine(affine, base.origin);
    next.size_pt = (f64::from(base.size_pt) * params.scale_y.abs().max(0.05)).clamp(4.0, 600.0) as f32;

    let axis_aligned_uniform = params.rotation_deg.abs() < 1e-4
        && params.skew_x_deg.abs() < 1e-4
        && params.skew_y_deg.abs() < 1e-4
        && !params.flip_h
        && !params.flip_v
        && (params.scale_x - params.scale_y).abs() < 1e-4;

    if axis_aligned_uniform {
        next.rebuild_cache(doc_bounds, dpi, system_fonts_loaded);
    } else {
        next.cache = transform_surface(&base.cache, src_bounds, affine, doc_bounds, params.resample);
    }
    next
}

/// Porter-Duff source-over composites `overlay` onto `base`.
pub fn composite_over_surface(base: &TiledSurface, overlay: &TiledSurface) -> TiledSurface {
    if overlay.is_empty() {
        return base.clone();
    }
    if base.is_empty() {
        return overlay.clone();
    }
    let mut out = base.clone();
    let side = TILE_SIZE as i32;
    for (&(tx, ty), src_tile) in overlay.tiles() {
        let left = tx * side;
        let top = ty * side;
        for ly in 0..TILE_SIZE {
            let row_off = ly * TILE_SIZE * 4;
            for lx in 0..TILE_SIZE {
                let off = row_off + lx * 4;
                let sa = src_tile[off + 3];
                if sa == 0 {
                    continue;
                }
                let wx = left + lx as i32;
                let wy = top + ly as i32;
                if sa == 255 {
                    out.write_pixel(wx, wy, [src_tile[off], src_tile[off + 1], src_tile[off + 2], 255]);
                    continue;
                }
                let dst = out.read_pixel(wx, wy);
                let sa_f = f32::from(sa) / 255.0;
                let da_f = f32::from(dst[3]) / 255.0;
                let out_a = sa_f + da_f * (1.0 - sa_f);
                if out_a <= 1e-5 {
                    continue;
                }
                let blend = |sc: u8, dc: u8| -> u8 {
                    let v = (f32::from(sc) * sa_f + f32::from(dc) * da_f * (1.0 - sa_f)) / out_a;
                    v.round().clamp(0.0, 255.0) as u8
                };
                out.write_pixel(
                    wx,
                    wy,
                    [
                        blend(src_tile[off], dst[0]),
                        blend(src_tile[off + 1], dst[1]),
                        blend(src_tile[off + 2], dst[2]),
                        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
                    ],
                );
            }
        }
    }
    out
}
