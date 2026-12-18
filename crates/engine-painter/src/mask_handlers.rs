//! Command handlers for `LayerMask` and `Clipping Mask` (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::mask::{ActiveLayerMaskStroke, LayerEditTarget, LayerMask};
use crate::paint::{BrushParams, StrokePoint};
use crate::tools::PainterState;

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

fn target_layer_id(doc: &crate::doc::PainterDocument, args: &Value) -> Result<u64> {
    args.get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no layer selected".to_string()))
}

pub fn handle_mask_add(session: &mut Session, args: &Value) -> Result<Value> {
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("reveal_all");
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let mask = match mode {
        "hide_all" | "black" => LayerMask::hide_all(),
        "from_selection" | "selection" => {
            doc.selection.as_ref().map_or_else(LayerMask::reveal_all, LayerMask::from_selection)
        }
        _ => LayerMask::reveal_all(),
    };
    {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        layer.mask = Some(mask);
    }
    doc.active_layer_id = Some(lid);
    doc.set_edit_target(LayerEditTarget::Mask);
    doc.touch();
    Ok(json!({ "layer_id": lid, "mode": mode, "edit_target": doc.edit_target.key() }))
}

pub fn handle_mask_from_selection(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let had_selection = doc.selection.is_some();
    let mask = doc.selection.as_ref().map_or_else(LayerMask::reveal_all, LayerMask::from_selection);
    {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        layer.mask = Some(mask);
    }
    doc.active_layer_id = Some(lid);
    doc.set_edit_target(LayerEditTarget::Mask);
    doc.touch();
    Ok(json!({ "layer_id": lid, "had_selection": had_selection, "edit_target": doc.edit_target.key() }))
}

pub fn handle_mask_remove(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let removed = {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        layer.mask.take().is_some()
    };
    if doc.active_layer_id == Some(lid) {
        doc.set_edit_target(LayerEditTarget::Content);
    }
    if removed {
        doc.touch();
    }
    Ok(json!({ "layer_id": lid, "removed": removed }))
}

pub fn handle_mask_apply(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let size = doc.size;
    {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let Some(mask) = layer.mask.take() else {
            return Err(EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)));
        };
        match &mut layer.kind {
            LayerKind::Raster(surf) => mask.apply_to_surface(surf, size),
            LayerKind::Vector(v) => {
                let mut surf = v.cache.clone();
                mask.apply_to_surface(&mut surf, size);
                layer.kind = LayerKind::Raster(surf);
            }
            LayerKind::Text(t) => {
                let mut surf = t.cache.clone();
                mask.apply_to_surface(&mut surf, size);
                layer.kind = LayerKind::Raster(surf);
            }
            LayerKind::GradientFill(g) => {
                let mut surf = g.cache.clone();
                mask.apply_to_surface(&mut surf, size);
                layer.kind = LayerKind::Raster(surf);
            }
            LayerKind::SolidFill { color } => {
                let mut surf = crate::surface::TiledSurface::solid_rect(PixelRect::from_size(size), *color);
                mask.apply_to_surface(&mut surf, size);
                layer.kind = LayerKind::Raster(surf);
            }
            other => {
                layer.mask = Some(mask);
                return Err(EngineError::Failed(format!(
                    "cannot apply mask to {} layer `{}`",
                    other.kind_name(),
                    layer.name
                )));
            }
        }
    }
    if doc.active_layer_id == Some(lid) {
        doc.set_edit_target(LayerEditTarget::Content);
    }
    doc.touch();
    Ok(json!({ "layer_id": lid, "applied": true }))
}

pub fn handle_mask_invert(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        let mask = layer
            .mask
            .as_mut()
            .ok_or_else(|| EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)))?;
        mask.invert_pixels();
    }
    doc.touch();
    Ok(json!({ "layer_id": lid, "inverted": true }))
}

pub fn handle_mask_toggle(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("enabled").and_then(Value::as_bool);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let enabled = {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        let mask = layer
            .mask
            .as_mut()
            .ok_or_else(|| EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)))?;
        mask.enabled = explicit.unwrap_or(!mask.enabled);
        mask.enabled
    };
    doc.touch();
    Ok(json!({ "layer_id": lid, "enabled": enabled }))
}

