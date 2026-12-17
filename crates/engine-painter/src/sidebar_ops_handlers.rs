//! Command handlers for Step 3.3 interactive sidebar panels & canvas guides (`L2`, zero GUI):
//! - `painter.history.jump`
//! - `painter.channels.{toggle, reset}`
//! - `painter.paths.{save, select, toggleVisible, delete, fill, stroke, toSelection}`
//! - `painter.guides.{add, remove, clear, toggleLock}`
//! - `painter.view.{toggleRulers, toggleGuides, toggleSnap}`

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::channels::ChannelTarget;
use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::mask::LayerEditTarget;
use crate::selection::SelectionMask;
use crate::shapes::{DEFAULT_FLATTEN_TOL, VectorKnot, VectorPath, VectorSubpath};
use crate::sidebar_ops::{ChannelMask, Guide, SavedPath};
use crate::tools::PainterState;
use crate::vector::{FillRule, PathOp, overlay_surface};

fn invalid(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: cmd.to_string(), message: msg.into() }
}

fn parse_rgba(v: &Value) -> Option<Rgba8> {
    if let Some(arr) = v.as_array()
        && arr.len() >= 3
    {
        let r = arr.first()?.as_u64()?.min(255) as u8;
        let g = arr.get(1)?.as_u64()?.min(255) as u8;
        let b = arr.get(2)?.as_u64()?.min(255) as u8;
        let a = arr.get(3).and_then(Value::as_u64).unwrap_or(255).min(255) as u8;
        return Some(Rgba8::rgba(r, g, b, a));
    }
    if let Some(obj) = v.as_object() {
        let r = obj.get("r")?.as_u64()?.min(255) as u8;
        let g = obj.get("g")?.as_u64()?.min(255) as u8;
        let b = obj.get("b")?.as_u64()?.min(255) as u8;
        let a = obj.get("a").and_then(Value::as_u64).unwrap_or(255).min(255) as u8;
        return Some(Rgba8::rgba(r, g, b, a));
    }
    None
}

// ---------------------------------------------------------------------------
// History Jump
// ---------------------------------------------------------------------------

pub fn handle_history_jump(session: &mut Session, args: &Value) -> Result<Value> {
    let target_idx = args
        .get("index")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid("painter.history.jump", "missing integer `index`"))? as usize;
    let entries = session.history_entries();
    if target_idx >= entries.len() {
        return Err(invalid(
            "painter.history.jump",
            format!("history index {target_idx} out of range (len {})", entries.len()),
        ));
    }
    let cur_idx = entries.iter().position(|e| e.is_current).unwrap_or(0);
    if target_idx < cur_idx {
        for _ in 0..(cur_idx - target_idx) {
            session.undo()?;
        }
    } else if target_idx > cur_idx {
        for _ in 0..(target_idx - cur_idx) {
            session.redo()?;
        }
    }
    let updated = session.history_entries();
    let label = updated.get(target_idx).map_or_else(String::new, |e| e.label.clone());
    Ok(json!({
        "index": target_idx,
        "label": label,
        "can_undo": session.can_undo(),
        "can_redo": session.can_redo(),
    }))
}

// ---------------------------------------------------------------------------
// Channels
// ---------------------------------------------------------------------------

pub fn handle_channels_toggle(session: &mut Session, args: &Value) -> Result<Value> {
    let channel = args
        .get("channel")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.channels.toggle", "missing `channel` (r|g|b|a|rgb|all|alpha)"))?;
    let explicit = args.get("enabled").and_then(Value::as_bool);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;

    let normalized = channel.trim().to_ascii_lowercase();
    if normalized == "alpha" || normalized.starts_with("alpha:") {
        let idx = if let Some(rest) = normalized.strip_prefix("alpha:") {
            let parsed = rest
                .parse::<usize>()
                .map_err(|_| invalid("painter.channels.toggle", format!("invalid alpha index `{rest}`")))?;
            if parsed < doc.alpha_channels.len() {
                parsed
            } else {
                return Err(EngineError::Failed(format!("alpha channel index {parsed} out of bounds")));
            }
        } else {
            crate::alpha_channel_handlers::resolve_alpha_index(doc, args)?
        };
        let next_vis = explicit.unwrap_or(!doc.alpha_channels[idx].visible);
        doc.alpha_channels[idx].visible = next_vis;
        let ch_id = doc.alpha_channels[idx].id;
        doc.touch();
        return Ok(json!({ "alpha_id": ch_id, "index": idx, "visible": next_vis }));
    }

    if !doc.channel_mask.set_or_toggle(channel, explicit) {
        return Err(invalid("painter.channels.toggle", format!("unknown channel `{channel}`")));
    }
    doc.touch();
    let m = doc.channel_mask;
    Ok(json!({ "r": m.r, "g": m.g, "b": m.b, "a": m.a }))
}

