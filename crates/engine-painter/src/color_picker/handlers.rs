//! Engine commands backing the full Color Picker dialog (`L2`, zero GUI).
//!
//! The dialog owns a pending color only; the foreground/background color changes when the user
//! confirms (photocraft keeps FG/BG pickers dialog-local). All state lives in `UiState.dialogs` +
//! `PainterState`, so CLI/MCP/headless clients get the same behavior.

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogFieldKind, DialogFieldSpec, UiState};
use serde_json::{Value, json};

use crate::PainterDocumentSlot;
use crate::PainterState;
use crate::color_picker::model::{ColorModelId, ModelValues, remember_recent, web_safe_snap};
use crate::paint::eyedrop_document_pixel;
use crate::paint_handlers::parse_rgba;

use super::fields::{
    FIELD_COLOR, FIELD_HUE, FIELD_MODEL, FIELD_MODEL_VALUES, FIELD_ONLY_WEB, FIELD_PREVIEW_COMMAND,
    FIELD_PREVIEW_PARAMS, FIELD_TARGET, KIND, field_color, field_hue, field_model, field_model_values, find_dialog,
    hsva_hue, invalid, make_fields, only_web_colors, parse_hsva, picker_buttons, raise_existing, resolve_color,
    swatch_name_buttons, target_bg,
};

pub fn handle_open(session: &mut Session, args: &Value) -> Result<Value> {
    let target_bg = target_bg(args.get(FIELD_TARGET));
    let target = if target_bg { "bg" } else { "fg" };
    let preview_command = args.get(FIELD_PREVIEW_COMMAND).and_then(Value::as_str);
    let preview_params = args.get(FIELD_PREVIEW_PARAMS);
    if let Some(id) = raise_existing(session, target, preview_command.map(|c| (c, preview_params)))? {
        session.slot_mut::<PainterState>()?.picker_target_bg = target_bg;
        return Ok(json!({ "opened": false, "dialog_id": id, "target": target }));
    }
    let (current, default_model, base_hue, remembered_web) = {
        let ws = session.slot::<PainterState>()?;
        (
            if target_bg { ws.bg_color } else { ws.fg_color },
            ws.picker_model.map(ModelValues::model).unwrap_or(ColorModelId::Hsb),
            ws.picker_hue_deg,
            ws.picker_only_web,
        )
    };
    let requested = args.get(FIELD_COLOR).and_then(parse_rgba).unwrap_or(current);
    let only_web = args.get(FIELD_ONLY_WEB).and_then(Value::as_bool).unwrap_or(remembered_web);
    let color = if only_web { web_safe_snap(requested) } else { requested };
    let model = args.get(FIELD_MODEL).and_then(Value::as_str).and_then(ColorModelId::from_id).unwrap_or(default_model);
    let mut hue = base_hue;
    crate::handlers::sync_chromatic_hue(color, &mut hue);
    let model_values = ModelValues::from_rgb(model, color);
    let mut fields = make_fields(target, color, hue, model, model_values, only_web);
    if let Some(command) = args.get(FIELD_PREVIEW_COMMAND).and_then(Value::as_str) {
        fields.insert(FIELD_PREVIEW_COMMAND.to_string(), json!(command));
    }
    if let Some(params) = args.get(FIELD_PREVIEW_PARAMS) {
        fields.insert(FIELD_PREVIEW_PARAMS.to_string(), params.clone());
    }
    let default_title_key = if target_bg { "painter.colorPicker.title_bg" } else { "painter.colorPicker.title_fg" };
    let default_title = if target_bg { "Color Picker (Background)" } else { "Color Picker (Foreground)" };
    let title_key = args.get("title_key").and_then(Value::as_str).unwrap_or(default_title_key);
    let title = args.get("title").and_then(Value::as_str).unwrap_or(default_title);
    let out = session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": KIND,
            "title": title,
            "title_key": title_key,
            "confirm_command": "painter.colorPicker.commit",
            "cancel_command": "painter.colorPicker.close",
            "fields": fields.clone(),
            "reset_fields": fields,
            "buttons": picker_buttons(),
        }),
    ))?;
    {
        let ws = session.slot_mut::<PainterState>()?;
        ws.picker_target_bg = target_bg;
        ws.picker_hue_deg = hue;
        ws.picker_only_web = only_web;
        ws.color_picker_preview = None;
    }
    let defer = args.get("defer_tool_switch").and_then(Value::as_bool).unwrap_or(false);
    let tool = crate::color_picker::tool::on_open(session, defer)?;
    let dialog_id = out.data.get("id").and_then(Value::as_u64).unwrap_or(0);
    Ok(json!({
        "opened": true,
        "dialog_id": dialog_id,
        "target": target,
        "color": [color.r, color.g, color.b, color.a],
        "hue_deg": hue,
        "tool": tool.id(),
    }))
}

