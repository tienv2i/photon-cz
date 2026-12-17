//! Command handlers for `painter.gradient.set` and `painter.tool.gradient` (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::gradient::{
    AlphaStop, GradientKind, GradientMethod, GradientParams, GradientPreset, GradientStop, GradientToolMode, StopColor,
    apply_gradient_surface,
};
use crate::paint::BrushBlendMode;
use crate::paint_handlers::{dirty_json, parse_rgba};
use crate::tools::PainterState;

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn parse_color_stops(val: &Value, cmd: &str) -> Result<Vec<GradientStop>> {
    let arr = val.as_array().ok_or_else(|| invalid(cmd, "`stops` must be an array"))?;
    if arr.len() < 2 {
        return Err(invalid(cmd, "`stops` must contain at least 2 stops"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let pos = item.get("pos").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "stop missing `pos`"))? as f32;
        let midpoint = item.get("midpoint").and_then(Value::as_f64).map_or(0.5, |m| m as f32).clamp(0.05, 0.95);
        let color = match item.get("color") {
            Some(Value::String(s)) if s.eq_ignore_ascii_case("foreground") || s.eq_ignore_ascii_case("fg") => {
                StopColor::Foreground
            }
            Some(Value::String(s)) if s.eq_ignore_ascii_case("background") || s.eq_ignore_ascii_case("bg") => {
                StopColor::Background
            }
            Some(v) => {
                if let Some(rgba) = parse_rgba(v) {
                    StopColor::Fixed(rgba)
                } else if let Ok(sc) = serde_json::from_value::<StopColor>(v.clone()) {
                    sc
                } else {
                    return Err(invalid(cmd, "invalid stop `color`"));
                }
            }
            None => return Err(invalid(cmd, "stop missing `color`")),
        };
        out.push(GradientStop { pos: pos.clamp(0.0, 1.0), color, midpoint });
    }
    out.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    Ok(out)
}

fn parse_alpha_stops(val: &Value, cmd: &str) -> Result<Vec<AlphaStop>> {
    let arr = val.as_array().ok_or_else(|| invalid(cmd, "`alpha_stops` must be an array"))?;
    if arr.len() < 2 {
        return Err(invalid(cmd, "`alpha_stops` must contain at least 2 stops"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let pos =
            item.get("pos").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "alpha stop missing `pos`"))? as f32;
        let alpha =
            item.get("alpha").and_then(Value::as_f64).ok_or_else(|| invalid(cmd, "alpha stop missing `alpha`"))? as f32;
        let midpoint = item.get("midpoint").and_then(Value::as_f64).map_or(0.5, |m| m as f32).clamp(0.05, 0.95);
        out.push(AlphaStop { pos: pos.clamp(0.0, 1.0), alpha: alpha.clamp(0.0, 1.0), midpoint });
    }
    out.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    Ok(out)
}

