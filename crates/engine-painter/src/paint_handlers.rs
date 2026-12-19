//! Command handlers for brush/eraser strokes, flood fill, eyedropper, and brush options (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::geom::PixelRect;
use crate::paint::{
    ActiveStrokeSession, BrushBlendMode, BrushParams, BrushTipShape, DEFAULT_BRUSH_SEED, FillConfig, StrokePoint,
    eyedrop_document_area, flood_fill_surface_with_options,
};
use crate::symmetry::SymmetryMode;
use crate::tools::{BrushPreset, PainterState, PainterTool, default_brush_presets};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn active_doc_and_layer(session: &Session) -> Result<(u64, u64)> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
    Ok((doc.id, layer_id))
}

fn record_dirty(ws: &mut PainterState, doc_id: u64, revision: u64, dirty: PixelRect) {
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
}

fn parse_point_value(v: &Value, cmd: &str) -> Result<StrokePoint> {
    let coord = |key, index| v.get(key).or_else(|| v.get(index)).and_then(Value::as_f64);
    let x = coord("x", 0).ok_or_else(|| invalid(cmd, "missing numeric `x`"))?;
    let y = coord("y", 1).ok_or_else(|| invalid(cmd, "missing numeric `y`"))?;
    let pressure_val = coord("pressure", 2);
    let tilt_x = v.get("tilt_x").and_then(Value::as_f64).map_or(0.0, |t| (t as f32).clamp(-1.0, 1.0));
    let tilt_y = v.get("tilt_y").and_then(Value::as_f64).map_or(0.0, |t| (t as f32).clamp(-1.0, 1.0));
    Ok(StrokePoint {
        x,
        y,
        pressure: pressure_val.map_or(1.0, |p| (p as f32).clamp(0.0, 1.0)),
        pressure_present: pressure_val.is_some(),
        tilt_x,
        tilt_y,
    })
}

pub(crate) fn parse_points_arg(args: &Value, cmd: &str) -> Result<Vec<StrokePoint>> {
    if let Some(arr) = args.get("points").and_then(Value::as_array) {
        let mut pts = Vec::with_capacity(arr.len());
        for item in arr {
            pts.push(parse_point_value(item, cmd)?);
        }
        return Ok(pts);
    }
    Ok(vec![parse_point_value(args, cmd)?])
}

pub(crate) fn parse_rgba(val: &Value) -> Option<Rgba8> {
    if let Some(hex) = val.as_str() {
        let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
        if s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            return Some(Rgba8::rgb(r, g, b));
        }
        return None;
    }
    let arr = val.as_array()?;
    let r = arr.first()?.as_u64()? as u8;
    let g = arr.get(1)?.as_u64()? as u8;
    let b = arr.get(2)?.as_u64()? as u8;
    let a = arr.get(3).and_then(Value::as_u64).unwrap_or(255) as u8;
    Some(Rgba8::rgba(r, g, b, a))
}

pub(crate) fn resolve_brush_params(ws: &mut PainterState, args: &Value) -> BrushParams {
    let seed = if let Some(explicit) = args.get("seed").and_then(Value::as_u64) {
        explicit
    } else {
        ws.stroke_seed_counter = ws.stroke_seed_counter.wrapping_add(1);
        DEFAULT_BRUSH_SEED.wrapping_add(ws.stroke_seed_counter.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    };
    brush_params(ws, args, seed)
}

pub(crate) fn brush_params(ws: &PainterState, args: &Value, seed: u64) -> BrushParams {
    let erase_override = args.get("erase").and_then(Value::as_bool).or_else(|| {
        args.get("tool").and_then(Value::as_str).and_then(PainterTool::from_id).map(|t| t == PainterTool::Eraser)
    });
    let tip_shape =
        args.get("tip_shape").and_then(Value::as_str).and_then(BrushTipShape::from_id).unwrap_or(ws.brush_tip_shape);
    let blend_mode =
        args.get("blend_mode").and_then(Value::as_str).and_then(BrushBlendMode::from_id).unwrap_or(ws.brush_blend_mode);
    BrushParams {
        size: args.get("size").and_then(Value::as_f64).map_or(ws.brush_size, |v| v as f32),
        hardness: args.get("hardness").and_then(Value::as_f64).map_or(ws.brush_hardness / 100.0, |v| v as f32),
        opacity: args.get("opacity").and_then(Value::as_f64).map_or(ws.brush_opacity / 100.0, |v| v as f32),
        flow: args.get("flow").and_then(Value::as_f64).map_or(ws.brush_flow / 100.0, |v| v as f32),
        spacing: args.get("spacing").and_then(Value::as_f64).map_or(ws.brush_spacing, |v| v as f32),
        color: args.get("color").and_then(parse_rgba).unwrap_or(ws.fg_color),
        erase: erase_override.unwrap_or(
            ws.active_tool == PainterTool::Eraser || (ws.active_tool == PainterTool::Brush && ws.brush_eraser_mode),
        ),
        tip_shape,
        blend_mode,
        angle_deg: args
            .get("angle_deg")
            .or_else(|| args.get("angle"))
            .and_then(Value::as_f64)
            .map_or(ws.brush_angle_deg, |v| v as f32),
        roundness: args.get("roundness").and_then(Value::as_f64).map_or(ws.brush_roundness, |v| v as f32),
        scatter: args
            .get("scatter")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_scattering_enabled { ws.brush_scatter } else { 0.0 }, |v| v as f32),
        scatter_count: args
            .get("scatter_count")
            .and_then(Value::as_u64)
            .map_or(if ws.brush_scattering_enabled { ws.brush_scatter_count } else { 1 }, |v| v.clamp(1, 16) as u8),
        size_jitter: args
            .get("size_jitter")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_shape_dynamics_enabled { ws.brush_size_jitter } else { 0.0 }, |v| v as f32),
        opacity_jitter: args
            .get("opacity_jitter")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_transfer_enabled { ws.brush_opacity_jitter } else { 0.0 }, |v| v as f32),
        angle_jitter: args
            .get("angle_jitter")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_shape_dynamics_enabled { ws.brush_angle_jitter } else { 0.0 }, |v| v as f32),
        roundness_jitter: args
            .get("roundness_jitter")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_shape_dynamics_enabled { ws.brush_roundness_jitter } else { 0.0 }, |v| v as f32),
        follow_direction: args.get("follow_direction").and_then(Value::as_bool).unwrap_or(ws.brush_follow_direction),
        hue_jitter: args
            .get("hue_jitter")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_color_dynamics_enabled { ws.brush_hue_jitter } else { 0.0 }, |v| v as f32),
        fg_bg_jitter: args
            .get("fg_bg_jitter")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_color_dynamics_enabled { ws.brush_fg_bg_jitter } else { 0.0 }, |v| v as f32),
        bg_color: args.get("bg_color").and_then(parse_rgba).unwrap_or(ws.bg_color),
        stabilizer_mode: args
            .get("stabilizer_mode")
            .and_then(Value::as_str)
            .and_then(crate::stabilizer::StabilizerMode::from_id)
            .unwrap_or(if ws.brush_smoothing_enabled {
                ws.brush_stabilizer_mode
            } else {
                crate::stabilizer::StabilizerMode::None
            }),
        smoothing: args
            .get("smoothing")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_smoothing_enabled { ws.brush_smoothing } else { 0.0 }, |v| v as f32),
        stabilizer_distance: args
            .get("stabilizer_distance")
            .and_then(Value::as_f64)
            .map_or(ws.brush_stabilizer_distance, |v| v as f32),
        stabilizer_delay: args
            .get("stabilizer_delay")
            .and_then(Value::as_f64)
            .map_or(ws.brush_stabilizer_delay, |v| v as f32),
        catch_up: args
            .get("catch_up")
            .and_then(Value::as_bool)
            .unwrap_or(ws.brush_smoothing_enabled && ws.brush_catch_up),
        taper_start: args
            .get("taper_start")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_taper_enabled { ws.brush_taper_start } else { 0.0 }, |v| v as f32),
        taper_end: args
            .get("taper_end")
            .and_then(Value::as_f64)
            .map_or(if ws.brush_taper_enabled { ws.brush_taper_end } else { 0.0 }, |v| v as f32),
        taper_tip_size: args
            .get("taper_tip_size")
            .and_then(Value::as_f64)
            .map_or(ws.brush_taper_tip_size, |v| v as f32),
        taper_opacity: args
            .get("taper_opacity")
            .and_then(Value::as_bool)
            .unwrap_or(ws.brush_taper_enabled && ws.brush_taper_opacity),
        pressure_curve_gamma: args
            .get("pressure_curve_gamma")
            .and_then(Value::as_f64)
            .map_or(ws.brush_pressure_curve_gamma, |v| (v as f32).clamp(0.25, 4.0)),
        pressure_size: args.get("pressure_size").and_then(Value::as_bool).unwrap_or(ws.brush_pressure_size),
        pressure_opacity: args.get("pressure_opacity").and_then(Value::as_bool).unwrap_or(ws.brush_pressure_opacity),
        tilt_angle: args.get("tilt_angle").and_then(Value::as_bool).unwrap_or(ws.brush_tilt_angle),
        smudge_length: args
            .get("smudge_length")
            .and_then(Value::as_f64)
            .map_or(ws.brush_smudge_length, |v| (v as f32).clamp(0.0, 100.0)),
        smudge_color_rate: args
            .get("smudge_color_rate")
            .and_then(Value::as_f64)
            .map_or(ws.brush_smudge_color_rate, |v| (v as f32).clamp(0.0, 100.0)),
        seed,
    }
    .clamped()
}

