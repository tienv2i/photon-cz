//! Direct Selection (`PathSelect`) anchor & Bézier handle editing handlers (`L2`, zero GUI).

use photon_cz_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::shapes::{VectorKnot, VectorLayerData};
use crate::tools::{ActivePathEditSession, PainterState, PathHandleKind, SelectedPathNode};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn num_arg(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
}

fn parse_handle(raw: Option<&str>) -> PathHandleKind {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("in_ctrl" | "in") => PathHandleKind::InCtrl,
        Some("out_ctrl" | "out") => PathHandleKind::OutCtrl,
        _ => PathHandleKind::Anchor,
    }
}

fn handle_key(h: PathHandleKind) -> &'static str {
    match h {
        PathHandleKind::Anchor => "anchor",
        PathHandleKind::InCtrl => "in_ctrl",
        PathHandleKind::OutCtrl => "out_ctrl",
    }
}

/// Hit-tests handles on the currently selected knot first, then all anchors in the vector layer.
pub fn hit_test_vector_node(
    vec_data: &VectorLayerData,
    selected: Option<SelectedPathNode>,
    layer_id: u64,
    x: f64,
    y: f64,
    tol: f64,
) -> Option<(usize, usize, PathHandleKind)> {
    let tol_sq = tol * tol;
    if let Some(sel) = selected
        && sel.layer_id == layer_id
        && let Some(sub) = vec_data.path.subpaths.get(sel.subpath_idx)
        && let Some(knot) = sub.knots.get(sel.knot_idx)
    {
        let d_in = (x - knot.in_ctrl[0]).powi(2) + (y - knot.in_ctrl[1]).powi(2);
        let in_distinct = (knot.in_ctrl[0] - knot.anchor[0]).hypot(knot.in_ctrl[1] - knot.anchor[1]) > 1.5;
        if in_distinct && d_in <= tol_sq {
            return Some((sel.subpath_idx, sel.knot_idx, PathHandleKind::InCtrl));
        }
        let d_out = (x - knot.out_ctrl[0]).powi(2) + (y - knot.out_ctrl[1]).powi(2);
        let out_distinct = (knot.out_ctrl[0] - knot.anchor[0]).hypot(knot.out_ctrl[1] - knot.anchor[1]) > 1.5;
        if out_distinct && d_out <= tol_sq {
            return Some((sel.subpath_idx, sel.knot_idx, PathHandleKind::OutCtrl));
        }
    }

    let mut best: Option<(f64, usize, usize)> = None;
    for (si, sub) in vec_data.path.subpaths.iter().enumerate() {
        for (ki, knot) in sub.knots.iter().enumerate() {
            let d2 = (x - knot.anchor[0]).powi(2) + (y - knot.anchor[1]).powi(2);
            if d2 <= tol_sq && best.is_none_or(|(bd, _, _)| d2 < bd) {
                best = Some((d2, si, ki));
            }
        }
    }
    best.map(|(_, si, ki)| (si, ki, PathHandleKind::Anchor))
}

fn active_vector_layer(session: &Session) -> Result<(u64, u64, VectorLayerData)> {
    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    if layer.locked {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    let LayerKind::Vector(ref data) = layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
    };
    Ok((doc.id, lid, data.clone()))
}

fn apply_node_delta(knot: &mut VectorKnot, handle: PathHandleKind, dx: f64, dy: f64, break_smooth: bool) {
    match handle {
        PathHandleKind::Anchor => knot.translate(dx, dy),
        PathHandleKind::InCtrl => {
            knot.in_ctrl[0] += dx;
            knot.in_ctrl[1] += dy;
            if break_smooth {
                knot.smooth = false;
            } else if knot.smooth {
                let vx = knot.anchor[0] - knot.in_ctrl[0];
                let vy = knot.anchor[1] - knot.in_ctrl[1];
                let vlen = vx.hypot(vy);
                if vlen > 1e-4 {
                    let opp_len = (knot.out_ctrl[0] - knot.anchor[0]).hypot(knot.out_ctrl[1] - knot.anchor[1]);
                    let target_len = if opp_len > 1e-4 { opp_len } else { vlen };
                    knot.out_ctrl = [knot.anchor[0] + vx / vlen * target_len, knot.anchor[1] + vy / vlen * target_len];
                }
            }
        }
        PathHandleKind::OutCtrl => {
            knot.out_ctrl[0] += dx;
            knot.out_ctrl[1] += dy;
            if break_smooth {
                knot.smooth = false;
            } else if knot.smooth {
                let vx = knot.anchor[0] - knot.out_ctrl[0];
                let vy = knot.anchor[1] - knot.out_ctrl[1];
                let vlen = vx.hypot(vy);
                if vlen > 1e-4 {
                    let opp_len = (knot.in_ctrl[0] - knot.anchor[0]).hypot(knot.in_ctrl[1] - knot.anchor[1]);
                    let target_len = if opp_len > 1e-4 { opp_len } else { vlen };
                    knot.in_ctrl = [knot.anchor[0] + vx / vlen * target_len, knot.anchor[1] + vy / vlen * target_len];
                }
            }
        }
    }
}