pub fn handle_set(session: &mut Session, args: &Value) -> Result<Value> {
    let dialog_id = args.get("dialog_id").and_then(Value::as_u64);
    let ui = session.slot_mut::<UiState>()?;
    let idx = find_dialog(ui, dialog_id).ok_or_else(|| invalid("no open color picker dialog"))?;
    let dialog = &mut ui.dialogs[idx];
    let current = field_color(&dialog.fields).ok_or_else(|| invalid("dialog has no color field"))?;
    let explicit_model =
        args.get(FIELD_MODEL_VALUES).and_then(|v| serde_json::from_value::<ModelValues>(v.clone()).ok());
    let prev_model = field_model(&dialog.fields);
    let model = explicit_model
        .map(ModelValues::model)
        .or_else(|| args.get(FIELD_MODEL).and_then(Value::as_str).and_then(ColorModelId::from_id))
        .unwrap_or(prev_model);
    let changed = resolve_color(args, current)?;
    let was_web = only_web_colors(&dialog.fields);
    let want_web = args.get(FIELD_ONLY_WEB).and_then(Value::as_bool).unwrap_or(was_web);
    let mut color = changed.unwrap_or(current);
    if want_web {
        color = web_safe_snap(color);
    }
    let model_values = match explicit_model {
        Some(values) => (0..values.channel_count()).fold(values, |acc, i| acc.with_channel(i, acc.channels()[i])),
        None if changed.is_some() || want_web != was_web || model != prev_model => ModelValues::from_rgb(model, color),
        None => field_model_values(&dialog.fields).unwrap_or_else(|| ModelValues::from_rgb(model, color)),
    };
    let mut hue = field_hue(&dialog.fields);
    if let Some(hsva) = args.get("hsva").and_then(|v| parse_hsva(v, color.a)) {
        if let Some(h) = args.get("hsva").and_then(hsva_hue) {
            hue = h;
        } else {
            crate::handlers::sync_chromatic_hue(hsva, &mut hue);
        }
    }
    if let Some(h) = args.get(FIELD_HUE).and_then(Value::as_f64) {
        hue = (h as f32).rem_euclid(360.0);
    } else if args.get("hsva").is_none() {
        crate::handlers::sync_chromatic_hue(color, &mut hue);
    }
    dialog.fields.insert(FIELD_COLOR.to_string(), json!([color.r, color.g, color.b, color.a]));
    dialog.fields.insert(FIELD_HUE.to_string(), json!(hue));
    dialog.fields.insert(FIELD_MODEL.to_string(), json!(model_values.model().as_str()));
    dialog.fields.insert(FIELD_MODEL_VALUES.to_string(), serde_json::to_value(model_values).unwrap_or(Value::Null));
    dialog.fields.insert(FIELD_ONLY_WEB.to_string(), json!(want_web));
    dialog.error = None;
    let fields = dialog.fields.clone();
    ui.bump_revision();
    session.slot_mut::<PainterState>()?.picker_only_web = want_web;
    Ok(json!({
        "color": [color.r, color.g, color.b, color.a],
        "hue_deg": hue,
        "model": model_values.model().as_str(),
        "model_values": model_values,
        "only_web_colors": want_web,
        "fields": fields,
    }))
}