pub fn handle_gradient_set(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(raw_kind) = args.get("kind").and_then(Value::as_str) {
        ws.gradient_kind = GradientKind::from_id(raw_kind)
            .ok_or_else(|| invalid("painter.gradient.set", format!("unknown gradient kind `{raw_kind}`")))?;
    }
    if let Some(raw_mode) = args.get("mode").and_then(Value::as_str) {
        ws.gradient_mode = GradientToolMode::from_id(raw_mode)
            .ok_or_else(|| invalid("painter.gradient.set", format!("unknown gradient mode `{raw_mode}`")))?;
    }
    if let Some(raw_preset) = args.get("preset").and_then(Value::as_str) {
        if let Some(def) = ws.gradient_presets.iter().find(|p| p.id == raw_preset).cloned() {
            def.apply_to_state(ws);
        } else if let Some(legacy) = GradientPreset::from_id(raw_preset) {
            ws.gradient_preset = legacy;
            let (stops, alpha_stops) = legacy.default_stops();
            ws.gradient_stops = stops;
            ws.gradient_alpha_stops = alpha_stops;
            ws.active_gradient_preset_id = Some(legacy.id().to_string());
        } else {
            return Err(invalid("painter.gradient.set", format!("unknown gradient preset `{raw_preset}`")));
        }
    }
    if let Some(stops_val) = args.get("stops") {
        ws.gradient_stops = parse_color_stops(stops_val, "painter.gradient.set")?;
        ws.active_gradient_preset_id = None;
    }
    if let Some(alpha_val) = args.get("alpha_stops") {
        ws.gradient_alpha_stops = parse_alpha_stops(alpha_val, "painter.gradient.set")?;
        ws.active_gradient_preset_id = None;
    }
    if let Some(rev) = args.get("reverse").and_then(Value::as_bool) {
        ws.gradient_reverse = rev;
    }
    if let Some(op) = args.get("opacity").and_then(Value::as_f64) {
        ws.gradient_opacity = (op as f32).clamp(1.0, 100.0);
    }
    if let Some(dither) = args.get("dither").and_then(Value::as_bool) {
        ws.gradient_dither = dither;
    }
    if let Some(transparency) = args.get("transparency").and_then(Value::as_bool) {
        ws.gradient_transparency = transparency;
    }
    if let Some(raw_method) = args.get("method").and_then(Value::as_str) {
        ws.gradient_method = GradientMethod::from_id(raw_method)
            .ok_or_else(|| invalid("painter.gradient.set", format!("unknown gradient method `{raw_method}`")))?;
    }
    if let Some(raw_blend) = args.get("blend_mode").and_then(Value::as_str) {
        ws.gradient_blend_mode = BrushBlendMode::from_id(raw_blend)
            .ok_or_else(|| invalid("painter.gradient.set", format!("unknown blend_mode `{raw_blend}`")))?;
    }
    Ok(json!({
        "kind": ws.gradient_kind.id(),
        "mode": ws.gradient_mode.id(),
        "preset": ws.active_gradient_preset_id.as_deref().unwrap_or(ws.gradient_preset.id()),
        "reverse": ws.gradient_reverse,
        "opacity": ws.gradient_opacity,
        "dither": ws.gradient_dither,
        "transparency": ws.gradient_transparency,
        "method": ws.gradient_method.id(),
        "blend_mode": ws.gradient_blend_mode.id(),
        "stops": ws.gradient_stops.len(),
    }))
}

fn resolve_gradient_stops(ws: &PainterState, args: &Value) -> Result<(Vec<GradientStop>, Vec<AlphaStop>)> {
    if let Some(stops_val) = args.get("stops") {
        let stops = parse_color_stops(stops_val, "painter.tool.gradient")?;
        let alpha_stops = match args.get("alpha_stops") {
            Some(v) => parse_alpha_stops(v, "painter.tool.gradient")?,
            None => ws.gradient_alpha_stops.clone(),
        };
        return Ok((stops, alpha_stops));
    }
    let explicit_start = args.get("start_color").and_then(parse_rgba);
    let explicit_end = args.get("end_color").and_then(parse_rgba);
    if explicit_start.is_some() || explicit_end.is_some() {
        let preset =
            args.get("preset").and_then(Value::as_str).and_then(GradientPreset::from_id).unwrap_or(ws.gradient_preset);
        let (def_s, def_e) = preset.endpoints(ws.fg_color, ws.bg_color);
        let s = explicit_start.unwrap_or(def_s);
        let e = explicit_end.unwrap_or(def_e);
        return Ok((
            vec![GradientStop::fixed(0.0, s), GradientStop::fixed(1.0, e)],
            vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)],
        ));
    }
    if let Some(raw_preset) = args.get("preset").and_then(Value::as_str) {
        if let Some(def) = ws.gradient_presets.iter().find(|p| p.id == raw_preset) {
            return Ok((def.stops.clone(), def.alpha_stops.clone()));
        }
        if let Some(legacy) = GradientPreset::from_id(raw_preset) {
            return Ok(legacy.default_stops());
        }
    }
    let alpha_stops = match args.get("alpha_stops") {
        Some(v) => parse_alpha_stops(v, "painter.tool.gradient")?,
        None => ws.gradient_alpha_stops.clone(),
    };
    Ok((ws.gradient_stops.clone(), alpha_stops))
}

