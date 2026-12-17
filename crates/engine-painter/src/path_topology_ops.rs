//! Vector node handle modes (Sharp/Cusp/Smooth/Symmetric) & path topology ops (`L2`, zero GUI).
//!
//! Covers: `setNodeMode`, `subdivide` (Add Node), `cutAtNode`, `breakSegment`, `joinNodes`, `reverse`.

use std::collections::{BTreeMap, BTreeSet};

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::curve_math::insert_anchor;
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::path_edit_handlers::{active_vector_layer, selected_nodes, vector_data_dirty_rect};
use crate::shapes::{NodeHandleMode, VectorKnot, VectorLayerData, VectorSubpath};
use crate::tools::{PainterState, SelectedPathNode};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn commit_vector_mutation(
    session: &mut Session,
    layer_id: u64,
    mut data: VectorLayerData,
    new_selection: Vec<SelectedPathNode>,
) -> Result<()> {
    data.live_shape = None;
    let (doc_id, rev, dirty) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let size = doc.size;
        let bounds = PixelRect::from_size(size);
        let old_dirty = doc.layer(layer_id).and_then(|l| match &l.kind {
            LayerKind::Vector(v) => vector_data_dirty_rect(v, size),
            _ => None,
        });
        data.rebuild_cache(bounds);
        let new_dirty = vector_data_dirty_rect(&data, size);
        let dirty = match (old_dirty, new_dirty) {
            (Some(a), Some(b)) => Some(a.union(&b)),
            (a, b) => a.or(b),
        };
        if let Some(layer) = doc.layer_mut(layer_id) {
            layer.kind = LayerKind::Vector(data);
        }
        doc.touch();
        (doc.id, doc.revision, dirty)
    };
    let ws = session.slot_mut::<PainterState>()?;
    ws.selected_path_node = new_selection.first().copied();
    ws.selected_path_nodes = new_selection;
    ws.record_dirty(doc_id, rev, dirty);
    Ok(())
}

fn default_tangent(sub: &VectorSubpath, ki: usize) -> ([f64; 2], f64) {
    let n = sub.knots.len();
    let prev = if ki > 0 {
        sub.knots[ki - 1].anchor
    } else if sub.closed && n > 1 {
        sub.knots[n - 1].anchor
    } else {
        sub.knots[ki].anchor
    };
    let next = if ki + 1 < n {
        sub.knots[ki + 1].anchor
    } else if sub.closed && n > 1 {
        sub.knots[0].anchor
    } else {
        sub.knots[ki].anchor
    };
    let dx = next[0] - prev[0];
    let dy = next[1] - prev[1];
    let len = dx.hypot(dy);
    if len > 1e-4 { ([dx / len, dy / len], (len * 0.2).clamp(8.0, 48.0)) } else { ([1.0, 0.0], 16.0) }
}