pub(crate) fn dirty_json(rect: PixelRect) -> Value {
    json!({ "x0": rect.x0, "y0": rect.y0, "x1": rect.x1, "y1": rect.y1 })
}

fn is_quick_mask_brush(ws: &PainterState, args: &Value) -> bool {
    if !ws.quick_mask {
        return false;
    }
    if let Some(t) = args.get("tool").and_then(Value::as_str).and_then(PainterTool::from_id) {
        return matches!(t, PainterTool::Brush | PainterTool::Eraser);
    }
    matches!(ws.active_tool, PainterTool::Brush | PainterTool::Eraser)
}

fn selection_brush_selected(session: &Session, args: &Value) -> Result<bool> {
    let ws = session.slot::<PainterState>()?;
    let explicit = args.get("tool").and_then(Value::as_str).and_then(PainterTool::from_id);
    Ok(explicit.unwrap_or(ws.active_tool) == PainterTool::SelectionBrush)
}

pub fn handle_stroke_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let pt = parse_point_value(args, "painter.stroke.begin")?;

    // Restore any orphaned mid-stroke state cleanly before starting a new stroke.
    cancel_orphaned_stroke(session);

    if selection_brush_selected(session, args)? {
        let (params, subtract) = crate::selection_brush::brush_config(session.slot_mut::<PainterState>()?, args);
        return crate::selection_brush::begin(session, pt, params, subtract);
    }
    let (mut params, tool, quick_mask) = {
        let ws = session.slot_mut::<PainterState>()?;
        let p = resolve_brush_params(ws, args);
        let t = if p.erase { PainterTool::Eraser } else { PainterTool::Brush };
        if !p.erase {
            crate::color_picker::model::remember_recent(&mut ws.recent_colors, p.color);
        }
        (p, t, is_quick_mask_brush(ws, args))
    };
    if let Some(mode) = session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.color_mode) {
        params.color = crate::color_mode_ops::constrain_rgba_for_mode(params.color, mode);
        params.bg_color = crate::color_mode_ops::constrain_rgba_for_mode(params.bg_color, mode);
    }
    if quick_mask {
        return crate::quick_mask::begin(session, pt, &params);
    }
    if session.slot::<PainterDocumentSlot>()?.active_doc().is_some_and(|d| d.active_alpha_index().is_some()) {
        return crate::mask_handlers::begin_alpha_channel_stroke(session, pt, &params);
    }
    if session.slot::<PainterDocumentSlot>()?.active_doc().is_some_and(crate::doc::PainterDocument::is_editing_mask) {
        return crate::mask_handlers::begin_layer_mask_stroke(session, pt, &params);
    }

    let (doc_id, layer_id) = active_doc_and_layer(session)?;

    let (mut stroke_session, doc_size) = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lock_alpha = doc.layer(layer_id).is_some_and(|l| l.lock_alpha);
        let ch_mask = doc.channel_write_mask();
        let mut s = ActiveStrokeSession::begin(doc_id, layer_id, tool, params, doc.size, doc.selection.clone())
            .with_symmetry(doc.symmetry_mode, doc.symmetry_center_px())
            .with_channel_mask(ch_mask)
            .with_assistants(&doc.assistants, doc.assistants_snap && doc.assistants_visible)
            .with_wrap_around(doc.wrap_around);
        s.material = session.slot::<PainterState>()?.material.clone();
        s.lock_alpha = lock_alpha;
        (s, doc.size)
    };

    let (dirty, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
        let d = stroke_session.push_points(&[pt], surf);
        doc.touch();
        (d, doc.revision)
    };

    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
    let dab_count = stroke_session.dab_count;
    ws.active_stroke = Some(stroke_session);

    Ok(json!({ "layer_id": layer_id, "dabs": dab_count, "width": doc_size.width, "dirty": dirty_json(dirty) }))
}

