//! Selection mask, clipboard (Copy/Cut/Paste), interactive layer Move, and canvas Crop handlers (`L2`, zero GUI).

use std::sync::Arc;

use photon_cz_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::mask::{LayerEditTarget, LayerMask};
use crate::selection::{SelectOp, SelectionMask};
use crate::sidebar_ops::{DEFAULT_SNAP_THRESHOLD_PX, snap_bbox_delta_to_guides, snap_coord_to_guides};
use crate::surface::TiledSurface;
use crate::tools::{ActiveMoveSession, ClipboardBuffer, PainterState};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn parse_rect_arg(args: &Value, cmd: &str) -> Result<PixelRect> {
    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
        args.get("x0").and_then(Value::as_f64),
        args.get("y0").and_then(Value::as_f64),
        args.get("x1").and_then(Value::as_f64),
        args.get("y1").and_then(Value::as_f64),
    ) {
        let min_x = x0.min(x1).round() as i32;
        let min_y = y0.min(y1).round() as i32;
        let max_x = x0.max(x1).round() as i32;
        let max_y = y0.max(y1).round() as i32;
        return Ok(PixelRect::new(min_x, min_y, max_x, max_y));
    }
    if let (Some(x), Some(y), Some(w), Some(h)) = (
        args.get("x").and_then(Value::as_f64),
        args.get("y").and_then(Value::as_f64),
        args.get("width").and_then(Value::as_f64),
        args.get("height").and_then(Value::as_f64),
    ) {
        let x0 = x.round() as i32;
        let y0 = y.round() as i32;
        let x1 = x0.saturating_add(w.round().max(0.0) as i32);
        let y1 = y0.saturating_add(h.round().max(0.0) as i32);
        return Ok(PixelRect::new(x0, y0, x1, y1));
    }
    Err(invalid(cmd, "expected `{ x0, y0, x1, y1 }` or `{ x, y, width, height }`"))
}

fn selection_summary(sel: Option<&SelectionMask>) -> Value {
    match sel.and_then(SelectionMask::bounds) {
        Some(b) => json!({ "active": true, "bounds": { "x0": b.x0, "y0": b.y0, "x1": b.x1, "y1": b.y1 } }),
        None => json!({ "active": false }),
    }
}

pub fn handle_select_all(session: &mut Session, _args: &Value) -> Result<Value> {
    crate::float_selection::drop_active_float_quietly(session);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.selection = Some(SelectionMask::select_all(doc.size));
    doc.touch();
    Ok(selection_summary(doc.selection.as_ref()))
}

pub fn handle_select_deselect(session: &mut Session, _args: &Value) -> Result<Value> {
    crate::float_selection::drop_active_float_quietly(session);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.selection = None;
    doc.touch();
    Ok(json!({ "active": false }))
}

pub fn handle_select_invert(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let inverted = match &doc.selection {
        Some(cur) => cur.invert(doc.size),
        None => SelectionMask::select_all(doc.size),
    };
    doc.selection = (!inverted.is_empty()).then_some(inverted);
    doc.touch();
    Ok(selection_summary(doc.selection.as_ref()))
}

pub fn handle_select_rect(session: &mut Session, args: &Value) -> Result<Value> {
    let mut rect = parse_rect_arg(args, "painter.select.rect")?;
    let op = SelectOp::parse(args.get("mode").and_then(Value::as_str));
    let snap_active = session.slot::<PainterState>().is_ok_and(|ws| ws.snap_enabled && ws.show_guides);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if snap_active && !doc.guides.is_empty() {
        let sx0 =
            snap_coord_to_guides(f64::from(rect.x0), false, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX).round() as i32;
        let sy0 = snap_coord_to_guides(f64::from(rect.y0), true, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX).round() as i32;
        let sx1 =
            snap_coord_to_guides(f64::from(rect.x1), false, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX).round() as i32;
        let sy1 = snap_coord_to_guides(f64::from(rect.y1), true, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX).round() as i32;
        rect = PixelRect::new(sx0.min(sx1), sy0.min(sy1), sx0.max(sx1), sy0.max(sy1));
    }
    let is_ellipse = args.get("shape").and_then(Value::as_str) == Some("ellipse");
    let incoming =
        if is_ellipse { SelectionMask::ellipse(rect, doc.size) } else { SelectionMask::rect(rect, doc.size) };
    let combined = match &doc.selection {
        Some(prev) => prev.combine(&incoming, op, doc.size),
        None if op == SelectOp::Subtract => SelectionMask::empty(),
        None => incoming,
    };
    doc.selection = (!combined.is_empty()).then_some(combined);
    doc.touch();
    Ok(selection_summary(doc.selection.as_ref()))
}

