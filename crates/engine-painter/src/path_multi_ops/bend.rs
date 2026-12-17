//! Direct Bézier segment bending: interactive preview plus one undoable commit.

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::{Value, json};

use crate::curve_math::{bend_subpath_segment, nearest_on_subpath, segment_count};
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::path_edit_handlers::{active_vector_layer, invalid, num_arg, union_opt_rects, vector_data_dirty_rect};
use crate::shapes::VectorLayerData;
use crate::tools::{ActivePathBendSession, PainterState};

pub fn handle_path_bend_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_path_bend_cancel(session, &json!({}));
    let (doc_id, layer_id, data) = active_vector_layer(session)?;
    let (si, seg, t, start) = if let (Some(si), Some(seg)) =
        (args.get("subpath_idx").and_then(Value::as_u64), args.get("segment_idx").and_then(Value::as_u64))
    {
        (
            si as usize,
            seg as usize,
            num_arg(args, "t").unwrap_or(0.5).clamp(0.05, 0.95),
            [num_arg(args, "x").unwrap_or(0.0), num_arg(args, "y").unwrap_or(0.0)],
        )
    } else {
        let x = num_arg(args, "x").ok_or_else(|| invalid("painter.path.bendSegmentBegin", "missing `x`"))?;
        let y = num_arg(args, "y").ok_or_else(|| invalid("painter.path.bendSegmentBegin", "missing `y`"))?;
        let mut best: Option<(f64, usize, usize, f64, [f64; 2])> = None;
        for (si, sub) in data.path.subpaths.iter().enumerate() {
            if let Some(hit) = nearest_on_subpath(sub, [x, y])
                && best.is_none_or(|(bd, _, _, _, _)| hit.distance < bd)
            {
                best = Some((hit.distance, si, hit.segment, hit.t, hit.point));
            }
        }
        let Some((_, si, seg, t, point)) = best else {
            return Ok(json!({ "hit": false }));
        };
        (si, seg, t, point)
    };
    let Some(sub) = data.path.subpaths.get(si) else {
        return Err(invalid("painter.path.bendSegmentBegin", "subpath index out of range"));
    };
    if seg >= segment_count(sub) {
        return Err(invalid("painter.path.bendSegmentBegin", "segment index out of range"));
    }
    session.slot_mut::<PainterState>()?.active_path_bend = Some(ActivePathBendSession {
        doc_id,
        layer_id,
        start_data: data,
        subpath_idx: si,
        segment_idx: seg,
        t,
        start_pos: start,
    });
    Ok(json!({ "hit": true, "layer_id": layer_id, "subpath_idx": si, "segment_idx": seg, "t": t }))
}

pub fn handle_path_bend_step(session: &mut Session, args: &Value) -> Result<Value> {
    let (sess, dx, dy) = {
        let ws = session.slot::<PainterState>()?;
        let sess =
            ws.active_path_bend.as_ref().ok_or_else(|| EngineError::Failed("no active path bend".to_string()))?.clone();
        let (nx, ny) = if let (Some(x), Some(y)) = (num_arg(args, "x"), num_arg(args, "y")) {
            (x, y)
        } else {
            (
                sess.start_pos[0] + num_arg(args, "dx").unwrap_or(0.0),
                sess.start_pos[1] + num_arg(args, "dy").unwrap_or(0.0),
            )
        };
        let (dx, dy) = (nx - sess.start_pos[0], ny - sess.start_pos[1]);
        (sess, dx, dy)
    };
    let preview = args.get("preview").and_then(Value::as_bool).unwrap_or(false);
    if !preview {
        return Ok(json!({ "dx": dx, "dy": dy }));
    }
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs
        .active_doc_mut()
        .filter(|d| d.id == sess.doc_id)
        .ok_or_else(|| EngineError::Failed("bend document closed".to_string()))?;
    let layer = doc.layer_mut(sess.layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
    let LayerKind::Vector(ref mut data) = layer.kind else {
        return Err(EngineError::Failed("target layer is not a vector layer".to_string()));
    };
    apply_bend(data, &sess, dx, dy);
    Ok(json!({ "dx": dx, "dy": dy, "preview": true }))
}

fn apply_bend(data: &mut VectorLayerData, sess: &ActivePathBendSession, dx: f64, dy: f64) {
    *data = sess.start_data.clone();
    if let Some(sub) = data.path.subpaths.get_mut(sess.subpath_idx) {
        bend_subpath_segment(sub, sess.segment_idx, sess.t, [dx, dy]);
    }
}

pub fn handle_path_bend_end(session: &mut Session, args: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_path_bend
        .take()
        .ok_or_else(|| EngineError::Failed("no active path bend to commit".to_string()))?;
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
        return Ok(json!({ "bent": false, "dx": 0.0, "dy": 0.0 }));
    }
    session.execute(CommandInvocation::new(
        "painter.path.commitBendSegment",
        json!({
            "layer_id": sess.layer_id,
            "subpath_idx": sess.subpath_idx,
            "segment_idx": sess.segment_idx,
            "t": sess.t,
            "dx": dx,
            "dy": dy,
        }),
    ))?;
    Ok(json!({ "bent": true, "dx": dx, "dy": dy }))
}

pub fn handle_path_commit_bend(session: &mut Session, args: &Value) -> Result<Value> {
    let (doc_id, rev, dirty) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid = args
            .get("layer_id")
            .and_then(Value::as_u64)
            .or(doc.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let si = args
            .get("subpath_idx")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("painter.path.commitBendSegment", "missing `subpath_idx`"))?
            as usize;
        let seg = args
            .get("segment_idx")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid("painter.path.commitBendSegment", "missing `segment_idx`"))?
            as usize;
        let t = num_arg(args, "t").unwrap_or(0.5);
        let dx = num_arg(args, "dx").unwrap_or(0.0);
        let dy = num_arg(args, "dy").unwrap_or(0.0);
        let bounds = PixelRect::from_size(doc.size);
        let doc_id = doc.id;
        let size = doc.size;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("target layer is not a vector layer".to_string()));
        };
        let old = vector_data_dirty_rect(data, size);
        let session_stub = ActivePathBendSession {
            doc_id,
            layer_id: lid,
            start_data: data.clone(),
            subpath_idx: si,
            segment_idx: seg,
            t,
            start_pos: [0.0, 0.0],
        };
        apply_bend(data, &session_stub, dx, dy);
        let dirty = union_opt_rects(old, vector_data_dirty_rect(data, size));
        data.rebuild_cache(bounds);
        doc.touch();
        (doc_id, doc.revision, dirty)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "committed": true }))
}

pub fn handle_path_bend_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(sess) = session.slot_mut::<PainterState>()?.active_path_bend.take() else {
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