pub fn handle_stroke_move(session: &mut Session, args: &Value) -> Result<Value> {
    let pts = parse_points_arg(args, "painter.stroke.move")?;
    if session.slot::<PainterState>()?.active_selection_brush.is_some() {
        return crate::selection_brush::push(session, &pts);
    }
    if session.slot::<PainterState>()?.active_mask_stroke.is_some() {
        return crate::quick_mask::push(session, &pts);
    }
    if session.slot::<PainterState>()?.active_layer_mask_stroke.is_some() {
        return crate::mask_handlers::move_layer_mask_stroke(session, &pts);
    }
    let mut active = session
        .slot_mut::<PainterState>()?
        .active_stroke
        .take()
        .ok_or_else(|| EngineError::Failed("no active stroke in progress".to_string()))?;

    let result = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs
            .active_doc_mut()
            .filter(|d| d.id == active.doc_id)
            .ok_or_else(|| EngineError::Failed("active stroke document closed".to_string()))?;
        let surf = doc.raster_surface_mut(active.layer_id).map_err(EngineError::Failed)?;
        let dirty = active.push_points(&pts, surf);
        if !dirty.is_empty() {
            doc.touch();
        }
        Ok((dirty, doc.id, doc.revision))
    };

    match result {
        Ok((dirty, doc_id, revision)) => {
            let dabs = active.dab_count;
            let ws = session.slot_mut::<PainterState>()?;
            ws.last_dirty_doc_id = doc_id;
            ws.last_dirty_revision = revision;
            ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);
            ws.active_stroke = Some(active);
            Ok(json!({ "dabs": dabs, "dirty": dirty_json(dirty) }))
        }
        Err(err) => {
            session.slot_mut::<PainterState>()?.active_stroke = Some(active);
            Err(err)
        }
    }
}

pub fn handle_stroke_end(session: &mut Session, _args: &Value) -> Result<Value> {
    if let Some(stroke) = session.slot_mut::<PainterState>()?.active_selection_brush.take() {
        return crate::selection_brush::end(session, stroke);
    }
    if let Some(mask_stroke) = session.slot_mut::<PainterState>()?.active_mask_stroke.take() {
        return Ok(crate::quick_mask::end(session, mask_stroke));
    }
    if let Some(lm_stroke) = session.slot_mut::<PainterState>()?.active_layer_mask_stroke.take() {
        return Ok(crate::mask_handlers::end_layer_mask_stroke(session, lm_stroke));
    }
    let mut active = session
        .slot_mut::<PainterState>()?
        .active_stroke
        .take()
        .ok_or_else(|| EngineError::Failed("no active stroke to commit".to_string()))?;
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == active.doc_id)
        && let Ok(surf) = doc.raster_surface_mut(active.layer_id)
    {
        let tail_dirty = active.finish(surf);
        if !tail_dirty.is_empty() {
            doc.touch();
            let rev = doc.revision;
            let doc_id = doc.id;
            if let Ok(ws) = session.slot_mut::<PainterState>() {
                record_dirty(ws, doc_id, rev, tail_dirty);
            }
        }
    }
    if active.dab_count > 0 {
        crate::recorder::on_stroke_committed(session);
    }
    Ok(json!({
        "doc_id": active.doc_id,
        "layer_id": active.layer_id,
        "tool": active.tool.id(),
        "dabs": active.dab_count,
        "dirty": dirty_json(active.dirty_bounds),
    }))
}

pub fn handle_stroke_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let restored = cancel_orphaned_stroke(session);
    Ok(json!({ "cancelled": restored }))
}

fn cancel_orphaned_stroke(session: &mut Session) -> bool {
    if crate::selection_brush::cancel(session) || crate::quick_mask::cancel(session) {
        return true;
    }
    if crate::mask_handlers::cancel_layer_mask_stroke(session) {
        return true;
    }
    let Ok(ws) = session.slot_mut::<PainterState>() else {
        return false;
    };
    let Some(active) = ws.active_stroke.take() else {
        return false;
    };
    let restored = if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut().filter(|d| d.id == active.doc_id)
    {
        if let Ok(surf) = doc.raster_surface_mut(active.layer_id) {
            active.restore_pre_tiles(surf);
            doc.touch();
            Some((doc.id, doc.revision))
        } else {
            None
        }
    } else {
        None
    };
    if let Some((doc_id, rev)) = restored {
        if let Ok(ws_after) = session.slot_mut::<PainterState>() {
            record_dirty(ws_after, doc_id, rev, active.dirty_bounds);
        }
        return true;
    }
    false
}