pub fn handle_channels_reset(session: &mut Session, _args: &Value) -> Result<Value> {
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        doc.channel_mask = ChannelMask::all();
        doc.channel_target = ChannelTarget::Composite;
        doc.edit_target = LayerEditTarget::Content;
        for ch in &mut doc.alpha_channels {
            if ch.spot.is_none() {
                ch.visible = false;
            }
        }
        doc.touch();
    }
    if let Ok(ws) = session.slot_mut::<crate::tools::PainterState>() {
        ws.quick_mask = false;
    }
    Ok(json!({ "r": true, "g": true, "b": true, "a": true, "target": "composite" }))
}

// ---------------------------------------------------------------------------
// Saved Work Paths
// ---------------------------------------------------------------------------

fn resolve_target_path<'a>(doc: &'a PainterDocument, args: &Value) -> Result<&'a SavedPath> {
    let target_id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_path_id)
        .ok_or_else(|| EngineError::Failed("no active saved path".to_string()))?;
    doc.saved_paths
        .iter()
        .find(|p| p.id == target_id)
        .ok_or_else(|| EngineError::Failed(format!("saved path {target_id} not found")))
}

fn path_from_points_arg(args: &Value) -> Option<VectorPath> {
    let arr = args.get("points")?.as_array()?;
    let mut knots = Vec::with_capacity(arr.len());
    for pt in arr {
        if let Some(pair) = pt.as_array()
            && let (Some(x), Some(y)) = (pair.first().and_then(Value::as_f64), pair.get(1).and_then(Value::as_f64))
        {
            knots.push(VectorKnot::corner(x, y));
        } else if let (Some(x), Some(y)) = (pt.get("x").and_then(Value::as_f64), pt.get("y").and_then(Value::as_f64)) {
            knots.push(VectorKnot::corner(x, y));
        }
    }
    if knots.len() < 2 {
        return None;
    }
    let closed = args.get("closed").and_then(Value::as_bool).unwrap_or(true);
    Some(VectorPath {
        subpaths: vec![VectorSubpath { knots, closed, op: PathOp::Combine }],
        fill_rule: FillRule::NonZero,
        inverted: false,
    })
}

pub fn handle_paths_save(session: &mut Session, args: &Value) -> Result<Value> {
    let active_pen_knots = session.slot::<PainterState>()?.active_pen.as_ref().map(|p| (p.doc_id, p.knots.clone()));
    let explicit_name =
        args.get("name").and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let explicit_path = path_from_points_arg(args);

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;

    let vector_path = if let Some(p) = explicit_path {
        p
    } else if let Some((pen_doc_id, knots)) = active_pen_knots
        && pen_doc_id == doc.id
        && knots.len() >= 2
    {
        VectorPath {
            subpaths: vec![VectorSubpath { knots, closed: true, op: PathOp::Combine }],
            fill_rule: FillRule::NonZero,
            inverted: false,
        }
    } else if let Some(LayerKind::Vector(vec_data)) = doc.active_layer().map(|l| &l.kind) {
        vec_data.path.clone()
    } else if let Some(bounds) = doc.selection.as_ref().and_then(SelectionMask::bounds) {
        let pts = [
            (f64::from(bounds.x0), f64::from(bounds.y0)),
            (f64::from(bounds.x1), f64::from(bounds.y0)),
            (f64::from(bounds.x1), f64::from(bounds.y1)),
            (f64::from(bounds.x0), f64::from(bounds.y1)),
        ];
        VectorPath {
            subpaths: vec![VectorSubpath::polygon(&pts, PathOp::Combine)],
            fill_rule: FillRule::NonZero,
            inverted: false,
        }
    } else {
        return Err(EngineError::Failed(
            "no active vector layer, pen path, selection, or points to save as path".to_string(),
        ));
    };

    let id = doc.alloc_path_id();
    let name = explicit_name.unwrap_or_else(|| format!("Work Path {id}"));
    doc.saved_paths.push(SavedPath { id, name: name.clone(), path: vector_path, visible: true });
    doc.active_path_id = Some(id);
    doc.touch();
    Ok(json!({ "id": id, "name": name, "count": doc.saved_paths.len() }))
}