pub fn handle_select_lasso(session: &mut Session, args: &Value) -> Result<Value> {
    let arr = args
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("painter.select.lasso", "missing `points` array"))?;
    let mut pts = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(pair) = item.as_array()
            && let (Some(x), Some(y)) = (pair.first().and_then(Value::as_f64), pair.get(1).and_then(Value::as_f64))
        {
            pts.push([x, y]);
        } else if let (Some(x), Some(y)) =
            (item.get("x").and_then(Value::as_f64), item.get("y").and_then(Value::as_f64))
        {
            pts.push([x, y]);
        }
    }
    let op = SelectOp::parse(args.get("mode").and_then(Value::as_str));
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let incoming = SelectionMask::polygon(&pts, doc.size);
    let combined = match &doc.selection {
        Some(prev) => prev.combine(&incoming, op, doc.size),
        None if op == SelectOp::Subtract => SelectionMask::empty(),
        None => incoming,
    };
    doc.selection = (!combined.is_empty()).then_some(combined);
    doc.touch();
    Ok(selection_summary(doc.selection.as_ref()))
}

pub fn handle_select_delete(session: &mut Session, _args: &Value) -> Result<Value> {
    let (doc_id, dirty, revision) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let domain =
            doc.selection.as_ref().and_then(SelectionMask::bounds).unwrap_or_else(|| PixelRect::from_size(doc.size));
        let sel = doc.selection.clone();
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
        let cleared = surf.clear_masked(domain, sel.as_ref());
        if !cleared.is_empty() {
            doc.touch();
        }
        (doc.id, cleared, doc.revision)
    };
    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
    Ok(json!({ "cleared": !dirty.is_empty() }))
}

fn copy_active_region(session: &Session) -> Result<(u64, u64, PixelRect, ClipboardBuffer)> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Raster(surf) = &layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a raster layer", layer.name)));
    };
    let domain = doc
        .selection
        .as_ref()
        .and_then(SelectionMask::bounds)
        .unwrap_or_else(|| PixelRect::from_size(doc.size))
        .intersect(&PixelRect::from_size(doc.size));
    let rgba = surf.copy_rect_rgba8(domain, doc.selection.as_ref());
    let clip = ClipboardBuffer {
        width: domain.width(),
        height: domain.height(),
        offset_x: domain.x0,
        offset_y: domain.y0,
        rgba: Arc::new(rgba),
    };
    Ok((doc.id, layer_id, domain, clip))
}

pub fn handle_edit_copy(session: &mut Session, _args: &Value) -> Result<Value> {
    let (_, _, domain, clip) = copy_active_region(session)?;
    let (w, h) = (clip.width, clip.height);
    session.slot_mut::<PainterState>()?.clipboard = Some(clip);
    Ok(json!({ "width": w, "height": h, "x": domain.x0, "y": domain.y0 }))
}

pub fn handle_edit_cut(session: &mut Session, _args: &Value) -> Result<Value> {
    let (doc_id, layer_id, domain, clip) = copy_active_region(session)?;
    let (w, h) = (clip.width, clip.height);
    session.slot_mut::<PainterState>()?.clipboard = Some(clip);

    let (dirty, revision) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let sel = doc.selection.clone();
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
        let d = surf.clear_masked(domain, sel.as_ref());
        if !d.is_empty() {
            doc.touch();
        }
        (d, doc.revision)
    };
    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
    Ok(json!({ "width": w, "height": h, "cleared": !dirty.is_empty() }))
}

pub fn handle_edit_paste(session: &mut Session, _args: &Value) -> Result<Value> {
    let clip = session
        .slot::<PainterState>()?
        .clipboard
        .clone()
        .ok_or_else(|| EngineError::Failed("clipboard is empty".to_string()))?;
    if clip.width == 0 || clip.height == 0 {
        return Err(EngineError::Failed("clipboard image is empty".to_string()));
    }
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = doc.alloc_layer_id();
    let surf = TiledSurface::from_rgba8_offset(clip.offset_x, clip.offset_y, clip.width, clip.height, &clip.rgba);
    doc.layers.push(LayerNode::new(id, format!("Pasted Layer {id}"), LayerKind::Raster(surf)));
    doc.active_layer_id = Some(id);
    doc.touch();
    Ok(json!({ "layer_id": id, "width": clip.width, "height": clip.height, "layer_count": doc.layers.len() }))
}