pub fn handle_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let to_bg = target_bg(args.get(FIELD_TARGET));
    let raw = args.get(FIELD_COLOR).and_then(parse_rgba).ok_or_else(|| invalid("missing `color` field"))?;
    let only_web = args.get(FIELD_ONLY_WEB).and_then(Value::as_bool).unwrap_or(false);
    let color = if only_web { web_safe_snap(raw) } else { raw };
    if let Some(command) = args.get("preview_command").and_then(Value::as_str) {
        let mut params = args.get("preview_params").and_then(Value::as_object).cloned().unwrap_or_default();
        params.insert("color".to_string(), json!([color.r, color.g, color.b, color.a]));
        session.execute(CommandInvocation::new(command, Value::Object(params)))?;
        let recent = {
            let ws = session.slot_mut::<PainterState>()?;
            remember_recent(&mut ws.recent_colors, color);
            ws.recent_colors.len()
        };
        let restored = crate::color_picker::tool::on_commit(session, to_bg)?;
        crate::color_picker::preview::forget(session)?;
        return Ok(json!({
            "target": if to_bg { "bg" } else { "fg" },
            "color": [color.r, color.g, color.b, color.a],
            "command": command,
            "recent": recent,
            "restored_tool": restored.map(|t| t.id()),
        }));
    }
    let model =
        args.get(FIELD_MODEL).and_then(Value::as_str).and_then(ColorModelId::from_id).unwrap_or(ColorModelId::Hsb);
    let model_values = args
        .get(FIELD_MODEL_VALUES)
        .and_then(|v| serde_json::from_value::<ModelValues>(v.clone()).ok())
        .unwrap_or_else(|| ModelValues::from_rgb(model, color));
    let explicit_hue = args.get(FIELD_HUE).and_then(Value::as_f64).map(|h| (h as f32).rem_euclid(360.0));
    let (hue_deg, recent) = {
        let ws = session.slot_mut::<PainterState>()?;
        if to_bg {
            ws.bg_color = color;
        } else {
            ws.fg_color = color;
        }
        ws.picker_target_bg = to_bg;
        if let Some(h) = explicit_hue {
            ws.picker_hue_deg = h;
        } else {
            crate::handlers::sync_chromatic_hue(color, &mut ws.picker_hue_deg);
        }
        ws.picker_model = Some(model_values);
        ws.picker_only_web = only_web;
        remember_recent(&mut ws.recent_colors, color);
        (ws.picker_hue_deg, ws.recent_colors.len())
    };
    if !to_bg {
        crate::inline_text_handlers::sync_active_inline_text_from_ws(session)?;
    }
    let restored = crate::color_picker::tool::on_commit(session, to_bg)?;
    crate::color_picker::preview::forget(session)?;
    Ok(json!({
        "target": if to_bg { "bg" } else { "fg" },
        "color": [color.r, color.g, color.b, color.a],
        "hue_deg": hue_deg,
        "model": model_values.model().as_str(),
        "recent": recent,
        "restored_tool": restored.map(|t| t.id()),
    }))
}