pub fn handle_path_select_node(session: &mut Session, args: &Value) -> Result<Value> {
    let (_, layer_id, vec_data) = active_vector_layer(session)?;
    if let (Some(si), Some(ki)) =
        (args.get("subpath_idx").and_then(Value::as_u64), args.get("knot_idx").and_then(Value::as_u64))
    {
        let si = si as usize;
        let ki = ki as usize;
        let valid = vec_data.path.subpaths.get(si).is_some_and(|s| ki < s.knots.len());
        if !valid {
            return Err(invalid("painter.path.selectNode", "subpath/knot index out of range"));
        }
        session.slot_mut::<PainterState>()?.selected_path_node =
            Some(SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki });
        return Ok(json!({ "hit": true, "layer_id": layer_id, "subpath_idx": si, "knot_idx": ki, "handle": "anchor" }));
    }

    let x = num_arg(args, "x").ok_or_else(|| invalid("painter.path.selectNode", "missing `x`"))?;
    let y = num_arg(args, "y").ok_or_else(|| invalid("painter.path.selectNode", "missing `y`"))?;
    let tol = num_arg(args, "tolerance").unwrap_or(10.0).max(1.0);
    let cur_sel = session.slot::<PainterState>()?.selected_path_node;
    if let Some((si, ki, handle)) = hit_test_vector_node(&vec_data, cur_sel, layer_id, x, y, tol) {
        session.slot_mut::<PainterState>()?.selected_path_node =
            Some(SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki });
        Ok(json!({
            "hit": true,
            "layer_id": layer_id,
            "subpath_idx": si,
            "knot_idx": ki,
            "handle": handle_key(handle),
        }))
    } else {
        session.slot_mut::<PainterState>()?.selected_path_node = None;
        Ok(json!({ "hit": false }))
    }
}

pub fn handle_path_move_node_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_path_move_node_cancel(session, &json!({}));
    let (doc_id, layer_id, vec_data) = active_vector_layer(session)?;

    let (si, ki, handle, start_pos) = if let (Some(si), Some(ki)) =
        (args.get("subpath_idx").and_then(Value::as_u64), args.get("knot_idx").and_then(Value::as_u64))
    {
        let handle = parse_handle(args.get("handle").and_then(Value::as_str));
        let x = num_arg(args, "x").unwrap_or(0.0);
        let y = num_arg(args, "y").unwrap_or(0.0);
        (si as usize, ki as usize, handle, [x, y])
    } else {
        let x = num_arg(args, "x").ok_or_else(|| invalid("painter.path.moveNodeBegin", "missing `x`"))?;
        let y = num_arg(args, "y").ok_or_else(|| invalid("painter.path.moveNodeBegin", "missing `y`"))?;
        let tol = num_arg(args, "tolerance").unwrap_or(10.0).max(1.0);
        let cur_sel = session.slot::<PainterState>()?.selected_path_node;
        let Some((si, ki, handle)) = hit_test_vector_node(&vec_data, cur_sel, layer_id, x, y, tol) else {
            return Ok(json!({ "hit": false }));
        };
        (si, ki, handle, [x, y])
    };

    if vec_data.path.subpaths.get(si).is_none_or(|s| ki >= s.knots.len()) {
        return Err(invalid("painter.path.moveNodeBegin", "subpath/knot index out of range"));
    }
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_node = Some(SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki });
    ws.active_path_edit = Some(ActivePathEditSession {
        doc_id,
        layer_id,
        start_data: vec_data,
        subpath_idx: si,
        knot_idx: ki,
        handle,
        start_pos,
        break_smooth: args.get("break_smooth").and_then(Value::as_bool).unwrap_or(false),
    });
    Ok(json!({ "hit": true, "layer_id": layer_id, "subpath_idx": si, "knot_idx": ki, "handle": handle_key(handle) }))
}