pub fn handle_mask_update(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let (enabled, inverted, density, linked) = {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        let mask = layer
            .mask
            .as_mut()
            .ok_or_else(|| EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)))?;
        if let Some(v) = args.get("enabled").and_then(Value::as_bool) {
            mask.enabled = v;
        }
        if let Some(v) = args.get("inverted").and_then(Value::as_bool) {
            mask.inverted = v;
        }
        if let Some(v) = args.get("density").and_then(Value::as_f64) {
            let d = v as f32;
            mask.density = if d > 1.0 { (d / 100.0).clamp(0.0, 1.0) } else { d.clamp(0.0, 1.0) };
        }
        if let Some(v) = args.get("linked").and_then(Value::as_bool) {
            mask.linked = v;
        }
        (mask.enabled, mask.inverted, mask.density, mask.linked)
    };
    doc.touch();
    Ok(json!({
        "layer_id": lid,
        "enabled": enabled,
        "inverted": inverted,
        "density": density,
        "linked": linked,
    }))
}

pub fn handle_mask_set_target(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.mask.setTarget", "missing `target` (\"content\" | \"mask\")"))?;
    let target = LayerEditTarget::parse(raw)
        .ok_or_else(|| invalid("painter.mask.setTarget", format!("unknown target `{raw}`")))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let has_mask = doc.layer(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?.mask.is_some();
    if target == LayerEditTarget::Mask && !has_mask {
        return Err(EngineError::Failed(format!("layer {lid} has no layer mask to edit")));
    }
    doc.active_layer_id = Some(lid);
    doc.set_edit_target(target);
    Ok(json!({ "layer_id": lid, "edit_target": doc.edit_target.key() }))
}

pub fn handle_layer_toggle_clipping_mask(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("clip").and_then(Value::as_bool);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let clipped = {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        layer.clip_to_below = explicit.unwrap_or(!layer.clip_to_below);
        layer.clip_to_below
    };
    doc.touch();
    Ok(json!({ "layer_id": lid, "clip_to_below": clipped }))
}

pub fn handle_layer_set_inherit_alpha(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("enabled").and_then(Value::as_bool);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let inherit_alpha = {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        layer.inherit_alpha = explicit.unwrap_or(!layer.inherit_alpha);
        layer.inherit_alpha
    };
    doc.touch();
    Ok(json!({ "layer_id": lid, "inherit_alpha": inherit_alpha }))
}

// ── Layer Mask interactive stroke helpers (invoked by paint_handlers when editing a LayerMask) ──

pub(crate) fn begin_alpha_channel_stroke(
    session: &mut Session,
    pt: StrokePoint,
    params: &BrushParams,
) -> Result<Value> {
    let (doc_id, alpha_id, pre_mask, size, sym, sym_c) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        let idx = doc.active_alpha_index().ok_or_else(|| EngineError::Failed("no active alpha channel".to_string()))?;
        let ch = &doc.alpha_channels[idx];
        (doc.id, ch.id, ch.surface.clone(), doc.size, doc.symmetry_mode, doc.symmetry_center_px())
    };
    let mut stroke = ActiveLayerMaskStroke::new(doc_id, 0, pre_mask, params, size, sym, sym_c).for_alpha(alpha_id);
    stroke.stroke.material = session.slot::<crate::PainterState>()?.material.clone();
    let (dirty, revision) = apply_layer_mask_points(session, &mut stroke, &[pt])?;
    let dabs = stroke.dab_count;
    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
    ws.active_layer_mask_stroke = Some(stroke);
    Ok(json!({
        "alpha_channel_id": alpha_id,
        "layer_mask": false,
        "dabs": dabs,
        "width": size.width,
        "dirty": { "x0": dirty.x0, "y0": dirty.y0, "x1": dirty.x1, "y1": dirty.y1 },
    }))
}

