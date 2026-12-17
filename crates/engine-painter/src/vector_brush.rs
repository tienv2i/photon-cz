//! Hybrid Vector Brush: freehand cubic Bézier fitting & live textured brush rasterization (`L2`, zero GUI).
//!
//! Keeps freehand brush strokes non-destructively editable as cubic Bézier subpaths on
//! [`crate::doc::LayerKind::Vector`] with per-knot `width_scale` and live [`crate::shapes::LiveBrushStroke`].

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::{PixelRect, PixelSize};
use crate::paint::{ActiveStrokeSession, StrokePoint};
use crate::paint_handlers::resolve_brush_params;
use crate::path_edit_handlers::vector_data_dirty_rect;
use crate::shapes::{LiveBrushStroke, VectorKnot, VectorLayerData, VectorPath, VectorSubpath};
use crate::surface::TiledSurface;
use crate::tools::{PainterState, PainterTool};
use crate::vector::PathOp;

/// Minimum allowed per-knot `width_scale`.
pub const MIN_WIDTH_SCALE: f32 = 0.05;
/// Maximum allowed per-knot `width_scale`.
pub const MAX_WIDTH_SCALE: f32 = 4.0;

/// Single raw freehand sample captured during a `Vector Brush` drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawStrokeSample {
    pub x: f64,
    pub y: f64,
    pub pressure: f32,
}

impl RawStrokeSample {
    pub fn new(x: f64, y: f64, pressure: f32) -> Self {
        Self {
            x,
            y,
            pressure: if pressure.is_finite() { pressure.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE) } else { 1.0 },
        }
    }
}

/// Converts a raw freehand polyline with pressure samples into a smooth editable cubic Bézier
/// [`VectorSubpath`] preserving per-knot `width_scale`.
///
/// Pipeline:
/// 1. Deduplicate near-coincident points (`< 0.5 px`).
/// 2. Ramer–Douglas–Peucker decimation bounded by `tolerance` (`0.5..=24.0 px`).
/// 3. Catmull–Rom / chord-length weighted cubic tangent fitting with corner detection (`> 68°`).
pub fn fit_cubic_bezier(samples: &[RawStrokeSample], tolerance: f64) -> VectorSubpath {
    let mut cleaned: Vec<RawStrokeSample> = Vec::with_capacity(samples.len());
    for &s in samples {
        if !s.x.is_finite() || !s.y.is_finite() {
            continue;
        }
        if let Some(prev) = cleaned.last()
            && (s.x - prev.x).hypot(s.y - prev.y) < 0.5
        {
            continue;
        }
        cleaned.push(s);
    }
    if cleaned.is_empty() {
        return VectorSubpath { knots: Vec::new(), closed: false, op: PathOp::Combine };
    }
    if cleaned.len() == 1 {
        let p = cleaned[0];
        let mut k = VectorKnot::corner(p.x, p.y);
        k.width_scale = p.pressure.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE);
        return VectorSubpath { knots: vec![k], closed: false, op: PathOp::Combine };
    }

    let tol = tolerance.clamp(0.4, 24.0);
    let mut keep = vec![false; cleaned.len()];
    keep[0] = true;
    keep[cleaned.len() - 1] = true;
    rdp_mark(&cleaned, 0, cleaned.len() - 1, tol, &mut keep);

    let reduced: Vec<RawStrokeSample> = cleaned.iter().enumerate().filter_map(|(i, &s)| keep[i].then_some(s)).collect();
    if reduced.len() == 2 {
        let a = reduced[0];
        let b = reduced[1];
        let mut k0 = VectorKnot::corner(a.x, a.y);
        k0.width_scale = a.pressure.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE);
        let mut k1 = VectorKnot::corner(b.x, b.y);
        k1.width_scale = b.pressure.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE);
        return VectorSubpath { knots: vec![k0, k1], closed: false, op: PathOp::Combine };
    }

    // Cosine threshold for sharp corner detection (~68 degrees turning angle).
    const CORNER_COS_THRESHOLD: f64 = 0.37;
    let n = reduced.len();
    let mut knots = Vec::with_capacity(n);

    for i in 0..n {
        let cur = reduced[i];
        let p = [cur.x, cur.y];
        let width_scale = cur.pressure.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE);

        if i == 0 {
            let next = reduced[1];
            let dx = next.x - cur.x;
            let dy = next.y - cur.y;
            let out_ctrl = [cur.x + dx / 3.0, cur.y + dy / 3.0];
            knots.push(VectorKnot { anchor: p, in_ctrl: p, out_ctrl, smooth: false, symmetric: false, width_scale });
            continue;
        }
        if i == n - 1 {
            let prev = reduced[n - 2];
            let dx = prev.x - cur.x;
            let dy = prev.y - cur.y;
            let in_ctrl = [cur.x + dx / 3.0, cur.y + dy / 3.0];
            knots.push(VectorKnot { anchor: p, in_ctrl, out_ctrl: p, smooth: false, symmetric: false, width_scale });
            continue;
        }

        let prev = reduced[i - 1];
        let next = reduced[i + 1];
        let v_in = [cur.x - prev.x, cur.y - prev.y];
        let v_out = [next.x - cur.x, next.y - cur.y];
        let len_in = v_in[0].hypot(v_in[1]).max(1e-6);
        let len_out = v_out[0].hypot(v_out[1]).max(1e-6);
        let dot = (v_in[0] * v_out[0] + v_in[1] * v_out[1]) / (len_in * len_out);

        if dot < CORNER_COS_THRESHOLD {
            knots.push(VectorKnot { anchor: p, in_ctrl: p, out_ctrl: p, smooth: false, symmetric: false, width_scale });
        } else {
            // Chord-length weighted smooth tangent.
            let tx = next.x - prev.x;
            let ty = next.y - prev.y;
            let t_len = tx.hypot(ty).max(1e-6);
            let ux = tx / t_len;
            let uy = ty / t_len;
            let h_in = (len_in / 3.0).min(len_out * 0.65);
            let h_out = (len_out / 3.0).min(len_in * 0.65);
            knots.push(VectorKnot {
                anchor: p,
                in_ctrl: [cur.x - ux * h_in, cur.y - uy * h_in],
                out_ctrl: [cur.x + ux * h_out, cur.y + uy * h_out],
                smooth: true,
                symmetric: false,
                width_scale,
            });
        }
    }

    VectorSubpath { knots, closed: false, op: PathOp::Combine }
}

