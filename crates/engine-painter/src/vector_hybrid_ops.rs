//! Hybrid Brush + Pen Wave 4 operations: Width/Taper editing, Context-Aware Vector Eraser,
//! and QuickShape geometric snapping (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::curve_math::{insert_anchor, nearest_on_subpath};
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::path_edit_handlers::vector_data_dirty_rect;
use crate::shapes::{ShapeBuildSpec, ShapeKind, VectorKnot, VectorPath, VectorSubpath, build_shape_subpath};
use crate::tools::PainterState;
use crate::vector::PathOp;
use crate::vector_brush::{MAX_WIDTH_SCALE, MIN_WIDTH_SCALE, RawStrokeSample};

/// Context-aware erasing mode when using the `Eraser` tool on a `Vector` layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorEraserMode {
    /// Erase only the touched Bézier segment span, splitting the subpath into open pieces.
    Segment,
    /// Clip-Studio-style trim: erase up to the nearest curve-curve intersections on both sides.
    #[default]
    Intersection,
    /// Erase the entire touched subpath stroke.
    WholeStroke,
}

impl VectorEraserMode {
    pub const ALL: &'static [Self] = &[Self::Intersection, Self::Segment, Self::WholeStroke];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Segment => "segment",
            Self::Intersection => "intersection",
            Self::WholeStroke => "whole_stroke",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "segment" => Some(Self::Segment),
            "intersection" | "up_to_intersection" => Some(Self::Intersection),
            "whole" | "whole_stroke" => Some(Self::WholeStroke),
            _ => None,
        }
    }
}

/// Command `painter.path.setWidth`: adjusts per-knot `width_scale` at `(x, y)` on active Vector layer.
pub fn handle_path_set_width(session: &mut Session, args: &Value) -> Result<Value> {
    let x = args.get("x").and_then(Value::as_f64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.path.setWidth".to_string(),
        message: "missing `x`".to_string(),
    })?;
    let y = args.get("y").and_then(Value::as_f64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.path.setWidth".to_string(),
        message: "missing `y`".to_string(),
    })?;
    let width_scale = args
        .get("width_scale")
        .and_then(Value::as_f64)
        .ok_or_else(|| EngineError::InvalidParams {
            command: "painter.path.setWidth".to_string(),
            message: "missing `width_scale`".to_string(),
        })?
        .clamp(f64::from(MIN_WIDTH_SCALE), f64::from(MAX_WIDTH_SCALE)) as f32;
    let tolerance = args.get("tolerance").and_then(Value::as_f64).unwrap_or(24.0).clamp(2.0, 128.0);

    let (doc_id, rev, dirty, target_sub, target_knot) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let bounds = PixelRect::from_size(doc_size);
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer missing".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("active layer is not a Vector layer".to_string()));
        };
        let old_dirty = vector_data_dirty_rect(data, doc_size);

        // 1. Prefer an existing knot within tolerance.
        let mut best_knot: Option<(usize, usize, f64)> = None;
        for (si, sub) in data.path.subpaths.iter().enumerate() {
            for (ki, k) in sub.knots.iter().enumerate() {
                let d = (k.anchor[0] - x).hypot(k.anchor[1] - y);
                if d <= tolerance && best_knot.is_none_or(|(_, _, bd)| d < bd) {
                    best_knot = Some((si, ki, d));
                }
            }
        }
        let (si, ki) = if let Some((si, ki, _)) = best_knot {
            data.path.subpaths[si].knots[ki].width_scale = width_scale;
            (si, ki)
        } else {
            // 2. Otherwise split the nearest touched segment and set width on the inserted knot.
            let mut best_seg: Option<(usize, usize, f64, f64)> = None;
            for (si, sub) in data.path.subpaths.iter().enumerate() {
                if let Some(hit) = nearest_on_subpath(sub, [x, y])
                    && hit.distance <= tolerance
                    && best_seg.is_none_or(|(_, _, _, bd)| hit.distance < bd)
                {
                    best_seg = Some((si, hit.segment, hit.t, hit.distance));
                }
            }
            let Some((si, seg, t, _)) = best_seg else {
                return Err(EngineError::Failed("no vector stroke found near pointer".to_string()));
            };
            let inserted = insert_anchor(&mut data.path.subpaths[si], seg, t)
                .ok_or_else(|| EngineError::Failed("failed to insert width knot".to_string()))?;
            data.path.subpaths[si].knots[inserted].width_scale = width_scale;
            (si, inserted)
        };

        data.live_shape = None;
        data.rebuild_cache(bounds);
        let new_dirty = vector_data_dirty_rect(data, doc_size);
        let dirty = match (old_dirty, new_dirty) {
            (Some(a), Some(b)) => Some(a.union(&b)),
            (a, b) => a.or(b),
        };
        doc.touch();
        (doc.id, doc.revision, dirty, si, ki)
    };

    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "subpath_idx": target_sub, "knot_idx": target_knot, "width_scale": width_scale }))
}