pub(crate) fn any_descendant_locked(layer: &LayerNode) -> bool {
    if layer.locked {
        return true;
    }
    match &layer.kind {
        LayerKind::Group { children, .. } => children.iter().any(any_descendant_locked),
        _ => false,
    }
}

pub(crate) fn layer_content_bounds(layer: &LayerNode, mask_only: bool) -> Option<PixelRect> {
    if mask_only {
        return layer.mask.as_ref().and_then(LayerMask::content_bounds);
    }
    let body = match &layer.kind {
        LayerKind::Raster(surf) => surf.content_bounds(),
        LayerKind::Vector(vec_data) => vec_data.cache.content_bounds(),
        LayerKind::Text(text_data) => text_data.cache.content_bounds(),
        LayerKind::Group { children, .. } => {
            let mut acc = PixelRect::EMPTY;
            for child in children {
                if let Some(cb) = layer_content_bounds(child, false) {
                    acc = acc.union(&cb);
                }
            }
            (!acc.is_empty()).then_some(acc)
        }
        LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) => {
            layer.mask.as_ref().and_then(LayerMask::content_bounds)
        }
    };
    if let (Some(b), Some(m)) = (body, layer.mask.as_ref().filter(|m| m.linked).and_then(LayerMask::content_bounds)) {
        Some(b.union(&m))
    } else {
        body
    }
}

