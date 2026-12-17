//! Multi-anchor & multi-layer marquee selection, select-all, and deselect commands.

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::path_edit_handlers::{active_vector_layer, invalid, num_arg};
use crate::shapes::VectorSubpath;
use crate::tools::{PainterState, SelectedPathNode};

use super::collect_candidate_vector_layers;

fn subpath_intersects_rect(sub: &VectorSubpath, lo_x: f64, lo_y: f64, hi_x: f64, hi_y: f64) -> bool {
    if sub.knots.iter().any(|k| (lo_x..=hi_x).contains(&k.anchor[0]) && (lo_y..=hi_y).contains(&k.anchor[1])) {
        return true;
    }
    let (pts, _) = sub.to_polyline(2.0);
    if pts.is_empty() {
        return false;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(x, y) in &pts {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    max_x >= lo_x && min_x <= hi_x && max_y >= lo_y && min_y <= hi_y
}

fn select_whole_subpaths_in_rect(
    session: &mut Session,
    rect: [f64; 4],
    additive: bool,
    all_layers: bool,
) -> Result<Value> {
    let [lo_x, lo_y, hi_x, hi_y] = rect;
    let mut matched_layers: Vec<(u64, Vec<usize>)> = Vec::new();
    {
        let doc = session
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        for lid in collect_candidate_vector_layers(doc, all_layers) {
            if let Some(LayerKind::Vector(data)) = doc.layer(lid).map(|l| &l.kind) {
                let subs: Vec<usize> = data
                    .path
                    .subpaths
                    .iter()
                    .enumerate()
                    .filter_map(|(si, sub)| subpath_intersects_rect(sub, lo_x, lo_y, hi_x, hi_y).then_some(si))
                    .collect();
                if !subs.is_empty() {
                    matched_layers.push((lid, subs));
                }
            }
        }
    }
    if matched_layers.is_empty() {
        if !additive {
            let ws = session.slot_mut::<PainterState>()?;
            ws.selected_path_nodes.clear();
            ws.selected_path_node = None;
            if let Some(doc) = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut() {
                doc.move_layer_selection.clear();
            }
        }
        return Ok(json!({ "selected": 0, "hit": 0, "layers": 0 }));
    }

    let top_lid = matched_layers[0].0;
    let top_subs = matched_layers[0].1.clone();
    let mut top_nodes = Vec::new();
    {
        let doc = session
            .slot_mut::<PainterDocumentSlot>()?
            .active_doc_mut()
            .ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        if !additive {
            doc.move_layer_selection.clear();
        } else if let Some(prev) = doc.active_layer_id
            && doc.layer(prev).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_)))
            && !doc.move_layer_selection.contains(&prev)
        {
            doc.move_layer_selection.push(prev);
        }
        for &(lid, _) in &matched_layers {
            if !doc.move_layer_selection.contains(&lid) {
                doc.move_layer_selection.push(lid);
            }
        }
        if doc.move_layer_selection.len() <= 1 {
            doc.move_layer_selection.clear();
        }
        doc.active_layer_id = Some(top_lid);
        if let Some(LayerKind::Vector(data)) = doc.layer(top_lid).map(|l| &l.kind) {
            for si in top_subs {
                if let Some(sub) = data.path.subpaths.get(si) {
                    for ki in 0..sub.knots.len() {
                        top_nodes.push(SelectedPathNode { layer_id: top_lid, subpath_idx: si, knot_idx: ki });
                    }
                }
            }
        }
    }
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_nodes = top_nodes;
    ws.selected_path_node = ws.selected_path_nodes.first().copied();
    Ok(json!({
        "selected": ws.selected_path_nodes.len(),
        "hit": ws.selected_path_nodes.len(),
        "layers": matched_layers.len(),
    }))
}

pub fn handle_path_select_nodes_in_rect(session: &mut Session, args: &Value) -> Result<Value> {
    let x0 = num_arg(args, "x0").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `x0`"))?;
    let y0 = num_arg(args, "y0").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `y0`"))?;
    let x1 = num_arg(args, "x1").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `x1`"))?;
    let y1 = num_arg(args, "y1").ok_or_else(|| invalid("painter.path.selectNodesInRect", "missing `y1`"))?;
    let (lo_x, hi_x) = (x0.min(x1), x0.max(x1));
    let (lo_y, hi_y) = (y0.min(y1), y0.max(y1));
    let additive = args.get("additive").and_then(Value::as_bool).unwrap_or(false);
    let whole_subpath = args.get("whole_subpath").and_then(Value::as_bool).unwrap_or(false);
    let all_layers = args
        .get("all_layers")
        .and_then(Value::as_bool)
        .unwrap_or(session.slot::<PainterState>()?.path_select_all_layers);

    if whole_subpath {
        return select_whole_subpaths_in_rect(session, [lo_x, lo_y, hi_x, hi_y], additive, all_layers);
    }

    // DirectSelect marquee: select individual anchor points inside the rect.
    let target_layer_and_nodes: Option<(u64, Vec<SelectedPathNode>)> = {
        let doc = session
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let active_vec =
            doc.active_layer_id.filter(|&id| doc.layer(id).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_))));
        let scan_ids = if let Some(aid) = active_vec {
            vec![aid]
        } else if all_layers {
            collect_candidate_vector_layers(doc, true)
        } else {
            Vec::new()
        };
        let mut chosen = None;
        for lid in scan_ids {
            if let Some(LayerKind::Vector(data)) = doc.layer(lid).map(|l| &l.kind) {
                let mut found = Vec::new();
                for (si, sub) in data.path.subpaths.iter().enumerate() {
                    for (ki, knot) in sub.knots.iter().enumerate() {
                        let [x, y] = knot.anchor;
                        if (lo_x..=hi_x).contains(&x) && (lo_y..=hi_y).contains(&y) {
                            found.push(SelectedPathNode { layer_id: lid, subpath_idx: si, knot_idx: ki });
                        }
                    }
                }
                if !found.is_empty() || active_vec == Some(lid) {
                    chosen = Some((lid, found));
                    break;
                }
            }
        }
        chosen
    };

    let Some((layer_id, found)) = target_layer_and_nodes else {
        if !additive {
            let ws = session.slot_mut::<PainterState>()?;
            ws.selected_path_nodes.clear();
            ws.selected_path_node = None;
        }
        return Ok(json!({ "selected": 0, "hit": 0 }));
    };

    if let Some(doc) = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut()
        && doc.active_layer_id != Some(layer_id)
    {
        doc.active_layer_id = Some(layer_id);
        doc.move_layer_selection.clear();
    }

    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_nodes.retain(|n| n.layer_id == layer_id);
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

/// Clears the multi-anchor selection (and optionally multi-layer vector selection on empty canvas click).
pub fn handle_path_deselect_nodes(session: &mut Session, args: &Value) -> Result<Value> {
    let clear_layers = args.get("clear_layers").and_then(Value::as_bool).unwrap_or(false);
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_nodes.clear();
    ws.selected_path_node = None;
    if clear_layers && let Some(doc) = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut() {
        doc.move_layer_selection.clear();
    }
    Ok(json!({ "selected": 0 }))
}