pub fn handle_stroke_apply(session: &mut Session, args: &Value) -> Result<Value> {
    let pts = parse_points_arg(args, "painter.stroke.apply")?;
    if pts.is_empty() {
        return Err(invalid("painter.stroke.apply", "`points` must contain at least one point"));
    }
    apply_points(session, args, &pts)
}
pub(crate) fn apply_points(session: &mut Session, args: &Value, pts: &[StrokePoint]) -> Result<Value> {
    if selection_brush_selected(session, args)? {
        let (params, subtract) = crate::selection_brush::brush_config(session.slot_mut::<PainterState>()?, args);
        return crate::selection_brush::apply_all(session, pts, params, subtract);
    }
    let (mut params, tool, quick_mask) = {
        let ws = session.slot_mut::<PainterState>()?;
        let p = resolve_brush_params(ws, args);
        let t = if p.erase { PainterTool::Eraser } else { PainterTool::Brush };
        if !p.erase {
            crate::color_picker::model::remember_recent(&mut ws.recent_colors, p.color);
        }
        (p, t, is_quick_mask_brush(ws, args))
    };
    if let Some(mode) = session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.color_mode) {
        params.color = crate::color_mode_ops::constrain_rgba_for_mode(params.color, mode);
        params.bg_color = crate::color_mode_ops::constrain_rgba_for_mode(params.bg_color, mode);
    }
    if quick_mask {
        return crate::quick_mask::apply_stroke(session, pts, &params);
    }
    if session.slot::<PainterDocumentSlot>()?.active_doc().is_some_and(|d| d.active_alpha_index().is_some()) {
        return crate::mask_handlers::apply_alpha_channel_stroke_oneshot(session, pts, &params);
    }
    if session.slot::<PainterDocumentSlot>()?.active_doc().is_some_and(crate::doc::PainterDocument::is_editing_mask) {
        return crate::mask_handlers::apply_layer_mask_stroke_oneshot(session, pts, &params);
    }
    let (doc_id, layer_id) = active_doc_and_layer(session)?;

    let material = session.slot::<PainterState>()?.material.clone();
    let (dirty, dab_count, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let sel = doc.selection.clone();
        let sym_mode = doc.symmetry_mode;
        let sym_center = doc.symmetry_center_px();
        let lock_alpha = doc.layer(layer_id).is_some_and(|l| l.lock_alpha);
        let ch_mask = doc.channel_write_mask();
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
        let mut stroke = ActiveStrokeSession::begin(doc_id, layer_id, tool, params, doc_size, sel)
            .with_symmetry(sym_mode, sym_center)
            .with_channel_mask(ch_mask);
        stroke.material = material;
        stroke.lock_alpha = lock_alpha;
        let dirty = stroke.push_points(pts, surf).union(&stroke.finish(surf));
        doc.touch();
        (dirty, stroke.dab_count, doc.revision)
    };

    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);

    Ok(json!({
        "layer_id": layer_id,
        "tool": tool.id(),
        "dabs": dab_count,
        "dirty": dirty_json(dirty),
    }))
}

pub fn handle_tool_fill(session: &mut Session, args: &Value) -> Result<Value> {
    let edge = crate::lineart::Edge::parse(session, args, "painter.tool.fill")?;
    let pt = parse_point_value(args, "painter.tool.fill")?;
    let (doc_id, layer_id) = active_doc_and_layer(session)?;

    let (mut color, opacity, tolerance, contiguous, sample_all) = {
        let ws = session.slot::<PainterState>()?;
        let c = args.get("color").and_then(parse_rgba).unwrap_or(ws.fg_color);
        let o =
            args.get("opacity").and_then(Value::as_f64).map_or(ws.brush_opacity / 100.0, |v| v as f32).clamp(0.0, 1.0);
        let tol = args.get("tolerance").and_then(Value::as_u64).map_or(ws.fill_tolerance, |v| v.min(255) as u8);
        let cont = args.get("contiguous").and_then(Value::as_bool).unwrap_or(ws.fill_contiguous);
        let all = args.get("sample_all_layers").and_then(Value::as_bool).unwrap_or(ws.fill_sample_all_layers);
        (c, o, tol, cont, all)
    };
    if let Some(mode) = session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.color_mode) {
        color = crate::color_mode_ops::constrain_rgba_for_mode(color, mode);
    }

    let (filled, dirty, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let sel = doc.selection.clone();
        let cfg = FillConfig {
            color,
            opacity,
            tolerance,
            lock_alpha: doc.layer(layer_id).is_some_and(|l| l.lock_alpha),
            channel_mask: doc.channel_write_mask(),
        };
        let seed = (pt.x.floor() as i32, pt.y.floor() as i32);
        let (count, rect) = if edge.enabled() || sample_all {
            crate::lineart::bucket(doc, layer_id, seed, cfg, contiguous, sample_all, edge)?
        } else if let Some(ch) = doc.active_alpha_channel_mut() {
            let rect = ch.surface.fill_rect(doc_size, color, opacity, sel.as_ref());
            (rect.width() as u64 * rect.height() as u64, rect)
        } else if doc.is_editing_mask() {
            let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("missing layer".into()))?;
            if layer.locked {
                return Err(EngineError::Failed("locked layer".into()));
            }
            let mask = layer.mask.as_mut().ok_or_else(|| EngineError::Failed("missing mask".into()))?;
            let rect = mask.fill_rect(doc_size, color, opacity, sel.as_ref());
            (rect.width() as u64 * rect.height() as u64, rect)
        } else {
            let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
            flood_fill_surface_with_options(surf, None, doc_size, seed, cfg, contiguous, sel.as_ref())
        };
        if count > 0 {
            doc.touch();
        }
        (count, rect, doc.revision)
    };

    let ws = session.slot_mut::<PainterState>()?;
    ws.last_dirty_doc_id = doc_id;
    ws.last_dirty_revision = revision;
    ws.last_dirty_rect = (!dirty.is_empty()).then_some(dirty);

    Ok(json!({
        "layer_id": layer_id,
        "filled_pixels": filled,
        "dirty": dirty_json(dirty),
    }))
}

pub fn handle_fill_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    let edge = crate::lineart::Edge::parse(session, args, "painter.fill.set")?;
    let ws = session.slot_mut::<PainterState>()?;
    ws.fill_grow_px = edge.grow;
    ws.fill_feather_px = edge.feather;
    if let Some(tol) = args.get("tolerance").and_then(Value::as_f64) {
        ws.fill_tolerance = tol.round().clamp(0.0, 255.0) as u8;
    }
    if let Some(cont) = args.get("contiguous").and_then(Value::as_bool) {
        ws.fill_contiguous = cont;
    }
    if let Some(aa) = args.get("anti_alias").and_then(Value::as_bool) {
        ws.fill_anti_alias = aa;
    }
    if let Some(all) = args.get("sample_all_layers").and_then(Value::as_bool) {
        ws.fill_sample_all_layers = all;
    }
    Ok(json!({
        "grow_px":ws.fill_grow_px,"feather_px":ws.fill_feather_px,
        "tolerance": ws.fill_tolerance,
        "contiguous": ws.fill_contiguous,
        "anti_alias": ws.fill_anti_alias,
        "sample_all_layers": ws.fill_sample_all_layers,
    }))
}