fn rdp_mark(pts: &[RawStrokeSample], start: usize, end: usize, tol: f64, keep: &mut [bool]) {
    if end <= start + 1 {
        return;
    }
    let a = pts[start];
    let b = pts[end];
    let mut best_idx = start;
    let mut best_dist = -1.0f64;
    for (i, p) in pts.iter().enumerate().take(end).skip(start + 1) {
        let d = point_segment_dist(p.x, p.y, a.x, a.y, b.x, b.y);
        if d > best_dist {
            best_dist = d;
            best_idx = i;
        }
    }
    if best_dist > tol && best_idx > start && best_idx < end {
        keep[best_idx] = true;
        rdp_mark(pts, start, best_idx, tol, keep);
        rdp_mark(pts, best_idx, end, tol, keep);
    }
}

fn point_segment_dist(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-12 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = ax + t * dx;
    let proj_y = ay + t * dy;
    (px - proj_x).hypot(py - proj_y)
}

/// Evaluates a cubic Bézier curve at `t in 0.0..=1.0`.
#[inline]
fn eval_cubic(p0: [f64; 2], p1: [f64; 2], p2: [f64; 2], p3: [f64; 2], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let u2 = u * u;
    let t2 = t * t;
    let b0 = u2 * u;
    let b1 = 3.0 * u2 * t;
    let b2 = 3.0 * u * t2;
    let b3 = t2 * t;
    [b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0], b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1]]
}

