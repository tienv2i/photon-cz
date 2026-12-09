//! Multi-anchor selection, marquee selection, and direct Bézier segment bending (`L2`, zero GUI).
//!
//! Interactive `Step` commands mutate the live vector layer without touching the document
//! revision; `End` restores the pristine snapshot and delegates to one undoable commit command.

mod bend;
mod move_nodes;
mod selection;

pub use bend::{
    handle_path_bend_begin, handle_path_bend_cancel, handle_path_bend_end, handle_path_bend_step,
    handle_path_commit_bend,
};
pub use move_nodes::{
    handle_path_commit_multi_move, handle_path_move_nodes_begin, handle_path_move_nodes_cancel,
    handle_path_move_nodes_end, handle_path_move_nodes_step,
};
pub use selection::{handle_path_deselect_nodes, handle_path_select_all, handle_path_select_nodes_in_rect};

use photon_cz_engine_core::{CommandInvocation, Result, Session};
use serde_json::{Value, json};

use crate::curve_math::nearest_on_subpath;
use crate::path_edit_handlers::{active_vector_layer, invalid, num_arg, selected_nodes};
use crate::tools::{PainterState, SelectedPathNode};

pub(crate) fn parse_nodes(args: &Value) -> Vec<SelectedPathNode> {
    let Some(list) = args.get("nodes").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let Some(layer_id) = item.get("layer_id").and_then(Value::as_u64) else {
            continue;
        };
        let Some(subpath_idx) = item.get("subpath_idx").and_then(Value::as_u64) else {
            continue;
        };
        let Some(knot_idx) = item.get("knot_idx").and_then(Value::as_u64) else {
            continue;
        };
        let node = SelectedPathNode { layer_id, subpath_idx: subpath_idx as usize, knot_idx: knot_idx as usize };
        if !out.contains(&node) {
            out.push(node);
        }
    }
    out
}

pub(super) fn nodes_value(nodes: &[SelectedPathNode]) -> Value {
    json!(
        nodes
            .iter()
            .map(|n| json!({ "layer_id": n.layer_id, "subpath_idx": n.subpath_idx, "knot_idx": n.knot_idx }))
            .collect::<Vec<_>>()
    )
}

