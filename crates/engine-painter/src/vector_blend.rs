//! Vector Path Blend (`painter.path.blend` & `painter.dialog.path.blend`, `L2`, zero GUI).
//!
//! Smoothly interpolates `N` intermediate editable vector layers (geometry, fill RGBA, stroke RGBA
//! and width) between two selected vector layers or two subpaths of the active vector layer,
//! grouped into a `LayerKind::Group` in one undoable step.

use photon_cz_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_cz_engine_ui::{DialogFieldKind, DialogFieldSpec, Rgba8};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::shapes::{ShapeStroke, VectorKnot, VectorLayerData, VectorPath, VectorSubpath};
use crate::vector::{FillRule, PathOp};
use crate::vector_boolean::BOOLEAN_FLATTEN_TOL;
use crate::vector_ops::{collect_target_vector_ids, remove_layers_by_ids_rec};

type Pt = (f64, f64);

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn resample_polyline(raw: &[Pt], closed: bool, count: usize) -> Vec<Pt> {
    if raw.is_empty() || count == 0 {
        return Vec::new();
    }
    if raw.len() == 1 || count == 1 {
        return vec![raw[0]; count];
    }
    let mut pts = raw.to_vec();
    if closed
        && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
        && (first.0 - last.0).hypot(first.1 - last.1) > 1e-6
    {
        pts.push(first);
    }
    let mut cum = Vec::with_capacity(pts.len());
    cum.push(0.0_f64);
    for w in pts.windows(2) {
        let seg_len = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        let prev = cum.last().copied().unwrap_or(0.0);
        cum.push(prev + seg_len);
    }
    let total = cum.last().copied().unwrap_or(0.0);
    if total <= 1e-9 {
        return vec![pts[0]; count];
    }

    let denom = if closed { count as f64 } else { (count - 1).max(1) as f64 };
    let mut out = Vec::with_capacity(count);
    let mut seg_idx = 0usize;
    for i in 0..count {
        let target = total * (i as f64 / denom);
        while seg_idx + 1 < cum.len() && cum[seg_idx + 1] < target {
            seg_idx += 1;
        }
        let s0 = cum[seg_idx];
        let s1 = cum.get(seg_idx + 1).copied().unwrap_or(total);
        let p0 = pts[seg_idx];
        let p1 = pts.get(seg_idx + 1).copied().unwrap_or(p0);
        let frac = if (s1 - s0) > 1e-9 { ((target - s0) / (s1 - s0)).clamp(0.0, 1.0) } else { 0.0 };
        out.push((p0.0 + (p1.0 - p0.0) * frac, p0.1 + (p1.1 - p0.1) * frac));
    }
    out
}

fn align_closed_correspondence(a: &[Pt], b: &[Pt]) -> Vec<Pt> {
    let n = a.len();
    if n == 0 || b.len() != n {
        return b.to_vec();
    }
    let mut best_cost = f64::INFINITY;
    let mut best_shift = 0usize;
    let mut best_rev = false;

    for rev in [false, true] {
        for shift in 0..n {
            let mut cost = 0.0_f64;
            for (i, &(ax, ay)) in a.iter().enumerate() {
                let bi = if rev { (n + shift - i) % n } else { (shift + i) % n };
                let dx = ax - b[bi].0;
                let dy = ay - b[bi].1;
                cost += dx * dx + dy * dy;
            }
            if cost < best_cost {
                best_cost = cost;
                best_shift = shift;
                best_rev = rev;
            }
        }
    }

    let mut aligned = Vec::with_capacity(n);
    for i in 0..n {
        let bi = if best_rev { (n + best_shift - i) % n } else { (best_shift + i) % n };
        aligned.push(b[bi]);
    }
    aligned
}

fn lerp_u8(a: u8, b: u8, t: f64) -> u8 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round().clamp(0.0, 255.0) as u8
}

fn lerp_rgba(a: Rgba8, b: Rgba8, t: f64) -> Rgba8 {
    Rgba8::rgba(lerp_u8(a.r, b.r, t), lerp_u8(a.g, b.g, t), lerp_u8(a.b, b.b, t), lerp_u8(a.a, b.a, t))
}

fn lerp_fill(a: Option<Rgba8>, b: Option<Rgba8>, t: f64) -> Option<Rgba8> {
    match (a, b) {
        (Some(ca), Some(cb)) => Some(lerp_rgba(ca, cb, t)),
        (Some(ca), None) => Some(lerp_rgba(ca, Rgba8::rgba(ca.r, ca.g, ca.b, 0), t)),
        (None, Some(cb)) => Some(lerp_rgba(Rgba8::rgba(cb.r, cb.g, cb.b, 0), cb, t)),
        (None, None) => None,
    }
}