pub(crate) fn apply_alpha_channel_stroke_oneshot(
    session: &mut Session,
    pts: &[StrokePoint],
    params: &BrushParams,
) -> Result<Value> {
    let (doc_id, alpha_id, pre_mask, size, sym, sym_c) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        let idx = doc.active_alpha_index().ok_or_else(|| EngineError::Failed("no active alpha channel".to_string()))?;
        let ch = &doc.alpha_channels[idx];
        (doc.id, ch.id, ch.surface.clone(), doc.size, doc.symmetry_mode, doc.symmetry_center_px())
    };
    let mut stroke = ActiveLayerMaskStroke::new(doc_id, 0, pre_mask, params, size, sym, sym_c).for_alpha(alpha_id);
    stroke.stroke.material = session.slot::<crate::PainterState>()?.material.clone();
    let (mut dirty, mut revision) = apply_layer_mask_points(session, &mut stroke, pts)?;
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().filter(|d| d.id == doc_id).ok_or_else(no_doc)?;
        let selection = doc.selection.clone();
        if let Some(ch) = doc.alpha_channel_by_id_mut(alpha_id) {
            let tail = stroke.finish(&mut ch.surface, size, selection.as_ref());
            if !tail.is_empty() {
                doc.touch();
                dirty = dirty.union(&tail);
                revision = doc.revision;
            }
        }
    }
    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
    Ok(json!({
        "doc_id": doc_id,
        "alpha_channel_id": alpha_id,
        "dabs": stroke.dab_count,
        "dirty": { "x0": dirty.x0, "y0": dirty.y0, "x1": dirty.x1, "y1": dirty.y1 },
    }))
}

pub(crate) fn begin_layer_mask_stroke(session: &mut Session, pt: StrokePoint, params: &BrushParams) -> Result<Value> {
    let (doc_id, layer_id, pre_mask, size, sym, sym_c) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
        let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let mask = layer
            .mask
            .clone()
            .ok_or_else(|| EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)))?;
        (doc.id, lid, mask, doc.size, doc.symmetry_mode, doc.symmetry_center_px())
    };
    let mut stroke = ActiveLayerMaskStroke::new(doc_id, layer_id, pre_mask, params, size, sym, sym_c);
    stroke.stroke.material = session.slot::<crate::PainterState>()?.material.clone();
    let (dirty, revision) = apply_layer_mask_points(session, &mut stroke, &[pt])?;
    let dabs = stroke.dab_count;
    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
    ws.active_layer_mask_stroke = Some(stroke);
    Ok(json!({
        "layer_id": layer_id,
        "layer_mask": true,
        "dabs": dabs,
        "width": size.width,
        "dirty": { "x0": dirty.x0, "y0": dirty.y0, "x1": dirty.x1, "y1": dirty.y1 },
    }))
}

pub(crate) fn move_layer_mask_stroke(session: &mut Session, pts: &[StrokePoint]) -> Result<Value> {
    let mut stroke = session
        .slot_mut::<PainterState>()?
        .active_layer_mask_stroke
        .take()
        .ok_or_else(|| EngineError::Failed("no active layer mask stroke in progress".to_string()))?;
    let res = apply_layer_mask_points(session, &mut stroke, pts);
    let doc_id = stroke.doc_id;
    let dabs = stroke.dab_count;
    match res {
        Ok((dirty, revision)) => {
            let ws = session.slot_mut::<PainterState>()?;
            ws.last_dirty_doc_id = doc_id;
            ws.last_dirty_revision = revision;
            ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
            ws.active_layer_mask_stroke = Some(stroke);
            Ok(json!({
                "layer_mask": true,
                "dabs": dabs,
                "dirty": { "x0": dirty.x0, "y0": dirty.y0, "x1": dirty.x1, "y1": dirty.y1 },
            }))
        }
        Err(err) => {
            session.slot_mut::<PainterState>()?.active_layer_mask_stroke = Some(stroke);
            Err(err)
        }
    }
}

