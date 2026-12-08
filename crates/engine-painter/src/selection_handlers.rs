//! Selection mask, clipboard (Copy/Cut/Paste), interactive layer Move, and canvas Crop handlers (`L2`, zero GUI).

use std::sync::Arc;

use photon_cz_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::selection::{SelectOp, SelectionMask};
use crate::selection_wand::combine_selection;
use crate::sidebar_ops::{DEFAULT_SNAP_THRESHOLD_PX, snap_coord_to_guides};
use crate::surface::TiledSurface;
use crate::tools::{ClipboardBuffer, PainterState};

mod move_layer;
pub(crate) use move_layer::{any_descendant_locked, translate_layer_from_base};
pub use move_layer::{
    handle_layer_move, handle_layer_move_begin, handle_layer_move_cancel, handle_layer_move_end,
    handle_layer_move_step, layer_content_bounds,
};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

pub(crate) fn parse_rect_arg(args: &Value, cmd: &str) -> Result<PixelRect> {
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
    crate::float_selection::commit_active_float(session)?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.selection = Some(SelectionMask::select_all(doc.size));
    doc.touch_selection();
    Ok(selection_summary(doc.selection.as_ref()))
}

pub fn handle_select_deselect(session: &mut Session, _args: &Value) -> Result<Value> {
    crate::float_selection::commit_active_float(session)?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.selection = None;
    doc.touch_selection();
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
    doc.touch_selection();
    Ok(selection_summary(doc.selection.as_ref()))
}

pub fn handle_select_rect(session: &mut Session, args: &Value) -> Result<Value> {
    let mut rect = parse_rect_arg(args, "painter.select.rect")?;
    let (op, feather, anti_alias) = selection_args(session, args)?;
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
    let incoming = if is_ellipse {
        SelectionMask::ellipse_ex(rect, doc.size, anti_alias)
    } else {
        SelectionMask::rect(rect, doc.size)
    };
    Ok(apply_shape_selection(doc, incoming, op, feather))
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
    let (op, feather, anti_alias) = selection_args(session, args)?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let incoming = SelectionMask::polygon_ex(&pts, doc.size, anti_alias);
    Ok(apply_shape_selection(doc, incoming, op, feather))
}

fn selection_args(session: &Session, args: &Value) -> Result<(SelectOp, f32, bool)> {
    let ws = session.slot::<PainterState>()?;
    let op = args.get("mode").and_then(Value::as_str).map_or(ws.selection_op, |mode| SelectOp::parse(Some(mode)));
    let feather =
        args.get("feather").and_then(Value::as_f64).map_or(ws.selection_feather_px, |px| px.clamp(0.0, 250.0) as f32);
    let aa = args.get("anti_alias").and_then(Value::as_bool).unwrap_or(ws.selection_anti_alias);
    Ok((op, feather, aa))
}

fn apply_shape_selection(
    doc: &mut crate::doc::PainterDocument,
    incoming: SelectionMask,
    op: SelectOp,
    feather: f32,
) -> Value {
    let incoming = if feather > 0.0 { incoming.feathered(feather, doc.size) } else { incoming };
    doc.selection = combine_selection(doc.selection.as_ref(), incoming, op, doc.size);
    doc.touch_selection();
    crate::selection_extra_handlers::selection_result(doc.selection.as_ref())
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
