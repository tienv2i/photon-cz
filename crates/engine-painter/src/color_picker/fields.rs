//! Dialog field plumbing for the full Color Picker (`L2`, zero GUI).

use std::collections::BTreeMap;

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::{ButtonVariant, DialogButton, DialogButtonSlot, Rgba8, UiState};
use serde_json::{Value, json};

use crate::color_picker::convert;
use crate::color_picker::model::{ColorModelId, ModelValues};
use crate::paint_handlers::parse_rgba;

pub const KIND: &str = "painter.colorPicker";
pub const SWATCH_NAME_KIND: &str = "painter.colorPicker.swatchName";
pub const FIELD_TARGET: &str = "target";
pub const FIELD_COLOR: &str = "color";
pub const FIELD_HUE: &str = "hue_deg";
pub const FIELD_MODEL: &str = "model";
pub const FIELD_MODEL_VALUES: &str = "model_values";
pub const FIELD_ONLY_WEB: &str = "only_web_colors";
pub const FIELD_OPENING: &str = "opening_color";
pub const FIELD_PREVIEW_COMMAND: &str = "preview_command";
pub const FIELD_PREVIEW_PARAMS: &str = "preview_params";

pub fn invalid(msg: &str) -> EngineError {
    EngineError::Failed(format!("painter.colorPicker: {msg}"))
}

pub fn find_dialog(ui: &UiState, dialog_id: Option<u64>) -> Option<usize> {
    match dialog_id {
        Some(id) => ui.dialogs.iter().position(|d| d.id == id && d.kind == KIND),
        None => ui.dialogs.iter().rposition(|d| d.kind == KIND),
    }
}

pub fn field_color(fields: &BTreeMap<String, Value>) -> Option<Rgba8> {
    parse_rgba(fields.get(FIELD_COLOR)?)
}

pub fn field_hue(fields: &BTreeMap<String, Value>) -> f32 {
    fields.get(FIELD_HUE).and_then(Value::as_f64).map(|h| (h as f32).rem_euclid(360.0)).unwrap_or(0.0)
}

pub fn field_model(fields: &BTreeMap<String, Value>) -> ColorModelId {
    fields.get(FIELD_MODEL).and_then(Value::as_str).and_then(ColorModelId::from_id).unwrap_or(ColorModelId::Hsb)
}

pub fn field_model_values(fields: &BTreeMap<String, Value>) -> Option<ModelValues> {
    serde_json::from_value(fields.get(FIELD_MODEL_VALUES)?.clone()).ok()
}

pub fn only_web_colors(fields: &BTreeMap<String, Value>) -> bool {
    fields.get(FIELD_ONLY_WEB).and_then(Value::as_bool).unwrap_or(false)
}

pub fn target_bg(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str) == Some("bg")
}

pub fn make_fields(
    target: &str,
    color: Rgba8,
    hue: f32,
    model: ColorModelId,
    model_values: ModelValues,
    only_web: bool,
) -> BTreeMap<String, Value> {
    let mut fields = BTreeMap::new();
    fields.insert(FIELD_TARGET.to_string(), json!(target));
    fields.insert(FIELD_COLOR.to_string(), json!([color.r, color.g, color.b, color.a]));
    fields.insert(FIELD_HUE.to_string(), json!(hue));
    fields.insert(FIELD_MODEL.to_string(), json!(model.as_str()));
    fields.insert(FIELD_MODEL_VALUES.to_string(), serde_json::to_value(model_values).unwrap_or(Value::Null));
    fields.insert(FIELD_ONLY_WEB.to_string(), json!(only_web));
    fields.insert(FIELD_OPENING.to_string(), json!([color.r, color.g, color.b, color.a]));
    fields
}