fn translate_kind_from_base(
    base: &LayerKind,
    dx: f64,
    dy: f64,
    bounds: PixelRect,
    dpi: u16,
    fonts_loaded: bool,
) -> LayerKind {
    let ix = dx.round() as i32;
    let iy = dy.round() as i32;
    match base {
        LayerKind::Raster(surf) => LayerKind::Raster(surf.translated(ix, iy, None)),
        LayerKind::Vector(vec_data) => {
            let mut next = vec_data.clone();
            next.translate(dx, dy, Some(bounds));
            LayerKind::Vector(next)
        }
        LayerKind::Text(text_data) => {
            let mut next = text_data.clone();
            next.translate(dx, dy, Some(bounds), dpi, fonts_loaded);
            LayerKind::Text(next)
        }
        LayerKind::Group { children, pass_through } => {
            let next_children = children
                .iter()
                .map(|c| {
                    let mut cloned = c.clone();
                    translate_layer_from_base(
                        &mut cloned,
                        &c.kind,
                        c.mask.as_ref(),
                        false,
                        dx,
                        dy,
                        bounds,
                        dpi,
                        fonts_loaded,
                    );
                    cloned
                })
                .collect();
            LayerKind::Group { children: next_children, pass_through: *pass_through }
        }
        LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) => base.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn translate_layer_from_base(
    layer: &mut LayerNode,
    start_kind: &LayerKind,
    start_mask: Option<&LayerMask>,
    mask_only: bool,
    dx: f64,
    dy: f64,
    bounds: PixelRect,
    dpi: u16,
    fonts_loaded: bool,
) {
    let ix = dx.round() as i32;
    let iy = dy.round() as i32;
    if mask_only {
        if let Some(m) = start_mask {
            layer.mask = Some(m.translated(ix, iy));
        }
        return;
    }
    layer.kind = translate_kind_from_base(start_kind, dx, dy, bounds, dpi, fonts_loaded);
    if let Some(m) = start_mask {
        layer.mask = Some(if m.linked { m.translated(ix, iy) } else { m.clone() });
    }
}

fn effects_inflate_px(layer: &LayerNode) -> i32 {
    let e = &layer.effects;
    let mut pad = 2i32;
    if e.drop_shadow.enabled {
        pad = pad.max(e.drop_shadow.blur_radius.ceil() as i32 + e.drop_shadow.distance.ceil() as i32 + 4);
    }
    if e.outer_glow.enabled {
        pad = pad.max(e.outer_glow.blur_radius.ceil() as i32 + e.outer_glow.spread.ceil() as i32 + 4);
    }
    if e.stroke.enabled {
        pad = pad.max(e.stroke.size.ceil() as i32 + 4);
    }
    pad
}

pub fn handle_layer_move(session: &mut Session, args: &Value) -> Result<Value> {
    let mut dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0);
    let mut dy = args.get("dy").and_then(Value::as_f64).unwrap_or(0.0);
    let snap_active = session.slot::<PainterState>().is_ok_and(|ws| ws.snap_enabled && ws.show_guides);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let fonts_loaded = slot.fonts.system_loaded;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let edit_target = doc.edit_target;
    let guides = doc.guides.clone();
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let dpi = doc.dpi;
    let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    if any_descendant_locked(layer) {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    let mask_only = edit_target == LayerEditTarget::Mask && layer.mask.is_some();
    if snap_active && !guides.is_empty() {
        if let Some(bbox) = layer_content_bounds(layer, mask_only) {
            (dx, dy) = snap_bbox_delta_to_guides(bbox, dx, dy, &guides, DEFAULT_SNAP_THRESHOLD_PX);
        } else {
            dx = snap_coord_to_guides(dx, false, &guides, DEFAULT_SNAP_THRESHOLD_PX);
            dy = snap_coord_to_guides(dy, true, &guides, DEFAULT_SNAP_THRESHOLD_PX);
        }
    }
    let base_kind = layer.kind.clone();
    let base_mask = layer.mask.clone();
    translate_layer_from_base(layer, &base_kind, base_mask.as_ref(), mask_only, dx, dy, bounds, dpi, fonts_loaded);
    doc.touch();
    Ok(json!({ "layer_id": layer_id, "dx": dx.round() as i32, "dy": dy.round() as i32 }))
}

pub fn handle_layer_move_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_layer_move_cancel(session, &json!({}));
    let duplicate = args.get("duplicate").and_then(Value::as_bool).unwrap_or(false);
    let mv = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let orig_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let orig_rev = doc.revision;
        let orig_dirty = doc.dirty;
        {
            let orig = doc.layer(orig_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
            if any_descendant_locked(orig) {
                return Err(EngineError::Failed(format!("layer `{}` is locked", orig.name)));
            }
        }
        let (layer_id, duplicated_from_id) = if duplicate {
            let new_id = crate::layer_ops::duplicate_layer(doc, orig_id).map_err(EngineError::Failed)?;
            (new_id, Some(orig_id))
        } else {
            (orig_id, None)
        };
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
        let mask_only = doc.edit_target == LayerEditTarget::Mask && layer.mask.is_some();
        let start_bbox = layer_content_bounds(layer, mask_only);
        ActiveMoveSession {
            doc_id: doc.id,
            layer_id,
            duplicated_from_id,
            start_kind: layer.kind.clone(),
            start_mask: layer.mask.clone(),
            mask_only,
            start_bbox,
            start_revision: orig_rev,
            start_dirty: orig_dirty,
            last_bounds: start_bbox,
            total_dx: 0.0,
            total_dy: 0.0,
            last_ix: 0,
            last_iy: 0,
        }
    };
    let layer_id = mv.layer_id;
    session.slot_mut::<PainterState>()?.active_move = Some(mv);
    Ok(json!({ "layer_id": layer_id }))
}

