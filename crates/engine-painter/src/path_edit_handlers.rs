//! Direct Selection (`PathSelect`) anchor & Bézier handle editing handlers (`L2`, zero GUI).

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::{PixelRect, PixelSize};
use crate::shapes::{VectorKnot, VectorLayerData};
use crate::tools::{ActivePathEditSession, PainterState, PathHandleKind, SelectedPathNode};

pub(crate) fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

pub(crate) fn num_arg(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
}

fn parse_handle(raw: Option<&str>) -> PathHandleKind {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("in_ctrl" | "in") => PathHandleKind::InCtrl,
        Some("out_ctrl" | "out") => PathHandleKind::OutCtrl,
        Some("convert") => PathHandleKind::Convert,
        _ => PathHandleKind::Anchor,
    }
}

fn handle_key(h: PathHandleKind) -> &'static str {
    match h {
        PathHandleKind::Anchor => "anchor",
        PathHandleKind::InCtrl => "in_ctrl",
        PathHandleKind::OutCtrl => "out_ctrl",
        PathHandleKind::Convert => "convert",
    }
}

pub(crate) fn union_opt_rects(a: Option<PixelRect>, b: Option<PixelRect>) -> Option<PixelRect> {
    match (a, b) {
        (Some(ra), Some(rb)) => Some(ra.union(&rb)),
        (Some(r), None) | (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

/// Computes the document-clamped dirty pixel rectangle covering all knots and handles of `data`.
pub(crate) fn vector_data_dirty_rect(data: &VectorLayerData, size: PixelSize) -> Option<PixelRect> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for sub in &data.path.subpaths {
        for knot in &sub.knots {
            for pt in [knot.anchor, knot.in_ctrl, knot.out_ctrl] {
                min_x = min_x.min(pt[0]);
                min_y = min_y.min(pt[1]);
                max_x = max_x.max(pt[0]);
                max_y = max_y.max(pt[1]);
            }
        }
    }
    if !min_x.is_finite() {
        return None;
    }
    let pad = match data.stroke {
        Some(s) if s.enabled => s.width.max(0.0).ceil() as i32 + 4,
        _ => 4,
    };
    let rect = PixelRect::new(
        (min_x.floor() as i32).saturating_sub(pad),
        (min_y.floor() as i32).saturating_sub(pad),
        (max_x.ceil() as i32).saturating_add(pad),
        (max_y.ceil() as i32).saturating_add(pad),
    )
    .intersect(&PixelRect::from_size(size));
    (!rect.is_empty()).then_some(rect)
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

pub(crate) fn active_vector_layer(session: &Session) -> Result<(u64, u64, VectorLayerData)> {
    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    if layer.locked {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    match &layer.kind {
        LayerKind::Vector(data) => Ok((doc.id, lid, data.clone())),
        LayerKind::Blend(blend) if !blend.spec.no_spine => Ok((
            doc.id,
            lid,
            VectorLayerData {
                path: blend.effective_spine(),
                fill_color: None,
                fill_gradient: None,
                stroke: None,
                stroke_gradient: None,
                brush_stroke: None,
                live_shape: None,
                cache: crate::surface::TiledSurface::empty(),
            },
        )),
        _ => Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name))),
    }
}

fn apply_node_delta(knot: &mut VectorKnot, handle: PathHandleKind, dx: f64, dy: f64, break_smooth: bool) {
    match handle {
        PathHandleKind::Anchor => knot.translate(dx, dy),
        PathHandleKind::Convert => {
            let len = dx.hypot(dy);
            if len > 1e-4 {
                knot.smooth = true;
                knot.symmetric = true;
                knot.out_ctrl = [knot.anchor[0] + dx, knot.anchor[1] + dy];
                knot.in_ctrl = [knot.anchor[0] - dx, knot.anchor[1] - dy];
            } else {
                knot.smooth = false;
                knot.symmetric = false;
                knot.in_ctrl = knot.anchor;
                knot.out_ctrl = knot.anchor;
            }
        }
        PathHandleKind::InCtrl => {
            knot.in_ctrl[0] += dx;
            knot.in_ctrl[1] += dy;
            if break_smooth {
                knot.smooth = false;
                knot.symmetric = false;
            } else if knot.smooth {
                let vx = knot.anchor[0] - knot.in_ctrl[0];
                let vy = knot.anchor[1] - knot.in_ctrl[1];
                let vlen = vx.hypot(vy);
                if vlen > 1e-4 {
                    let opp_len = (knot.out_ctrl[0] - knot.anchor[0]).hypot(knot.out_ctrl[1] - knot.anchor[1]);
                    let target_len = if knot.symmetric || opp_len <= 1e-4 { vlen } else { opp_len };
                    knot.out_ctrl = [knot.anchor[0] + vx / vlen * target_len, knot.anchor[1] + vy / vlen * target_len];
                }
            }
        }
        PathHandleKind::OutCtrl => {
            knot.out_ctrl[0] += dx;
            knot.out_ctrl[1] += dy;
            if break_smooth {
                knot.smooth = false;
                knot.symmetric = false;
            } else if knot.smooth {
                let vx = knot.anchor[0] - knot.out_ctrl[0];
                let vy = knot.anchor[1] - knot.out_ctrl[1];
                let vlen = vx.hypot(vy);
                if vlen > 1e-4 {
                    let opp_len = (knot.in_ctrl[0] - knot.anchor[0]).hypot(knot.in_ctrl[1] - knot.anchor[1]);
                    let target_len = if knot.symmetric || opp_len <= 1e-4 { vlen } else { opp_len };
                    knot.in_ctrl = [knot.anchor[0] + vx / vlen * target_len, knot.anchor[1] + vy / vlen * target_len];
                }
            }
        }
    }
}

pub(crate) fn selected_nodes(session: &Session, layer_id: u64) -> Vec<SelectedPathNode> {
    let Ok(ws) = session.slot::<PainterState>() else {
        return Vec::new();
    };
    let mut nodes = ws.selected_path_nodes.clone();
    nodes.retain(|n| n.layer_id == layer_id);
    if nodes.is_empty()
        && let Some(primary) = ws.selected_path_node
        && primary.layer_id == layer_id
    {
        nodes.push(primary);
    }
    nodes.sort_by(|a, b| a.subpath_idx.cmp(&b.subpath_idx).then(a.knot_idx.cmp(&b.knot_idx)));
    nodes.dedup();
    nodes
}

fn set_knot_smooth(knot: &mut VectorKnot, prev_anchor: [f64; 2], next_anchor: [f64; 2], smooth: bool) {
    knot.smooth = smooth;
    if smooth {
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
}

pub fn handle_path_select_node(session: &mut Session, args: &Value) -> Result<Value> {
    let additive = args.get("additive").and_then(Value::as_bool).unwrap_or(false);
    let whole_subpath = args.get("whole_subpath").and_then(Value::as_bool).unwrap_or(false);
    let requested_layer_id = args.get("layer_id").and_then(Value::as_u64);
    let all_layers = session.slot::<PainterState>()?.path_select_all_layers;

    if let Some(target_lid) = requested_layer_id {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let is_vec = doc.layer(target_lid).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_)));
        if is_vec {
            if whole_subpath && additive {
                if let Some(prev_active) = doc.active_layer_id
                    && doc.layer(prev_active).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_)))
                    && !doc.move_layer_selection.contains(&prev_active)
                {
                    doc.move_layer_selection.push(prev_active);
                }
                if let Some(pos) = doc.move_layer_selection.iter().position(|&id| id == target_lid) {
                    if doc.move_layer_selection.len() > 1 {
                        doc.move_layer_selection.remove(pos);
                        if doc.active_layer_id == Some(target_lid) {
                            doc.active_layer_id = doc.move_layer_selection.last().copied();
                        }
                    }
                } else {
                    doc.move_layer_selection.push(target_lid);
                    doc.active_layer_id = Some(target_lid);
                }
            } else if whole_subpath {
                if !(!all_layers && doc.move_layer_selection.contains(&target_lid)) {
                    doc.move_layer_selection.clear();
                }
                doc.active_layer_id = Some(target_lid);
            } else if doc.active_layer_id != Some(target_lid) {
                doc.move_layer_selection.clear();
                doc.active_layer_id = Some(target_lid);
            }
        }
    }

    let (_, layer_id, vec_data) = active_vector_layer(session)?;
    let apply_selection = |session: &mut Session, node: Option<SelectedPathNode>| -> Result<()> {
        let ws = session.slot_mut::<PainterState>()?;
        ws.selected_path_nodes.retain(|n| n.layer_id == layer_id);
        if let Some(node) = node {
            if additive {
                if let Some(pos) = ws.selected_path_nodes.iter().position(|n| *n == node) {
                    ws.selected_path_nodes.remove(pos);
                } else {
                    ws.selected_path_nodes.push(node);
                }
            } else {
                ws.selected_path_nodes = vec![node];
            }
            ws.selected_path_node = ws.selected_path_nodes.last().copied();
        } else if !additive {
            ws.selected_path_nodes.clear();
            ws.selected_path_node = None;
        } else {
            ws.selected_path_node = ws.selected_path_nodes.last().copied();
        }
        Ok(())
    };
    if let Some(si) = args.get("subpath_idx").and_then(Value::as_u64) {
        let si = si as usize;
        if whole_subpath {
            let Some(sub) = vec_data.path.subpaths.get(si) else {
                return Err(invalid("painter.path.selectNode", "subpath index out of range"));
            };
            let ws = session.slot_mut::<PainterState>()?;
            if !additive {
                ws.selected_path_nodes.clear();
            } else {
                ws.selected_path_nodes.retain(|n| n.layer_id == layer_id);
            }
            for ki in 0..sub.knots.len() {
                let node = SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki };
                if !ws.selected_path_nodes.contains(&node) {
                    ws.selected_path_nodes.push(node);
                }
            }
            ws.selected_path_node = ws.selected_path_nodes.first().copied();
            return Ok(json!({
                "hit": true,
                "layer_id": layer_id,
                "subpath_idx": si,
                "selected_count": ws.selected_path_nodes.len(),
            }));
        }
        if let Some(ki) = args.get("knot_idx").and_then(Value::as_u64) {
            let ki = ki as usize;
            let valid = vec_data.path.subpaths.get(si).is_some_and(|s| ki < s.knots.len());
            if !valid {
                return Err(invalid("painter.path.selectNode", "subpath/knot index out of range"));
            }
            let node = SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki };
            apply_selection(session, Some(node))?;
            return Ok(
                json!({ "hit": true, "layer_id": layer_id, "subpath_idx": si, "knot_idx": ki, "handle": "anchor" }),
            );
        }
    }

    let x = num_arg(args, "x").ok_or_else(|| invalid("painter.path.selectNode", "missing `x`"))?;
    let y = num_arg(args, "y").ok_or_else(|| invalid("painter.path.selectNode", "missing `y`"))?;
    let tol = num_arg(args, "tolerance").unwrap_or(10.0).max(1.0);
    let cur_sel = session.slot::<PainterState>()?.selected_path_node;
    if let Some((si, ki, handle)) = hit_test_vector_node(&vec_data, cur_sel, layer_id, x, y, tol) {
        let node = SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki };
        apply_selection(session, Some(node))?;
        Ok(json!({
            "hit": true,
            "layer_id": layer_id,
            "subpath_idx": si,
            "knot_idx": ki,
            "handle": handle_key(handle),
        }))
    } else {
        apply_selection(session, None)?;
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
    let break_smooth = args.get("break_smooth").and_then(Value::as_bool).unwrap_or(false);
    let handle = if break_smooth && handle == PathHandleKind::Anchor { PathHandleKind::Convert } else { handle };
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_node = Some(SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki });
    if !ws.selected_path_nodes.contains(&SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki }) {
        ws.selected_path_nodes = vec![SelectedPathNode { layer_id, subpath_idx: si, knot_idx: ki }];
    }
    ws.active_path_edit = Some(ActivePathEditSession {
        doc_id,
        layer_id,
        start_data: vec_data,
        subpath_idx: si,
        knot_idx: ki,
        handle,
        start_pos,
        break_smooth,
    });
    Ok(json!({ "hit": true, "layer_id": layer_id, "subpath_idx": si, "knot_idx": ki, "handle": handle_key(handle) }))
}