pub fn handle_eyedrop_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(sz) = args.get("sample_size").and_then(Value::as_str) {
        ws.eyedrop_sample_size = match sz {
            "3" | "3x3" => 3,
            "5" | "5x5" => 5,
            _ => 1,
        };
    } else if let Some(sz) = args.get("sample_size").and_then(Value::as_u64) {
        ws.eyedrop_sample_size = match sz {
            3 => 3,
            5 => 5,
            _ => 1,
        };
    }
    if let Some(all) = args.get("sample_all_layers").and_then(Value::as_bool) {
        ws.eyedrop_sample_all_layers = all;
    }
    if let Some(blend) = args.get("blend").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        ws.eyedrop_blend = (blend as f32).clamp(0.0, 100.0);
    }
    if let Some(raw_mode) = args.get("mix_mode").and_then(Value::as_str) {
        ws.color_mix_mode =
            crate::color_mix::ColorMixMode::parse(raw_mode).ok_or_else(|| EngineError::InvalidParams {
                command: "painter.eyedrop.set".to_string(),
                message: format!("unknown mix_mode `{raw_mode}` (expected `rgb` or `pigment`)"),
            })?;
    }
    Ok(json!({
        "sample_size": ws.eyedrop_sample_size,
        "sample_all_layers": ws.eyedrop_sample_all_layers,
        "blend": ws.eyedrop_blend,
        "mix_mode": ws.color_mix_mode.id(),
    }))
}

pub fn handle_crop_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    if let Some(val) = args.get("ratio") {
        let ratio = val.as_str().ok_or_else(|| EngineError::InvalidParams {
            command: "painter.crop.set".to_string(),
            message: "ratio must be a string".to_string(),
        })?;
        match ratio {
            "free" | "original" | "1:1" | "4:3" | "16:9" | "3:2" => {
                session.slot_mut::<PainterState>()?.crop_ratio = ratio.to_string();
            }
            _ => {
                return Err(EngineError::InvalidParams {
                    command: "painter.crop.set".to_string(),
                    message: format!("invalid crop ratio '{ratio}'"),
                });
            }
        }
    }
    let ratio = session.slot::<PainterState>()?.crop_ratio.clone();
    Ok(json!({ "ratio": ratio }))
}

pub fn handle_tool_eyedrop(session: &mut Session, args: &Value) -> Result<Value> {
    let pt = parse_point_value(args, "painter.tool.eyedrop")?;
    let (sample_all, sample_size) = {
        let ws = session.slot::<PainterState>()?;
        let all = args.get("sample_all_layers").and_then(Value::as_bool).unwrap_or(ws.eyedrop_sample_all_layers);
        let sz = args.get("sample_size").and_then(Value::as_u64).map_or(ws.eyedrop_sample_size, |v| v.min(5) as u8);
        (all, sz)
    };
    let sampled = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        eyedrop_document_area(doc, pt.x.floor() as i32, pt.y.floor() as i32, sample_all, sample_size)
    };

    let Some(color) = sampled else {
        return Ok(json!({ "sampled": false }));
    };
    let target_bg = args.get("target").and_then(Value::as_str).is_some_and(|t| t.eq_ignore_ascii_case("bg"));
    let ws = session.slot_mut::<PainterState>()?;
    let blend = args
        .get("blend")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map_or(ws.eyedrop_blend, |v| (v as f32).clamp(0.0, 100.0));
    let final_color = if blend < 99.99 {
        let base = if target_bg { ws.bg_color } else { ws.fg_color };
        crate::color_mix::mix_colors(base, color, blend / 100.0, ws.color_mix_mode)
    } else {
        color
    };
    if target_bg {
        ws.bg_color = final_color;
    } else {
        ws.fg_color = final_color;
    }
    Ok(json!({
        "sampled": true,
        "target": if target_bg { "bg" } else { "fg" },
        "blend": blend,
        "color": [final_color.r, final_color.g, final_color.b, final_color.a],
    }))
}

fn apply_brush_dynamics_args(ws: &mut PainterState, args: &Value) {
    if let Some(mode) =
        args.get("stabilizer_mode").and_then(Value::as_str).and_then(crate::stabilizer::StabilizerMode::from_id)
    {
        ws.brush_stabilizer_mode = mode;
    }
    if let Some(smoothing) = args.get("smoothing").and_then(Value::as_f64) {
        ws.brush_smoothing = (smoothing as f32).clamp(0.0, 100.0);
    }
    if let Some(dist) = args.get("stabilizer_distance").and_then(Value::as_f64) {
        ws.brush_stabilizer_distance =
            (dist as f32).clamp(crate::stabilizer::MIN_STABILIZER_DISTANCE, crate::stabilizer::MAX_STABILIZER_DISTANCE);
    }
    if let Some(delay) = args.get("stabilizer_delay").and_then(Value::as_f64) {
        ws.brush_stabilizer_delay = (delay as f32).clamp(0.0, crate::stabilizer::MAX_STABILIZER_DELAY);
    }
    if let Some(catch_up) = args.get("catch_up").and_then(Value::as_bool) {
        ws.brush_catch_up = catch_up;
    }
    if let Some(angle) = args.get("angle_deg").or_else(|| args.get("angle")).and_then(Value::as_f64) {
        ws.brush_angle_deg = crate::doc::normalize_deg(angle as f32);
    }
    if let Some(roundness) = args.get("roundness").and_then(Value::as_f64) {
        ws.brush_roundness = (roundness as f32).clamp(0.1, 1.0);
    }
    if let Some(scatter) = args.get("scatter").and_then(Value::as_f64) {
        ws.brush_scatter = (scatter as f32).clamp(0.0, 100.0);
    }
    if let Some(count) = args.get("scatter_count").and_then(Value::as_f64) {
        ws.brush_scatter_count = (count.round() as u8).clamp(1, 16);
    }
    if let Some(size_jitter) = args.get("size_jitter").and_then(Value::as_f64) {
        ws.brush_size_jitter = (size_jitter as f32).clamp(0.0, 100.0);
    }
    if let Some(opacity_jitter) = args.get("opacity_jitter").and_then(Value::as_f64) {
        ws.brush_opacity_jitter = (opacity_jitter as f32).clamp(0.0, 100.0);
    }
    if let Some(angle_jitter) = args.get("angle_jitter").and_then(Value::as_f64) {
        ws.brush_angle_jitter = (angle_jitter as f32).clamp(0.0, 100.0);
    }
    if let Some(round_jitter) = args.get("roundness_jitter").and_then(Value::as_f64) {
        ws.brush_roundness_jitter = (round_jitter as f32).clamp(0.0, 100.0);
    }
    if let Some(follow) = args.get("follow_direction").and_then(Value::as_bool) {
        ws.brush_follow_direction = follow;
    }
    if let Some(hue_j) = args.get("hue_jitter").and_then(Value::as_f64) {
        ws.brush_hue_jitter = (hue_j as f32).clamp(0.0, 100.0);
    }
    if let Some(fg_bg_j) = args.get("fg_bg_jitter").and_then(Value::as_f64) {
        ws.brush_fg_bg_jitter = (fg_bg_j as f32).clamp(0.0, 100.0);
    }
    if let Some(gamma) = args.get("pressure_curve_gamma").and_then(Value::as_f64) {
        ws.brush_pressure_curve_gamma = (gamma as f32).clamp(0.25, 4.0);
    }
    if let Some(v) = args.get("pressure_size").and_then(Value::as_bool) {
        ws.brush_pressure_size = v;
    }
    if let Some(v) = args.get("pressure_opacity").and_then(Value::as_bool) {
        ws.brush_pressure_opacity = v;
    }
    if let Some(v) = args.get("tilt_angle").and_then(Value::as_bool) {
        ws.brush_tilt_angle = v;
    }
    if let Some(v) = args.get("smudge_length").and_then(Value::as_f64) {
        ws.brush_smudge_length = (v as f32).clamp(0.0, 100.0);
    }
    if let Some(v) = args.get("smudge_color_rate").and_then(Value::as_f64) {
        ws.brush_smudge_color_rate = (v as f32).clamp(0.0, 100.0);
    }
}

