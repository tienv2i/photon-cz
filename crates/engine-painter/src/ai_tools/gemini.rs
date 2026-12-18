//! Gemini Dewatermark dialog spec & field handlers (`L2`).

use std::collections::BTreeMap;

use photon_painter_engine_ui::{DialogFieldSpec, StudioSectionSpec};
use serde_json::{Value, json};

use super::types::{num_spec, opt, select_spec, toggle_spec};
use crate::gemini_dewatermark::{GeminiDewatermarkParams, GeminiWatermarkSize};

fn size_choices() -> Vec<photon_painter_engine_ui::DialogChoice> {
    vec![
        opt("auto", "painter.ai_studio.gemini.size_auto"),
        opt("banana3", "painter.ai_studio.gemini.size_banana3"),
        opt("small", "painter.ai_studio.gemini.size_small"),
        opt("large", "painter.ai_studio.gemini.size_large"),
    ]
}

pub(crate) fn apply_field(gemini: &mut GeminiDewatermarkParams, key: &str, val: &Value) -> bool {
    match key {
        "gemini_size" => {
            if let Some(sz) = val.as_str().and_then(GeminiWatermarkSize::from_id) {
                gemini.size = sz;
                return true;
            }
        }
        "gemini_auto_detect" => {
            if let Some(b) = val.as_bool() {
                gemini.auto_detect = b;
                return true;
            }
        }
        "gemini_force" => {
            if let Some(b) = val.as_bool() {
                gemini.force = b;
                return true;
            }
        }
        "gemini_logo_value" => {
            if let Some(v) = val.as_f64() {
                gemini.logo_value = (v as f32).clamp(128.0, 255.0);
                return true;
            }
        }
        "gemini_alpha_scale" => {
            if let Some(v) = val.as_f64() {
                gemini.alpha_scale = (v as f32 / 100.0).clamp(0.5, 1.5);
                return true;
            }
        }
        "gemini_offset_x" => {
            if let Some(v) = val.as_f64() {
                gemini.offset_x = (v.round() as i32).clamp(-64, 64);
                return true;
            }
        }
        "gemini_offset_y" => {
            if let Some(v) = val.as_f64() {
                gemini.offset_y = (v.round() as i32).clamp(-64, 64);
                return true;
            }
        }
        "gemini_passes" => {
            if let Some(v) = val.as_f64() {
                gemini.passes = (v.round() as i32).clamp(1, 3) as u8;
                return true;
            }
        }
        _ => {}
    }
    false
}

pub(crate) fn top_controls() -> Vec<DialogFieldSpec> {
    vec![
        select_spec("gemini_size", "painter.ai_studio.gemini.size", size_choices()),
        toggle_spec("gemini_force", "painter.ai_studio.gemini.force"),
        num_spec("gemini_logo_value", "painter.ai_studio.gemini.logo_value", 128.0, 255.0, 1.0),
    ]
}

pub(crate) fn section() -> StudioSectionSpec {
    StudioSectionSpec {
        id: "gemini".to_string(),
        title: "Gemini Dewatermark".to_string(),
        title_key: Some("painter.ai_studio.section.gemini".to_string()),
        expanded: true,
        fields: vec![
            select_spec("gemini_size", "painter.ai_studio.gemini.size", size_choices()),
            toggle_spec("gemini_auto_detect", "painter.ai_studio.gemini.auto_detect"),
            toggle_spec("gemini_force", "painter.ai_studio.gemini.force"),
            num_spec("gemini_logo_value", "painter.ai_studio.gemini.logo_value", 128.0, 255.0, 1.0),
            num_spec("gemini_alpha_scale", "painter.ai_studio.gemini.alpha_scale", 50.0, 150.0, 1.0),
            num_spec("gemini_offset_x", "painter.ai_studio.gemini.offset_x", -64.0, 64.0, 1.0),
            num_spec("gemini_offset_y", "painter.ai_studio.gemini.offset_y", -64.0, 64.0, 1.0),
            num_spec("gemini_passes", "painter.ai_studio.gemini.passes", 1.0, 3.0, 1.0),
        ],
    }
}

pub(crate) fn insert_fields(gemini: &GeminiDewatermarkParams, fields: &mut BTreeMap<String, Value>) {
    fields.insert("gemini_size".to_string(), json!(gemini.size.id()));
    fields.insert("gemini_auto_detect".to_string(), Value::Bool(gemini.auto_detect));
    fields.insert("gemini_force".to_string(), Value::Bool(gemini.force));
    fields.insert("gemini_logo_value".to_string(), json!(f64::from(gemini.logo_value)));
    fields.insert("gemini_alpha_scale".to_string(), json!((gemini.alpha_scale * 100.0).round()));
    fields.insert("gemini_offset_x".to_string(), json!(gemini.offset_x as f64));
    fields.insert("gemini_offset_y".to_string(), json!(gemini.offset_y as f64));
    fields.insert("gemini_passes".to_string(), json!(gemini.passes as f64));
}
