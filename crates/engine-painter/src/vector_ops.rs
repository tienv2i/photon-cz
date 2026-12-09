//! Vector Path & Compound Object operations (`L2`, zero GUI).
//!
//! Covers fill rule, open/close path, multi-layer Boolean ops (`combine`/`subtract`/`intersect`/`exclude`),
//! `breakApart`, and `combineLayers`.

use photon_cz_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::vector::FillRule;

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