/// Command `painter.vectorEraser.set`: configures the active Vector Eraser mode.
pub fn handle_vector_eraser_set(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(raw) = args.get("mode").and_then(Value::as_str) {
        let mode = VectorEraserMode::from_id(raw).ok_or_else(|| EngineError::InvalidParams {
            command: "painter.vectorEraser.set".to_string(),
            message: format!("unknown vector eraser mode `{raw}`"),
        })?;
        ws.vector_eraser_mode = mode;
    }
    Ok(json!({ "mode": ws.vector_eraser_mode.id() }))
}

/// Command `painter.vectorEraser.apply`: erases vector geometry at `(x, y)` using `mode`.
pub fn handle_vector_eraser_apply(session: &mut Session, args: &Value) -> Result<Value> {
    let x = args.get("x").and_then(Value::as_f64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.vectorEraser.apply".to_string(),
        message: "missing `x`".to_string(),
    })?;
    let y = args.get("y").and_then(Value::as_f64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.vectorEraser.apply".to_string(),
        message: "missing `y`".to_string(),
    })?;
    let (default_mode, default_radius) = {
        let ws = session.slot::<PainterState>()?;
        (ws.vector_eraser_mode, f64::from((ws.brush_size * 0.5).max(4.0)))
    };
    let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(default_radius).clamp(2.0, 256.0);
    let mode = args.get("mode").and_then(Value::as_str).and_then(VectorEraserMode::from_id).unwrap_or(default_mode);

    let result = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let bounds = PixelRect::from_size(doc_size);
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer missing".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("active layer is not a Vector layer".to_string()));
        };
        let old_dirty = vector_data_dirty_rect(data, doc_size);
        let changed = erase_vector_path(&mut data.path, x, y, radius, mode);
        if !changed {
            return Ok(json!({ "changed": false, "mode": mode.id() }));
        }
        data.live_shape = None;
        data.rebuild_cache(bounds);
        let new_dirty = vector_data_dirty_rect(data, doc_size);
        let dirty = match (old_dirty, new_dirty) {
            (Some(a), Some(b)) => Some(a.union(&b)),
            (a, b) => a.or(b),
        };
        let subpath_count = data.path.subpaths.len();
        doc.touch();
        (doc.id, doc.revision, dirty, subpath_count)
    };

    session.slot_mut::<PainterState>()?.record_dirty(result.0, result.1, result.2);
    Ok(json!({ "changed": true, "mode": mode.id(), "subpath_count": result.3 }))
}

fn subpath_aabb(sub: &VectorSubpath) -> Option<[f64; 4]> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for k in &sub.knots {
        for p in [k.anchor, k.in_ctrl, k.out_ctrl] {
            min_x = min_x.min(p[0]);
            min_y = min_y.min(p[1]);
            max_x = max_x.max(p[0]);
            max_y = max_y.max(p[1]);
        }
    }
    min_x.is_finite().then_some([min_x, min_y, max_x, max_y])
}