fn apply_node_mode(sub: &mut VectorSubpath, ki: usize, mode: NodeHandleMode) {
    let (def_dir, def_len) = default_tangent(sub, ki);
    let Some(knot) = sub.knots.get_mut(ki) else {
        return;
    };
    let a = knot.anchor;
    let in_v = [knot.in_ctrl[0] - a[0], knot.in_ctrl[1] - a[1]];
    let out_v = [knot.out_ctrl[0] - a[0], knot.out_ctrl[1] - a[1]];
    let in_len = in_v[0].hypot(in_v[1]);
    let out_len = out_v[0].hypot(out_v[1]);
    match mode {
        NodeHandleMode::Sharp => {
            knot.smooth = false;
            knot.symmetric = false;
            knot.in_ctrl = a;
            knot.out_ctrl = a;
        }
        NodeHandleMode::Cusp => {
            knot.smooth = false;
            knot.symmetric = false;
            if in_len <= 1.0 && out_len <= 1.0 {
                knot.in_ctrl = [a[0] - def_dir[0] * def_len, a[1] - def_dir[1] * def_len];
                knot.out_ctrl = [a[0] + def_dir[0] * def_len, a[1] + def_dir[1] * def_len];
            }
        }
        NodeHandleMode::Smooth | NodeHandleMode::Symmetric => {
            let dir = if out_len > 1.0 || in_len > 1.0 {
                let tx = out_v[0] - in_v[0];
                let ty = out_v[1] - in_v[1];
                let tlen = tx.hypot(ty);
                if tlen > 1e-4 { [tx / tlen, ty / tlen] } else { def_dir }
            } else {
                def_dir
            };
            let (l_in, l_out) = if mode == NodeHandleMode::Symmetric {
                let avg = if in_len > 1.0 && out_len > 1.0 {
                    (in_len + out_len) * 0.5
                } else if in_len > 1.0 {
                    in_len
                } else if out_len > 1.0 {
                    out_len
                } else {
                    def_len
                };
                (avg, avg)
            } else {
                (if in_len > 1.0 { in_len } else { def_len }, if out_len > 1.0 { out_len } else { def_len })
            };
            knot.smooth = true;
            knot.symmetric = mode == NodeHandleMode::Symmetric;
            knot.in_ctrl = [a[0] - dir[0] * l_in, a[1] - dir[1] * l_in];
            knot.out_ctrl = [a[0] + dir[0] * l_out, a[1] + dir[1] * l_out];
        }
    }
}

/// Sets the handle constraint mode (`sharp` | `cusp` | `smooth` | `symmetric`) on all selected nodes.
pub fn handle_path_set_node_mode(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("mode")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.path.setNodeMode", "missing `mode`"))?;
    let mode = NodeHandleMode::from_id(raw)
        .ok_or_else(|| invalid("painter.path.setNodeMode", format!("unknown mode `{raw}`")))?;
    let (_, layer_id, mut data) = active_vector_layer(session)?;
    let nodes = selected_nodes(session, layer_id);
    if nodes.is_empty() {
        return Ok(json!({ "updated": 0, "mode": mode.id() }));
    }
    let mut updated = 0usize;
    for sel in &nodes {
        if let Some(sub) = data.path.subpaths.get_mut(sel.subpath_idx)
            && sel.knot_idx < sub.knots.len()
        {
            apply_node_mode(sub, sel.knot_idx, mode);
            updated += 1;
        }
    }
    commit_vector_mutation(session, layer_id, data, nodes)?;
    Ok(json!({ "updated": updated, "mode": mode.id() }))
}

/// Inserts de Casteljau midpoint anchors on selected segments (or the segment after each selected node).
pub fn handle_path_subdivide(session: &mut Session, _args: &Value) -> Result<Value> {
    let (_, layer_id, mut data) = active_vector_layer(session)?;
    let nodes = selected_nodes(session, layer_id);
    if nodes.is_empty() {
        return Ok(json!({ "inserted": 0 }));
    }
    let mut by_sub: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for sel in &nodes {
        by_sub.entry(sel.subpath_idx).or_default().insert(sel.knot_idx);
    }
    let mut inserted = 0usize;
    let mut new_sel = Vec::new();
    for (si, idxs) in by_sub {
        let Some(sub) = data.path.subpaths.get_mut(si) else {
            continue;
        };
        let n = sub.knots.len();
        if n < 2 {
            continue;
        }
        let seg_count = if sub.closed { n } else { n - 1 };
        let mut segs: Vec<usize> =
            (0..seg_count).filter(|&i| idxs.contains(&i) && idxs.contains(&((i + 1) % n))).collect();
        if segs.is_empty() {
            for &ki in &idxs {
                let seg = if ki < seg_count { ki } else { seg_count - 1 };
                if !segs.contains(&seg) {
                    segs.push(seg);
                }
            }
        }
        segs.sort_unstable();
        segs.reverse();
        let mut inserted_positions = Vec::new();
        for seg in segs {
            if let Some(insert_at) = insert_anchor(sub, seg, 0.5) {
                inserted += 1;
                inserted_positions.push(insert_at);
            }
        }
        for pos in inserted_positions {
            new_sel.push(SelectedPathNode { layer_id, subpath_idx: si, knot_idx: pos });
        }
    }
    if inserted == 0 {
        return Ok(json!({ "inserted": 0 }));
    }
    commit_vector_mutation(session, layer_id, data, new_sel)?;
    Ok(json!({ "inserted": inserted }))
}