/// Samples the active document into the open picker without touching FG/BG. Transparent pixels,
/// points outside the document, and non-finite coordinates leave the pending color alone.
pub fn handle_sample(session: &mut Session, args: &Value) -> Result<Value> {
    let x = args.get("x").and_then(Value::as_f64).ok_or_else(|| invalid("missing `x` number"))?;
    let y = args.get("y").and_then(Value::as_f64).ok_or_else(|| invalid("missing `y` number"))?;
    if !x.is_finite() || !y.is_finite() {
        return Ok(json!({ "sampled": false }));
    }
    let dialog_id = args.get("dialog_id").and_then(Value::as_u64);
    let source_all = args.get("source").and_then(Value::as_str) != Some("current");
    let sampled = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        eyedrop_document_pixel(doc, x.floor() as i32, y.floor() as i32, source_all)
    };
    let Some(mut color) = sampled else {
        return Ok(json!({ "sampled": false }));
    };
    if color.a == 0 {
        return Ok(json!({ "sampled": false, "transparent": true }));
    }
    let (want_web, model, mut hue) = {
        let ui = session.slot::<UiState>()?;
        let idx = find_dialog(ui, dialog_id).ok_or_else(|| invalid("no open color picker dialog"))?;
        let fields = &ui.dialogs[idx].fields;
        (only_web_colors(fields), field_model(fields), field_hue(fields))
    };
    if want_web {
        color = web_safe_snap(color);
    }
    crate::handlers::sync_chromatic_hue(color, &mut hue);
    let model_values = ModelValues::from_rgb(model, color);
    {
        let ui = session.slot_mut::<UiState>()?;
        let idx = find_dialog(ui, dialog_id).ok_or_else(|| invalid("no open color picker dialog"))?;
        let dialog = &mut ui.dialogs[idx];
        dialog.fields.insert(FIELD_COLOR.to_string(), json!([color.r, color.g, color.b, color.a]));
        dialog.fields.insert(FIELD_HUE.to_string(), json!(hue));
        dialog.fields.insert(FIELD_MODEL.to_string(), json!(model_values.model().as_str()));
        dialog.fields.insert(FIELD_MODEL_VALUES.to_string(), serde_json::to_value(model_values).unwrap_or(Value::Null));
        dialog.error = None;
        ui.bump_revision();
    }
    Ok(json!({
        "sampled": true,
        "color": [color.r, color.g, color.b, color.a],
        "hue_deg": hue,
    }))
}

/// Closes the picker and puts back the tool it replaced.
pub fn handle_close(session: &mut Session, args: &Value) -> Result<Value> {
    let dialog_id = args.get("dialog_id").and_then(Value::as_u64);
    let removed = crate::color_picker::tool::close(session, dialog_id)?;
    crate::color_picker::preview::forget(session)?;
    Ok(json!({ "closed": removed.is_some(), "dialog_id": removed }))
}

/// Finishes a switch deferred until a canvas gesture released.
pub fn handle_sync_tool(session: &mut Session, _args: &Value) -> Result<Value> {
    let switched = crate::color_picker::tool::sync(session)?;
    Ok(json!({ "switched": switched }))
}

/// Opens the child "Add to Swatches" name dialog for the pending picker color.
pub fn handle_open_swatch_name(session: &mut Session, args: &Value) -> Result<Value> {
    let dialog_id = args.get("dialog_id").and_then(Value::as_u64);
    let color = {
        let ui = session.slot::<UiState>()?;
        let idx = find_dialog(ui, dialog_id).ok_or_else(|| invalid("no open color picker dialog"))?;
        field_color(&ui.dialogs[idx].fields).ok_or_else(|| invalid("dialog has no color field"))?
    };
    let swatch_count = session.slot::<PainterState>()?.swatches.len();
    let name = format!("Swatch {}", swatch_count + 1);
    let fields = json!({
        "name": name,
        "color": [color.r, color.g, color.b, color.a],
        "dialog_id": dialog_id,
    });
    let out = session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": crate::color_picker::fields::SWATCH_NAME_KIND,
            "title": "Add to Swatches",
            "title_key": "painter.colorPicker.add_swatch",
            "confirm_command": "painter.colorPicker.addSwatch",
            "fields": fields.clone(),
            "reset_fields": fields,
            "field_specs": [DialogFieldSpec {
                key: "name".to_string(),
                label: "Color Swatch Name".to_string(),
                label_key: Some("painter.colorPicker.swatch_name".to_string()),
                kind: DialogFieldKind::Text,
                disabled: false,
            }],
            "buttons": swatch_name_buttons(),
        }),
    ))?;
    let id = out.data.get("id").and_then(Value::as_u64).unwrap_or(0);
    Ok(json!({ "dialog_id": id, "name": name }))
}

