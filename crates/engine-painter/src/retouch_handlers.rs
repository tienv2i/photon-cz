//! Command handlers and registration for the retouch engine (`L2`, zero GUI).

use photon_painter_engine_core::registry::{CommandSpec, EnabledFn, RunFn, always_enabled};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::geom::PixelRect;
use crate::paint::{BrushParams, StrokePoint};
use crate::paint_handlers::parse_rgba;
use crate::retouch::{
    ActiveRetouchSession, BlurBrushMode, HealMode, RetouchState, RetouchStrokeConfig, RetouchToolKind, ToneMode,
    ToneRange,
};
use crate::tools::PainterState;

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn has_active_doc(s: &Session) -> std::result::Result<(), String> {
    if s.slot::<PainterDocumentSlot>().is_ok_and(|d| d.active_doc().is_some()) {
        Ok(())
    } else {
        Err("no active painter document".to_string())
    }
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

fn dirty_json(rect: PixelRect) -> Value {
    json!({ "x0": rect.x0, "y0": rect.y0, "x1": rect.x1, "y1": rect.y1 })
}

fn parse_point_value(v: &Value, cmd: &str) -> Result<StrokePoint> {
    let x = v.get("x").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "missing numeric `x`"))?;
    let y = v.get("y").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "missing numeric `y`"))?;
    let pressure_val = v.get("pressure").and_then(Value::as_f64);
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

fn parse_points_arg(args: &Value, cmd: &str) -> Result<Vec<StrokePoint>> {
    if let Some(arr) = args.get("points").and_then(Value::as_array) {
        let mut pts = Vec::with_capacity(arr.len());
        for item in arr {
            pts.push(parse_point_value(item, cmd)?);
        }
        return Ok(pts);
    }
    Ok(vec![parse_point_value(args, cmd)?])
}

fn parse_vec2(val: &Value) -> Option<[f32; 2]> {
    let arr = val.as_array()?;
    let x = arr.first()?.as_f64()? as f32;
    let y = arr.get(1)?.as_f64()? as f32;
    (x.is_finite() && y.is_finite()).then_some([x, y])
}

fn resolve_retouch_brush(ws: &PainterState, args: &Value) -> BrushParams {
    BrushParams {
        size: args.get("size").and_then(Value::as_f64).map_or(ws.brush_size, |v| v as f32),
        hardness: args.get("hardness").and_then(Value::as_f64).map_or(ws.brush_hardness / 100.0, |v| v as f32),
        opacity: args.get("opacity").and_then(Value::as_f64).map_or(ws.brush_opacity / 100.0, |v| v as f32),
        flow: args.get("flow").and_then(Value::as_f64).map_or(ws.brush_flow / 100.0, |v| v as f32),
        spacing: args.get("spacing").and_then(Value::as_f64).map_or(ws.brush_spacing, |v| v as f32),
        color: args.get("color").and_then(parse_rgba).unwrap_or(ws.fg_color),
        erase: false,
        ..BrushParams::default()
    }
    .clamped()
}

fn resolve_retouch_tool(ws: &PainterState, args: &Value, cmd: &str) -> Result<RetouchToolKind> {
    if let Some(raw) = args.get("tool").and_then(Value::as_str) {
        return RetouchToolKind::from_id(raw).ok_or_else(|| invalid(cmd, format!("unknown retouch tool `{raw}`")));
    }
    RetouchToolKind::from_painter_tool(ws.active_tool)
        .ok_or_else(|| invalid(cmd, format!("active tool `{}` is not a retouch tool", ws.active_tool.id())))
}

fn options_json(state: &RetouchState) -> Value {
    json!({
        "clone_source": state.clone_source,
        "clone_aligned": state.clone_aligned,
        "clone_locked_offset": state.clone_locked_offset,
        "clone_sample_all": state.clone_sample_all,
        "heal_mode": state.heal_mode.id(),
        "heal_sample_all": state.heal_sample_all,
        "blur_mode": state.blur_mode.id(),
        "blur_strength": state.blur_strength,
        "blur_sample_all": state.blur_sample_all,
        "smudge_finger_painting": state.smudge_finger_painting,
        "dodge_mode": state.dodge_mode.id(),
        "dodge_range": state.dodge_range.id(),
        "dodge_exposure": state.dodge_exposure,
        "dodge_protect_tones": state.dodge_protect_tones,
        "sponge_mode": state.sponge_mode.id(),
    })
}