pub fn handle_path_move_node_step(session: &mut Session, args: &Value) -> Result<Value> {
    let break_smooth_arg = args.get("break_smooth").and_then(Value::as_bool);
    let preview = args.get("preview").and_then(Value::as_bool).unwrap_or(false);

    if preview {
        let (doc_id, layer_id, si, ki, handle, start_pos, break_smooth, start_knot) = {
            let ws = session.slot_mut::<PainterState>()?;
            let sess = ws
                .active_path_edit
                .as_mut()
                .ok_or_else(|| EngineError::Failed("no active path node edit".to_string()))?;
            if let Some(bs) = break_smooth_arg {
                sess.break_smooth = bs;
            }
            let start_knot =
                sess.start_data.path.subpaths.get(sess.subpath_idx).and_then(|s| s.knots.get(sess.knot_idx)).copied();
            (
                sess.doc_id,
                sess.layer_id,
                sess.subpath_idx,
                sess.knot_idx,
                sess.handle,
                sess.start_pos,
                sess.break_smooth,
                start_knot,
            )
        };

        let (dx, dy) = if let (Some(x), Some(y)) = (num_arg(args, "x"), num_arg(args, "y")) {
            (x - start_pos[0], y - start_pos[1])
        } else {
            (num_arg(args, "dx").unwrap_or(0.0), num_arg(args, "dy").unwrap_or(0.0))
        };

        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs
            .active_doc_mut()
            .filter(|d| d.id == doc_id)
            .ok_or_else(|| EngineError::Failed("path edit document closed".to_string()))?;
        let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        let target_path = match &mut layer.kind {
            LayerKind::Vector(vec_data) => &mut vec_data.path,
            LayerKind::Blend(blend) if !blend.spec.no_spine => {
                if blend.spec.spine.is_none() {
                    blend.spec.spine = Some(blend.effective_spine());
                }
                blend.spec.spine.as_mut().ok_or_else(|| EngineError::Failed("blend spine missing".to_string()))?
            }
            _ => return Err(EngineError::Failed("target layer is not a vector layer".to_string())),
        };
        if let Some(orig_knot) = start_knot
            && let Some(sub) = target_path.subpaths.get_mut(si)
            && let Some(knot) = sub.knots.get_mut(ki)
        {
            *knot = orig_knot;
            apply_node_delta(knot, handle, dx, dy, break_smooth);
        }
        return Ok(json!({ "dx": dx, "dy": dy, "preview": true }));
    }

    let sess = {
        let ws = session.slot_mut::<PainterState>()?;
        let sess =
            ws.active_path_edit.as_mut().ok_or_else(|| EngineError::Failed("no active path node edit".to_string()))?;
        if let Some(bs) = break_smooth_arg {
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

    let (doc_id, rev, dirty) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs
            .active_doc_mut()
            .filter(|d| d.id == sess.doc_id)
            .ok_or_else(|| EngineError::Failed("path edit document closed".to_string()))?;
        let size = doc.size;
        let bounds = PixelRect::from_size(size);
        let old_bbox = doc.layer(sess.layer_id).and_then(|l| match &l.kind {
            LayerKind::Vector(v) => vector_data_dirty_rect(v, size),
            _ => None,
        });
        let new_bbox = vector_data_dirty_rect(&next_data, size);
        let dirty = union_opt_rects(old_bbox, new_bbox);
        let layer = doc.layer_mut(sess.layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        let mut full_dirty = dirty;
        match &mut layer.kind {
            LayerKind::Blend(blend) => {
                blend.spec.spine = Some(next_data.path);
                blend.rebuild_cache(bounds);
                full_dirty = Some(bounds);
            }
            _ => {
                next_data.rebuild_cache(bounds);
                layer.kind = LayerKind::Vector(next_data);
                if doc.rebuild_ancestor_blends(sess.layer_id) {
                    full_dirty = Some(bounds);
                }
            }
        }
        doc.touch();
        (doc.id, doc.revision, full_dirty)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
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
                LayerKind::Blend(b) => b.spec.spine.as_ref()?.subpaths.get(sess.subpath_idx)?.knots.get(sess.knot_idx),
                _ => None,
            },
        );
        let start_knot = sess.start_data.path.subpaths.get(sess.subpath_idx).and_then(|s| s.knots.get(sess.knot_idx));
        match (cur_knot, start_knot) {
            (Some(c), Some(s)) => match sess.handle {
                PathHandleKind::Anchor => (c.anchor[0] - s.anchor[0], c.anchor[1] - s.anchor[1]),
                PathHandleKind::InCtrl => (c.in_ctrl[0] - s.in_ctrl[0], c.in_ctrl[1] - s.in_ctrl[1]),
                PathHandleKind::OutCtrl => (c.out_ctrl[0] - s.out_ctrl[0], c.out_ctrl[1] - s.out_ctrl[1]),
                PathHandleKind::Convert => (c.out_ctrl[0] - s.out_ctrl[0], c.out_ctrl[1] - s.out_ctrl[1]),
            },
            _ => (0.0, 0.0),
        }
    };

    // Restore pristine start_data so `commitNodeEdit` records exact pre-drag Undo snapshot.
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
    {
        let bounds = PixelRect::from_size(doc.size);
        if let Some(layer) = doc.layer_mut(sess.layer_id) {
            match &mut layer.kind {
                LayerKind::Blend(blend) => {
                    blend.spec.spine = Some(sess.start_data.path);
                    blend.rebuild_cache(bounds);
                }
                _ => {
                    layer.kind = LayerKind::Vector(sess.start_data);
                    doc.rebuild_ancestor_blends(sess.layer_id);
                }
            }
            doc.touch();
        }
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

    let (doc_id, lid, rev, dirty) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid = layer_id.or(doc.active_layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let size = doc.size;
        let bounds = PixelRect::from_size(size);
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        let dirty = match &mut layer.kind {
            LayerKind::Vector(vec_data) => {
                let old_bbox = vector_data_dirty_rect(vec_data, size);
                let knot = vec_data
                    .path
                    .subpaths
                    .get_mut(si)
                    .and_then(|s| s.knots.get_mut(ki))
                    .ok_or_else(|| invalid("painter.path.commitNodeEdit", "subpath/knot index out of range"))?;
                apply_node_delta(knot, handle, dx, dy, break_smooth);
                let new_bbox = vector_data_dirty_rect(vec_data, size);
                let dirty = union_opt_rects(old_bbox, new_bbox);
                vec_data.live_shape = None;
                vec_data.rebuild_cache(bounds);
                if doc.rebuild_ancestor_blends(lid) { Some(bounds) } else { dirty }
            }
            LayerKind::Blend(blend) if !blend.spec.no_spine => {
                if blend.spec.spine.is_none() {
                    blend.spec.spine = Some(blend.effective_spine());
                }
                let knot = blend
                    .spec
                    .spine
                    .as_mut()
                    .and_then(|p| p.subpaths.get_mut(si))
                    .and_then(|s| s.knots.get_mut(ki))
                    .ok_or_else(|| invalid("painter.path.commitNodeEdit", "subpath/knot index out of range"))?;
                apply_node_delta(knot, handle, dx, dy, break_smooth);
                blend.rebuild_cache(bounds);
                Some(bounds)
            }
            _ => return Err(EngineError::Failed("target layer is not a vector layer".to_string())),
        };
        doc.touch();
        (doc.id, lid, doc.revision, dirty)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "committed": true, "layer_id": lid, "subpath_idx": si, "knot_idx": ki }))
}

