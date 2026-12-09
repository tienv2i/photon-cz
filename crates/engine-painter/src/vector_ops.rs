//! Vector Path & Compound Object operations (`L2`, zero GUI).
//!
//! Covers fill rule, open/close path, multi-layer Boolean ops (`combine`/`subtract`/`intersect`/`exclude`),
//! `breakApart`, and `combineLayers`.

use photon_cz_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::shapes::{VectorLayerData, VectorPath};
use crate::vector::{FillRule, PathOp};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

pub fn handle_path_set_fill_rule(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("rule")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.path.setFillRule", "missing `rule` (`non_zero` | `even_odd`)"))?;
    let rule = match raw.trim().to_ascii_lowercase().as_str() {
        "non_zero" | "nonzero" => FillRule::NonZero,
        "even_odd" | "evenodd" => FillRule::EvenOdd,
        _ => return Err(invalid("painter.path.setFillRule", format!("unknown fill rule `{raw}`"))),
    };
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(ref mut data) = layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
    };
    data.path.fill_rule = rule;
    data.rebuild_cache(bounds);
    doc.touch();
    let rule_str = match rule {
        FillRule::NonZero => "non_zero",
        FillRule::EvenOdd => "even_odd",
    };
    Ok(json!({ "layer_id": lid, "rule": rule_str }))
}

pub fn handle_path_toggle_closed(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(ref mut data) = layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
    };
    if data.path.subpaths.is_empty() {
        return Err(EngineError::Failed("vector layer has no subpaths".to_string()));
    }
    let next_closed = !data.path.subpaths.iter().all(|s| s.closed);
    for sub in &mut data.path.subpaths {
        sub.closed = next_closed;
    }
    data.live_shape = None;
    data.rebuild_cache(bounds);
    doc.touch();
    Ok(json!({ "layer_id": lid, "closed": next_closed }))
}

fn collect_target_vector_ids(doc: &PainterDocument) -> Vec<u64> {
    let mut ids: Vec<u64> = doc
        .move_layer_selection
        .iter()
        .copied()
        .filter(|&id| doc.layer(id).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_))))
        .collect();
    if let Some(active) = doc.active_layer_id
        && doc.layer(active).is_some_and(|l| matches!(l.kind, LayerKind::Vector(_)))
        && !ids.contains(&active)
    {
        ids.push(active);
    }
    if ids.len() == 1
        && let Some(active) = ids.first().copied()
        && let Some(pos) = doc.layers.iter().position(|l| l.id == active)
        && pos > 0
        && matches!(doc.layers[pos - 1].kind, LayerKind::Vector(_))
    {
        ids.insert(0, doc.layers[pos - 1].id);
    }
    // Preserve bottom-to-top document order.
    ids.sort_by_key(|id| doc.layers.iter().position(|l| l.id == *id).unwrap_or(usize::MAX));
    ids
}

fn merge_vector_layers_with_op(doc: &mut PainterDocument, op_override: Option<PathOp>) -> Result<(u64, usize)> {
    let ids = collect_target_vector_ids(doc);
    if ids.is_empty() {
        return Err(EngineError::Failed("no vector layer selected".to_string()));
    }
    let bounds = PixelRect::from_size(doc.size);
    if ids.len() == 1 {
        let lid = ids[0];
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("vector layer not found".to_string()))?;
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("layer is not a vector layer".to_string()));
        };
        if data.path.subpaths.len() < 2 {
            return Err(EngineError::Failed("need at least 2 vector layers or subpaths".to_string()));
        }
        if let Some(op) = op_override {
            for sub in data.path.subpaths.iter_mut().skip(1) {
                sub.op = op;
            }
        }
        data.live_shape = None;
        data.rebuild_cache(bounds);
        let count = data.path.subpaths.len();
        doc.touch();
        return Ok((lid, count));
    }

    let base_id = ids[0];
    let mut combined_subs = Vec::new();
    let mut fill_color = None;
    let mut stroke = None;
    let mut fill_rule = FillRule::NonZero;
    for (idx, &id) in ids.iter().enumerate() {
        if let Some(LayerKind::Vector(v)) = doc.layer(id).map(|l| &l.kind) {
            if idx == 0 {
                fill_color = v.fill_color;
                stroke = v.stroke;
                fill_rule = v.path.fill_rule;
            }
            for mut sub in v.path.subpaths.clone() {
                if idx > 0
                    && let Some(op) = op_override
                {
                    sub.op = op;
                }
                combined_subs.push(sub);
            }
        }
    }
    let sub_count = combined_subs.len();
    let remove_ids: Vec<u64> = ids[1..].to_vec();
    doc.layers.retain(|l| !remove_ids.contains(&l.id));
    if let Some(base_layer) = doc.layer_mut(base_id) {
        let path = VectorPath { subpaths: combined_subs, fill_rule, inverted: false };
        base_layer.kind = LayerKind::Vector(VectorLayerData::new(path, fill_color, stroke, bounds));
    }
    doc.active_layer_id = Some(base_id);
    doc.move_layer_selection.clear();
    doc.touch();
    Ok((base_id, sub_count))
}

pub fn handle_path_boolean(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args.get("op").and_then(Value::as_str).ok_or_else(|| {
        invalid("painter.path.boolean", "missing `op` (`combine` | `subtract` | `intersect` | `exclude`)")
    })?;
    let op =
        PathOp::from_key(raw).ok_or_else(|| invalid("painter.path.boolean", format!("unknown boolean op `{raw}`")))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let (layer_id, subpath_count) = merge_vector_layers_with_op(doc, Some(op))?;
    Ok(json!({ "layer_id": layer_id, "op": raw, "subpaths": subpath_count }))
}

pub fn handle_path_combine_layers(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let (layer_id, subpath_count) = merge_vector_layers_with_op(doc, None)?;
    Ok(json!({ "layer_id": layer_id, "subpaths": subpath_count }))
}

pub fn handle_path_break_apart(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let pos = doc
        .layers
        .iter()
        .position(|l| l.id == lid)
        .ok_or_else(|| EngineError::Failed("active layer not at root".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let (base_name, fill_color, stroke, fill_rule, subpaths) = {
        let layer = &doc.layers[pos];
        let LayerKind::Vector(v) = &layer.kind else {
            return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
        };
        if v.path.subpaths.len() < 2 {
            return Err(EngineError::Failed("vector layer must have at least 2 subpaths to break apart".to_string()));
        }
        (layer.name.clone(), v.fill_color, v.stroke, v.path.fill_rule, v.path.subpaths.clone())
    };
    let created_count = subpaths.len();
    let mut new_layers = Vec::with_capacity(created_count);
    for (idx, mut sub) in subpaths.into_iter().enumerate() {
        sub.op = PathOp::Combine;
        let path = VectorPath { subpaths: vec![sub], fill_rule, inverted: false };
        let data = VectorLayerData::new(path, fill_color, stroke, bounds);
        let id = if idx == 0 { lid } else { doc.alloc_layer_id() };
        let name = if idx == 0 { base_name.clone() } else { format!("{base_name} ({})", idx + 1) };
        new_layers.push(LayerNode::new(id, name, LayerKind::Vector(data)));
    }
    let last_id = new_layers.last().map_or(lid, |l| l.id);
    doc.layers.splice(pos..=pos, new_layers);
    doc.active_layer_id = Some(last_id);
    doc.touch();
    Ok(json!({ "count": created_count, "active_layer_id": last_id }))
}