/// Samples a [`VectorSubpath`] into dense `(x, y, width_scale)` points with taper applied.
pub fn sample_subpath_with_width(
    sub: &VectorSubpath,
    step_px: f64,
    taper_start: f32,
    taper_end: f32,
) -> Vec<StrokePoint> {
    if sub.knots.is_empty() {
        return Vec::new();
    }
    if sub.knots.len() == 1 {
        let k = sub.knots[0];
        return vec![StrokePoint {
            x: k.anchor[0],
            y: k.anchor[1],
            pressure: k.width_scale.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE),
            pressure_present: true,
            tilt_x: 0.0,
            tilt_y: 0.0,
        }];
    }

    let step = step_px.max(1.0);
    let seg_count = if sub.closed { sub.knots.len() } else { sub.knots.len() - 1 };
    let mut raw: Vec<(f64, f64, f32)> = Vec::with_capacity(seg_count * 8 + 1);
    let mut cum_len: Vec<f64> = Vec::with_capacity(seg_count * 8 + 1);
    let first = sub.knots[0];
    raw.push((first.anchor[0], first.anchor[1], first.width_scale.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE)));
    cum_len.push(0.0);
    let mut total_len = 0.0f64;

    for i in 0..seg_count {
        let a = sub.knots[i];
        let b = sub.knots[(i + 1) % sub.knots.len()];
        let chord = (b.anchor[0] - a.anchor[0]).hypot(b.anchor[1] - a.anchor[1]);
        let ctrl_len = (a.out_ctrl[0] - a.anchor[0]).hypot(a.out_ctrl[1] - a.anchor[1])
            + (b.in_ctrl[0] - a.out_ctrl[0]).hypot(b.in_ctrl[1] - a.out_ctrl[1])
            + (b.anchor[0] - b.in_ctrl[0]).hypot(b.anchor[1] - b.in_ctrl[1]);
        let approx_len = chord.max(ctrl_len * 0.75);
        let steps = (approx_len / step).ceil().clamp(2.0, 256.0) as usize;
        let w0 = a.width_scale.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE);
        let w1 = b.width_scale.clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE);
        let mut prev_pt = a.anchor;

        for s in 1..=steps {
            let t = (s as f64) / (steps as f64);
            let pt = eval_cubic(a.anchor, a.out_ctrl, b.in_ctrl, b.anchor, t);
            total_len += (pt[0] - prev_pt[0]).hypot(pt[1] - prev_pt[1]);
            prev_pt = pt;
            let w = w0 + (w1 - w0) * (t as f32);
            raw.push((pt[0], pt[1], w));
            cum_len.push(total_len);
        }
    }

    let denom = total_len.max(1.0);
    let ts = f64::from(taper_start.clamp(0.0, 0.5));
    let te = f64::from(taper_end.clamp(0.0, 0.5));
    raw.into_iter()
        .zip(cum_len)
        .map(|((x, y, base_w), dist)| {
            let u = (dist / denom).clamp(0.0, 1.0);
            let mut taper = 1.0f32;
            if ts > 1e-4 && u < ts {
                taper *= (u / ts).clamp(0.08, 1.0) as f32;
            }
            if te > 1e-4 && u > 1.0 - te {
                taper *= ((1.0 - u) / te).clamp(0.08, 1.0) as f32;
            }
            StrokePoint {
                x,
                y,
                pressure: (base_w * taper).clamp(MIN_WIDTH_SCALE, MAX_WIDTH_SCALE),
                pressure_present: true,
                tilt_x: 0.0,
                tilt_y: 0.0,
            }
        })
        .collect()
}