pub fn handle_path_move_node_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(sess) = session.slot_mut::<PainterState>()?.active_path_edit.take() else {
        return Ok(json!({ "cancelled": false }));
    };
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)
    {
        let bounds = PixelRect::from_size(doc.size);
        if let Some(layer) = doc.layer_mut(sess.layer_id) {
            match &mut layer.kind {
                LayerKind::Blend(blend) => {
                    blend.spec.spine = Some(sess.start_data.path);
                    blend.rebuild_cache(bounds);
                }
                _ => {
                    layer.kind = LayerKind::Vector(sess.start_data);
                    doc.rebuild_ancestor_blends(sess.layer_id);
                }
            }
            doc.touch();
            return Ok(json!({ "cancelled": true }));
        }
    }
    Ok(json!({ "cancelled": false }))
}

pub fn handle_path_delete_node(session: &mut Session, args: &Value) -> Result<Value> {
    let layer_id = {
        let primary = session.slot::<PainterState>()?.selected_path_node;
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        primary
            .map(|n| n.layer_id)
            .or(doc.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no active layer".to_string()))?
    };
    let nodes = if let (Some(si), Some(ki)) =
        (args.get("subpath_idx").and_then(Value::as_u64), args.get("knot_idx").and_then(Value::as_u64))
    {
        vec![SelectedPathNode { layer_id, subpath_idx: si as usize, knot_idx: ki as usize }]
    } else {
        selected_nodes(session, layer_id)
    };
    if nodes.is_empty() {
        return Err(EngineError::Failed("no selected path anchor".to_string()));
    }

    let mut removed = 0usize;
    let remaining = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let bounds = PixelRect::from_size(doc.size);
        let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Vector(ref mut vec_data) = layer.kind else {
            return Err(EngineError::Failed("selected node layer is not vector".to_string()));
        };
        let mut by_sub: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
        for node in &nodes {
            by_sub.entry(node.subpath_idx).or_default().push(node.knot_idx);
        }
        for (si, mut indices) in by_sub.into_iter().rev() {
            indices.sort_unstable_by(|a, b| b.cmp(a));
            indices.dedup();
            let Some(sub) = vec_data.path.subpaths.get_mut(si) else {
                continue;
            };
            for ki in indices {
                if ki < sub.knots.len() {
                    sub.knots.remove(ki);
                    removed += 1;
                }
            }
            if sub.knots.len() < 2 {
                vec_data.path.subpaths.remove(si);
            }
        }
        vec_data.live_shape = None;
        vec_data.rebuild_cache(bounds);
        let count: usize = vec_data.path.subpaths.iter().map(|s| s.knots.len()).sum();
        doc.touch();
        count
    };

    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_nodes.clear();
    ws.selected_path_node = None;
    Ok(json!({ "deleted": removed > 0, "deleted_count": removed, "remaining_knots": remaining }))
}