/// Hit-tests handles (priority 1), anchors (priority 2), and segment bodies (priority 3) in document space.
pub fn handle_path_hit_test(session: &mut Session, args: &Value) -> Result<Value> {
    let (_, layer_id, data) = active_vector_layer(session)?;
    let x = num_arg(args, "x").ok_or_else(|| invalid("painter.path.hitTest", "missing `x`"))?;
    let y = num_arg(args, "y").ok_or_else(|| invalid("painter.path.hitTest", "missing `y`"))?;
    let tol = num_arg(args, "tolerance").unwrap_or(10.0).max(1.0);
    let handle_tol = num_arg(args, "handle_tolerance").unwrap_or(tol).max(1.0);

    // Priority 1: Bézier control handles on currently selected nodes.
    let selected_nodes = {
        let ws = session.slot::<PainterState>()?;
        let mut nodes = ws.selected_path_nodes.clone();
        if let Some(primary) = ws.selected_path_node
            && !nodes.contains(&primary)
        {
            nodes.push(primary);
        }
        nodes
    };
    let mut best_handle: Option<(f64, usize, usize, &'static str)> = None;
    for sel in &selected_nodes {
        if sel.layer_id != layer_id {
            continue;
        }
        let Some(knot) = data.path.subpaths.get(sel.subpath_idx).and_then(|s| s.knots.get(sel.knot_idx)) else {
            continue;
        };
        for (ctrl, name) in [(knot.in_ctrl, "in"), (knot.out_ctrl, "out")] {
            if (ctrl[0] - knot.anchor[0]).hypot(ctrl[1] - knot.anchor[1]) <= 1.5 {
                continue;
            }
            let d = (x - ctrl[0]).hypot(y - ctrl[1]);
            if d <= handle_tol && best_handle.is_none_or(|(bd, _, _, _)| d < bd) {
                best_handle = Some((d, sel.subpath_idx, sel.knot_idx, name));
            }
        }
    }
    if let Some((_, si, ki, handle)) = best_handle {
        return Ok(json!({
            "kind": "handle", "layer_id": layer_id, "subpath_idx": si, "knot_idx": ki, "handle": handle,
        }));
    }

    // Priority 2: Anchor nodes across all subpaths.
    let mut best: Option<(f64, usize, usize)> = None;
    for (si, sub) in data.path.subpaths.iter().enumerate() {
        for (ki, knot) in sub.knots.iter().enumerate() {
            let d = (x - knot.anchor[0]).hypot(y - knot.anchor[1]);
            if d <= tol && best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, si, ki));
            }
        }
    }
    if let Some((_, si, ki)) = best {
        return Ok(json!({
            "kind": "node", "layer_id": layer_id, "subpath_idx": si, "knot_idx": ki, "handle": "anchor",
        }));
    }

    let mut near: Option<(f64, usize, usize, f64, [f64; 2])> = None;
    for (si, sub) in data.path.subpaths.iter().enumerate() {
        if let Some(hit) = nearest_on_subpath(sub, [x, y])
            && hit.distance <= tol
            && near.is_none_or(|(bd, _, _, _, _)| hit.distance < bd)
        {
            near = Some((hit.distance, si, hit.segment, hit.t, hit.point));
        }
    }
    if let Some((distance, si, segment, t, point)) = near {
        return Ok(json!({
            "kind": "segment", "layer_id": layer_id, "subpath_idx": si,
            "segment_idx": segment, "t": t, "distance": distance, "point": point,
        }));
    }

    if args.get("include_interior").and_then(Value::as_bool).unwrap_or(false) {
        for (si, sub) in data.path.subpaths.iter().enumerate().rev() {
            if !sub.closed || sub.knots.len() < 3 {
                continue;
            }
            let (poly, _) = sub.to_polyline(1.5);
            if point_in_polygon([x, y], &poly) {
                return Ok(json!({
                    "kind": "interior", "layer_id": layer_id, "subpath_idx": si,
                }));
            }
        }
    }
    Ok(json!({ "kind": "none", "layer_id": layer_id }))
}

fn point_in_polygon(pt: [f64; 2], poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let (px, py) = (pt[0], pt[1]);
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let crosses = (yi > py) != (yj > py);
        if crosses && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Records the hovered segment for the live canvas overlay (view-only, no document revision).
pub fn handle_path_set_hover(session: &mut Session, args: &Value) -> Result<Value> {
    let layer_id = args.get("layer_id").and_then(Value::as_u64);
    let segment = if let (Some(si), Some(seg)) =
        (args.get("subpath_idx").and_then(Value::as_u64), args.get("segment_idx").and_then(Value::as_u64))
    {
        Some((layer_id.unwrap_or(0), si as usize, seg as usize))
    } else {
        None
    };
    session.slot_mut::<PainterState>()?.hovered_path_segment = segment;
    Ok(json!({ "hover": segment.is_some() }))
}

pub fn handle_path_nudge_selected(session: &mut Session, args: &Value) -> Result<Value> {
    let dx = num_arg(args, "dx").unwrap_or(0.0);
    let dy = num_arg(args, "dy").unwrap_or(0.0);
    let (_, layer_id, _) = active_vector_layer(session)?;
    let nodes = selected_nodes(session, layer_id);
    if nodes.is_empty() {
        return Ok(json!({ "nudged": false }));
    }
    session.execute(CommandInvocation::new(
        "painter.path.commitMultiNodeMove",
        json!({ "layer_id": layer_id, "nodes": nodes_value(&nodes), "dx": dx, "dy": dy }),
    ))?;
    Ok(json!({ "nudged": true, "count": nodes.len() }))
}
