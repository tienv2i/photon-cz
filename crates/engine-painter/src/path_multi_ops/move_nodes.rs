//! Multi-anchor move: interactive GPU-overlay preview plus one undoable commit.

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::path_edit_handlers::{
    active_vector_layer, num_arg, selected_nodes, union_opt_rects, vector_data_dirty_rect,
};
use crate::shapes::VectorLayerData;
use crate::tools::{ActiveMultiNodeEditSession, PainterState, SelectedPathNode};

use super::{nodes_value, parse_nodes};

pub fn handle_path_move_nodes_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_path_move_nodes_cancel(session, &json!({}));
    let (doc_id, layer_id, data) = active_vector_layer(session)?;
    let nodes = parse_nodes(args);
    let nodes = if nodes.is_empty() { selected_nodes(session, layer_id) } else { nodes };
    if nodes.is_empty() {
        return Ok(json!({ "hit": false }));
    }
    let x = num_arg(args, "x").unwrap_or(0.0);
    let y = num_arg(args, "y").unwrap_or(0.0);
    session.slot_mut::<PainterState>()?.active_multi_node_edit = Some(ActiveMultiNodeEditSession {
        doc_id,
        layer_id,
        start_data: data,
        nodes: nodes.clone(),
        start_pos: [x, y],
    });
    Ok(json!({ "hit": true, "layer_id": layer_id, "nodes": nodes_value(&nodes) }))
}

pub fn handle_path_move_nodes_step(session: &mut Session, args: &Value) -> Result<Value> {
    let (sess, dx, dy, preview) = {
        let ws = session.slot::<PainterState>()?;
        let sess = ws
            .active_multi_node_edit
            .as_ref()
            .ok_or_else(|| EngineError::Failed("no active multi-node edit".to_string()))?
            .clone();
        let (nx, ny) = if let (Some(x), Some(y)) = (num_arg(args, "x"), num_arg(args, "y")) {
            (x, y)
        } else {
            (
                sess.start_pos[0] + num_arg(args, "dx").unwrap_or(0.0),
                sess.start_pos[1] + num_arg(args, "dy").unwrap_or(0.0),
            )
        };
        let (dx, dy) = (nx - sess.start_pos[0], ny - sess.start_pos[1]);
        (sess, dx, dy, args.get("preview").and_then(Value::as_bool).unwrap_or(false))
    };
    if !preview {
        return Ok(json!({ "dx": dx, "dy": dy }));
    }
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs
        .active_doc_mut()
        .filter(|d| d.id == sess.doc_id)
        .ok_or_else(|| EngineError::Failed("multi-node edit document closed".to_string()))?;
    let layer = doc.layer_mut(sess.layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
    let LayerKind::Vector(ref mut data) = layer.kind else {
        return Err(EngineError::Failed("target layer is not a vector layer".to_string()));
    };
    *data = sess.start_data.clone();
    apply_multi_delta(data, &sess.nodes, dx, dy);
    Ok(json!({ "dx": dx, "dy": dy, "preview": true }))
}

fn apply_multi_delta(data: &mut VectorLayerData, nodes: &[SelectedPathNode], dx: f64, dy: f64) {
    for node in nodes {
        if let Some(sub) = data.path.subpaths.get_mut(node.subpath_idx)
            && let Some(knot) = sub.knots.get_mut(node.knot_idx)
        {
            knot.translate(dx, dy);
        }
    }
}

pub fn handle_path_move_nodes_end(session: &mut Session, args: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_multi_node_edit
        .take()
        .ok_or_else(|| EngineError::Failed("no active multi-node edit to commit".to_string()))?;
    let (dx, dy) = if let (Some(x), Some(y)) = (num_arg(args, "x"), num_arg(args, "y")) {
        (x - sess.start_pos[0], y - sess.start_pos[1])
    } else {
        (num_arg(args, "dx").unwrap_or(0.0), num_arg(args, "dy").unwrap_or(0.0))
    };
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
        && let Some(layer) = doc.layer_mut(sess.layer_id)
    {
        layer.kind = LayerKind::Vector(sess.start_data.clone());
        doc.touch();
    }
    if dx.hypot(dy) < 1e-4 {
        return Ok(json!({ "moved": false }));
    }
    session.execute(CommandInvocation::new(
        "painter.path.commitMultiNodeMove",
        json!({ "layer_id": sess.layer_id, "nodes": nodes_value(&sess.nodes), "dx": dx, "dy": dy }),
    ))?;
    Ok(json!({ "moved": true, "dx": dx, "dy": dy, "count": sess.nodes.len() }))
}

pub fn handle_path_commit_multi_move(session: &mut Session, args: &Value) -> Result<Value> {
    let nodes = parse_nodes(args);
    let dx = num_arg(args, "dx").unwrap_or(0.0);
    let dy = num_arg(args, "dy").unwrap_or(0.0);
    let (doc_id, rev, dirty) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid = args.get("layer_id").and_then(Value::as_u64).or(doc.active_layer_id).unwrap_or(0);
        let bounds = PixelRect::from_size(doc.size);
        let doc_id = doc.id;
        let size = doc.size;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("target layer is not a vector layer".to_string()));
        };
        let old = vector_data_dirty_rect(data, size);
        apply_multi_delta(data, &nodes, dx, dy);
        let dirty = union_opt_rects(old, vector_data_dirty_rect(data, size));
        data.rebuild_cache(bounds);
        doc.touch();
        (doc_id, doc.revision, dirty)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "committed": true, "count": nodes.len() }))
}

pub fn handle_path_move_nodes_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(sess) = session.slot_mut::<PainterState>()?.active_multi_node_edit.take() else {
        return Ok(json!({ "cancelled": false }));
    };
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
        && let Some(layer) = doc.layer_mut(sess.layer_id)
    {
        layer.kind = LayerKind::Vector(sess.start_data);
        doc.touch();
        return Ok(json!({ "cancelled": true }));
    }
    Ok(json!({ "cancelled": false }))
}