/// Cuts the path open at the primary selected anchor (opens a closed path or splits an open path into 2).
pub fn handle_path_cut_at_node(session: &mut Session, _args: &Value) -> Result<Value> {
    let (_, layer_id, mut data) = active_vector_layer(session)?;
    let Some(sel) = selected_nodes(session, layer_id).into_iter().next() else {
        return Ok(json!({ "cut": false }));
    };
    let Some(sub) = data.path.subpaths.get(sel.subpath_idx).cloned() else {
        return Ok(json!({ "cut": false }));
    };
    let n = sub.knots.len();
    if n < 2 || sel.knot_idx >= n {
        return Ok(json!({ "cut": false }));
    }
    let mut new_sel = Vec::new();
    if sub.closed {
        let mut rotated = Vec::with_capacity(n + 1);
        for offset in 0..n {
            rotated.push(sub.knots[(sel.knot_idx + offset) % n]);
        }
        let mut tail = rotated[0];
        rotated[0].in_ctrl = rotated[0].anchor;
        rotated[0].smooth = false;
        rotated[0].symmetric = false;
        tail.out_ctrl = tail.anchor;
        tail.smooth = false;
        tail.symmetric = false;
        rotated.push(tail);
        data.path.subpaths[sel.subpath_idx] = VectorSubpath { knots: rotated, closed: false, op: sub.op };
        new_sel.push(SelectedPathNode { layer_id, subpath_idx: sel.subpath_idx, knot_idx: 0 });
    } else {
        if sel.knot_idx == 0 || sel.knot_idx + 1 >= n {
            return Ok(json!({ "cut": false }));
        }
        let mut first = sub.knots[..=sel.knot_idx].to_vec();
        let mut second = sub.knots[sel.knot_idx..].to_vec();
        if let Some(last) = first.last_mut() {
            last.out_ctrl = last.anchor;
            last.smooth = false;
            last.symmetric = false;
        }
        if let Some(head) = second.first_mut() {
            head.in_ctrl = head.anchor;
            head.smooth = false;
            head.symmetric = false;
        }
        data.path.subpaths[sel.subpath_idx] = VectorSubpath { knots: first, closed: false, op: sub.op };
        data.path.subpaths.insert(sel.subpath_idx + 1, VectorSubpath { knots: second, closed: false, op: sub.op });
        new_sel.push(SelectedPathNode { layer_id, subpath_idx: sel.subpath_idx + 1, knot_idx: 0 });
    }
    let subpaths = data.path.subpaths.len();
    commit_vector_mutation(session, layer_id, data, new_sel)?;
    Ok(json!({ "cut": true, "subpaths": subpaths }))
}