fn apply_taper_args(ws: &mut PainterState, args: &Value) -> Result<()> {
    if let Some(raw) = args.get("taper_start") {
        let v = raw.as_f64().ok_or_else(|| invalid("painter.brush.set", "`taper_start` must be a number"))?;
        if !v.is_finite() {
            return Err(invalid("painter.brush.set", "`taper_start` must be finite"));
        }
        ws.brush_taper_start = (v as f32).clamp(0.0, crate::taper::MAX_TAPER_PX);
    }
    if let Some(raw) = args.get("taper_end") {
        let v = raw.as_f64().ok_or_else(|| invalid("painter.brush.set", "`taper_end` must be a number"))?;
        if !v.is_finite() {
            return Err(invalid("painter.brush.set", "`taper_end` must be finite"));
        }
        ws.brush_taper_end = (v as f32).clamp(0.0, crate::taper::MAX_TAPER_PX);
    }
    if let Some(raw) = args.get("taper_tip_size") {
        let v = raw.as_f64().ok_or_else(|| invalid("painter.brush.set", "`taper_tip_size` must be a number"))?;
        if !v.is_finite() {
            return Err(invalid("painter.brush.set", "`taper_tip_size` must be finite"));
        }
        ws.brush_taper_tip_size = (v as f32).clamp(0.0, 1.0);
    }
    if let Some(fade) = args.get("taper_opacity").and_then(Value::as_bool) {
        ws.brush_taper_opacity = fade;
    }
    Ok(())
}

pub fn handle_brush_toggle_eraser_mode(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    match ws.active_tool {
        PainterTool::Brush => ws.brush_eraser_mode = !ws.brush_eraser_mode,
        PainterTool::Eraser => {
            ws.active_tool = PainterTool::Brush;
            ws.last_brush_slot_tool = PainterTool::Brush;
            ws.brush_eraser_mode = false;
        }
        _ => {
            ws.active_tool = PainterTool::Brush;
            ws.last_brush_slot_tool = PainterTool::Brush;
            ws.brush_eraser_mode = true;
        }
    }
    Ok(json!({ "tool": ws.active_tool.id(), "eraser_mode": ws.brush_eraser_mode }))
}

fn apply_eraser_mode_arg(ws: &mut PainterState, args: &Value) {
    if let Some(em) = args.get("eraser_mode").and_then(Value::as_bool) {
        ws.brush_eraser_mode = em;
    }
    if args.get("toggle_eraser_mode").and_then(Value::as_bool) == Some(true) {
        ws.brush_eraser_mode = !ws.brush_eraser_mode;
    }
}