/// Rasterizes a [`LiveBrushStroke`] along all subpaths of `path` into `target`, bounded to `doc_bounds`.
pub fn rasterize_live_brush_stroke(
    path: &VectorPath,
    stroke: LiveBrushStroke,
    doc_bounds: PixelRect,
    target: &mut TiledSurface,
) {
    if !stroke.enabled || stroke.params.size <= 0.0 || stroke.params.opacity <= 0.0 || path.subpaths.is_empty() {
        return;
    }
    let mut params = stroke.params;
    // Live vector brush uses normalized taper from LiveBrushStroke + knot width_scale; disable
    // pixel-distance taper inside ActiveStrokeSession to avoid double-tapering.
    params.taper_start = 0.0;
    params.taper_end = 0.0;
    params.smoothing = 0.0;

    let doc_size = PixelSize::new(doc_bounds.x1.max(1) as u32, doc_bounds.y1.max(1) as u32);
    let step_px = (f64::from(params.size) * f64::from(params.spacing.clamp(0.05, 1.0)) * 0.5).clamp(1.0, 6.0);
    for sub in &path.subpaths {
        let pts = sample_subpath_with_width(sub, step_px, stroke.taper_start, stroke.taper_end);
        if pts.is_empty() {
            continue;
        }
        let mut active = ActiveStrokeSession::begin(0, 0, PainterTool::Brush, params, doc_size, None);
        let _ = active.push_points(&pts, target);
        let _ = active.finish(target);
    }
}

/// Command `painter.vectorBrush.commit`: fits freehand points to cubic Bézier and commits onto a Vector layer.
pub fn handle_vector_brush_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let raw_pts = args.get("points").and_then(Value::as_array).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.vectorBrush.commit".to_string(),
        message: "missing `points` array".to_string(),
    })?;
    let mut samples = Vec::with_capacity(raw_pts.len());
    for entry in raw_pts {
        if let Some(arr) = entry.as_array()
            && arr.len() >= 2
            && let (Some(x), Some(y)) = (arr[0].as_f64(), arr[1].as_f64())
        {
            let p = arr.get(2).and_then(Value::as_f64).map_or(1.0, |v| v as f32);
            samples.push(RawStrokeSample::new(x, y, p));
        }
    }
    if samples.is_empty() {
        return Err(EngineError::InvalidParams {
            command: "painter.vectorBrush.commit".to_string(),
            message: "`points` must contain at least 1 valid point".to_string(),
        });
    }

    let (tolerance, taper_start, taper_end, add_to_active, quick_shape, brush_params) = {
        let ws = session.slot_mut::<PainterState>()?;
        let tol = args.get("tolerance").and_then(Value::as_f64).unwrap_or(f64::from(ws.vector_brush_tolerance));
        let ts = args
            .get("taper_start")
            .and_then(Value::as_f64)
            .map_or(ws.vector_brush_taper_start, |v| v as f32)
            .clamp(0.0, 0.5);
        let te = args
            .get("taper_end")
            .and_then(Value::as_f64)
            .map_or(ws.vector_brush_taper_end, |v| v as f32)
            .clamp(0.0, 0.5);
        let add = args.get("add_to_active").and_then(Value::as_bool).unwrap_or(ws.vector_brush_add_to_active);
        let qs = args.get("quick_shape").and_then(Value::as_bool).unwrap_or(false);
        let params = resolve_brush_params(ws, &json!({}));
        (tol, ts, te, add, qs, params)
    };

    let (subpath, quick_shape_kind) =
        if quick_shape && let Some(qs) = crate::vector_hybrid_ops::classify_quick_shape(&samples) {
            (qs.subpath, Some(qs.kind))
        } else {
            (fit_cubic_bezier(&samples, tolerance), None)
        };
    let knot_count = subpath.knots.len();
    let live_brush = LiveBrushStroke { enabled: true, params: brush_params, taper_start, taper_end };

    let (doc_id, rev, layer_id, dirty) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let bounds = PixelRect::from_size(doc_size);

        let append_target_id: Option<u64> = if add_to_active {
            doc.active_layer_id.and_then(|aid| {
                let layer = doc.layer(aid)?;
                if layer.locked {
                    return None;
                }
                match &layer.kind {
                    LayerKind::Vector(v) if v.brush_stroke.is_some() && v.live_shape.is_none() => Some(aid),
                    LayerKind::Group { children, vector_layer: true, .. } => children.last().and_then(|c| {
                        (!c.locked
                            && matches!(&c.kind, LayerKind::Vector(v) if v.brush_stroke.is_some() && v.live_shape.is_none()))
                        .then_some(c.id)
                    }),
                    _ => None,
                }
            })
        } else {
            None
        };

        let (lid, dirty) = if let Some(lid) = append_target_id {
            if let Some(layer) = doc.layer_mut(lid)
                && let LayerKind::Vector(ref mut data) = layer.kind
            {
                let old_dirty = vector_data_dirty_rect(data, doc_size);
                data.path.subpaths.push(subpath);
                data.brush_stroke = Some(live_brush);
                data.rebuild_cache(bounds);
                let new_dirty = vector_data_dirty_rect(data, doc_size);
                let combined = match (old_dirty, new_dirty) {
                    (Some(a), Some(b)) => Some(a.union(&b)),
                    (a, b) => a.or(b),
                };
                doc.active_layer_id = Some(lid);
                doc.move_layer_selection = vec![lid];
                (lid, combined)
            } else {
                return Err(EngineError::Failed("active vector layer missing".to_string()));
            }
        } else {
            let id = doc.alloc_layer_id();
            let name = format!("Vector Brush {id}");
            let mut path = VectorPath::default();
            path.subpaths.push(subpath);
            let mut data = VectorLayerData::new_live(path, None, None, None, bounds);
            data.brush_stroke = Some(live_brush);
            data.rebuild_cache(bounds);
            let dirty = vector_data_dirty_rect(&data, doc_size);
            let node = LayerNode::new(id, name, LayerKind::Vector(data));
            let (child_id, _) = doc.insert_into_vector_layer(node).map_err(EngineError::Failed)?;
            (child_id, dirty)
        };
        doc.touch();
        (doc.id, doc.revision, lid, dirty)
    };

    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "layer_id": layer_id, "knots": knot_count, "quick_shape": quick_shape_kind }))
}