/// Deletes the segment connecting 2 adjacent selected nodes (or the segment after the primary selected node).
pub fn handle_path_break_segment(session: &mut Session, _args: &Value) -> Result<Value> {
    let (_, layer_id, mut data) = active_vector_layer(session)?;
    let nodes = selected_nodes(session, layer_id);
    if nodes.is_empty() {
        return Ok(json!({ "broken": false }));
    }
    let si = nodes[0].subpath_idx;
    let Some(sub) = data.path.subpaths.get(si).cloned() else {
        return Ok(json!({ "broken": false }));
    };
    let n = sub.knots.len();
    if n < 2 {
        return Ok(json!({ "broken": false }));
    }
    let seg_count = if sub.closed { n } else { n - 1 };
    let idxs: BTreeSet<usize> = nodes.iter().filter(|s| s.subpath_idx == si).map(|s| s.knot_idx).collect();
    let seg = (0..seg_count).find(|&i| idxs.contains(&i) && idxs.contains(&((i + 1) % n))).or_else(|| {
        let ki = nodes[0].knot_idx;
        Some(if ki < seg_count { ki } else { seg_count - 1 })
    });
    let Some(seg_idx) = seg else {
        return Ok(json!({ "broken": false }));
    };

    if sub.closed {
        let mut rotated = Vec::with_capacity(n);
        for offset in 0..n {
            rotated.push(sub.knots[(seg_idx + 1 + offset) % n]);
        }
        if let Some(first) = rotated.first_mut() {
            first.in_ctrl = first.anchor;
            first.smooth = false;
            first.symmetric = false;
        }
        if let Some(last) = rotated.last_mut() {
            last.out_ctrl = last.anchor;
            last.smooth = false;
            last.symmetric = false;
        }
        data.path.subpaths[si] = VectorSubpath { knots: rotated, closed: false, op: sub.op };
    } else {
        let mut left = sub.knots[..=seg_idx].to_vec();
        let mut right = sub.knots[(seg_idx + 1)..].to_vec();
        if let Some(last) = left.last_mut() {
            last.out_ctrl = last.anchor;
            last.smooth = false;
            last.symmetric = false;
        }
        if let Some(first) = right.first_mut() {
            first.in_ctrl = first.anchor;
            first.smooth = false;
            first.symmetric = false;
        }
        data.path.subpaths.remove(si);
        let mut insert_at = si;
        if left.len() >= 2 {
            data.path.subpaths.insert(insert_at, VectorSubpath { knots: left, closed: false, op: sub.op });
            insert_at += 1;
        }
        if right.len() >= 2 {
            data.path.subpaths.insert(insert_at, VectorSubpath { knots: right, closed: false, op: sub.op });
        }
    }
    let subpaths = data.path.subpaths.len();
    commit_vector_mutation(session, layer_id, data, Vec::new())?;
    Ok(json!({ "broken": true, "subpaths": subpaths }))
}

fn reverse_knots(knots: &mut [VectorKnot]) {
    knots.reverse();
    for k in knots {
        std::mem::swap(&mut k.in_ctrl, &mut k.out_ctrl);
    }
}