pub fn handle_paths_select(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if args.get("id").is_none_or(Value::is_null) {
        doc.active_path_id = None;
        return Ok(json!({ "active_path_id": Value::Null }));
    }
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| invalid("painter.paths.select", "invalid `id`"))?;
    if !doc.saved_paths.iter().any(|p| p.id == id) {
        return Err(EngineError::Failed(format!("saved path {id} not found")));
    }
    doc.active_path_id = Some(id);
    Ok(json!({ "active_path_id": id }))
}

pub fn handle_paths_toggle_visible(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("visible").and_then(Value::as_bool);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let target_id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_path_id)
        .ok_or_else(|| EngineError::Failed("no active saved path".to_string()))?;
    let path = doc
        .saved_paths
        .iter_mut()
        .find(|p| p.id == target_id)
        .ok_or_else(|| EngineError::Failed(format!("saved path {target_id} not found")))?;
    path.visible = explicit.unwrap_or(!path.visible);
    let visible = path.visible;
    doc.touch();
    Ok(json!({ "id": target_id, "visible": visible }))
}

pub fn handle_paths_delete(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let target_id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_path_id)
        .ok_or_else(|| EngineError::Failed("no active saved path".to_string()))?;
    let before = doc.saved_paths.len();
    doc.saved_paths.retain(|p| p.id != target_id);
    if doc.saved_paths.len() == before {
        return Err(EngineError::Failed(format!("saved path {target_id} not found")));
    }
    if doc.active_path_id == Some(target_id) {
        doc.active_path_id = doc.saved_paths.last().map(|p| p.id);
    }
    doc.touch();
    Ok(json!({ "deleted_id": target_id, "count": doc.saved_paths.len() }))
}

pub fn handle_paths_fill(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot::<PainterState>()?.clone();
    let color = args.get("color").and_then(parse_rgba).unwrap_or(ws.fg_color);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let saved = resolve_target_path(doc, args)?.clone();
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let fill_surf = saved.path.compile_fill_rasterizer(DEFAULT_FLATTEN_TOL).render_to_surface(bounds, color);
    let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
    overlay_surface(surf, &fill_surf, bounds);
    doc.touch();
    Ok(json!({ "id": saved.id, "layer_id": layer_id }))
}

pub fn handle_paths_stroke(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot::<PainterState>()?.clone();
    let color = args.get("color").and_then(parse_rgba).unwrap_or(ws.fg_color);
    let width = args.get("width").and_then(Value::as_f64).unwrap_or_else(|| f64::from(ws.shape_stroke_width)).max(1.0);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let saved = resolve_target_path(doc, args)?.clone();
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let stroke_surf = saved.path.compile_stroke_rasterizer(width, DEFAULT_FLATTEN_TOL).render_to_surface(bounds, color);
    let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
    overlay_surface(surf, &stroke_surf, bounds);
    doc.touch();
    Ok(json!({ "id": saved.id, "layer_id": layer_id, "width": width }))
}

pub fn handle_paths_to_selection(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let saved = resolve_target_path(doc, args)?.clone();
    let bounds = PixelRect::from_size(doc.size);
    let cov = saved.path.compile_fill_rasterizer(DEFAULT_FLATTEN_TOL).render(bounds);
    let mask = SelectionMask::from_coverage(&cov, doc.size);
    doc.selection = (!mask.is_empty()).then_some(mask);
    doc.touch();
    Ok(json!({ "id": saved.id, "selected": doc.selection.is_some() }))
}