pub fn handle_path_move_node_step(session: &mut Session, args: &Value) -> Result<Value> {
    let break_smooth = args.get("break_smooth").and_then(Value::as_bool);
    let sess = {
        let ws = session.slot_mut::<PainterState>()?;
        let sess =
            ws.active_path_edit.as_mut().ok_or_else(|| EngineError::Failed("no active path node edit".to_string()))?;
        if let Some(bs) = break_smooth {
            sess.break_smooth = bs;
        }
        sess.clone()
    };

    let (dx, dy) = if let (Some(x), Some(y)) = (num_arg(args, "x"), num_arg(args, "y")) {
        (x - sess.start_pos[0], y - sess.start_pos[1])
    } else {
        (num_arg(args, "dx").unwrap_or(0.0), num_arg(args, "dy").unwrap_or(0.0))
    };

    let mut next_data = sess.start_data.clone();
    if let Some(sub) = next_data.path.subpaths.get_mut(sess.subpath_idx)
        && let Some(knot) = sub.knots.get_mut(sess.knot_idx)
    {
        apply_node_delta(knot, sess.handle, dx, dy, sess.break_smooth);
    }

    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs
        .active_doc_mut()
        .filter(|d| d.id == sess.doc_id)
        .ok_or_else(|| EngineError::Failed("path edit document closed".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    next_data.rebuild_cache(bounds);
    let layer = doc.layer_mut(sess.layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
    layer.kind = LayerKind::Vector(next_data);
    doc.touch();
    Ok(json!({ "dx": dx, "dy": dy }))
}

pub fn handle_path_move_node_end(session: &mut Session, args: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_path_edit
        .take()
        .ok_or_else(|| EngineError::Failed("no active path edit to commit".to_string()))?;

    let (dx, dy) = if let (Some(x), Some(y)) = (num_arg(args, "x"), num_arg(args, "y")) {
        (x - sess.start_pos[0], y - sess.start_pos[1])
    } else {
        // Compute net delta from current modified knot vs start_data knot.
        let docs = session.slot::<PainterDocumentSlot>()?;
        let cur_knot = docs.active_doc().filter(|d| d.id == sess.doc_id).and_then(|d| d.layer(sess.layer_id)).and_then(
            |l| match &l.kind {
                LayerKind::Vector(v) => v.path.subpaths.get(sess.subpath_idx)?.knots.get(sess.knot_idx),
                _ => None,
            },
        );
        let start_knot = sess.start_data.path.subpaths.get(sess.subpath_idx).and_then(|s| s.knots.get(sess.knot_idx));
        match (cur_knot, start_knot) {
            (Some(c), Some(s)) => match sess.handle {
                PathHandleKind::Anchor => (c.anchor[0] - s.anchor[0], c.anchor[1] - s.anchor[1]),
                PathHandleKind::InCtrl => (c.in_ctrl[0] - s.in_ctrl[0], c.in_ctrl[1] - s.in_ctrl[1]),
                PathHandleKind::OutCtrl => (c.out_ctrl[0] - s.out_ctrl[0], c.out_ctrl[1] - s.out_ctrl[1]),
            },
            _ => (0.0, 0.0),
        }
    };

    // Restore pristine start_data so `commitNodeEdit` records exact pre-drag Undo snapshot.
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
        && let Some(layer) = doc.layer_mut(sess.layer_id)
    {
        layer.kind = LayerKind::Vector(sess.start_data);
        doc.touch();
    }

    let break_smooth = args.get("break_smooth").and_then(Value::as_bool).unwrap_or(sess.break_smooth);
    if dx.hypot(dy) < 1e-4 && !break_smooth {
        return Ok(json!({
            "moved": false,
            "layer_id": sess.layer_id,
            "subpath_idx": sess.subpath_idx,
            "knot_idx": sess.knot_idx,
            "dx": 0.0,
            "dy": 0.0,
        }));
    }

    session.execute(CommandInvocation::new(
        "painter.path.commitNodeEdit",
        json!({
            "layer_id": sess.layer_id,
            "subpath_idx": sess.subpath_idx,
            "knot_idx": sess.knot_idx,
            "handle": handle_key(sess.handle),
            "dx": dx,
            "dy": dy,
            "break_smooth": break_smooth,
        }),
    ))?;

    Ok(json!({
        "moved": true,
        "layer_id": sess.layer_id,
        "subpath_idx": sess.subpath_idx,
        "knot_idx": sess.knot_idx,
        "dx": dx,
        "dy": dy,
    }))
}

pub fn handle_path_commit_node_edit(session: &mut Session, args: &Value) -> Result<Value> {
    let layer_id = args.get("layer_id").and_then(Value::as_u64);
    let si = args
        .get("subpath_idx")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid("painter.path.commitNodeEdit", "missing `subpath_idx`"))? as usize;
    let ki = args
        .get("knot_idx")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid("painter.path.commitNodeEdit", "missing `knot_idx`"))? as usize;
    let handle = parse_handle(args.get("handle").and_then(Value::as_str));
    let dx = num_arg(args, "dx").unwrap_or(0.0);
    let dy = num_arg(args, "dy").unwrap_or(0.0);
    let break_smooth = args.get("break_smooth").and_then(Value::as_bool).unwrap_or(false);

    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = layer_id.or(doc.active_layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
    let LayerKind::Vector(ref mut vec_data) = layer.kind else {
        return Err(EngineError::Failed("target layer is not a vector layer".to_string()));
    };
    let knot = vec_data
        .path
        .subpaths
        .get_mut(si)
        .and_then(|s| s.knots.get_mut(ki))
        .ok_or_else(|| invalid("painter.path.commitNodeEdit", "subpath/knot index out of range"))?;
    apply_node_delta(knot, handle, dx, dy, break_smooth);
    vec_data.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "committed": true, "layer_id": lid, "subpath_idx": si, "knot_idx": ki }))
}

