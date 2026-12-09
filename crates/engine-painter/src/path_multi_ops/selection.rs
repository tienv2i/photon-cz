//! Multi-anchor selection via marquee rectangle and select-all/deselect commands.

use photon_cz_engine_core::{Result, Session};
use serde_json::{Value, json};

use crate::path_edit_handlers::{active_vector_layer, invalid, num_arg};
use crate::tools::{PainterState, SelectedPathNode};

pub fn handle_path_select_nodes_in_rect(session: &mut Session, args: &Value) -> Result<Value> {
    let (_, layer_id, data) = active_vector_layer(session)?;
    let x0 = num_arg(args, "x0").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `x0`"))?;
    let y0 = num_arg(args, "y0").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `y0`"))?;
    let x1 = num_arg(args, "x1").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `x1`"))?;
    let y1 = num_arg(args, "y1").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `y1`"))?;
    let (lo_x, hi_x) = (x0.min(x1), x0.max(x1));
    let (lo_y, hi_y) = (y0.min(y1), y0.max(y1));
    let additive = args.get("additive").and_then(Value::as_bool).unwrap_or(false);
    let mut found = Vec::new();
    for (si, sub) in data.path.subpaths.iter().enumerate() {
        for (ki, knot) in sub.knots.iter().enumerate() {
            let [x, y] = knot.anchor;
            if (lo_x..=hi_x).contains(&x) && (lo_y..=hi_y).contains(&y) {
                found.push(SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki });
            }
        }
    }
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_nodes.retain(|n| n.layer_id != layer_id);
    if additive {
        for node in found.iter().rev() {
            if let Some(pos) = ws.selected_path_nodes.iter().position(|n| n == node) {
                ws.selected_path_nodes.remove(pos);
            } else {
                ws.selected_path_nodes.push(*node);
            }
        }
    } else {
        ws.selected_path_nodes = found.clone();
    }
    ws.selected_path_node = ws.selected_path_nodes.last().copied();
    Ok(json!({ "selected": ws.selected_path_nodes.len(), "hit": found.len() }))
}

/// Selects every anchor on the active vector layer.
pub fn handle_path_select_all(session: &mut Session, _args: &Value) -> Result<Value> {
    let (_, layer_id, data) = active_vector_layer(session)?;
    let mut nodes = Vec::new();
    for (si, sub) in data.path.subpaths.iter().enumerate() {
        for ki in 0..sub.knots.len() {
            nodes.push(SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki });
        }
    }
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_nodes = nodes;
    ws.selected_path_node = ws.selected_path_nodes.last().copied();
    Ok(json!({ "selected": ws.selected_path_nodes.len() }))
}

/// Clears the multi-anchor selection.
pub fn handle_path_deselect_nodes(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_nodes.clear();
    ws.selected_path_node = None;
    Ok(json!({ "selected": 0 }))
}