fn aabb_overlaps(a: [f64; 4], b: [f64; 4], pad: f64) -> bool {
    a[0] - pad <= b[2] && a[2] + pad >= b[0] && a[1] - pad <= b[3] && a[3] + pad >= b[1]
}

fn seg_intersect_t(a0: (f64, f64), a1: (f64, f64), b0: (f64, f64), b1: (f64, f64)) -> Option<f64> {
    let dax = a1.0 - a0.0;
    let day = a1.1 - a0.1;
    let dbx = b1.0 - b0.0;
    let dby = b1.1 - b0.1;
    let denom = dax * dby - day * dbx;
    if denom.abs() < 1e-9 {
        return None;
    }
    let dx = b0.0 - a0.0;
    let dy = b0.1 - a0.1;
    let t = (dx * dby - dy * dbx) / denom;
    let u = (dx * day - dy * dax) / denom;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

/// Erases part or all of a touched subpath in `path` using AABB-culled hit testing.
pub fn erase_vector_path(path: &mut VectorPath, cx: f64, cy: f64, radius: f64, mode: VectorEraserMode) -> bool {
    let query_box = [cx - radius, cy - radius, cx + radius, cy + radius];
    let mut hit_target: Option<(usize, usize, f64)> = None;
    for (si, sub) in path.subpaths.iter().enumerate() {
        let Some(bb) = subpath_aabb(sub) else { continue };
        if !aabb_overlaps(bb, query_box, 1.0) {
            continue;
        }
        if let Some(hit) = nearest_on_subpath(sub, [cx, cy])
            && hit.distance <= radius
        {
            hit_target = Some((si, hit.segment, hit.t));
            break;
        }
    }
    let Some((target_si, target_seg, target_t)) = hit_target else {
        return false;
    };

    match mode {
        VectorEraserMode::WholeStroke => {
            path.subpaths.remove(target_si);
            true
        }
        VectorEraserMode::Segment => {
            let sub = path.subpaths.remove(target_si);
            let n = sub.knots.len();
            if n <= 2 {
                return true;
            }
            if sub.closed {
                // Open the closed loop by removing `target_seg` (between target_seg and (target_seg+1)%n).
                let start = (target_seg + 1) % n;
                let mut knots = Vec::with_capacity(n);
                for offset in 0..n {
                    knots.push(sub.knots[(start + offset) % n]);
                }
                path.subpaths.insert(target_si, VectorSubpath { knots, closed: false, op: sub.op });
            } else {
                let left = sub.knots[..=target_seg].to_vec();
                let right = sub.knots[(target_seg + 1)..].to_vec();
                let mut insert_at = target_si;
                if left.len() >= 2 {
                    path.subpaths.insert(insert_at, VectorSubpath { knots: left, closed: false, op: sub.op });
                    insert_at += 1;
                }
                if right.len() >= 2 {
                    path.subpaths.insert(insert_at, VectorSubpath { knots: right, closed: false, op: sub.op });
                }
            }
            true
        }
        VectorEraserMode::Intersection => erase_up_to_intersection(path, target_si, target_seg, target_t),
    }
}

fn erase_up_to_intersection(path: &mut VectorPath, target_si: usize, target_seg: usize, target_t: f64) -> bool {
    let target = &path.subpaths[target_si];
    let Some(target_bb) = subpath_aabb(target) else {
        path.subpaths.remove(target_si);
        return true;
    };
    let (poly, closed) = target.to_polyline(1.0);
    if poly.len() < 2 {
        path.subpaths.remove(target_si);
        return true;
    }

    // Build cumulative arc-length along the target polyline.
    let seg_count = if closed { poly.len() } else { poly.len() - 1 };
    let mut cum = Vec::with_capacity(seg_count + 1);
    cum.push(0.0f64);
    let mut total_len = 0.0f64;
    for i in 0..seg_count {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        total_len += (b.0 - a.0).hypot(b.1 - a.1);
        cum.push(total_len);
    }
    if total_len < 1e-3 {
        path.subpaths.remove(target_si);
        return true;
    }

    // Approximate click arc-length from segment index + parameter.
    let knot_segs = if target.closed { target.knots.len().max(1) } else { target.knots.len().saturating_sub(1).max(1) };
    let click_s = ((target_seg as f64 + target_t.clamp(0.0, 1.0)) / (knot_segs as f64)) * total_len;

    // Collect AABB-culled intersections with all other subpaths.
    let mut hits: Vec<f64> = Vec::new();
    for (other_si, other) in path.subpaths.iter().enumerate() {
        if other_si == target_si {
            continue;
        }
        let Some(other_bb) = subpath_aabb(other) else { continue };
        if !aabb_overlaps(target_bb, other_bb, 1.0) {
            continue;
        }
        let (opoly, oclosed) = other.to_polyline(1.0);
        if opoly.len() < 2 {
            continue;
        }
        let oseg = if oclosed { opoly.len() } else { opoly.len() - 1 };
        for i in 0..seg_count {
            let a0 = poly[i];
            let a1 = poly[(i + 1) % poly.len()];
            let seg_len = cum[i + 1] - cum[i];
            for j in 0..oseg {
                let b0 = opoly[j];
                let b1 = opoly[(j + 1) % opoly.len()];
                if let Some(t) = seg_intersect_t(a0, a1, b0, b1) {
                    hits.push(cum[i] + t * seg_len);
                }
            }
        }
    }

    hits.sort_by(|a, b| a.total_cmp(b));
    let prev_s = hits.iter().copied().rfind(|&s| s < click_s - 0.5).unwrap_or(0.0);
    let next_s = hits.iter().copied().find(|&s| s > click_s + 0.5).unwrap_or(total_len);

    // If no intersection bounds either side, erase the whole stroke cleanly.
    if prev_s <= 0.5 && next_s >= total_len - 0.5 {
        path.subpaths.remove(target_si);
        return true;
    }

    let op = target.op;
    let mut replacements: Vec<VectorSubpath> = Vec::new();
    if prev_s > 1.0 {
        let left_pts = slice_polyline(&poly, &cum, 0.0, prev_s);
        if left_pts.len() >= 2 {
            replacements.push(polyline_to_subpath(&left_pts, op));
        }
    }
    if next_s < total_len - 1.0 {
        let right_pts = slice_polyline(&poly, &cum, next_s, total_len);
        if right_pts.len() >= 2 {
            replacements.push(polyline_to_subpath(&right_pts, op));
        }
    }
    path.subpaths.remove(target_si);
    for (offset, rep) in replacements.into_iter().enumerate() {
        path.subpaths.insert(target_si + offset, rep);
    }
    true
}

fn slice_polyline(poly: &[(f64, f64)], cum: &[f64], s0: f64, s1: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let segs = cum.len().saturating_sub(1);
    for i in 0..segs {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let ca = cum[i];
        let cb = cum[i + 1];
        if cb < s0 || ca > s1 {
            continue;
        }
        let len = (cb - ca).max(1e-6);
        let t0 = ((s0 - ca) / len).clamp(0.0, 1.0);
        let t1 = ((s1 - ca) / len).clamp(0.0, 1.0);
        let p0 = (a.0 + (b.0 - a.0) * t0, a.1 + (b.1 - a.1) * t0);
        let p1 = (a.0 + (b.0 - a.0) * t1, a.1 + (b.1 - a.1) * t1);
        if out.is_empty() {
            out.push(p0);
        }
        out.push(p1);
    }
    out
}

fn polyline_to_subpath(pts: &[(f64, f64)], op: PathOp) -> VectorSubpath {
    let samples: Vec<RawStrokeSample> = pts.iter().map(|&(x, y)| RawStrokeSample::new(x, y, 1.0)).collect();
    let mut sub = crate::vector_brush::fit_cubic_bezier(&samples, 1.5);
    sub.op = op;
    sub
}

/// Geometric classification result produced by [`classify_quick_shape`].
#[derive(Clone, Debug, PartialEq)]
pub struct QuickShapeResult {
    pub kind: &'static str,
    pub subpath: VectorSubpath,
}

/// Classifies a freehand stroke into a clean geometric primitive (`line`, `ellipse`, `polygon`, or `arc`)
/// when the user holds the pointer steady at the end of a `Vector Brush` stroke.
pub fn classify_quick_shape(samples: &[RawStrokeSample]) -> Option<QuickShapeResult> {
    if samples.len() < 2 {
        return None;
    }
    let first = samples[0];
    let last = samples[samples.len() - 1];
    let avg_w = (samples.iter().map(|s| s.pressure).sum::<f32>() / samples.len() as f32)
        .clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE);

    let (mut min_x, mut min_y, mut max_x, mut max_y) =
        (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut path_len = 0.0f64;
    for (i, s) in samples.iter().enumerate() {
        min_x = min_x.min(s.x);
        min_y = min_y.min(s.y);
        max_x = max_x.max(s.x);
        max_y = max_y.max(s.y);
        if i > 0 {
            path_len += (s.x - samples[i - 1].x).hypot(s.y - samples[i - 1].y);
        }
    }
    let diag = (max_x - min_x).hypot(max_y - min_y);
    if diag < 8.0 {
        return None;
    }

    let chord = (last.x - first.x).hypot(last.y - first.y);
    // 1. Straight Line: open stroke where max perpendicular deviation < 6% of chord.
    if chord > diag * 0.75 {
        let mut max_dev = 0.0f64;
        for s in samples {
            let num = ((last.y - first.y) * s.x - (last.x - first.x) * s.y + last.x * first.y - last.y * first.x).abs();
            max_dev = max_dev.max(num / chord.max(1e-6));
        }
        if max_dev <= (chord * 0.06).max(4.0) {
            let mut k0 = VectorKnot::corner(first.x, first.y);
            k0.width_scale = avg_w;
            let mut k1 = VectorKnot::corner(last.x, last.y);
            k1.width_scale = avg_w;
            return Some(QuickShapeResult {
                kind: "line",
                subpath: VectorSubpath { knots: vec![k0, k1], closed: false, op: PathOp::Combine },
            });
        }
    }

    // 2. Closed shapes (Ellipse / Circle / Polygon): endpoints are close relative to size.
    let closed_like = chord <= (diag * 0.30).max(18.0) && path_len >= diag * 1.8;
    if closed_like {
        let w = (max_x - min_x).max(2.0);
        let h = (max_y - min_y).max(2.0);
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        let rx = w * 0.5;
        let ry = h * 0.5;

        // Measure normalized radial fit to an axis-aligned ellipse.
        let mean_err = samples
            .iter()
            .map(|s| {
                let nx = (s.x - cx) / rx;
                let ny = (s.y - cy) / ry;
                (nx.hypot(ny) - 1.0).abs()
            })
            .sum::<f64>()
            / (samples.len() as f64);

        if mean_err <= 0.16 {
            let ratio = w / h;
            let (x0, y0, x1, y1) = if (0.85..=1.18).contains(&ratio) {
                let r = (rx + ry) * 0.5;
                (cx - r, cy - r, cx + r, cy + r)
            } else {
                (min_x, min_y, max_x, max_y)
            };
            let mut sub = build_shape_subpath(ShapeBuildSpec {
                kind: ShapeKind::Ellipse,
                x0,
                y0,
                x1,
                y1,
                corner_radius: 0.0,
                corner_radii: None,
                sides: 4,
                star_ratio: 0.5,
                op: PathOp::Combine,
            });
            for k in &mut sub.knots {
                k.width_scale = avg_w;
            }
            return Some(QuickShapeResult { kind: "ellipse", subpath: sub });
        }

        // Otherwise snap to a clean closed polygon (triangle/quad/etc.).
        let mut sub = crate::vector_brush::fit_cubic_bezier(samples, (diag * 0.08).clamp(4.0, 20.0));
        if sub.knots.len() >= 3 {
            if let (Some(a), Some(b)) = (sub.knots.first(), sub.knots.last())
                && (a.anchor[0] - b.anchor[0]).hypot(a.anchor[1] - b.anchor[1]) < diag * 0.25
            {
                sub.knots.pop();
            }
            for k in &mut sub.knots {
                k.in_ctrl = k.anchor;
                k.out_ctrl = k.anchor;
                k.smooth = false;
                k.width_scale = avg_w;
            }
            sub.closed = true;
            return Some(QuickShapeResult { kind: "polygon", subpath: sub });
        }
    }

    // 3. Open smooth Arc fallback (single cubic Bezier through start, mid, end).
    let mid = samples[samples.len() / 2];
    let c1 = [first.x + (mid.x - first.x) * 1.15, first.y + (mid.y - first.y) * 1.15];
    let c2 = [last.x + (mid.x - last.x) * 1.15, last.y + (mid.y - last.y) * 1.15];
    let k0 = VectorKnot {
        anchor: [first.x, first.y],
        in_ctrl: [first.x, first.y],
        out_ctrl: c1,
        smooth: false,
        symmetric: false,
        width_scale: avg_w,
    };
    let k1 = VectorKnot {
        anchor: [last.x, last.y],
        in_ctrl: c2,
        out_ctrl: [last.x, last.y],
        smooth: false,
        symmetric: false,
        width_scale: avg_w,
    };
    Some(QuickShapeResult {
        kind: "arc",
        subpath: VectorSubpath { knots: vec![k0, k1], closed: false, op: PathOp::Combine },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_shape_classifies_line_and_circle() {
        let line_pts: Vec<RawStrokeSample> =
            (0..=20).map(|i| RawStrokeSample::new(10.0 + f64::from(i) * 5.0, 20.0 + (i % 2) as f64, 1.0)).collect();
        let res = classify_quick_shape(&line_pts);
        assert_eq!(res.as_ref().map(|r| r.kind), Some("line"));
        assert_eq!(res.as_ref().map(|r| r.subpath.knots.len()), Some(2));

        let circle_pts: Vec<RawStrokeSample> = (0..=40)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 40.0;
                RawStrokeSample::new(100.0 + 40.0 * a.cos(), 100.0 + 40.0 * a.sin(), 0.8)
            })
            .collect();
        let res = classify_quick_shape(&circle_pts);
        assert_eq!(res.as_ref().map(|r| r.kind), Some("ellipse"));
        assert!(res.as_ref().is_some_and(|r| r.subpath.closed && r.subpath.knots.len() == 4));
    }

    #[test]
    fn vector_eraser_trims_up_to_intersection_and_whole_stroke() {
        // Horizontal line y=50 (x: 0..100) crossed by vertical line x=50 (y: 0..100).
        let horiz = VectorSubpath {
            knots: vec![VectorKnot::corner(0.0, 50.0), VectorKnot::corner(100.0, 50.0)],
            closed: false,
            op: PathOp::Combine,
        };
        let vert = VectorSubpath {
            knots: vec![VectorKnot::corner(50.0, 0.0), VectorKnot::corner(50.0, 100.0)],
            closed: false,
            op: PathOp::Combine,
        };
        let mut path = VectorPath { subpaths: vec![horiz, vert], ..VectorPath::default() };

        // Erase right half of horizontal line (x=80, y=50) up to intersection at x=50.
        assert!(erase_vector_path(&mut path, 80.0, 50.0, 8.0, VectorEraserMode::Intersection));
        assert_eq!(path.subpaths.len(), 2);
        let max_x = path.subpaths[0].knots.iter().map(|k| k.anchor[0]).fold(0.0_f64, f64::max);
        assert!((max_x - 50.0).abs() < 2.0, "expected horizontal line trimmed at x=50, got max_x={max_x}");

        // WholeStroke removes the remaining vertical stroke completely.
        assert!(erase_vector_path(&mut path, 50.0, 80.0, 8.0, VectorEraserMode::WholeStroke));
        assert_eq!(path.subpaths.len(), 1);
    }
}