pub fn picker_buttons() -> Vec<DialogButton> {
    vec![
        DialogButton {
            id: "reset".to_string(),
            label: "Reset".to_string(),
            label_key: Some("ui.button.reset".to_string()),
            command_id: "ui.dialog.reset".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Left,
        },
        DialogButton {
            id: "add_swatch".to_string(),
            label: "Add to Swatches".to_string(),
            label_key: Some("painter.colorPicker.add_swatch".to_string()),
            command_id: "painter.colorPicker.openSwatchName".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Left,
        },
        DialogButton {
            id: "confirm".to_string(),
            label: "OK".to_string(),
            label_key: Some("ui.button.ok".to_string()),
            command_id: "painter.colorPicker.commit".to_string(),
            params: Value::Null,
            use_dialog_fields: true,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "cancel".to_string(),
            label: "Cancel".to_string(),
            label_key: Some("ui.button.cancel".to_string()),
            command_id: "ui.dialog.cancel".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
    ]
}

pub fn swatch_name_buttons() -> Vec<DialogButton> {
    vec![
        DialogButton {
            id: "confirm".to_string(),
            label: "OK".to_string(),
            label_key: Some("ui.button.ok".to_string()),
            command_id: "painter.colorPicker.addSwatch".to_string(),
            params: Value::Null,
            use_dialog_fields: true,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "cancel".to_string(),
            label: "Cancel".to_string(),
            label_key: Some("ui.button.cancel".to_string()),
            command_id: "ui.dialog.cancel".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
    ]
}

pub fn raise_existing(
    session: &mut Session,
    target: &str,
    preview: Option<(&str, Option<&Value>)>,
) -> Result<Option<u64>> {
    let ui = session.slot_mut::<UiState>()?;
    let Some(idx) = ui.dialogs.iter().position(|d| {
        d.kind == KIND
            && d.fields.get(FIELD_TARGET).and_then(Value::as_str) == Some(target)
            && preview.is_none_or(|(command, params)| {
                d.fields.get(FIELD_PREVIEW_COMMAND).and_then(Value::as_str) == Some(command)
                    && d.fields.get(FIELD_PREVIEW_PARAMS) == params
            })
    }) else {
        return Ok(None);
    };
    let dialog = ui.dialogs.remove(idx);
    let id = dialog.id;
    ui.dialogs.push(dialog);
    ui.bump_revision();
    Ok(Some(id))
}

pub fn parse_hsva(value: &Value, alpha: u8) -> Option<Rgba8> {
    let read = |obj: &serde_json::Map<String, Value>, key: &str| obj.get(key).and_then(Value::as_f64);
    let (h, s, v, a) = if let Some(obj) = value.as_object() {
        let a = obj.get("a").and_then(Value::as_u64).map(|v| v as u8).unwrap_or(alpha);
        (read(obj, "h")?, read(obj, "s")?, read(obj, "v")?, a)
    } else {
        let arr = value.as_array()?;
        let a = arr.get(3).and_then(Value::as_u64).map(|v| v as u8).unwrap_or(alpha);
        (arr.first()?.as_f64()?, arr.get(1)?.as_f64()?, arr.get(2)?.as_f64()?, a)
    };
    Some(convert::hsb_to_rgb(h as f32, (s as f32) / 100.0, (v as f32) / 100.0, a))
}

pub fn resolve_color(args: &Value, current: Rgba8) -> Result<Option<Rgba8>> {
    if let Some(hex) = args.get("hex") {
        let parsed = hex.as_str().and_then(|h| parse_rgba(&Value::String(h.to_string())));
        return parsed.map(Some).ok_or_else(|| invalid("`hex` must be #RRGGBB"));
    }
    if let Some(rgba) = args.get("rgba") {
        return parse_rgba(rgba).map(Some).ok_or_else(|| invalid("`rgba` must be [r,g,b,a?]"));
    }
    if let Some(hsva) = args.get("hsva") {
        return parse_hsva(hsva, current.a).map(Some).ok_or_else(|| invalid("`hsva` must be {h,s,v,a?}"));
    }
    if let Some(alpha) = args.get("alpha").and_then(Value::as_u64) {
        return Ok(Some(Rgba8::rgba(current.r, current.g, current.b, alpha as u8)));
    }
    Ok(None)
}

pub fn hsva_hue(value: &Value) -> Option<f32> {
    let raw = value
        .get("h")
        .and_then(Value::as_f64)
        .or_else(|| value.as_array().and_then(|a| a.first()).and_then(Value::as_f64))?;
    Some((raw as f32).rem_euclid(360.0))
}