/// Sets the Alt+Click Clone Stamp source anchor (`painter.retouch.set_source`).
pub fn handle_retouch_set_source(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.retouch.set_source";
    let x = args.get("x").and_then(Value::as_f64).ok_or_else(|| invalid(CMD, "missing numeric `x`"))? as f32;
    let y = args.get("y").and_then(Value::as_f64).ok_or_else(|| invalid(CMD, "missing numeric `y`"))? as f32;
    if !x.is_finite() || !y.is_finite() {
        return Err(invalid(CMD, "`x` and `y` must be finite numbers"));
    }
    let state = session.slot_mut::<RetouchState>()?;
    state.set_clone_source(x, y);
    Ok(json!({
        "source": [x, y],
        "aligned": state.clone_aligned,
    }))
}

/// Updates any subset of retouch tool options (`painter.retouch.options.set`).
pub fn handle_retouch_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.retouch.options.set";
    let state = session.slot_mut::<RetouchState>()?;
    apply_clone_and_heal_options(state, args, CMD)?;
    apply_blur_and_dodge_options(state, args, CMD)?;
    Ok(options_json(state))
}

fn apply_clone_and_heal_options(state: &mut RetouchState, args: &Value, cmd: &str) -> Result<()> {
    if let Some(aligned) = args.get("clone_aligned").and_then(Value::as_bool) {
        state.clone_aligned = aligned;
        if !aligned {
            state.clone_locked_offset = None;
        }
    }
    if let Some(all) = args.get("clone_sample_all").and_then(Value::as_bool) {
        state.clone_sample_all = all;
    }
    if let Some(raw_mode) = args.get("heal_mode").and_then(Value::as_str) {
        state.heal_mode =
            HealMode::from_id(raw_mode).ok_or_else(|| invalid(cmd, format!("unknown heal_mode `{raw_mode}`")))?;
    }
    if let Some(all) = args.get("heal_sample_all").and_then(Value::as_bool) {
        state.heal_sample_all = all;
    }
    Ok(())
}

fn apply_blur_and_dodge_options(state: &mut RetouchState, args: &Value, cmd: &str) -> Result<()> {
    if let Some(raw_mode) = args.get("blur_mode").and_then(Value::as_str) {
        state.blur_mode =
            BlurBrushMode::from_id(raw_mode).ok_or_else(|| invalid(cmd, format!("unknown blur_mode `{raw_mode}`")))?;
    }
    if let Some(strength) = args.get("blur_strength").and_then(Value::as_f64)
        && strength.is_finite()
    {
        state.blur_strength = (strength as f32).clamp(0.01, 1.0);
    }
    if let Some(all) = args.get("blur_sample_all").and_then(Value::as_bool) {
        state.blur_sample_all = all;
    }
    if let Some(fp) = args.get("smudge_finger_painting").and_then(Value::as_bool) {
        state.smudge_finger_painting = fp;
    }
    if let Some(raw_mode) = args.get("dodge_mode").and_then(Value::as_str) {
        state.dodge_mode =
            ToneMode::from_id(raw_mode).ok_or_else(|| invalid(cmd, format!("unknown dodge_mode `{raw_mode}`")))?;
    }
    if let Some(raw_range) = args.get("dodge_range").and_then(Value::as_str) {
        state.dodge_range =
            ToneRange::from_id(raw_range).ok_or_else(|| invalid(cmd, format!("unknown dodge_range `{raw_range}`")))?;
    }
    if let Some(exposure) = args.get("dodge_exposure").and_then(Value::as_f64)
        && exposure.is_finite()
    {
        state.dodge_exposure = (exposure as f32).clamp(0.01, 1.0);
    }
    if let Some(protect) = args.get("dodge_protect_tones").and_then(Value::as_bool) {
        state.dodge_protect_tones = protect;
    }
    if let Some(raw) = args.get("sponge_mode").and_then(Value::as_str) {
        state.sponge_mode = crate::retouch::SpongeMode::from_id(raw)
            .ok_or_else(|| invalid("painter.retouch.options.set", format!("unknown sponge_mode `{raw}`")))?;
    }
    Ok(())
}