/// Sets or toggles the interactive `PathSelect` sub-mode (`select` | `add_node` | `delete_node`)
/// and/or `Select: All Layers | Active Layers` scope (`all_layers`).
pub fn handle_path_set_edit_mode(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let mut scope_set = false;
    if let Some(all) = args.get("all_layers").and_then(Value::as_bool) {
        ws.path_select_all_layers = all;
        scope_set = true;
    }
    if let Some(scope) = args.get("scope").and_then(Value::as_str) {
        match scope.trim().to_ascii_lowercase().as_str() {
            "all" | "all_layers" => {
                ws.path_select_all_layers = true;
                scope_set = true;
            }
            "active" | "active_layers" => {
                ws.path_select_all_layers = false;
                scope_set = true;
            }
            _ => return Err(invalid("painter.path.setEditMode", format!("unknown scope `{scope}`"))),
        }
    }
    if let Some(raw) = args.get("toggle").and_then(Value::as_str) {
        let target = crate::tools::PathEditSubMode::from_id(raw)
            .ok_or_else(|| invalid("painter.path.setEditMode", format!("unknown mode `{raw}`")))?;
        ws.path_edit_mode = if ws.path_edit_mode == target { crate::tools::PathEditSubMode::Select } else { target };
    } else if let Some(raw) = args.get("mode").and_then(Value::as_str) {
        ws.path_edit_mode = crate::tools::PathEditSubMode::from_id(raw)
            .ok_or_else(|| invalid("painter.path.setEditMode", format!("unknown mode `{raw}`")))?;
    } else if !scope_set {
        ws.path_edit_mode = crate::tools::PathEditSubMode::Select;
    }
    Ok(json!({ "mode": ws.path_edit_mode.id(), "all_layers": ws.path_select_all_layers }))
}