pub fn handle_tool_gradient(session: &mut Session, args: &Value) -> Result<Value> {
    let x0 = args.get("x0").and_then(Value::as_f64).ok_or_else(|| invalid("painter.tool.gradient", "missing `x0`"))?;
    let y0 = args.get("y0").and_then(Value::as_f64).ok_or_else(|| invalid("painter.tool.gradient", "missing `y0`"))?;
    let x1 = args.get("x1").and_then(Value::as_f64).ok_or_else(|| invalid("painter.tool.gradient", "missing `x1`"))?;
    let y1 = args.get("y1").and_then(Value::as_f64).ok_or_else(|| invalid("painter.tool.gradient", "missing `y1`"))?;

    let (doc_id, layer_id) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer selected".to_string()))?;
        (doc.id, lid)
    };

    let (kind, mut stops, alpha_stops, mut fg, mut bg, reverse, opacity, dither, transparency, method, blend_mode) = {
        let ws = session.slot::<PainterState>()?;
        let kind = args.get("kind").and_then(Value::as_str).and_then(GradientKind::from_id).unwrap_or(ws.gradient_kind);
        let (stops, alpha_stops) = resolve_gradient_stops(ws, args)?;
        let reverse = args.get("reverse").and_then(Value::as_bool).unwrap_or(ws.gradient_reverse);
        let opacity = args
            .get("opacity")
            .and_then(Value::as_f64)
            .map_or(ws.gradient_opacity / 100.0, |v| (v as f32 / 100.0).clamp(0.01, 1.0));
        let dither = args.get("dither").and_then(Value::as_bool).unwrap_or(ws.gradient_dither);
        let transparency = args.get("transparency").and_then(Value::as_bool).unwrap_or(ws.gradient_transparency);
        let method =
            args.get("method").and_then(Value::as_str).and_then(GradientMethod::from_id).unwrap_or(ws.gradient_method);
        let blend_mode = args
            .get("blend_mode")
            .and_then(Value::as_str)
            .and_then(BrushBlendMode::from_id)
            .unwrap_or(ws.gradient_blend_mode);
        (kind, stops, alpha_stops, ws.fg_color, ws.bg_color, reverse, opacity, dither, transparency, method, blend_mode)
    };

    if let Some(mode) = session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.color_mode) {
        fg = crate::color_mode_ops::constrain_rgba_for_mode(fg, mode);
        bg = crate::color_mode_ops::constrain_rgba_for_mode(bg, mode);
        for s in &mut stops {
            if let StopColor::Fixed(c) = &mut s.color {
                *c = crate::color_mode_ops::constrain_rgba_for_mode(*c, mode);
            }
        }
    }

    let (dirty, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let mask = doc.selection.clone();
        let lock_alpha = doc.layer(layer_id).is_some_and(|l| l.lock_alpha);
        let channel_mask = doc.channel_write_mask();
        let grad_params = GradientParams {
            x0,
            y0,
            x1,
            y1,
            kind,
            stops,
            alpha_stops,
            fg,
            bg,
            reverse,
            opacity,
            dither,
            transparency,
            method,
            blend_mode,
            lock_alpha,
            channel_mask,
        };
        let rect = if let Some(ch) = doc.active_alpha_channel_mut() {
            ch.surface.apply_gradient(doc_size, &grad_params, mask.as_ref())
        } else if doc.is_editing_mask() {
            let layer =
                doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed(format!("layer {layer_id} not found")))?;
            if layer.locked {
                return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
            }
            let lmask = layer
                .mask
                .as_mut()
                .ok_or_else(|| EngineError::Failed(format!("layer `{}` has no layer mask", layer.name)))?;
            lmask.apply_gradient(doc_size, &grad_params, mask.as_ref())
        } else {
            let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
            apply_gradient_surface(surf, doc_size, mask.as_ref(), &grad_params)
        };
        if !rect.is_empty() {
            doc.touch();
        }
        (rect, doc.revision)
    };

    let ws = session.slot_mut::<PainterState>()?;
    ws.record_dirty(doc_id, revision, Some(dirty));
    Ok(json!({ "layer_id": layer_id, "kind": kind.id(), "dirty": dirty_json(dirty) }))
}

/// No-op commit receiver used when Color Picker edits a dialog draft stop without altering FG/BG.
pub fn handle_gradient_editor_accept_stop_color(_session: &mut Session, args: &Value) -> Result<Value> {
    let color = args.get("color").cloned().unwrap_or(Value::Null);
    Ok(json!({ "color": color }))
}