/// Adds the picker color under the child dialog's name, refusing a blank name.
pub fn handle_add_swatch(session: &mut Session, args: &Value) -> Result<Value> {
    let name = args.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Err(invalid("swatch name must not be blank"));
    }
    let color = args.get(FIELD_COLOR).and_then(parse_rgba).ok_or_else(|| invalid("missing `color` field"))?;
    let out = session.execute(CommandInvocation::new(
        "painter.swatches.add",
        json!({
            "name": name,
            "color": [color.r, color.g, color.b, color.a],
        }),
    ))?;
    Ok(json!({
        "added": out.data.get("added").cloned().unwrap_or(Value::Bool(false)),
        "count": out.data.get("count").cloned().unwrap_or(Value::Null),
        "name": name,
    }))
}

/// Applies the nearest representable color for a gamut or web-safe warning click.
pub fn handle_snap_warning(session: &mut Session, args: &Value) -> Result<Value> {
    let dialog_id = args.get("dialog_id").and_then(Value::as_u64);
    let which = args.get("which").and_then(Value::as_str).unwrap_or("web");
    let ui = session.slot_mut::<UiState>()?;
    let idx = find_dialog(ui, dialog_id).ok_or_else(|| invalid("no open color picker dialog"))?;
    let dialog = &mut ui.dialogs[idx];
    let current = field_color(&dialog.fields).ok_or_else(|| invalid("dialog has no color field"))?;
    let model = field_model(&dialog.fields);
    let color = if which == "gamut" {
        field_model_values(&dialog.fields).unwrap_or_else(|| ModelValues::from_rgb(model, current)).to_rgb(current.a)
    } else {
        web_safe_snap(current)
    };
    let model_values = ModelValues::from_rgb(model, color);
    let mut hue = field_hue(&dialog.fields);
    crate::handlers::sync_chromatic_hue(color, &mut hue);
    dialog.fields.insert(FIELD_COLOR.to_string(), json!([color.r, color.g, color.b, color.a]));
    dialog.fields.insert(FIELD_HUE.to_string(), json!(hue));
    dialog.fields.insert(FIELD_MODEL.to_string(), json!(model_values.model().as_str()));
    dialog.fields.insert(FIELD_MODEL_VALUES.to_string(), serde_json::to_value(model_values).unwrap_or(Value::Null));
    dialog.error = None;
    ui.bump_revision();
    Ok(json!({
        "which": which,
        "color": [color.r, color.g, color.b, color.a],
        "hue_deg": hue,
        "not_web_safe": !crate::color_picker::model::is_web_safe(color),
        "out_of_gamut": model_values.is_out_of_gamut(),
    }))
}

/// Switches sidebar Color Selector Docker mode (`wheel` | `box`) and/or Krita Gamut Mask preset.
pub fn handle_set_selector(session: &mut Session, args: &Value) -> Result<Value> {
    let option = |key: &str, choices: &[&str]| {
        args.get(key)
            .map(|value| {
                value
                    .as_str()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| choices.contains(&s.as_str()))
                    .ok_or_else(|| EngineError::InvalidParams {
                        command: "painter.color.setSelector".into(),
                        message: format!("invalid {key}, expected one of {choices:?}"),
                    })
            })
            .transpose()
    };
    let mode = option("mode", &["wheel", "box"])?;
    let gamut = option("gamut_mask", &["none", "atmospheric_triad", "complementary", "warm_cool", "analogous"])?;
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(mode) = mode {
        ws.color_selector_mode = mode;
    }
    if let Some(gamut) = gamut {
        ws.gamut_mask = gamut;
    }
    let result = json!({ "mode": ws.color_selector_mode, "gamut_mask": ws.gamut_mask });
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(result)
}