pub fn handle_brush_set(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(size) = args.get("size").and_then(Value::as_f64) {
        ws.brush_size = (size as f32).clamp(1.0, 1000.0);
    }
    if let Some(delta) = args.get("delta_size").and_then(Value::as_f64) {
        ws.brush_size = (ws.brush_size + delta as f32).clamp(1.0, 1000.0);
    }
    if let Some(scale) = args.get("scale_size").and_then(Value::as_f64) {
        let cur = ws.brush_size.max(1.0);
        let factor = scale as f32;
        let next =
            if factor >= 1.0 { (cur * factor).round().max(cur + 1.0) } else { (cur * factor).round().min(cur - 1.0) };
        ws.brush_size = next.clamp(1.0, 1000.0);
    }
    if let Some(hardness) = args.get("hardness").and_then(Value::as_f64) {
        ws.brush_hardness = (hardness as f32).clamp(0.0, 100.0);
    }
    if let Some(delta_h) = args.get("delta_hardness").and_then(Value::as_f64) {
        ws.brush_hardness = (ws.brush_hardness + delta_h as f32).clamp(0.0, 100.0);
    }
    if let Some(opacity) = args.get("opacity").and_then(Value::as_f64) {
        ws.brush_opacity = (opacity as f32).clamp(0.0, 100.0);
    }
    if let Some(delta_op) = args.get("delta_opacity").and_then(Value::as_f64) {
        ws.brush_opacity = (ws.brush_opacity + delta_op as f32).clamp(0.0, 100.0);
    }
    apply_eraser_mode_arg(ws, args);
    if let Some(flow) = args.get("flow").and_then(Value::as_f64) {
        ws.brush_flow = (flow as f32).clamp(1.0, 100.0);
    }
    if let Some(spacing) = args.get("spacing").and_then(Value::as_f64) {
        ws.brush_spacing = (spacing as f32).clamp(0.01, 5.0);
    }
    if let Some(raw_tip) = args.get("tip_shape").and_then(Value::as_str) {
        ws.brush_tip_shape = BrushTipShape::from_id(raw_tip)
            .ok_or_else(|| invalid("painter.brush.set", format!("unknown tip_shape `{raw_tip}`")))?;
    }
    if let Some(raw_mode) = args.get("blend_mode").and_then(Value::as_str) {
        ws.brush_blend_mode = BrushBlendMode::from_id(raw_mode)
            .ok_or_else(|| invalid("painter.brush.set", format!("unknown blend_mode `{raw_mode}`")))?;
    }
    apply_brush_dynamics_args(ws, args);
    apply_taper_args(ws, args)?;
    if let Some(v) = args.get("taper_enabled").and_then(Value::as_bool) {
        ws.brush_taper_enabled = v;
    }
    if let Some(v) = args.get("shape_dynamics_enabled").and_then(Value::as_bool) {
        ws.brush_shape_dynamics_enabled = v;
    }
    if let Some(v) = args.get("scattering_enabled").and_then(Value::as_bool) {
        ws.brush_scattering_enabled = v;
    }
    if let Some(v) = args.get("color_dynamics_enabled").and_then(Value::as_bool) {
        ws.brush_color_dynamics_enabled = v;
    }
    if let Some(v) = args.get("transfer_enabled").and_then(Value::as_bool) {
        ws.brush_transfer_enabled = v;
    }
    if let Some(v) = args.get("smoothing_enabled").and_then(Value::as_bool) {
        ws.brush_smoothing_enabled = v;
    }
    if let Some(fg) = args.get("color").and_then(parse_rgba) {
        ws.fg_color = fg;
    }
    let brush_param_keys = [
        "size",
        "delta_size",
        "hardness",
        "opacity",
        "delta_opacity",
        "flow",
        "spacing",
        "tip_shape",
        "blend_mode",
        "smoothing",
        "catch_up",
        "angle_deg",
        "angle",
        "roundness",
        "scatter",
        "size_jitter",
        "opacity_jitter",
        "angle_jitter",
        "taper_start",
        "taper_end",
        "taper_tip_size",
        "taper_opacity",
    ];
    if brush_param_keys.iter().any(|k| args.get(*k).is_some()) {
        ws.active_brush_preset_id = None;
    }
    let live_size = ws.brush_size;
    let live_hardness = ws.brush_hardness;
    if let Some(stroke) = ws.active_stroke.as_mut() {
        stroke.update_live_size_hardness(live_size, live_hardness);
    }
    if let Some(mask_stroke) = ws.active_mask_stroke.as_mut() {
        mask_stroke.update_live_size_hardness(live_size, live_hardness);
    }
    if let Some(layer_mask_stroke) = ws.active_layer_mask_stroke.as_mut() {
        layer_mask_stroke.update_live_size_hardness(live_size, live_hardness);
    }
    let out = json!({
        "size": ws.brush_size,
        "hardness": ws.brush_hardness,
        "opacity": ws.brush_opacity,
        "flow": ws.brush_flow,
        "spacing": ws.brush_spacing,
        "tip_shape": ws.brush_tip_shape.id(),
        "blend_mode": ws.brush_blend_mode.id(),
        "stabilizer_mode": ws.brush_stabilizer_mode.id(),
        "smoothing": ws.brush_smoothing,
        "stabilizer_distance": ws.brush_stabilizer_distance,
        "stabilizer_delay": ws.brush_stabilizer_delay,
        "catch_up": ws.brush_catch_up,
        "angle_deg": ws.brush_angle_deg,
        "roundness": ws.brush_roundness,
        "scatter": ws.brush_scatter,
        "size_jitter": ws.brush_size_jitter,
        "opacity_jitter": ws.brush_opacity_jitter,
        "angle_jitter": ws.brush_angle_jitter,
        "taper_start": ws.brush_taper_start,
        "taper_end": ws.brush_taper_end,
        "taper_tip_size": ws.brush_taper_tip_size,
        "taper_opacity": ws.brush_taper_opacity,
        "pressure_curve_gamma": ws.brush_pressure_curve_gamma,
        "pressure_size": ws.brush_pressure_size,
        "pressure_opacity": ws.brush_pressure_opacity,
        "tilt_angle": ws.brush_tilt_angle,
        "smudge_length": ws.brush_smudge_length,
        "smudge_color_rate": ws.brush_smudge_color_rate,
        "fg_color": [ws.fg_color.r, ws.fg_color.g, ws.fg_color.b, ws.fg_color.a],
    });
    let sync_vector_brush = (ws.active_tool == PainterTool::VectorBrush).then(|| resolve_brush_params(ws, &json!({})));
    if let Some(params) = sync_vector_brush {
        sync_active_vector_brush_params(session, params)?;
    }
    Ok(out)
}