pub fn handle_path_toggle_smooth(session: &mut Session, _args: &Value) -> Result<Value> {
    let layer_id = {
        let primary = session.slot::<PainterState>()?.selected_path_node;
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        primary
            .map(|n| n.layer_id)
            .or(doc.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no active layer".to_string()))?
    };
    let nodes = selected_nodes(session, layer_id);
    if nodes.is_empty() {
        return Err(EngineError::Failed("no selected path anchor".to_string()));
    }

    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
    if layer.locked {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    let path_ref = match &mut layer.kind {
        LayerKind::Vector(vec_data) => &mut vec_data.path,
        LayerKind::Blend(blend) if !blend.spec.no_spine => {
            if blend.spec.spine.is_none() {
                blend.spec.spine = Some(blend.effective_spine());
            }
            blend.spec.spine.as_mut().ok_or_else(|| EngineError::Failed("blend spine missing".to_string()))?
        }
        _ => return Err(EngineError::Failed("selected node layer is not vector".to_string())),
    };

    let target_smooth = {
        let first = &nodes[0];
        path_ref.subpaths.get(first.subpath_idx).and_then(|s| s.knots.get(first.knot_idx)).is_none_or(|k| !k.smooth)
    };
    for node in &nodes {
        let Some(sub) = path_ref.subpaths.get_mut(node.subpath_idx) else {
            continue;
        };
        let n = sub.knots.len();
        if n == 0 || node.knot_idx >= n {
            continue;
        }
        let prev_anchor = sub.knots[(node.knot_idx + n - 1) % n].anchor;
        let next_anchor = sub.knots[(node.knot_idx + 1) % n].anchor;
        set_knot_smooth(&mut sub.knots[node.knot_idx], prev_anchor, next_anchor, target_smooth);
    }
    match &mut layer.kind {
        LayerKind::Vector(vec_data) => {
            vec_data.rebuild_cache(bounds);
            doc.rebuild_ancestor_blends(layer_id);
        }
        LayerKind::Blend(blend) => blend.rebuild_cache(bounds),
        _ => {}
    }
    doc.touch();
    Ok(json!({ "smooth": target_smooth, "count": nodes.len() }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::registry::Install;
    use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
    use serde_json::json;

    use crate::{LayerKind, PainterDocumentSlot, PainterState, PixelRect, register};

    fn boot_session() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        register(&mut install);
        Session::from_install(install)
    }

    #[test]
    fn preview_move_node_step_skips_rasterize_and_commit_records_bounded_dirty_rect() -> Result<()> {
        let mut session = boot_session();
        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 1024, "height": 1024 })))?;
        session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [20, 180, 60, 255] })))?;
        session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({ "kind": "rectangle", "x0": 20.0, "y0": 20.0, "x1": 60.0, "y1": 60.0 }),
        ))?;

        let rev_before = session
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| EngineError::Failed("missing doc".into()))?
            .revision;

        let hit = session.execute(CommandInvocation::new(
            "painter.path.moveNodeBegin",
            json!({ "x": 60.0, "y": 60.0, "tolerance": 6.0 }),
        ))?;
        assert_eq!(hit.data.get("hit"), Some(&json!(true)));
        let knot_idx =
            hit.data.get("knot_idx").and_then(|v| v.as_u64()).ok_or_else(|| EngineError::Failed("knot_idx".into()))?
                as usize;

        let step = session.execute(CommandInvocation::new(
            "painter.path.moveNodeStep",
            json!({ "x": 90.0, "y": 100.0, "preview": true }),
        ))?;
        assert_eq!(step.data.get("preview"), Some(&json!(true)));

        // Preview step does NOT bump doc.revision (GPU proxy quad renders live fill), and updates live knot coords.
        {
            let docs = session.slot::<PainterDocumentSlot>()?;
            let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
            assert_eq!(doc.revision, rev_before);
            let layer = doc.active_layer().ok_or_else(|| EngineError::Failed("missing layer".into()))?;
            let LayerKind::Vector(ref vd) = layer.kind else {
                return Err(EngineError::Failed("expected vector layer".into()));
            };
            assert_eq!(vd.path.subpaths[0].knots[knot_idx].anchor, [90.0, 100.0]);
            let proxy = vd.rasterize_proxy_rgba(PixelRect::from_size(doc.size), 384);
            assert!(proxy.is_some());
        }

        // Committing via moveNodeEnd rasterizes the updated vector and records a bounded dirty_rect.
        let end = session.execute(CommandInvocation::new("painter.path.moveNodeEnd", json!({})))?;
        assert_eq!(end.data.get("moved"), Some(&json!(true)));

        let (doc_id, rev_after) = {
            let docs = session.slot::<PainterDocumentSlot>()?;
            let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
            (doc.id, doc.revision)
        };
        assert!(rev_after > rev_before);

        let ws = session.slot::<PainterState>()?;
        assert_eq!(ws.last_dirty_doc_id, doc_id);
        assert_eq!(ws.last_dirty_revision, rev_after);
        let dirty = ws.last_dirty_rect.ok_or_else(|| EngineError::Failed("expected bounded dirty_rect".into()))?;
        assert_eq!(dirty, PixelRect::new(16, 16, 94, 104));
        assert!(dirty.width() < 1024 && dirty.height() < 1024);

        // Rasterized cache reflects the committed geometry (75, 75 is inside the stretched polygon).
        let px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 75.0, "y": 75.0 })))?;
        assert_eq!(px.data.get("color"), Some(&json!([20, 180, 60, 255])));
        Ok(())
    }
}