fn lerp_stroke(a: Option<ShapeStroke>, b: Option<ShapeStroke>, t: f64) -> Option<ShapeStroke> {
    let a_on = a.filter(|s| s.enabled && s.width > 0.0);
    let b_on = b.filter(|s| s.enabled && s.width > 0.0);
    match (a_on, b_on) {
        (Some(sa), Some(sb)) => Some(ShapeStroke {
            enabled: true,
            width: (f64::from(sa.width) + (f64::from(sb.width) - f64::from(sa.width)) * t) as f32,
            color: lerp_rgba(sa.color, sb.color, t),
            ..sa
        }),
        (Some(sa), None) => Some(ShapeStroke {
            enabled: true,
            width: (f64::from(sa.width) * (1.0 - t)).max(0.25) as f32,
            color: lerp_rgba(sa.color, Rgba8::rgba(sa.color.r, sa.color.g, sa.color.b, 0), t),
            ..sa
        }),
        (None, Some(sb)) => Some(ShapeStroke {
            enabled: true,
            width: (f64::from(sb.width) * t).max(0.25) as f32,
            color: lerp_rgba(Rgba8::rgba(sb.color.r, sb.color.g, sb.color.b, 0), sb.color, t),
            ..sb
        }),
        (None, None) => None,
    }
}

struct BlendEndpoint {
    subpath: VectorSubpath,
    fill: Option<Rgba8>,
    stroke: Option<ShapeStroke>,
    fill_rule: FillRule,
}

fn replace_layer_in_tree_rec(layers: &mut [LayerNode], target_id: u64, node: LayerNode) -> bool {
    if let Some(pos) = layers.iter().position(|l| l.id == target_id) {
        layers[pos] = node;
        return true;
    }
    for layer in layers.iter_mut() {
        if let LayerKind::Group { children, .. } = &mut layer.kind
            && replace_layer_in_tree_rec(children, target_id, node.clone())
        {
            return true;
        }
    }
    false
}