/// Joins 2 selected open endpoints (closes same subpath, or merges 2 different open subpaths into one).
pub fn handle_path_join_nodes(session: &mut Session, _args: &Value) -> Result<Value> {
    let (_, layer_id, mut data) = active_vector_layer(session)?;
    let nodes = selected_nodes(session, layer_id);
    if nodes.len() < 2 {
        // Fallback: if 1 node (or none) on an open subpath is selected, close that open subpath.
        let target_si = nodes.first().map_or(0, |s| s.subpath_idx);
        let Some(sub) = data.path.subpaths.get_mut(target_si) else {
            return Ok(json!({ "joined": false }));
        };
        if sub.closed || sub.knots.len() < 2 {
            return Ok(json!({ "joined": false }));
        }
        if let (Some(first), Some(last)) = (sub.knots.first().copied(), sub.knots.last().copied())
            && (first.anchor[0] - last.anchor[0]).hypot(first.anchor[1] - last.anchor[1]) <= 1.0
            && sub.knots.len() >= 3
        {
            sub.knots[0].in_ctrl = last.in_ctrl;
            sub.knots.pop();
        }
        sub.closed = true;
        commit_vector_mutation(
            session,
            layer_id,
            data,
            vec![SelectedPathNode { layer_id, subpath_idx: target_si, knot_idx: 0 }],
        )?;
        return Ok(json!({ "joined": true, "closed": true }));
    }

    let a = nodes[0];
    let b = nodes[1];
    if a.subpath_idx == b.subpath_idx {
        let Some(sub) = data.path.subpaths.get_mut(a.subpath_idx) else {
            return Ok(json!({ "joined": false }));
        };
        if sub.closed || sub.knots.len() < 2 {
            return Ok(json!({ "joined": false }));
        }
        if let (Some(first), Some(last)) = (sub.knots.first().copied(), sub.knots.last().copied())
            && (first.anchor[0] - last.anchor[0]).hypot(first.anchor[1] - last.anchor[1]) <= 1.0
            && sub.knots.len() >= 3
        {
            sub.knots[0].in_ctrl = last.in_ctrl;
            sub.knots.pop();
        }
        sub.closed = true;
        commit_vector_mutation(
            session,
            layer_id,
            data,
            vec![SelectedPathNode { layer_id, subpath_idx: a.subpath_idx, knot_idx: 0 }],
        )?;
        return Ok(json!({ "joined": true, "closed": true }));
    }

    let (lo, hi) = if a.subpath_idx < b.subpath_idx { (a, b) } else { (b, a) };
    let (Some(sub_lo), Some(sub_hi)) = (data.path.subpaths.get(lo.subpath_idx), data.path.subpaths.get(hi.subpath_idx))
    else {
        return Ok(json!({ "joined": false }));
    };
    if sub_lo.closed || sub_hi.closed || sub_lo.knots.is_empty() || sub_hi.knots.is_empty() {
        return Ok(json!({ "joined": false }));
    }
    let mut knots_a = sub_lo.knots.clone();
    let mut knots_b = sub_hi.knots.clone();
    let op = sub_lo.op;
    // Orient `knots_a` so `lo.knot_idx` is at the tail, and `knots_b` so `hi.knot_idx` is at the head.
    if lo.knot_idx == 0 {
        reverse_knots(&mut knots_a);
    }
    if hi.knot_idx + 1 == knots_b.len() {
        reverse_knots(&mut knots_b);
    }
    let join_idx = knots_a.len().saturating_sub(1);
    if let (Some(tail_a), Some(head_b)) = (knots_a.last_mut(), knots_b.first())
        && (tail_a.anchor[0] - head_b.anchor[0]).hypot(tail_a.anchor[1] - head_b.anchor[1]) <= 1.0
    {
        tail_a.out_ctrl = head_b.out_ctrl;
        knots_a.extend_from_slice(&knots_b[1..]);
    } else {
        knots_a.extend(knots_b);
    }
    data.path.subpaths[lo.subpath_idx] = VectorSubpath { knots: knots_a, closed: false, op };
    data.path.subpaths.remove(hi.subpath_idx);
    let subpaths = data.path.subpaths.len();
    commit_vector_mutation(
        session,
        layer_id,
        data,
        vec![SelectedPathNode { layer_id, subpath_idx: lo.subpath_idx, knot_idx: join_idx }],
    )?;
    Ok(json!({ "joined": true, "closed": false, "subpaths": subpaths }))
}

/// Reverses knot direction (swapping `in_ctrl` and `out_ctrl`) on selected subpaths (or all subpaths).
pub fn handle_path_reverse(session: &mut Session, _args: &Value) -> Result<Value> {
    let (_, layer_id, mut data) = active_vector_layer(session)?;
    let nodes = selected_nodes(session, layer_id);
    let mut targets: BTreeSet<usize> = nodes.iter().map(|s| s.subpath_idx).collect();
    if targets.is_empty() {
        targets.extend(0..data.path.subpaths.len());
    }
    let mut reversed = 0usize;
    for si in targets {
        if let Some(sub) = data.path.subpaths.get_mut(si)
            && sub.knots.len() >= 2
        {
            reverse_knots(&mut sub.knots);
            reversed += 1;
        }
    }
    if reversed == 0 {
        return Ok(json!({ "reversed": 0 }));
    }
    commit_vector_mutation(session, layer_id, data, Vec::new())?;
    Ok(json!({ "reversed": reversed }))
}
