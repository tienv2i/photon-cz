//! Free Transform (`Ctrl+T`) geometry, resampling & live session state (`L2`, zero GUI).
//!
//! Supports FreeTransform, Scale, Rotate, Skew, Distort, Perspective, Warp modes,
//! 9-point reference anchors, planar projective homography, and Nearest/Bilinear/Bicubic resampling
//! across Raster, Vector, Text, and Selection targets.

mod math;
mod resample;
mod warp;

pub use math::{
    Homography, TransformAnchor, TransformMatrix, TransformMode, TransformParams, TransformResample, apply_affine,
    is_valid_convex_quad, midpoint, quad_winding,
};
pub use resample::{transform_selection_mask_matrix, transform_surface_matrix};
pub use warp::{
    WarpMesh, WarpStyle, forward_warp_uv, src_to_uv, to_world_mesh_points, transform_selection_mask_warped,
    transform_surface_warped, transform_vector_data_warped, uv_to_src, warp_src_point,
};

use serde::{Deserialize, Serialize};

use crate::geom::{Affine, PixelRect, PixelSize};
use crate::selection::SelectionMask;
use crate::shapes::VectorLayerData;
use crate::surface::{TILE_SIZE, TiledSurface};
use crate::text::TextLayerData;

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

    /// Returns the background layer surface with the selected region cleared (`RasterSelection` only).
    pub const fn cleared_base(&self) -> Option<&TiledSurface> {
        match self {
            Self::RasterSelection { cleared_base, .. } => Some(cleared_base),
            _ => None,
        }
    }

    /// Returns the lifted floating pixel surface (`RasterSelection` only).
    pub const fn floating(&self) -> Option<&TiledSurface> {
        match self {
            Self::RasterSelection { floating, .. } => Some(floating),
            _ => None,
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
    /// `true` when updated with `"preview": true` and full CPU pixel resampling has not yet flushed to `doc`.
    pub deferred: bool,
    /// Clipped integer pixel bounds written to the document by the most recent `apply_transform_to_doc` call.
    pub last_applied_bounds: Option<PixelRect>,
}

fn rect_from_f64_bounds(b: [f64; 4]) -> PixelRect {
    let limit = f64::from(i32::MAX / 2);
    PixelRect::new(
        b[0].floor().clamp(-limit, limit) as i32,
        b[1].floor().clamp(-limit, limit) as i32,
        b[2].ceil().clamp(-limit, limit) as i32,
        b[3].ceil().clamp(-limit, limit) as i32,
    )
}

impl ActiveTransformSession {
    /// Returns the axis-aligned integer pixel bounds enclosing [`Self::src_bounds`].
    pub fn src_bounds_rect(&self) -> PixelRect {
        rect_from_f64_bounds(self.src_bounds)
    }

    /// Returns the integer pixel bounding box enclosing the transformed corners (and warp mesh if active).
    pub fn transformed_bounds_rect(&self) -> PixelRect {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for [x, y] in self.transformed_corners() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        if self.params.has_warp() {
            for [x, y] in self.warp_world_points() {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
        if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
            return PixelRect::EMPTY;
        }
        rect_from_f64_bounds([min_x, min_y, max_x, max_y])
    }

    /// Returns the 4 source bounding-box corners `[TL, TR, BR, BL]` in document pixels.
    pub fn src_corners(&self) -> [[f64; 2]; 4] {
        let [x0, y0, x1, y1] = self.src_bounds;
        [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
    }

    /// Returns the 4 transformed bounding-box corners `[TL, TR, BR, BL]` in document pixels,
    /// evaluating both affine parameters and per-corner distortion offsets.
    pub fn transformed_corners(&self) -> [[f64; 2]; 4] {
        self.params.transformed_corners(self.src_bounds)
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

    /// Returns the effective forward transform (affine fast-path or 3x3 homography), or `None`
    /// if `corner_offsets` creates a folded/concave/degenerate quad.
    pub fn effective_matrix(&self) -> Option<TransformMatrix> {
        self.params.effective_matrix(self.src_bounds)
    }

    /// Evaluates the 16 control points of the active warp mesh (or uniform identity grid) in document space.
    pub fn warp_world_points(&self) -> [[f64; 2]; 16] {
        let mesh = self.params.warp_mesh.unwrap_or_else(WarpMesh::identity);
        let matrix = self.effective_matrix().unwrap_or_else(|| TransformMatrix::Affine(self.params.to_affine()));
        let mut out = [[0.0; 2]; 16];
        for (dst, &uv) in out.iter_mut().zip(mesh.points_uv.iter()) {
            let src = uv_to_src(self.src_bounds, uv);
            *dst = matrix.apply_point(src).unwrap_or(src);
        }
        out
    }

    /// Samples the 4 horizontal and 4 vertical Bézier grid curves (`v = 0, 1/3, 2/3, 1` and
    /// `u = 0, 1/3, 2/3, 1`) in document space for overlay rendering (`subdiv` segments per curve).
    pub fn warp_display_mesh_grid(&self, subdiv: usize) -> Vec<Vec<[f64; 2]>> {
        let steps = subdiv.max(1);
        let mesh = self.params.warp_mesh.unwrap_or_else(WarpMesh::identity);
        let matrix = self.effective_matrix().unwrap_or_else(|| TransformMatrix::Affine(self.params.to_affine()));
        let mut lines = Vec::with_capacity(8);

        for row in 0..4 {
            let v = (row as f64) / 3.0;
            let mut curve = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let u = (i as f64) / (steps as f64);
                let src = uv_to_src(self.src_bounds, mesh.eval_uv(u, v));
                curve.push(matrix.apply_point(src).unwrap_or(src));
            }
            lines.push(curve);
        }
        for col in 0..4 {
            let u = (col as f64) / 3.0;
            let mut curve = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let v = (i as f64) / (steps as f64);
                let src = uv_to_src(self.src_bounds, mesh.eval_uv(u, v));
                curve.push(matrix.apply_point(src).unwrap_or(src));
            }
            lines.push(curve);
        }
        lines
    }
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

/// Transforms a [`TiledSurface`] by `affine` using Nearest, Bilinear, or Bicubic resampling.
pub fn transform_surface(
    src: &TiledSurface,
    src_bounds: [f64; 4],
    affine: Affine,
    clip: PixelRect,
    resample: TransformResample,
) -> TiledSurface {
    transform_surface_matrix(src, src_bounds, TransformMatrix::Affine(affine), clip, resample)
}

/// Transforms a [`SelectionMask`] by `affine` using Nearest, Bilinear, or Bicubic resampling.
pub fn transform_selection_mask(
    src: &SelectionMask,
    src_bounds: [f64; 4],
    affine: Affine,
    doc_size: PixelSize,
    resample: TransformResample,
) -> SelectionMask {
    transform_selection_mask_matrix(src, src_bounds, TransformMatrix::Affine(affine), doc_size, resample)
}

/// Transforms a [`VectorLayerData`] losslessly by applying `affine` to every Bézier knot and handle.
pub fn transform_vector_data(base: &VectorLayerData, affine: Affine, doc_bounds: PixelRect) -> VectorLayerData {
    transform_vector_data_matrix(base, TransformMatrix::Affine(affine), doc_bounds)
}

/// Transforms a [`VectorLayerData`] by `matrix` (affine or projective homography).
pub fn transform_vector_data_matrix(
    base: &VectorLayerData,
    matrix: TransformMatrix,
    doc_bounds: PixelRect,
) -> VectorLayerData {
    let mut next = base.clone();
    for sub in &mut next.path.subpaths {
        for knot in &mut sub.knots {
            if let Some(p) = matrix.apply_point(knot.anchor) {
                knot.anchor = p;
            }
            if let Some(p) = matrix.apply_point(knot.in_ctrl) {
                knot.in_ctrl = p;
            }
            if let Some(p) = matrix.apply_point(knot.out_ctrl) {
                knot.out_ctrl = p;
            }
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
    let matrix = params.effective_matrix(src_bounds).unwrap_or_else(|| TransformMatrix::Affine(params.to_affine()));
    let mut next = base.clone();
    next.origin = warp_src_point(src_bounds, matrix, params.warp_mesh.as_ref(), base.origin).unwrap_or(base.origin);
    next.size_pt = (f64::from(base.size_pt) * params.scale_y.abs().max(0.05)).clamp(4.0, 600.0) as f32;

    let axis_aligned_uniform = !params.has_corner_offsets()
        && !params.has_warp()
        && params.rotation_deg.abs() < 1e-4
        && params.skew_x_deg.abs() < 1e-4
        && params.skew_y_deg.abs() < 1e-4
        && !params.flip_h
        && !params.flip_v
        && (params.scale_x - params.scale_y).abs() < 1e-4;

    if axis_aligned_uniform {
        next.rebuild_cache(doc_bounds, dpi, system_fonts_loaded);
    } else {
        let hi_scale = params.scale_x.abs().max(params.scale_y.abs()).clamp(1.0, 4.0);
        if hi_scale > 1.05 {
            // Re-rasterize glyphs at scaled point size before resampling so upscaled rotated/skewed
            // Type Free Transform stays crisp instead of magnifying a blurry 1x bitmap (#5901).
            let mut hi_text = base.clone();
            hi_text.size_pt = (f64::from(base.size_pt) * hi_scale).clamp(4.0, 600.0) as f32;
            hi_text.origin = [base.origin[0] * hi_scale, base.origin[1] * hi_scale];
            let hi_bounds = PixelRect {
                x0: (f64::from(doc_bounds.x0) * hi_scale).floor() as i32,
                y0: (f64::from(doc_bounds.y0) * hi_scale).floor() as i32,
                x1: (f64::from(doc_bounds.x1) * hi_scale).ceil() as i32,
                y1: (f64::from(doc_bounds.y1) * hi_scale).ceil() as i32,
            };
            hi_text.rebuild_cache(hi_bounds, dpi, system_fonts_loaded);
            let inv = 1.0 / hi_scale;
            let hi_matrix = match matrix {
                TransformMatrix::Affine(a) => TransformMatrix::Affine(a * kurbo::Affine::scale(inv)),
                TransformMatrix::Projective(h) => TransformMatrix::Projective(Homography {
                    m: [
                        h.m[0] * inv,
                        h.m[1] * inv,
                        h.m[2],
                        h.m[3] * inv,
                        h.m[4] * inv,
                        h.m[5],
                        h.m[6] * inv,
                        h.m[7] * inv,
                        h.m[8],
                    ],
                }),
            };
            let hi_src_bounds = [
                src_bounds[0] * hi_scale,
                src_bounds[1] * hi_scale,
                src_bounds[2] * hi_scale,
                src_bounds[3] * hi_scale,
            ];
            next.cache = transform_surface_warped(
                &hi_text.cache,
                hi_src_bounds,
                hi_matrix,
                params.warp_mesh.as_ref(),
                doc_bounds,
                params.resample,
            );
        } else {
            next.cache = transform_surface_warped(
                &base.cache,
                src_bounds,
                matrix,
                params.warp_mesh.as_ref(),
                doc_bounds,
                params.resample,
            );
        }
    }
    next
}

/// Porter-Duff source-over composites `overlay` onto `base` tile-by-tile.
pub fn composite_over_surface(base: &TiledSurface, overlay: &TiledSurface) -> TiledSurface {
    if overlay.is_empty() {
        return base.clone();
    }
    if base.is_empty() {
        return overlay.clone();
    }
    let mut out = base.clone();
    for (&(tx, ty), src_tile) in overlay.tiles() {
        if base.tile(tx, ty).is_none() {
            out.set_tile(tx, ty, Some(src_tile.clone()));
            continue;
        }
        let dst_tile = out.tile_mut(tx, ty);
        for off in (0..src_tile.len()).step_by(4) {
            let sa = src_tile[off + 3];
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                dst_tile[off..off + 4].copy_from_slice(&src_tile[off..off + 4]);
                continue;
            }
            let da = dst_tile[off + 3];
            if da == 0 {
                dst_tile[off..off + 4].copy_from_slice(&src_tile[off..off + 4]);
                continue;
            }
            let sa_f = f32::from(sa) / 255.0;
            let da_f = f32::from(da) / 255.0;
            let out_a = sa_f + da_f * (1.0 - sa_f);
            if out_a <= 1e-5 {
                continue;
            }
            let inv_out_a = 1.0 / out_a;
            let da_rem = da_f * (1.0 - sa_f);
            for ch in 0..3 {
                let v = (f32::from(src_tile[off + ch]) * sa_f + f32::from(dst_tile[off + ch]) * da_rem) * inv_out_a;
                dst_tile[off + ch] = v.round().clamp(0.0, 255.0) as u8;
            }
            dst_tile[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}