pub fn handle_layer_move_step(session: &mut Session, args: &Value) -> Result<Value> {
    let dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0);
    let dy = args.get("dy").and_then(Value::as_f64).unwrap_or(0.0);
    let absolute = args.get("absolute").and_then(Value::as_bool).unwrap_or(false);
    let (snap_active, mut mv) = {
        let ws = session.slot_mut::<PainterState>()?;
        let snap_active = ws.snap_enabled && ws.show_guides;
        let mv = ws.active_move.take().ok_or_else(|| EngineError::Failed("no active layer move".to_string()))?;
        (snap_active, mv)
    };
    if absolute {
        mv.total_dx = dx;
        mv.total_dy = dy;
    } else {
        mv.total_dx += dx;
        mv.total_dy += dy;
    }
    let mut eff_dx = mv.total_dx;
    let mut eff_dy = mv.total_dy;
    let mut dirty_info: Option<(u64, u64, Option<PixelRect>)> = None;

    let res = (|| {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let fonts_loaded = slot.fonts.system_loaded;
        let doc = slot
            .active_doc_mut()
            .filter(|d| d.id == mv.doc_id)
            .ok_or_else(|| EngineError::Failed("move document is not active".to_string()))?;
        if snap_active && !doc.guides.is_empty() {
            if let Some(bbox) = mv.start_bbox {
                (eff_dx, eff_dy) =
                    snap_bbox_delta_to_guides(bbox, eff_dx, eff_dy, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
            } else {
                eff_dx = snap_coord_to_guides(eff_dx, false, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
                eff_dy = snap_coord_to_guides(eff_dy, true, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
            }
        }
        let bounds = PixelRect::from_size(doc.size);
        let dpi = doc.dpi;
        let ix = eff_dx.round() as i32;
        let iy = eff_dy.round() as i32;
        let layer = doc.layer_mut(mv.layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
        if ix != mv.last_ix || iy != mv.last_iy {
            translate_layer_from_base(
                layer,
                &mv.start_kind,
                mv.start_mask.as_ref(),
                mv.mask_only,
                eff_dx,
                eff_dy,
                bounds,
                dpi,
                fonts_loaded,
            );
            let pad = effects_inflate_px(layer);
            let next_bounds = mv.start_bbox.map(|b| b.translate(ix, iy));
            let dirty = match (mv.last_bounds, next_bounds) {
                (Some(prev), Some(next)) => Some(prev.union(&next).inflate(pad).intersect(&bounds)),
                _ => None,
            };
            mv.last_bounds = next_bounds;
            mv.last_ix = ix;
            mv.last_iy = iy;
            doc.touch();
            dirty_info = Some((doc.id, doc.revision, dirty));
        }
        Ok(())
    })();
    let ix = mv.last_ix;
    let iy = mv.last_iy;
    {
        let ws = session.slot_mut::<PainterState>()?;
        ws.active_move = Some(mv);
        if let Some((doc_id, rev, rect)) = dirty_info {
            ws.last_dirty_doc_id = doc_id;
            ws.last_dirty_revision = rev;
            ws.last_dirty_rect = rect;
        }
    }
    res?;
    Ok(json!({ "dx": ix, "dy": iy }))
}

pub fn handle_layer_move_end(session: &mut Session, _args: &Value) -> Result<Value> {
    let mv = session
        .slot::<PainterState>()?
        .active_move
        .as_ref()
        .ok_or_else(|| EngineError::Failed("no active layer move to commit".to_string()))?;
    if session.slot::<PainterDocumentSlot>()?.active_id != Some(mv.doc_id) {
        return Err(EngineError::Failed("move document is not active".to_string()));
    }
    if mv.last_ix == 0 && mv.last_iy == 0 {
        handle_layer_move_cancel(session, &json!({}))?;
        return Err(EngineError::Failed("no layer displacement to commit".to_string()));
    }
    let out = json!({ "layer_id": mv.layer_id, "dx": mv.last_ix, "dy": mv.last_iy });
    session.slot_mut::<PainterState>()?.active_move = None;
    Ok(out)
}

pub fn handle_layer_move_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(mv) = session.slot_mut::<PainterState>()?.active_move.take() else {
        return Ok(json!({ "cancelled": false }));
    };
    if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = slot.documents.iter_mut().find(|d| d.id == mv.doc_id)
    {
        if let Some(orig_id) = mv.duplicated_from_id {
            doc.remove_layer(mv.layer_id);
            doc.active_layer_id = Some(orig_id);
            doc.revision = mv.start_revision;
            doc.dirty = mv.start_dirty;
            return Ok(json!({ "cancelled": true }));
        }
        if let Some(layer) = doc.layer_mut(mv.layer_id) {
            layer.kind = mv.start_kind;
            layer.mask = mv.start_mask;
            doc.revision = mv.start_revision;
            doc.dirty = mv.start_dirty;
            return Ok(json!({ "cancelled": true }));
        }
    }
    Ok(json!({ "cancelled": false }))
}

pub fn handle_doc_crop(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = if args.get("x0").is_some() { Some(parse_rect_arg(args, "painter.doc.crop")?) } else { None };
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let rect = match explicit {
        Some(r) => r,
        None => doc
            .selection
            .as_ref()
            .and_then(|s| s.bounds())
            .ok_or_else(|| invalid("painter.doc.crop", "missing crop rectangle or active selection"))?,
    };
    if !doc.crop_to(rect) {
        return Err(invalid("painter.doc.crop", "crop rectangle does not intersect canvas bounds"));
    }
    Ok(json!({ "width": doc.size.width, "height": doc.size.height }))
}
