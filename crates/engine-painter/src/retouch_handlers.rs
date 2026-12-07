//! Command handlers and registration for the retouch engine (`L2`, zero GUI).

use photon_cz_engine_core::registry::{CommandSpec, EnabledFn, RunFn, always_enabled};
use photon_cz_engine_core::{EngineError, Result, Session};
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
    Ok(StrokePoint {
        x,
        y,
        pressure: pressure_val.map_or(1.0, |p| (p as f32).clamp(0.0, 1.0)),
        pressure_present: pressure_val.is_some(),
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
                    "dodge_mode": { "type": "string", "enum": ["dodge", "burn"] },
                    "dodge_range": { "type": "string", "enum": ["shadows", "midtones", "highlights"] },
                    "dodge_exposure": { "type": "number", "minimum": 0.01, "maximum": 1.0 },
                    "dodge_protect_tones": { "type": "boolean" }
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

#[cfg(test)]
mod tests {
    use photon_cz_engine_core::registry::Install;
    use photon_cz_engine_core::{CommandInvocation, EngineError, Result, Session};
    use serde_json::json;

    use crate::doc::{LayerKind, PainterDocumentSlot};
    use crate::geom::PixelRect;
    use crate::retouch::{BlurBrushMode, HealMode, RetouchState, ToneMode, ToneRange, dodge_burn_rgb, rec601_luma};
    use crate::selection::SelectionMask;
    use crate::{PainterState, register};

    fn boot_session() -> Session {
        let mut install = Install::new();
        photon_cz_engine_ui::register(&mut install);
        register(&mut install);
        Session::from_install(install)
    }

    fn new_doc(session: &mut Session, w: u32, h: u32, bg: [u8; 4]) -> Result<()> {
        session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": w, "height": h, "title": "RetouchTest", "transparent": true }),
        ))?;
        if bg[3] > 0 {
            write_active_rect(session, PixelRect::new(0, 0, w as i32, h as i32), bg)?;
            record_baseline_history(session)?;
        }
        Ok(())
    }

    fn read_active_px(session: &Session, x: i32, y: i32) -> Result<[u8; 4]> {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let layer = doc.active_layer().ok_or_else(|| EngineError::Failed("no layer".into()))?;
        let LayerKind::Raster(surf) = &layer.kind else {
            return Err(EngineError::Failed("not raster".into()));
        };
        Ok(surf.read_pixel(x, y))
    }

    fn write_active_rect(session: &mut Session, rect: PixelRect, px: [u8; 4]) -> Result<()> {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
        let surf = doc.raster_surface_mut(id).map_err(EngineError::Failed)?;
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                surf.write_pixel(x, y, px);
            }
        }
        doc.touch();
        Ok(())
    }

    fn record_baseline_history(session: &mut Session) -> Result<()> {
        // Commit a no-op layer rename or opacity set so pixel edits written directly in test setup are snapshotted.
        let id = {
            let docs = session.slot::<PainterDocumentSlot>()?;
            docs.active_doc().and_then(|d| d.active_layer_id).unwrap_or(1)
        };
        session.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "id": id, "opacity": 1.0 })))?;
        Ok(())
    }

    #[test]
    fn clone_stamp_aligned_vs_non_aligned_and_single_step_undo_cancel() -> Result<()> {
        let mut session = boot_session();
        new_doc(&mut session, 128, 128, [0, 0, 0, 0])?;
        write_active_rect(&mut session, PixelRect::new(10, 10, 30, 30), [240, 40, 20, 255])?;
        write_active_rect(&mut session, PixelRect::new(30, 10, 50, 30), [20, 200, 60, 255])?;
        record_baseline_history(&mut session)?;

        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 10.0, "hardness": 100.0, "opacity": 100.0 }),
        ))?;

        // Without source, CloneStamp begin must fail gracefully.
        assert!(
            session
                .execute(CommandInvocation::new(
                    "painter.retouch.begin",
                    json!({ "x": 80.0, "y": 20.0, "tool": "clone_stamp" }),
                ))
                .is_err()
        );

        // Alt+Click sets source at red block (20, 20).
        session.execute(CommandInvocation::new("painter.retouch.set_source", json!({ "x": 20.0, "y": 20.0 })))?;
        let hist_before = session.history_entries().len();

        // Stroke 1 at (80, 20) -> locks offset (-60, 0).
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 80.0, "y": 20.0, "tool": "clone_stamp" }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.move", json!({ "x": 84.0, "y": 20.0 })))?;
        assert_eq!(session.history_entries().len(), hist_before);
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        assert_eq!(session.history_entries().len(), hist_before + 1);
        assert_eq!(read_active_px(&session, 80, 20)?, [240, 40, 20, 255]);

        // Aligned=true: Stroke 2 at (100, 20) uses locked offset (-60, 0) -> samples (40, 20) which is GREEN!
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 100.0, "y": 20.0, "tool": "clone_stamp" }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        assert_eq!(read_active_px(&session, 100, 20)?, [20, 200, 60, 255]);

        // Undo restores pre-Stroke-2 cleanly; Redo re-applies it.
        session.undo()?;
        assert_eq!(read_active_px(&session, 100, 20)?, [0, 0, 0, 0]);
        session.redo()?;
        assert_eq!(read_active_px(&session, 100, 20)?, [20, 200, 60, 255]);

        // Aligned=false: Stroke 3 at (100, 80) re-anchors from original source (20, 20) -> RED!
        session.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "clone_aligned": false })))?;
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 100.0, "y": 80.0, "tool": "clone_stamp" }),
        ))?;
        assert_eq!(read_active_px(&session, 100, 80)?, [240, 40, 20, 255]);

        // Cancel rolls back Stroke 3 without touching history.
        let hist_before_cancel = session.history_entries().len();
        session.execute(CommandInvocation::new("painter.retouch.cancel", json!({})))?;
        assert_eq!(session.history_entries().len(), hist_before_cancel);
        assert_eq!(read_active_px(&session, 100, 80)?, [0, 0, 0, 0]);
        Ok(())
    }

    #[test]
    fn clone_stamp_sample_all_reads_underlying_layer() -> Result<()> {
        let mut session = boot_session();
        new_doc(&mut session, 64, 64, [20, 120, 220, 255])?;
        session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Top" })))?;
        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 10.0, "hardness": 100.0, "opacity": 100.0 }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "clone_sample_all": true })))?;
        session.execute(CommandInvocation::new("painter.retouch.set_source", json!({ "x": 10.0, "y": 10.0 })))?;
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 40.0, "y": 40.0, "tool": "clone_stamp" }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        assert_eq!(read_active_px(&session, 40, 40)?, [20, 120, 220, 255]);
        Ok(())
    }

    #[test]
    fn spot_healing_removes_blemish_in_all_three_modes() -> Result<()> {
        for mode in ["content_aware", "proximity_match", "create_texture"] {
            let mut session = boot_session();
            new_doc(&mut session, 96, 96, [120, 150, 180, 255])?;
            // Place a bright red blemish at center (44..52, 44..52).
            write_active_rect(&mut session, PixelRect::new(44, 44, 52, 52), [250, 10, 10, 255])?;
            record_baseline_history(&mut session)?;

            session.execute(CommandInvocation::new(
                "painter.brush.set",
                json!({ "size": 16.0, "hardness": 100.0, "opacity": 100.0 }),
            ))?;
            session.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "heal_mode": mode })))?;
            session.execute(CommandInvocation::new(
                "painter.retouch.begin",
                json!({ "x": 48.0, "y": 48.0, "tool": "spot_healing" }),
            ))?;
            session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;

            let healed = read_active_px(&session, 48, 48)?;
            assert!(
                healed[0].abs_diff(120) <= 10 && healed[1].abs_diff(150) <= 10 && healed[2].abs_diff(180) <= 10,
                "mode {mode} failed to remove blemish: got {healed:?}"
            );

            // Single-step Undo restores blemish cleanly.
            session.undo()?;
            assert_eq!(read_active_px(&session, 48, 48)?, [250, 10, 10, 255]);
        }
        Ok(())
    }

    #[test]
    fn blur_sharpen_and_smudge_behave_without_transparent_fringes() -> Result<()> {
        // 1. Blur reduces checkerboard contrast and preserves opaque color next to transparency.
        let mut session = boot_session();
        new_doc(&mut session, 64, 64, [0, 0, 0, 0])?;
        {
            let docs = session.slot_mut::<PainterDocumentSlot>()?;
            let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
            let surf = doc.raster_surface_mut(1).map_err(EngineError::Failed)?;
            for y in 0..32 {
                for x in 0..64 {
                    let v = if (x + y) % 2 == 0 { 40 } else { 220 };
                    surf.write_pixel(x, y, [v, v, v, 255]);
                }
            }
            // Bottom half: opaque pure red on left (x < 32), transparent on right (x >= 32).
            for y in 32..64 {
                for x in 0..32 {
                    surf.write_pixel(x, y, [255, 0, 0, 255]);
                }
            }
        }
        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 16.0, "hardness": 100.0, "opacity": 100.0 }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.retouch.options.set",
            json!({ "blur_mode": "blur", "blur_strength": 1.0 }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 16.0, "y": 16.0, "tool": "blur" }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        let blurred_px = read_active_px(&session, 16, 16)?;
        assert!(blurred_px[0] > 70 && blurred_px[0] < 190, "expected blurred mid-grey, got {blurred_px:?}");

        // Blur across opaque-red/transparent boundary: green/blue stay 0 and red stays ~255 (no dark fringe).
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 32.0, "y": 48.0, "tool": "blur" }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        let edge_px = read_active_px(&session, 32, 48)?;
        assert!(edge_px[3] > 0 && edge_px[0] >= 250 && edge_px[1] == 0 && edge_px[2] == 0, "dark fringe: {edge_px:?}");

        // 2. Sharpen increases contrast along a soft ramp edge.
        let mut sharp_sess = boot_session();
        new_doc(&mut sharp_sess, 64, 64, [100, 100, 100, 255])?;
        write_active_rect(&mut sharp_sess, PixelRect::new(32, 0, 64, 64), [160, 160, 160, 255])?;
        sharp_sess.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 16.0, "hardness": 100.0, "opacity": 100.0 }),
        ))?;
        sharp_sess.execute(CommandInvocation::new(
            "painter.retouch.options.set",
            json!({ "blur_mode": "sharpen", "blur_strength": 1.0 }),
        ))?;
        sharp_sess.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 32.0, "y": 32.0, "tool": "blur" }),
        ))?;
        sharp_sess.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        let left_edge = read_active_px(&sharp_sess, 31, 32)?[0];
        let right_edge = read_active_px(&sharp_sess, 32, 32)?[0];
        assert!(left_edge < 100 && right_edge > 160, "expected sharpened step edge, got {left_edge}..{right_edge}");

        // 3. Smudge carries color into neighboring pixels & finger painting seeds from fg_color.
        let mut smudge_sess = boot_session();
        new_doc(&mut smudge_sess, 64, 64, [0, 0, 0, 0])?;
        write_active_rect(&mut smudge_sess, PixelRect::new(8, 20, 24, 44), [250, 20, 20, 255])?;
        smudge_sess.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 12.0, "hardness": 100.0, "opacity": 100.0, "spacing": 0.25 }),
        ))?;
        smudge_sess.execute(CommandInvocation::new(
            "painter.retouch.options.set",
            json!({ "blur_mode": "smudge", "blur_strength": 0.85, "smudge_finger_painting": false }),
        ))?;
        smudge_sess.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 16.0, "y": 32.0, "tool": "blur" }),
        ))?;
        smudge_sess.execute(CommandInvocation::new("painter.retouch.move", json!({ "x": 32.0, "y": 32.0 })))?;
        smudge_sess.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        let carried = read_active_px(&smudge_sess, 30, 32)?;
        assert!(carried[3] > 30 && carried[0] > 230 && carried[1] < 35, "smudge carried: {carried:?}");

        // Finger painting seeds empty canvas with fg_color.
        smudge_sess.execute(CommandInvocation::new("painter.brush.set", json!({ "color": [30, 210, 90, 255] })))?;
        smudge_sess.execute(CommandInvocation::new(
            "painter.retouch.options.set",
            json!({ "blur_mode": "smudge", "blur_strength": 0.9, "smudge_finger_painting": true }),
        ))?;
        smudge_sess.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 50.0, "y": 12.0, "tool": "blur" }),
        ))?;
        smudge_sess.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        let finger = read_active_px(&smudge_sess, 50, 12)?;
        assert!(finger[3] > 150 && finger[1] > 190, "finger painting failed: {finger:?}");
        Ok(())
    }

    #[test]
    fn dodge_and_burn_cap_within_one_stroke_and_respect_selection() -> Result<()> {
        let mut session = boot_session();
        new_doc(&mut session, 64, 64, [128, 128, 128, 255])?;
        // Restrict selection to x in [20, 44).
        {
            let docs = session.slot_mut::<PainterDocumentSlot>()?;
            let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
            doc.selection = Some(SelectionMask::rect(PixelRect::new(20, 20, 44, 44), doc.size));
        }
        record_baseline_history(&mut session)?;

        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 24.0, "hardness": 100.0, "opacity": 100.0, "flow": 100.0, "spacing": 0.25 }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.retouch.options.set",
            json!({
                "dodge_mode": "dodge",
                "dodge_range": "midtones",
                "dodge_exposure": 0.5,
                "dodge_protect_tones": true
            }),
        ))?;

        // Back-and-forth overlapping passes in ONE stroke must NOT compound past single-pass dodge.
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 32.0, "y": 32.0, "tool": "dodge" }),
        ))?;
        let after_one_dab = read_active_px(&session, 32, 32)?[0];
        session.execute(CommandInvocation::new(
            "painter.retouch.move",
            json!({ "points": [{ "x": 22.0, "y": 32.0 }, { "x": 42.0, "y": 32.0 }, { "x": 32.0, "y": 32.0 }] }),
        ))?;
        let after_drag = read_active_px(&session, 32, 32)?[0];
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;

        assert!(after_one_dab > 145, "dodge should lighten midgrey, got {after_one_dab}");
        assert_eq!(after_one_dab, after_drag, "single stroke must not compound over itself");
        // Selection clipping: x=16 is within brush radius of (22, 32) but outside selection!
        assert_eq!(read_active_px(&session, 16, 32)?, [128, 128, 128, 255]);

        // Burn darkens back down cleanly.
        session.execute(CommandInvocation::new(
            "painter.retouch.options.set",
            json!({ "dodge_mode": "burn", "dodge_range": "midtones", "dodge_exposure": 0.8 }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 32.0, "y": 32.0, "tool": "dodge" }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        let after_burn = read_active_px(&session, 32, 32)?[0];
        assert!(after_burn < after_drag, "burn should darken, got {after_burn} vs {after_drag}");

        // Protect Tones keeps hue ratio on saturated warm color.
        let src = [0.6f32, 0.3, 0.2];
        let dodged = dodge_burn_rgb(src, 0.7, ToneRange::Midtones, false, true);
        assert!(rec601_luma(dodged) > rec601_luma(src));
        assert!((dodged[0] / dodged[1] - src[0] / src[1]).abs() < 0.05);
        Ok(())
    }

    #[test]
    fn options_set_updates_retouch_slot_and_tool_resolution() -> Result<()> {
        let mut session = boot_session();
        session.execute(CommandInvocation::new(
            "painter.retouch.options.set",
            json!({
                "clone_aligned": false,
                "clone_sample_all": true,
                "heal_mode": "proximity_match",
                "heal_sample_all": true,
                "blur_mode": "smudge",
                "blur_strength": 0.75,
                "blur_sample_all": true,
                "smudge_finger_painting": true,
                "dodge_mode": "burn",
                "dodge_range": "highlights",
                "dodge_exposure": 0.35,
                "dodge_protect_tones": false
            }),
        ))?;
        let state = session.slot::<RetouchState>()?;
        assert!(!state.clone_aligned);
        assert!(state.clone_sample_all);
        assert_eq!(state.heal_mode, HealMode::ProximityMatch);
        assert!(state.heal_sample_all);
        assert_eq!(state.blur_mode, BlurBrushMode::Smudge);
        assert!((state.blur_strength - 0.75).abs() < 1e-5);
        assert!(state.blur_sample_all);
        assert!(state.smudge_finger_painting);
        assert_eq!(state.dodge_mode, ToneMode::Burn);
        assert_eq!(state.dodge_range, ToneRange::Highlights);
        assert!((state.dodge_exposure - 0.35).abs() < 1e-5);
        assert!(!state.dodge_protect_tones);

        // Selecting active_tool = Dodge allows retouch.begin without explicit `tool` param.
        new_doc(&mut session, 32, 32, [120, 120, 120, 255])?;
        session.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "dodge" })))?;
        assert_eq!(session.slot::<PainterState>()?.active_tool.id(), "dodge");
        session.execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 16.0, "y": 16.0 })))?;
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
        Ok(())
    }
}