// ---------------------------------------------------------------------------
// Guides & View Toggles
// ---------------------------------------------------------------------------

pub fn handle_guides_add(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if doc.guides_locked {
        return Err(EngineError::Failed("guides are locked".to_string()));
    }
    let horizontal = if let Some(h) = args.get("horizontal").and_then(Value::as_bool) {
        h
    } else if let Some(ori) = args.get("orientation").and_then(Value::as_str) {
        !matches!(ori.trim().to_ascii_lowercase().as_str(), "v" | "vert" | "vertical")
    } else {
        true
    };
    let default_pos = if horizontal { doc.size.height as f32 * 0.5 } else { doc.size.width as f32 * 0.5 };
    let pos_px = args.get("pos_px").and_then(Value::as_f64).map_or(default_pos, |v| v as f32);
    let id = doc.alloc_guide_id();
    let guide = Guide { id, horizontal, pos_px };
    doc.guides.push(guide);
    doc.touch();
    let count = doc.guides.len();
    session.slot_mut::<PainterState>()?.show_guides = true;
    Ok(json!({ "id": id, "horizontal": horizontal, "pos_px": pos_px, "count": count }))
}

pub fn handle_guides_move(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| invalid("painter.guides.move", "missing `id`"))?;
    let pos_px =
        args.get("pos_px").and_then(Value::as_f64).ok_or_else(|| invalid("painter.guides.move", "missing `pos_px`"))?
            as f32;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if doc.guides_locked {
        return Err(EngineError::Failed("guides are locked".to_string()));
    }
    let Some(g) = doc.guides.iter_mut().find(|g| g.id == id) else {
        return Err(EngineError::Failed(format!("guide {id} not found")));
    };
    if let Some(h) = args.get("horizontal").and_then(Value::as_bool) {
        g.horizontal = h;
    }
    g.pos_px = pos_px;
    let horizontal = g.horizontal;
    doc.touch();
    Ok(json!({ "id": id, "horizontal": horizontal, "pos_px": pos_px }))
}

pub fn handle_guides_remove(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| invalid("painter.guides.remove", "missing `id`"))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if doc.guides_locked {
        return Err(EngineError::Failed("guides are locked".to_string()));
    }
    let before = doc.guides.len();
    doc.guides.retain(|g| g.id != id);
    if doc.guides.len() == before {
        return Err(EngineError::Failed(format!("guide {id} not found")));
    }
    doc.touch();
    Ok(json!({ "removed_id": id, "count": doc.guides.len() }))
}

pub fn handle_guides_clear(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if doc.guides_locked {
        return Err(EngineError::Failed("guides are locked".to_string()));
    }
    let cleared = doc.guides.len();
    doc.guides.clear();
    if cleared > 0 {
        doc.touch();
    }
    Ok(json!({ "cleared": cleared }))
}

pub fn handle_guides_toggle_lock(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("locked").and_then(Value::as_bool);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.guides_locked = explicit.unwrap_or(!doc.guides_locked);
    let locked = doc.guides_locked;
    doc.touch();
    Ok(json!({ "locked": locked }))
}

pub fn handle_view_toggle_rulers(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("enabled").and_then(Value::as_bool);
    let ws = session.slot_mut::<PainterState>()?;
    ws.show_rulers = explicit.unwrap_or(!ws.show_rulers);
    Ok(json!({ "show_rulers": ws.show_rulers }))
}

pub fn handle_view_toggle_guides(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("enabled").and_then(Value::as_bool);
    let ws = session.slot_mut::<PainterState>()?;
    ws.show_guides = explicit.unwrap_or(!ws.show_guides);
    Ok(json!({ "show_guides": ws.show_guides }))
}

pub fn handle_view_toggle_snap(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("enabled").and_then(Value::as_bool);
    let ws = session.slot_mut::<PainterState>()?;
    ws.snap_enabled = explicit.unwrap_or(!ws.snap_enabled);
    Ok(json!({ "snap_enabled": ws.snap_enabled }))
}