pub(crate) fn end_layer_mask_stroke(session: &mut Session, mut stroke: ActiveLayerMaskStroke) -> Value {
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == stroke.doc_id)
    {
        let size = doc.size;
        let selection = doc.selection.clone();
        let tail = if let Some(alpha_id) = stroke.alpha_channel_id {
            doc.alpha_channel_by_id_mut(alpha_id)
                .map_or(PixelRect::EMPTY, |ch| stroke.finish(&mut ch.surface, size, selection.as_ref()))
        } else if let Some(layer) = doc.layer_mut(stroke.layer_id)
            && let Some(mask) = layer.mask.as_mut()
        {
            stroke.finish(mask, size, selection.as_ref())
        } else {
            PixelRect::EMPTY
        };
        if !tail.is_empty() {
            doc.touch();
            let rev = doc.revision;
            if let Ok(ws) = session.slot_mut::<PainterState>() {
                ws.last_dirty_doc_id = stroke.doc_id;
                ws.last_dirty_revision = rev;
                ws.last_dirty_rect = Some(tail);
            }
        }
    }
    json!({
        "doc_id": stroke.doc_id,
        "layer_id": stroke.layer_id,
        "layer_mask": true,
        "dabs": stroke.dab_count,
    })
}

pub(crate) fn apply_layer_mask_stroke_oneshot(
    session: &mut Session,
    pts: &[StrokePoint],
    params: &BrushParams,
) -> Result<Value> {
    let (doc_id, layer_id, pre_mask, size, sym, sym_c) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(no_doc)?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
        let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let mask = layer
            .mask
            .clone()
            .ok_or_else(|| EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)))?;
        (doc.id, lid, mask, doc.size, doc.symmetry_mode, doc.symmetry_center_px())
    };
    let mut stroke = ActiveLayerMaskStroke::new(doc_id, layer_id, pre_mask, params, size, sym, sym_c);
    stroke.stroke.material = session.slot::<crate::PainterState>()?.material.clone();
    let (mut dirty, mut revision) = apply_layer_mask_points(session, &mut stroke, pts)?;
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().filter(|d| d.id == doc_id).ok_or_else(no_doc)?;
        let selection = doc.selection.clone();
        if let Some(layer) = doc.layer_mut(layer_id)
            && let Some(mask) = layer.mask.as_mut()
        {
            let tail = stroke.finish(mask, size, selection.as_ref());
            if !tail.is_empty() {
                doc.touch();
                dirty = dirty.union(&tail);
                revision = doc.revision;
            }
        }
    }
    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
    Ok(json!({
        "doc_id": doc_id,
        "layer_id": layer_id,
        "layer_mask": true,
        "dabs": stroke.dab_count,
        "dirty": { "x0": dirty.x0, "y0": dirty.y0, "x1": dirty.x1, "y1": dirty.y1 },
    }))
}

pub(crate) fn cancel_layer_mask_stroke(session: &mut Session) -> bool {
    let Ok(ws) = session.slot_mut::<PainterState>() else {
        return false;
    };
    let Some(stroke) = ws.active_layer_mask_stroke.take() else {
        return false;
    };
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == stroke.doc_id)
    {
        if let Some(alpha_id) = stroke.alpha_channel_id {
            if let Some(ch) = doc.alpha_channel_by_id_mut(alpha_id) {
                ch.surface = stroke.pre_mask;
                doc.touch();
            }
        } else if let Some(layer) = doc.layer_mut(stroke.layer_id) {
            layer.mask = Some(stroke.pre_mask);
            doc.touch();
        }
    }
    true
}

fn apply_layer_mask_points(
    session: &mut Session,
    stroke: &mut ActiveLayerMaskStroke,
    pts: &[StrokePoint],
) -> Result<(PixelRect, u64)> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().filter(|d| d.id == stroke.doc_id).ok_or_else(no_doc)?;
    let size = doc.size;
    let selection = doc.selection.clone();
    let dirty = if let Some(alpha_id) = stroke.alpha_channel_id {
        let ch = doc
            .alpha_channel_by_id_mut(alpha_id)
            .ok_or_else(|| EngineError::Failed(format!("alpha channel {alpha_id} not found")))?;
        stroke.push_points(&mut ch.surface, pts, size, selection.as_ref())
    } else {
        let layer = doc
            .layer_mut(stroke.layer_id)
            .ok_or_else(|| EngineError::Failed(format!("layer {} not found", stroke.layer_id)))?;
        let mask = layer
            .mask
            .as_mut()
            .ok_or_else(|| EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)))?;
        stroke.push_points(mask, pts, size, selection.as_ref())
    };
    if !dirty.is_empty() {
        doc.touch();
    }
    Ok((dirty, doc.revision))
}
