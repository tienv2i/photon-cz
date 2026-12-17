//! Vector Path Geometry Ops (`L2`, zero GUI): `strokeToPath`, `simplify`, `offset`, and `fromSelection`.

use std::collections::HashMap;

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::layer_ops::insert_layer_above_active;
use crate::shapes::{DEFAULT_FLATTEN_TOL, VectorKnot, VectorLayerData, VectorPath, VectorSubpath};
use crate::tools::PainterState;
use crate::vector::{FillRule, PathOp, stroke_polylines};
use crate::vector_boolean::{clean_closed_poly, clean_offset_polygon, signed_area};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn poly_to_subpath(pts: &[(f64, f64)], closed: bool, op: PathOp) -> VectorSubpath {
    let knots = pts.iter().map(|&(x, y)| VectorKnot::corner(x, y)).collect();
    VectorSubpath { knots, closed, op }
}

/// Converts the active vector layer's stroke into closed filled outlines (`Stroke to Path`).
pub fn handle_path_stroke_to_path(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(ref mut data) = layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
    };
    let stroke = data.stroke.ok_or_else(|| EngineError::Failed("vector layer has no stroke".to_string()))?;
    if stroke.width <= 0.05 {
        return Err(EngineError::Failed("stroke width must be > 0".to_string()));
    }
    let polys: Vec<(Vec<(f64, f64)>, bool)> =
        data.path.subpaths.iter().map(|s| s.to_polyline(DEFAULT_FLATTEN_TOL * 4.0)).collect();
    let outlines = stroke_polylines(&polys, f64::from(stroke.width));
    if outlines.is_empty() {
        return Err(EngineError::Failed("stroke produced no outline geometry".to_string()));
    }
    let subpaths: Vec<VectorSubpath> =
        outlines.iter().filter(|p| p.len() >= 3).map(|p| poly_to_subpath(p, true, PathOp::Combine)).collect();
    let count = subpaths.len();
    data.path = VectorPath { subpaths, fill_rule: FillRule::NonZero, inverted: false };
    data.fill_color = Some(stroke.color);
    data.stroke = None;
    data.live_shape = None;
    data.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "layer_id": lid, "subpaths": count }))
}

fn perp_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-12 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    ((dy * p.0 - dx * p.1 + b.0 * a.1 - b.1 * a.0).abs()) / len_sq.sqrt()
}

fn rdp_simplify(pts: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let mut best_i = lo;
        let mut best_d = 0.0_f64;
        for i in (lo + 1)..hi {
            let d = perp_dist(pts[i], pts[lo], pts[hi]);
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        if best_d > tol {
            keep[best_i] = true;
            stack.push((lo, best_i));
            stack.push((best_i, hi));
        }
    }
    pts.iter().enumerate().filter_map(|(i, &p)| keep[i].then_some(p)).collect()
}

/// Reduces redundant anchor points on the active vector layer using Ramer-Douglas-Peucker simplification.
pub fn handle_path_simplify(session: &mut Session, args: &Value) -> Result<Value> {
    let tol = args.get("tolerance").and_then(Value::as_f64).unwrap_or(2.0).clamp(0.25, 64.0);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(ref mut data) = layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
    };
    let mut before_knots = 0usize;
    let mut after_knots = 0usize;
    for sub in &mut data.path.subpaths {
        before_knots += sub.knots.len();
        let mut pts: Vec<(f64, f64)> = sub.knots.iter().map(|k| (k.anchor[0], k.anchor[1])).collect();
        if sub.closed && pts.len() >= 3 {
            pts.push(pts[0]);
            let mut simplified = rdp_simplify(&pts, tol);
            if simplified.len() > 3 {
                simplified.pop();
            }
            if simplified.len() >= 3 {
                sub.knots = simplified.into_iter().map(|(x, y)| VectorKnot::corner(x, y)).collect();
            }
        } else if pts.len() >= 3 {
            let simplified = rdp_simplify(&pts, tol);
            sub.knots = simplified.into_iter().map(|(x, y)| VectorKnot::corner(x, y)).collect();
        }
        after_knots += sub.knots.len();
    }
    data.live_shape = None;
    data.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "layer_id": lid, "before_knots": before_knots, "after_knots": after_knots }))
}