/// Command `painter.vectorBrush.set`: configures Vector Brush options and live-updates active Vector Brush layer.
pub fn handle_vector_brush_set(session: &mut Session, args: &Value) -> Result<Value> {
    let (tol, ts, te, add) = {
        let ws = session.slot_mut::<PainterState>()?;
        if let Some(v) = args.get("tolerance").and_then(Value::as_f64) {
            ws.vector_brush_tolerance = (v as f32).clamp(0.4, 24.0);
        }
        if let Some(v) = args.get("taper_start").and_then(Value::as_f64) {
            ws.vector_brush_taper_start = (v as f32).clamp(0.0, 0.5);
        }
        if let Some(v) = args.get("taper_end").and_then(Value::as_f64) {
            ws.vector_brush_taper_end = (v as f32).clamp(0.0, 0.5);
        }
        if let Some(v) = args.get("add_to_active").and_then(Value::as_bool) {
            ws.vector_brush_add_to_active = v;
        }
        if let Some(v) = args.get("quick_shape").and_then(Value::as_bool) {
            ws.vector_brush_quick_shape = v;
        }
        (
            ws.vector_brush_tolerance,
            ws.vector_brush_taper_start,
            ws.vector_brush_taper_end,
            ws.vector_brush_add_to_active,
        )
    };

    // If taper changed and active layer is a live Vector Brush layer, live-update its cache.
    let taper_changed = args.get("taper_start").is_some() || args.get("taper_end").is_some();
    if taper_changed {
        let updated = {
            let slot = session.slot_mut::<PainterDocumentSlot>()?;
            if let Some(doc) = slot.active_doc_mut()
                && let Some(lid) = doc.active_layer_id
            {
                let doc_size = doc.size;
                let bounds = PixelRect::from_size(doc_size);
                if let Some(layer) = doc.layer_mut(lid)
                    && !layer.locked
                    && let LayerKind::Vector(ref mut data) = layer.kind
                    && data.brush_stroke.is_some()
                {
                    let old_dirty = vector_data_dirty_rect(data, doc_size);
                    if let Some(ref mut bs) = data.brush_stroke {
                        bs.taper_start = ts;
                        bs.taper_end = te;
                    }
                    data.rebuild_cache(bounds);
                    let new_dirty = vector_data_dirty_rect(data, doc_size);
                    let dirty = match (old_dirty, new_dirty) {
                        (Some(a), Some(b)) => Some(a.union(&b)),
                        (a, b) => a.or(b),
                    };
                    doc.touch();
                    Some((doc.id, doc.revision, dirty))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some((doc_id, rev, dirty)) = updated {
            session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
        }
    }

    Ok(json!({
        "tolerance": tol,
        "taper_start": ts,
        "taper_end": te,
        "add_to_active": add,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_cubic_bezier_simplifies_dense_arc_and_preserves_width_scale() {
        let samples: Vec<RawStrokeSample> = (0..=40)
            .map(|i| {
                let t = f64::from(i) / 40.0;
                let angle = t * std::f64::consts::PI;
                let pressure = 0.3 + 0.7 * (t * std::f64::consts::PI).sin() as f32;
                RawStrokeSample::new(100.0 + 80.0 * angle.cos(), 100.0 + 80.0 * angle.sin(), pressure)
            })
            .collect();
        let sub = fit_cubic_bezier(&samples, 2.0);
        assert!(!sub.closed);
        assert!(sub.knots.len() >= 3 && sub.knots.len() < 15, "expected compact knots, got {}", sub.knots.len());
        assert!((sub.knots[0].width_scale - 0.3).abs() < 0.05);
        assert!(sub.knots.iter().any(|k| k.smooth));
        assert!(sub.knots.iter().any(|k| k.width_scale > 0.8));
    }

    #[test]
    fn fit_cubic_bezier_preserves_sharp_corner() {
        let samples = vec![
            RawStrokeSample::new(0.0, 0.0, 1.0),
            RawStrokeSample::new(50.0, 0.0, 1.0),
            RawStrokeSample::new(100.0, 0.0, 1.0),
            RawStrokeSample::new(100.0, 50.0, 1.0),
            RawStrokeSample::new(100.0, 100.0, 1.0),
        ];
        let sub = fit_cubic_bezier(&samples, 1.5);
        assert_eq!(sub.knots.len(), 3);
        assert!(!sub.knots[1].smooth, "90-degree corner should remain sharp");
    }

    #[test]
    fn vector_brush_commit_creates_live_vector_layer_and_supports_live_updates() {
        use photon_painter_engine_core::CommandInvocation;

        let mut install = photon_painter_engine_core::Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = photon_painter_engine_core::Session::from_install(install);
        assert!(
            session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 256, "height": 256 }))).is_ok()
        );
        assert!(
            session.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "vector_brush" }))).is_ok()
        );
        assert!(
            session
                .execute(CommandInvocation::new(
                    "painter.brush.set",
                    json!({ "size": 14.0, "fg_color": [220, 40, 40, 255] }),
                ))
                .is_ok()
        );
        let res = session.execute(CommandInvocation::new(
            "painter.vectorBrush.commit",
            json!({
                "points": [[20.0, 40.0, 0.5], [80.0, 60.0, 1.0], [160.0, 40.0, 0.7], [220.0, 90.0, 0.4]],
                "taper_start": 0.2,
                "taper_end": 0.2
            }),
        ));
        assert!(res.is_ok(), "vectorBrush.commit failed: {res:?}");
        let docs = session.slot::<PainterDocumentSlot>().ok();
        let active_layer = docs.and_then(|d| d.active_doc()).and_then(|d| d.active_layer());
        let has_pixels = active_layer.is_some_and(|l| match &l.kind {
            LayerKind::Vector(v) => v.brush_stroke.is_some() && !v.cache.tiles().is_empty(),
            _ => false,
        });
        assert!(has_pixels, "expected rasterized LiveBrushStroke tiles on Vector layer");

        // Live-updating brush size while VectorBrush is active re-renders the active Vector Brush layer.
        assert!(session.execute(CommandInvocation::new("painter.brush.set", json!({ "size": 28.0 }))).is_ok());
        let updated_size = session.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc()).and_then(|d| {
            d.active_layer().and_then(|l| match &l.kind {
                LayerKind::Vector(v) => v.brush_stroke.map(|b| b.params.size),
                _ => None,
            })
        });
        assert_eq!(updated_size, Some(28.0));
    }

    #[test]
    fn add_vector_layer_creates_empty_vector_and_reuses_for_brush_and_shape() {
        use photon_painter_engine_core::CommandInvocation;

        let mut install = photon_painter_engine_core::Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = photon_painter_engine_core::Session::from_install(install);
        assert!(
            session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 256, "height": 256 }))).is_ok()
        );

        let added = session.execute(CommandInvocation::new("painter.layer.addVector", json!({ "name": "My Vector" })));
        assert!(added.is_ok(), "painter.layer.addVector failed: {added:?}");
        let vec_id = added.ok().and_then(|v| v.data.get("layer_id").and_then(Value::as_u64));
        assert!(vec_id.is_some());

        let is_empty_vec = session
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|d| d.active_doc())
            .and_then(|d| d.active_layer())
            .is_some_and(|l| {
                Some(l.id) == vec_id
                    && l.name == "My Vector"
                    && matches!(&l.kind, LayerKind::Group { children, vector_layer: true, .. } if children.is_empty())
            });
        assert!(is_empty_vec, "expected active empty Vector Layer container");

        // Undo & Redo
        assert!(session.execute(CommandInvocation::new("engine.history.undo", json!({}))).is_ok());
        assert_eq!(
            session.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc()).map(|d| d.layers.len()),
            Some(1)
        );
        assert!(session.execute(CommandInvocation::new("engine.history.redo", json!({}))).is_ok());
        assert_eq!(
            session.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc()).map(|d| d.layers.len()),
            Some(2)
        );

        // Vector Brush stroke inserts into the active Vector Layer container without creating a new top-level layer.
        let brush_res = session.execute(CommandInvocation::new(
            "painter.vectorBrush.commit",
            json!({ "points": [[20.0, 20.0, 1.0], [100.0, 80.0, 1.0], [180.0, 40.0, 1.0]] }),
        ));
        assert!(brush_res.is_ok(), "vectorBrush.commit failed: {brush_res:?}");
        let brush_layer_id = brush_res.ok().and_then(|v| v.data.get("layer_id").and_then(Value::as_u64));
        assert!(brush_layer_id.is_some() && brush_layer_id != vec_id);

        // A second Vector Brush stroke appends to the same brush object (grouped).
        let brush_res2 = session.execute(CommandInvocation::new(
            "painter.vectorBrush.commit",
            json!({ "points": [[30.0, 90.0, 1.0], [120.0, 130.0, 1.0]] }),
        ));
        assert!(brush_res2.is_ok());
        assert_eq!(brush_res2.ok().and_then(|v| v.data.get("layer_id").and_then(Value::as_u64)), brush_layer_id);

        // Shape and Text created while inside the Vector Layer become sibling children inside the same Vector Layer.
        let shape_res = session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({ "x0": 20.0, "y0": 20.0, "x1": 120.0, "y1": 100.0 }),
        ));
        assert!(shape_res.is_ok(), "shape.create failed: {shape_res:?}");
        let text_res = session
            .execute(CommandInvocation::new("painter.text.create", json!({ "body": "Hello", "x": 30.0, "y": 40.0 })));
        assert!(text_res.is_ok(), "text.create failed: {text_res:?}");

        let (top_count, child_count) = session
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|d| d.active_doc())
            .map(|d| {
                let kids = d
                    .layers
                    .get(1)
                    .and_then(|l| match &l.kind {
                        LayerKind::Group { children, vector_layer: true, .. } => Some(children.len()),
                        _ => None,
                    })
                    .unwrap_or(0);
                (d.layers.len(), kids)
            })
            .unwrap_or((0, 0));
        assert_eq!(top_count, 2, "all vector/text objects stay inside the active Vector Layer");
        assert_eq!(child_count, 3, "expected [VectorBrush, Shape, Text] children");

        // Dropping a Raster layer into a Vector Layer must be rejected.
        let raster_id = session
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|d| d.active_doc())
            .map(|d| d.layers[0].id)
            .unwrap_or(1);
        let drop_res = session
            .execute(CommandInvocation::new("painter.layer.reorder", json!({ "id": raster_id, "parent_id": vec_id })));
        assert!(drop_res.is_err(), "raster layer must not be allowed inside a Vector Layer");

        // Creating Text while on a Raster layer auto-creates a new Vector Layer container.
        assert!(session.execute(CommandInvocation::new("painter.layer.select", json!({ "id": raster_id }))).is_ok());
        assert!(
            session
                .execute(CommandInvocation::new(
                    "painter.text.create",
                    json!({ "body": "NewVec", "x": 10.0, "y": 10.0 })
                ))
                .is_ok()
        );
        let top_after_text =
            session.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc()).map(|d| d.layers.len());
        assert_eq!(top_after_text, Some(3), "Text on Raster creates a new Vector Layer container");
    }

    #[test]
    fn raster_paint_blocked_on_vector_layer_but_mask_paint_and_break_apart_work() {
        use photon_painter_engine_core::CommandInvocation;

        let mut install = photon_painter_engine_core::Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = photon_painter_engine_core::Session::from_install(install);
        assert!(
            session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 }))).is_ok()
        );
        let added = session.execute(CommandInvocation::new("painter.layer.addVector", json!({ "name": "Ink" })));
        let vec_id = added.ok().and_then(|v| v.data.get("layer_id").and_then(Value::as_u64));
        assert!(vec_id.is_some());

        // Raster brush and fill on Vector Layer container must be rejected without creating a new layer.
        assert!(
            session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 20.0 }))).is_err()
        );
        assert!(session.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 20.0, "y": 20.0 }))).is_err());
        assert_eq!(
            session.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc()).map(|d| d.layers.len()),
            Some(2)
        );

        // Adding a Layer Mask on the Vector Layer allows painting onto the mask.
        assert!(session.execute(CommandInvocation::new("painter.mask.add", json!({ "mode": "reveal" }))).is_ok());
        assert!(
            session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 20.0 }))).is_ok()
        );
        assert!(session.execute(CommandInvocation::new("painter.stroke.end", json!({}))).is_ok());

        // Switch back to content, draw 2 grouped VectorBrush strokes, then Break Apart inside the Vector Layer.
        assert!(
            session
                .execute(CommandInvocation::new("painter.layer.select", json!({ "id": vec_id, "target": "content" })))
                .is_ok()
        );
        assert!(
            session
                .execute(CommandInvocation::new(
                    "painter.vectorBrush.commit",
                    json!({ "points": [[10.0, 10.0, 1.0], [60.0, 20.0, 1.0]] }),
                ))
                .is_ok()
        );
        assert!(
            session
                .execute(CommandInvocation::new(
                    "painter.vectorBrush.commit",
                    json!({ "points": [[10.0, 60.0, 1.0], [60.0, 80.0, 1.0]] }),
                ))
                .is_ok()
        );
        // Raster brush on child vector object is also blocked.
        assert!(
            session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 20.0 }))).is_err()
        );

        // Select parent Vector Layer container and Break Apart splits the grouped brush strokes into 2 child objects.
        assert!(session.execute(CommandInvocation::new("painter.layer.select", json!({ "id": vec_id }))).is_ok());
        let split = session.execute(CommandInvocation::new("painter.path.breakApart", json!({})));
        assert!(split.is_ok(), "breakApart failed: {split:?}");
        assert_eq!(split.ok().and_then(|v| v.data.get("count").and_then(Value::as_u64)), Some(2));
        let children_after = session
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|d| d.active_doc())
            .and_then(|d| d.layers.get(1))
            .and_then(|l| match &l.kind {
                LayerKind::Group { children, vector_layer: true, .. } => Some(children.len()),
                _ => None,
            });
        assert_eq!(children_after, Some(2));

        // Undo collapses back to 1 grouped brush child inside the Vector Layer.
        assert!(session.execute(CommandInvocation::new("engine.history.undo", json!({}))).is_ok());
        let children_undone = session
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|d| d.active_doc())
            .and_then(|d| d.layers.get(1))
            .and_then(|l| match &l.kind {
                LayerKind::Group { children, vector_layer: true, .. } => Some(children.len()),
                _ => None,
            });
        assert_eq!(children_undone, Some(1));
    }
}