pub fn handle_path_move_node_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(sess) = session.slot_mut::<PainterState>()?.active_path_edit.take() else {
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

pub fn handle_path_delete_node(session: &mut Session, _args: &Value) -> Result<Value> {
    let sel = session
        .slot::<PainterState>()?
        .selected_path_node
        .ok_or_else(|| EngineError::Failed("no selected path anchor".to_string()))?;

    let remaining = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let bounds = PixelRect::from_size(doc.size);
        let layer = doc.layer_mut(sel.layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Vector(ref mut vec_data) = layer.kind else {
            return Err(EngineError::Failed("selected node layer is not vector".to_string()));
        };
        let sub = vec_data
            .path
            .subpaths
            .get_mut(sel.subpath_idx)
            .ok_or_else(|| EngineError::Failed("subpath missing".to_string()))?;
        if sel.knot_idx >= sub.knots.len() {
            return Err(EngineError::Failed("knot missing".to_string()));
        }
        sub.knots.remove(sel.knot_idx);
        if sub.knots.len() < 2 {
            vec_data.path.subpaths.remove(sel.subpath_idx);
        }
        vec_data.rebuild_cache(bounds);
        let rem = vec_data.path.subpaths.get(sel.subpath_idx).map_or(0, |s| s.knots.len());
        doc.touch();
        rem
    };

    let ws = session.slot_mut::<PainterState>()?;
    if remaining == 0 {
        ws.selected_path_node = None;
    } else {
        ws.selected_path_node = Some(SelectedPathNode {
            layer_id: sel.layer_id,
            subpath_idx: sel.subpath_idx,
            knot_idx: sel.knot_idx.min(remaining - 1),
        });
    }
    Ok(json!({ "deleted": true, "remaining_knots": remaining }))
}

pub fn handle_path_toggle_smooth(session: &mut Session, _args: &Value) -> Result<Value> {
    let sel = session
        .slot::<PainterState>()?
        .selected_path_node
        .ok_or_else(|| EngineError::Failed("no selected path anchor".to_string()))?;

    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(sel.layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
    if layer.locked {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    let LayerKind::Vector(ref mut vec_data) = layer.kind else {
        return Err(EngineError::Failed("selected node layer is not vector".to_string()));
    };
    let sub = vec_data
        .path
        .subpaths
        .get_mut(sel.subpath_idx)
        .ok_or_else(|| EngineError::Failed("subpath missing".to_string()))?;
    let n = sub.knots.len();
    if sel.knot_idx >= n {
        return Err(EngineError::Failed("knot missing".to_string()));
    }

    let prev_anchor = sub.knots[(sel.knot_idx + n - 1) % n].anchor;
    let next_anchor = sub.knots[(sel.knot_idx + 1) % n].anchor;
    let knot = &mut sub.knots[sel.knot_idx];
    knot.smooth = !knot.smooth;
    if knot.smooth {
        let tx = next_anchor[0] - prev_anchor[0];
        let ty = next_anchor[1] - prev_anchor[1];
        let tlen = tx.hypot(ty);
        if tlen > 1e-4 {
            let hlen = (tlen * 0.2).clamp(6.0, 48.0);
            let ux = tx / tlen * hlen;
            let uy = ty / tlen * hlen;
            knot.in_ctrl = [knot.anchor[0] - ux, knot.anchor[1] - uy];
            knot.out_ctrl = [knot.anchor[0] + ux, knot.anchor[1] + uy];
        }
    } else {
        knot.in_ctrl = knot.anchor;
        knot.out_ctrl = knot.anchor;
    }
    let is_smooth = knot.smooth;
    vec_data.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "smooth": is_smooth }))
}