fn offset_polygon(pts: &[(f64, f64)], dist: f64, closed: bool) -> Vec<(f64, f64)> {
    let n = pts.len();
    if n < 2 {
        return pts.to_vec();
    }
    // Positive distance expands outward regardless of CW/CCW winding.
    let sign = if closed && signed_area(pts) < 0.0 { -1.0 } else { 1.0 };
    let d = dist * sign;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = if i == 0 { if closed { pts[n - 1] } else { pts[0] } } else { pts[i - 1] };
        let cur = pts[i];
        let next = if i + 1 == n { if closed { pts[0] } else { pts[n - 1] } } else { pts[i + 1] };
        let e1 = (cur.0 - prev.0, cur.1 - prev.1);
        let e2 = (next.0 - cur.0, next.1 - cur.1);
        let l1 = e1.0.hypot(e1.1);
        let l2 = e2.0.hypot(e2.1);
        let n1 = if l1 > 1e-9 { (e1.1 / l1, -e1.0 / l1) } else { (0.0, 0.0) };
        let n2 = if l2 > 1e-9 { (e2.1 / l2, -e2.0 / l2) } else { (0.0, 0.0) };
        let bx = n1.0 + n2.0;
        let by = n1.1 + n2.1;
        let bl = bx.hypot(by);
        if bl > 1e-6 {
            let nx = bx / bl;
            let ny = by / bl;
            let cos_half = (nx * n1.0 + ny * n1.1).abs().max(0.33);
            let scale = (d / cos_half).clamp(-d.abs() * 3.0, d.abs() * 3.0);
            out.push((cur.0 + nx * scale, cur.1 + ny * scale));
        } else {
            out.push((cur.0 + n2.0 * d, cur.1 + n2.1 * d));
        }
    }
    out
}

/// Offsets all subpaths of the active vector layer outward (`distance > 0`) or inward (`distance < 0`),
/// flattening Bézier curves first and cleaning self-intersections on closed insets.
pub fn handle_path_offset(session: &mut Session, args: &Value) -> Result<Value> {
    let dist = args.get("distance").and_then(Value::as_f64).unwrap_or(4.0);
    if !dist.is_finite() || dist.abs() > 500.0 {
        return Err(invalid("painter.path.offset", "`distance` must be finite in -500..=500"));
    }
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(ref mut data) = layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
    };
    if dist.abs() < 1e-6 {
        return Ok(json!({ "layer_id": lid, "distance": 0.0, "subpaths": data.path.subpaths.len() }));
    }
    let mut next_subpaths = Vec::with_capacity(data.path.subpaths.len());
    for sub in &data.path.subpaths {
        let (raw_pts, closed) = sub.to_polyline(DEFAULT_FLATTEN_TOL * 4.0);
        if closed {
            let orig = clean_closed_poly(&raw_pts);
            if orig.is_empty() {
                continue;
            }
            let shifted = offset_polygon(&orig, dist, true);
            let cleaned_rings = clean_offset_polygon(&shifted, &orig, dist < 0.0);
            for mut ring in cleaned_rings {
                if ring.len() > 64 {
                    ring.push(ring[0]);
                    let mut simp = rdp_simplify(&ring, 0.2);
                    if simp.len() > 3 {
                        simp.pop();
                    }
                    if simp.len() >= 3 {
                        ring = simp;
                    }
                }
                next_subpaths.push(poly_to_subpath(&ring, true, sub.op));
            }
        } else if raw_pts.len() >= 2 {
            let shifted = offset_polygon(&raw_pts, dist, false);
            next_subpaths.push(poly_to_subpath(&shifted, false, sub.op));
        }
    }
    if next_subpaths.is_empty() {
        return Err(EngineError::Failed("path collapsed completely under inward inset".to_string()));
    }
    let count = next_subpaths.len();
    data.path.subpaths = next_subpaths;
    data.live_shape = None;
    data.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "layer_id": lid, "distance": dist, "subpaths": count }))
}

