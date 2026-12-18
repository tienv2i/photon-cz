//! Watermark Remover dialog spec & field handlers (`L2`).

use std::collections::BTreeMap;

use photon_painter_engine_ui::{DialogFieldSpec, StudioSectionSpec};
use serde_json::{Value, json};

use super::types::{num_spec, opt, select_spec};
use crate::watermark_remover::{WatermarkRemoveAlgorithm, WatermarkRemoveParams};

fn algorithm_choices() -> Vec<photon_painter_engine_ui::DialogChoice> {
    vec![
        opt("inpaint_patch", "painter.ai_studio.wm.alg_inpaint"),
        opt("semi_transparent_deblend", "painter.ai_studio.wm.alg_deblend"),
        opt("ai_onnx_inpaint", "painter.ai_studio.wm.alg_ai_inpaint"),
    ]
}

fn inpaint_model_choices() -> Vec<photon_painter_engine_ui::DialogChoice> {
    vec![opt("migan-512", "painter.ai_studio.model.migan_512"), opt("lama-512", "painter.ai_studio.model.lama_512")]
}

pub(crate) fn apply_field(
    wm: &mut WatermarkRemoveParams,
    brush_size: &mut f64,
    inpaint_model: &mut String,
    key: &str,
    val: &Value,
) -> bool {
    match key {
        "brush_size" => {
            if let Some(v) = val.as_f64() {
                *brush_size = v.clamp(2.0, 1000.0);
                return true;
            }
        }
        "wm_algorithm" => {
            if let Some(alg) = val.as_str().and_then(WatermarkRemoveAlgorithm::from_id) {
                wm.algorithm = alg;
                return true;
            }
        }
        "wm_dilate" => {
            if let Some(v) = val.as_f64() {
                wm.dilate_px = (v.round() as i32).clamp(0, 24) as u32;
                return true;
            }
        }
        "wm_feather" => {
            if let Some(v) = val.as_f64() {
                wm.feather_px = (v.round() as i32).clamp(0, 24) as u32;
                return true;
            }
        }
        "wm_patch_radius" => {
            if let Some(v) = val.as_f64() {
                wm.patch_radius = (v.round() as i32).clamp(2, 7) as u32;
                return true;
            }
        }
        "wm_deblend_alpha" => {
            if let Some(v) = val.as_f64() {
                wm.deblend_alpha = (v as f32 / 100.0).clamp(0.05, 0.85);
                return true;
            }
        }
        "wm_deblend_brightness" => {
            if let Some(v) = val.as_f64() {
                wm.deblend_brightness = (v as f32).clamp(0.0, 255.0);
                return true;
            }
        }
        "wm_repeat_threshold" => {
            if let Some(v) = val.as_f64() {
                wm.repeat_threshold = (v as f32 / 100.0).clamp(0.45, 0.98);
                return true;
            }
        }
        "inpaint_model" => {
            if let Some(raw) = val.as_str() {
                *inpaint_model = raw.to_string();
                return true;
            }
        }
        _ => {}
    }
    false
}

pub(crate) fn top_controls() -> Vec<DialogFieldSpec> {
    vec![
        select_spec("wm_algorithm", "painter.ai_studio.wm.algorithm", algorithm_choices()),
        num_spec("brush_size", "painter.ai_studio.brush_size", 2.0, 1000.0, 1.0),
    ]
}

pub(crate) fn section(wm: &WatermarkRemoveParams) -> StudioSectionSpec {
    let mut fields = vec![
        select_spec("wm_algorithm", "painter.ai_studio.wm.algorithm", algorithm_choices()),
        num_spec("brush_size", "painter.ai_studio.brush_size", 2.0, 1000.0, 1.0),
        num_spec("wm_dilate", "painter.ai_studio.wm.dilate", 0.0, 24.0, 1.0),
        num_spec("wm_feather", "painter.ai_studio.wm.feather", 0.0, 24.0, 1.0),
    ];
    match wm.algorithm {
        WatermarkRemoveAlgorithm::InpaintPatch => {
            fields.push(num_spec("wm_patch_radius", "painter.ai_studio.wm.patch_radius", 2.0, 7.0, 1.0));
        }
        WatermarkRemoveAlgorithm::SemiTransparentDeblend => {
            fields.push(num_spec("wm_deblend_alpha", "painter.ai_studio.wm.deblend_alpha", 5.0, 85.0, 1.0));
            fields.push(num_spec("wm_deblend_brightness", "painter.ai_studio.wm.deblend_brightness", 0.0, 255.0, 1.0));
        }
        WatermarkRemoveAlgorithm::AiOnnxInpaint => {
            fields.push(select_spec("inpaint_model", "painter.ai_studio.inpaint.model", inpaint_model_choices()));
        }
    }
    fields.push(num_spec("wm_repeat_threshold", "painter.ai_studio.wm.repeat_threshold", 45.0, 98.0, 1.0));
    StudioSectionSpec {
        id: "watermark".to_string(),
        title: "Watermark Remover".to_string(),
        title_key: Some("painter.ai_tool.watermark.title".to_string()),
        expanded: true,
        fields,
    }
}

pub(crate) fn insert_fields(
    wm: &WatermarkRemoveParams,
    brush_size: f64,
    inpaint_model: &str,
    fields: &mut BTreeMap<String, Value>,
) {
    fields.insert("brush_size".to_string(), json!(brush_size));
    fields.insert("wm_algorithm".to_string(), json!(wm.algorithm.id()));
    fields.insert("wm_dilate".to_string(), json!(wm.dilate_px as f64));
    fields.insert("wm_feather".to_string(), json!(wm.feather_px as f64));
    fields.insert("wm_patch_radius".to_string(), json!(wm.patch_radius as f64));
    fields.insert("wm_deblend_alpha".to_string(), json!((wm.deblend_alpha * 100.0).round()));
    fields.insert("wm_deblend_brightness".to_string(), json!(f64::from(wm.deblend_brightness)));
    fields.insert("wm_repeat_threshold".to_string(), json!((wm.repeat_threshold * 100.0).round()));
    fields.insert("inpaint_model".to_string(), json!(inpaint_model));
}