fn sync_active_vector_brush_params(session: &mut Session, params: BrushParams) -> Result<()> {
    let updated = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
        {
            let doc_size = doc.size;
            let bounds = PixelRect::from_size(doc_size);
            if let Some(layer) = doc.layer_mut(lid)
                && !layer.locked
                && let crate::doc::LayerKind::Vector(ref mut data) = layer.kind
                && data.brush_stroke.is_some()
            {
                let old_dirty = crate::path_edit_handlers::vector_data_dirty_rect(data, doc_size);
                if let Some(ref mut bs) = data.brush_stroke {
                    bs.params = params;
                }
                data.rebuild_cache(bounds);
                let new_dirty = crate::path_edit_handlers::vector_data_dirty_rect(data, doc_size);
                let dirty = match (old_dirty, new_dirty) {
                    (Some(a), Some(b)) => Some(a.union(&b)),
                    (a, b) => a.or(b),
                };
                doc.touch();
                Some((doc.id, doc.revision, dirty))
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some((doc_id, rev, dirty)) = updated {
        session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    }
    Ok(())
}

pub fn handle_symmetry_set(session: &mut Session, args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if args.get("cycle").and_then(Value::as_bool).unwrap_or(false) {
        doc.symmetry_mode = doc.symmetry_mode.next_preset();
    } else if let Some(raw_mode) = args.get("mode").and_then(Value::as_str) {
        let segs = args.get("segments").and_then(Value::as_u64).map(|v| v.clamp(2, 16) as u8);
        doc.symmetry_mode = SymmetryMode::from_id(raw_mode, segs)
            .ok_or_else(|| invalid("painter.symmetry.set", format!("unknown symmetry mode `{raw_mode}`")))?;
    } else if let Some(segs) = args.get("segments").and_then(Value::as_u64) {
        doc.symmetry_mode = SymmetryMode::Radial { segments: segs.clamp(2, 16) as u8 };
    }
    if args.get("reset_center").and_then(Value::as_bool).unwrap_or(false) {
        doc.symmetry_center = None;
    } else {
        let cx = args.get("center_x").and_then(Value::as_f64);
        let cy = args.get("center_y").and_then(Value::as_f64);
        if cx.is_some() || cy.is_some() {
            let cur = doc.symmetry_center_px();
            doc.symmetry_center = Some([cx.unwrap_or(cur[0]), cy.unwrap_or(cur[1])]);
        }
    }
    if let Some(v) = args.get("locked").and_then(Value::as_bool) {
        doc.symmetry_locked = v;
    } else if args.get("toggle_lock").and_then(Value::as_bool).unwrap_or(false) {
        doc.symmetry_locked = !doc.symmetry_locked;
    }
    if let Some(v) = args.get("visible").and_then(Value::as_bool) {
        doc.symmetry_visible = v;
    } else if args.get("toggle_visible").and_then(Value::as_bool).unwrap_or(false) {
        doc.symmetry_visible = !doc.symmetry_visible;
    }
    let center = doc.symmetry_center_px();
    let segments = match doc.symmetry_mode {
        SymmetryMode::Radial { segments } => Some(segments),
        _ => None,
    };
    Ok(json!({
        "mode": doc.symmetry_mode.id(),
        "segments": segments,
        "center": center,
        "locked": doc.symmetry_locked,
        "visible": doc.symmetry_visible,
    }))
}

pub fn handle_brushes_select(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_str).ok_or_else(|| invalid("painter.brushes.select", "missing `id`"))?;
    let keep_size = args.get("keep_size").and_then(Value::as_bool).unwrap_or(false);
    let ws = session.slot_mut::<PainterState>()?;
    let preset = ws
        .brush_presets
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or_else(|| invalid("painter.brushes.select", format!("unknown brush preset `{id}`")))?;
    if ws.workflow.remember {
        crate::brush_workflow::remember(ws);
    }
    let preset = ws.workflow.tweaks.get(id).cloned().unwrap_or(preset);
    preset.apply_to_state(ws, keep_size);
    if !matches!(ws.active_tool, PainterTool::Brush | PainterTool::Eraser) {
        ws.active_tool = PainterTool::Brush;
    }
    Ok(json!({
        "id": preset.id,
        "name": preset.name,
        "size": ws.brush_size,
        "hardness": ws.brush_hardness,
        "tip_shape": ws.brush_tip_shape.id(),
        "blend_mode": ws.brush_blend_mode.id(),
        "taper_start": ws.brush_taper_start,
        "taper_end": ws.brush_taper_end,
        "taper_tip_size": ws.brush_taper_tip_size,
        "taper_opacity": ws.brush_taper_opacity,
    }))
}

pub fn handle_brushes_add(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let custom_idx = ws.brush_presets.iter().filter(|p| !p.builtin).count() + 1;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("Custom Brush {custom_idx} ({:.0}px)", ws.brush_size), str::to_string);
    let mut seq = custom_idx;
    let id = loop {
        let cand = format!("custom_{seq}");
        if ws.brush_presets.iter().all(|p| p.id != cand) {
            break cand;
        }
        seq += 1;
    };
    let preset = BrushPreset::capture_from_state(&id, &name, false, ws);
    ws.brush_presets.push(preset);
    ws.workflow.visit(&id);
    ws.active_brush_preset_id = Some(id.clone());
    Ok(json!({ "id": id, "name": name }))
}

pub fn handle_brushes_duplicate(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let src_id = args
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| ws.active_brush_preset_id.clone())
        .or_else(|| ws.brush_presets.first().map(|p| p.id.clone()))
        .ok_or_else(|| EngineError::Failed("no brush preset to duplicate".to_string()))?;
    let src = ws
        .brush_presets
        .iter()
        .find(|p| p.id == src_id)
        .cloned()
        .ok_or_else(|| EngineError::Failed(format!("brush preset `{src_id}` not found")))?;
    let mut seq = ws.brush_presets.iter().filter(|p| !p.builtin).count() + 1;
    let id = loop {
        let cand = format!("custom_{seq}");
        if ws.brush_presets.iter().all(|p| p.id != cand) {
            break cand;
        }
        seq += 1;
    };
    let mut copy = src;
    copy.id = id.clone();
    copy.name = format!("{} Copy", copy.name);
    copy.builtin = false;
    let name = copy.name.clone();
    copy.apply_to_state(ws, false);
    ws.brush_presets.push(copy);
    Ok(json!({ "id": id, "name": name }))
}

pub fn handle_brushes_delete(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_str).ok_or_else(|| invalid("painter.brushes.delete", "missing `id`"))?;
    let ws = session.slot_mut::<PainterState>()?;
    let Some(idx) = ws.brush_presets.iter().position(|p| p.id == id) else {
        return Err(EngineError::Failed(format!("brush preset `{id}` not found")));
    };
    if ws.brush_presets[idx].builtin {
        return Err(EngineError::Failed("cannot delete built-in brush preset".to_string()));
    }
    let active = crate::brush_workflow::current(ws) == Some(id);
    ws.brush_presets.remove(idx);
    ws.workflow.forget(id);
    if active {
        if let Some(first) = ws.brush_presets.first().cloned() {
            first.apply_to_state(ws, false);
        } else {
            ws.active_brush_preset_id = None;
        }
    }
    Ok(json!({ "deleted": id }))
}

pub fn handle_brushes_set_tag_filter(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let next = args
        .get("tag")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(|s| s.to_ascii_lowercase());
    ws.brush_tag_filter = next.clone();
    let count = ws.brush_presets.iter().filter(|p| ws.preset_matches_tag_filter(p)).count();
    Ok(json!({ "tag": next.unwrap_or_else(|| "all".to_string()), "count": count }))
}

pub fn handle_brushes_set_tags(session: &mut Session, args: &Value) -> Result<Value> {
    let id =
        args.get("id").and_then(Value::as_str).ok_or_else(|| invalid("painter.brushes.setTags", "missing `id`"))?;
    let tags: Vec<String> = args
        .get("tags")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("painter.brushes.setTags", "missing array `tags`"))?
        .iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let ws = session.slot_mut::<PainterState>()?;
    let Some(preset) = ws.brush_presets.iter_mut().find(|p| p.id == id) else {
        return Err(EngineError::Failed(format!("brush preset `{id}` not found")));
    };
    preset.tags = tags.clone();
    Ok(json!({ "id": id, "tags": tags }))
}

pub fn handle_brushes_reset(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.workflow = Default::default();
    ws.brush_presets = default_brush_presets();
    if let Some(first) = ws.brush_presets.first().cloned() {
        first.apply_to_state(ws, false);
    }
    Ok(json!({ "count": ws.brush_presets.len() }))
}