/// Begins a live interactive retouch stroke (`painter.retouch.begin`, non-undoable).
pub fn handle_retouch_begin(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.retouch.begin";
    let pt = parse_point_value(args, CMD)?;
    let (doc_id, layer_id) = active_doc_and_layer(session)?;
    cancel_orphaned_retouch(session);

    let (brush, tool) = {
        let ws = session.slot::<PainterState>()?;
        (resolve_retouch_brush(ws, args), resolve_retouch_tool(ws, args, CMD)?)
    };

    let explicit_source = args.get("source").and_then(parse_vec2);
    let explicit_offset = args.get("offset").and_then(parse_vec2);

    let config = {
        let retouch = session.slot_mut::<RetouchState>()?;
        let offset = if tool == RetouchToolKind::CloneStamp {
            retouch
                .resolve_clone_offset(pt.x as f32, pt.y as f32, explicit_source, explicit_offset)
                .map_err(EngineError::Failed)?
        } else {
            [0.0, 0.0]
        };
        RetouchStrokeConfig::from_state(retouch, tool, brush, offset)
    };

    let (mut active, dirty, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let snapshot_doc = doc.clone();
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
        let mut active = ActiveRetouchSession::begin(&snapshot_doc, layer_id, config, surf);
        let dirty = active.push_points(&[pt], surf);
        if !dirty.is_empty() {
            doc.touch();
        }
        (active, dirty, doc.revision)
    };

    let dabs = active.dab_count;
    active.dirty |= !dirty.is_empty();
    let ws = session.slot_mut::<PainterState>()?;
    record_dirty(ws, doc_id, revision, dirty);
    session.slot_mut::<RetouchState>()?.active = Some(active);

    Ok(json!({
        "layer_id": layer_id,
        "tool": tool.id(),
        "dabs": dabs,
        "dirty": dirty_json(dirty),
    }))
}

/// Extends an in-progress interactive retouch stroke (`painter.retouch.move`, non-undoable).
pub fn handle_retouch_move(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.retouch.move";
    let pts = parse_points_arg(args, CMD)?;
    let mut active = session
        .slot_mut::<RetouchState>()?
        .active
        .take()
        .ok_or_else(|| EngineError::Failed("no active retouch stroke in progress".to_string()))?;

    let result = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs
            .active_doc_mut()
            .filter(|d| d.id == active.doc_id)
            .ok_or_else(|| EngineError::Failed("active retouch document closed".to_string()))?;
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
            active.dirty |= !dirty.is_empty();
            let ws = session.slot_mut::<PainterState>()?;
            record_dirty(ws, doc_id, revision, dirty);
            session.slot_mut::<RetouchState>()?.active = Some(active);
            Ok(json!({ "dabs": dabs, "dirty": dirty_json(dirty) }))
        }
        Err(err) => {
            session.slot_mut::<RetouchState>()?.active = Some(active);
            Err(err)
        }
    }
}

/// Commits an in-progress retouch stroke as a single undoable history step (`painter.retouch.end`).
pub fn handle_retouch_end(session: &mut Session, _args: &Value) -> Result<Value> {
    let active = session
        .slot_mut::<RetouchState>()?
        .active
        .take()
        .ok_or_else(|| EngineError::Failed("no active retouch stroke to commit".to_string()))?;

    if active.dirty {
        let rev = {
            let docs = session.slot_mut::<PainterDocumentSlot>()?;
            if let Some(doc) = docs.active_doc_mut().filter(|d| d.id == active.doc_id) {
                doc.touch();
                Some((doc.id, doc.revision))
            } else {
                None
            }
        };
        if let Some((doc_id, revision)) = rev {
            let ws = session.slot_mut::<PainterState>()?;
            record_dirty(ws, doc_id, revision, active.dirty_bounds);
        }
    }

    Ok(json!({
        "doc_id": active.doc_id,
        "layer_id": active.layer_id,
        "tool": active.config.tool.id(),
        "dabs": active.dab_count,
        "dirty": dirty_json(active.dirty_bounds),
    }))
}