/// Generates `steps` (`1..=64`) smoothly interpolated vector layers between 2 selected vector layers
/// (or 2 subpaths of the active vector layer) and wraps the result in a `LayerKind::Group`.
pub fn handle_path_blend(session: &mut Session, args: &Value) -> Result<Value> {
    let steps = args
        .get("steps")
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.round().max(0.0) as u64)))
        .unwrap_or(5);
    if !(1..=64).contains(&steps) {
        return Err(invalid("painter.path.blend", "`steps` must be an integer in 1..=64"));
    }
    let steps = steps as usize;

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let ids = collect_target_vector_ids(doc);
    if ids.is_empty() {
        return Err(EngineError::Failed("no vector layer selected".to_string()));
    }

    let (anchor_id, remove_extra, start, end) = if ids.len() >= 2 {
        let start_id = ids[0];
        let end_id = ids[ids.len() - 1];
        let LayerKind::Vector(va) =
            &doc.layer(start_id).ok_or_else(|| EngineError::Failed("start vector layer not found".to_string()))?.kind
        else {
            return Err(EngineError::Failed("start layer is not a vector layer".to_string()));
        };
        let LayerKind::Vector(vb) =
            &doc.layer(end_id).ok_or_else(|| EngineError::Failed("end vector layer not found".to_string()))?.kind
        else {
            return Err(EngineError::Failed("end layer is not a vector layer".to_string()));
        };
        let sub_a = va
            .path
            .subpaths
            .first()
            .cloned()
            .ok_or_else(|| EngineError::Failed("start vector layer has no subpaths".to_string()))?;
        let sub_b = vb
            .path
            .subpaths
            .first()
            .cloned()
            .ok_or_else(|| EngineError::Failed("end vector layer has no subpaths".to_string()))?;
        (
            start_id,
            vec![end_id],
            BlendEndpoint { subpath: sub_a, fill: va.fill_color, stroke: va.stroke, fill_rule: va.path.fill_rule },
            BlendEndpoint { subpath: sub_b, fill: vb.fill_color, stroke: vb.stroke, fill_rule: vb.path.fill_rule },
        )
    } else {
        let lid = ids[0];
        let LayerKind::Vector(v) =
            &doc.layer(lid).ok_or_else(|| EngineError::Failed("vector layer not found".to_string()))?.kind
        else {
            return Err(EngineError::Failed("layer is not a vector layer".to_string()));
        };
        if v.path.subpaths.len() < 2 {
            return Err(EngineError::Failed("need at least 2 vector layers or subpaths to blend".to_string()));
        }
        let sub_a = v.path.subpaths[0].clone();
        let sub_b = v.path.subpaths[v.path.subpaths.len() - 1].clone();
        (
            lid,
            Vec::new(),
            BlendEndpoint { subpath: sub_a, fill: v.fill_color, stroke: v.stroke, fill_rule: v.path.fill_rule },
            BlendEndpoint { subpath: sub_b, fill: v.fill_color, stroke: v.stroke, fill_rule: v.path.fill_rule },
        )
    };

    let (raw_a, closed_a) = start.subpath.to_polyline(BOOLEAN_FLATTEN_TOL);
    let (raw_b, closed_b) = end.subpath.to_polyline(BOOLEAN_FLATTEN_TOL);
    if raw_a.len() < 2 || raw_b.len() < 2 {
        return Err(EngineError::Failed("blend endpoints must have at least 2 points".to_string()));
    }
    let closed = closed_a && closed_b;
    let sample_count = raw_a.len().max(raw_b.len()).clamp(16, 128);
    let pts_a = resample_polyline(&raw_a, closed, sample_count);
    let pts_b_raw = resample_polyline(&raw_b, closed, sample_count);
    let pts_b = if closed { align_closed_correspondence(&pts_a, &pts_b_raw) } else { pts_b_raw };

    let mut children = Vec::with_capacity(steps + 2);
    // Start layer.
    let start_layer_id = doc.alloc_layer_id();
    let start_data = VectorLayerData::new(
        VectorPath { subpaths: vec![start.subpath], fill_rule: start.fill_rule, inverted: false },
        start.fill,
        start.stroke,
        bounds,
    );
    children.push(LayerNode::new(start_layer_id, "Blend Start".to_string(), LayerKind::Vector(start_data)));

    // Intermediate interpolated steps.
    for i in 1..=steps {
        let t = i as f64 / (steps + 1) as f64;
        let knots: Vec<VectorKnot> = pts_a
            .iter()
            .zip(pts_b.iter())
            .map(|(&(ax, ay), &(bx, by))| VectorKnot::corner(ax + (bx - ax) * t, ay + (by - ay) * t))
            .collect();
        let sub = VectorSubpath { knots, closed, op: PathOp::Combine };
        let path = VectorPath { subpaths: vec![sub], fill_rule: start.fill_rule, inverted: false };
        let data = VectorLayerData::new(
            path,
            lerp_fill(start.fill, end.fill, t),
            lerp_stroke(start.stroke, end.stroke, t),
            bounds,
        );
        let id = doc.alloc_layer_id();
        children.push(LayerNode::new(id, format!("Blend Step {i}"), LayerKind::Vector(data)));
    }

    // End layer.
    let end_layer_id = doc.alloc_layer_id();
    let end_data = VectorLayerData::new(
        VectorPath { subpaths: vec![end.subpath], fill_rule: end.fill_rule, inverted: false },
        end.fill,
        end.stroke,
        bounds,
    );
    children.push(LayerNode::new(end_layer_id, "Blend End".to_string(), LayerKind::Vector(end_data)));

    let total_children = children.len();
    let group_id = doc.alloc_layer_id();
    let group_node =
        LayerNode::new(group_id, format!("Blend ({steps})"), LayerKind::Group { children, pass_through: true });

    if !remove_extra.is_empty() {
        remove_layers_by_ids_rec(&mut doc.layers, &remove_extra);
    }
    if !replace_layer_in_tree_rec(&mut doc.layers, anchor_id, group_node) {
        return Err(EngineError::Failed("failed to place blend group in layer tree".to_string()));
    }
    doc.active_layer_id = Some(group_id);
    doc.move_layer_selection.clear();
    doc.touch();
    Ok(json!({ "group_id": group_id, "steps": steps, "layers": total_children }))
}

/// Opens the numeric `Blend Paths…` dialog (`steps` in `1..=64`).
pub fn handle_dialog_path_blend(session: &mut Session, _args: &Value) -> Result<Value> {
    let field_specs = vec![DialogFieldSpec {
        key: "steps".to_string(),
        label: "Steps".to_string(),
        label_key: Some("painter.dialog.path.blend_steps".to_string()),
        kind: DialogFieldKind::Number { min: 1.0, max: 64.0, step: 1.0 },
        disabled: false,
    }];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.path.blend",
            "title": "Blend Paths",
            "title_key": "painter.menu.path.blend",
            "confirm_command": "painter.path.blend",
            "fields": { "steps": 5.0 },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "painter.path.blend" }))
}