/// Opens the numeric `Offset / Inset Path…` dialog (`distance` in `-500..=500` px).
pub fn handle_dialog_path_offset(session: &mut Session, _args: &Value) -> Result<Value> {
    let field_specs = vec![DialogFieldSpec {
        key: "distance".to_string(),
        label: "Distance (px)".to_string(),
        label_key: Some("painter.dialog.path.offset_distance".to_string()),
        kind: DialogFieldKind::Number { min: -500.0, max: 500.0, step: 1.0 },
        disabled: false,
    }];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.path.offset",
            "title": "Offset / Inset Path",
            "title_key": "painter.menu.path.offset_dialog",
            "confirm_command": "painter.path.offset",
            "fields": { "distance": 4.0 },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "painter.path.offset" }))
}

/// Traces boundary contours of the active `doc.selection` into a new editable Vector layer (`Selection to Path`).
pub fn handle_path_from_selection(session: &mut Session, args: &Value) -> Result<Value> {
    let tol = args.get("tolerance").and_then(Value::as_f64).unwrap_or(1.5).clamp(0.25, 16.0);
    let fg = session.slot::<PainterState>()?.fg_color;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let sel = doc.selection.as_ref().ok_or_else(|| EngineError::Failed("no active selection".to_string()))?;
    let sel_bounds = sel.bounds().ok_or_else(|| EngineError::Failed("selection is empty".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let mut adj: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
    for y in sel_bounds.y0..sel_bounds.y1 {
        for x in sel_bounds.x0..sel_bounds.x1 {
            if sel.byte_at(x, y) < 128 {
                continue;
            }
            if sel.byte_at(x, y - 1) < 128 {
                adj.entry((x, y)).or_default().push((x + 1, y));
            }
            if sel.byte_at(x + 1, y) < 128 {
                adj.entry((x + 1, y)).or_default().push((x + 1, y + 1));
            }
            if sel.byte_at(x, y + 1) < 128 {
                adj.entry((x + 1, y + 1)).or_default().push((x, y + 1));
            }
            if sel.byte_at(x - 1, y) < 128 {
                adj.entry((x, y + 1)).or_default().push((x, y));
            }
        }
    }
    let mut subpaths = Vec::new();
    while let Some(&start) = adj.keys().next() {
        let mut loop_pts = vec![(f64::from(start.0), f64::from(start.1))];
        let mut cur = start;
        loop {
            let next = adj.get_mut(&cur).and_then(Vec::pop);
            if adj.get(&cur).is_some_and(Vec::is_empty) {
                adj.remove(&cur);
            }
            let Some(nxt) = next else { break };
            if nxt == start {
                break;
            }
            loop_pts.push((f64::from(nxt.0), f64::from(nxt.1)));
            cur = nxt;
        }
        if loop_pts.len() >= 3 {
            loop_pts.push(loop_pts[0]);
            let mut simplified = rdp_simplify(&loop_pts, tol);
            if simplified.len() > 3 {
                simplified.pop();
            }
            if simplified.len() >= 3 {
                subpaths.push(poly_to_subpath(&simplified, true, PathOp::Combine));
            }
        }
    }
    if subpaths.is_empty() {
        return Err(EngineError::Failed("selection produced no vector contour".to_string()));
    }
    let count = subpaths.len();
    let path = VectorPath { subpaths, fill_rule: FillRule::EvenOdd, inverted: false };
    let data = VectorLayerData::new(path, Some(fg), None, bounds);
    let id = doc.alloc_layer_id();
    let layer = LayerNode::new(id, format!("Selection Path {id}"), LayerKind::Vector(data));
    insert_layer_above_active(doc, layer);
    doc.touch();
    Ok(json!({ "layer_id": id, "subpaths": count }))
}