/// Rolls back an in-progress retouch stroke via `pre_tiles` without recording history (`painter.retouch.cancel`).
pub fn handle_retouch_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let cancelled = cancel_orphaned_retouch(session);
    Ok(json!({ "cancelled": cancelled }))
}

fn cancel_orphaned_retouch(session: &mut Session) -> bool {
    let Ok(retouch) = session.slot_mut::<RetouchState>() else {
        return false;
    };
    let Some(active) = retouch.active.take() else {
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
        if let Ok(ws) = session.slot_mut::<PainterState>() {
            record_dirty(ws, doc_id, rev, active.dirty_bounds);
        }
        return true;
    }
    false
}

fn retouch_cmd(
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    params_schema: Value,
    enabled: EnabledFn,
    run: RunFn,
    undoable: bool,
) -> CommandSpec {
    CommandSpec { id, label, summary, params_schema, enabled, run, journal: true, undoable }
}

/// Builds all retouch [`CommandSpec`] definitions for registration in `commands::build_painter_commands`.
pub(crate) fn build_retouch_commands() -> Vec<CommandSpec> {
    vec![
        retouch_cmd(
            "painter.retouch.set_source",
            "Set Clone Source",
            "Set the Clone Stamp Alt+Click source anchor point",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" }
                }
            }),
            has_active_doc,
            handle_retouch_set_source,
            false,
        ),
        retouch_cmd(
            "painter.retouch.options.set",
            "Set Retouch Options",
            "Configure Clone Stamp, Spot Healing, Blur/Sharpen/Smudge, and Dodge/Burn options",
            json!({
                "type": "object",
                "properties": {
                    "clone_aligned": { "type": "boolean" },
                    "clone_sample_all": { "type": "boolean" },
                    "heal_mode": { "type": "string", "enum": ["content_aware", "proximity_match", "create_texture"] },
                    "heal_sample_all": { "type": "boolean" },
                    "blur_mode": { "type": "string", "enum": ["blur", "sharpen", "smudge"] },
                    "blur_strength": { "type": "number", "minimum": 0.01, "maximum": 1.0 },
                    "blur_sample_all": { "type": "boolean" },
                    "smudge_finger_painting": { "type": "boolean" },
                    "dodge_mode": { "type": "string", "enum": ["dodge", "burn", "sponge"] },
                    "dodge_range": { "type": "string", "enum": ["shadows", "midtones", "highlights"] },
                    "dodge_exposure": { "type": "number", "minimum": 0.01, "maximum": 1.0 },
                    "dodge_protect_tones": { "type": "boolean" },
                    "sponge_mode": { "type": "string", "enum": ["desaturate", "saturate"] }
                }
            }),
            always_enabled,
            handle_retouch_options_set,
            false,
        ),
        retouch_cmd(
            "painter.retouch.begin",
            "Begin Retouch Stroke",
            "Start a live Clone Stamp, Spot Healing, Blur/Sharpen/Smudge, or Dodge/Burn stroke",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "tool": { "type": "string", "enum": ["clone_stamp", "spot_healing", "blur", "dodge"] },
                    "pressure": { "type": "number", "minimum": 0.0, "maximum": 1.0 }
                }
            }),
            has_active_doc,
            handle_retouch_begin,
            false,
        ),
        retouch_cmd(
            "painter.retouch.move",
            "Extend Retouch Stroke",
            "Extend active retouch stroke across pointer coordinates",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "pressure": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "points": { "type": "array" }
                }
            }),
            has_active_doc,
            handle_retouch_move,
            false,
        ),
        retouch_cmd(
            "painter.retouch.end",
            "Commit Retouch Stroke",
            "Commit active retouch stroke as a single Undo step",
            json!({ "type": "object" }),
            has_active_doc,
            handle_retouch_end,
            true,
        ),
        retouch_cmd(
            "painter.retouch.cancel",
            "Cancel Retouch Stroke",
            "Roll back active retouch stroke restoring pre-stroke tiles",
            json!({ "type": "object" }),
            has_active_doc,
            handle_retouch_cancel,
            false,
        ),
    ]
}
