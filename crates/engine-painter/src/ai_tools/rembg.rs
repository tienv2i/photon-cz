//! AI Background Remover (`rembg` ONNX) dialog spec & field handlers (`L2`).

use std::collections::BTreeMap;

use photon_painter_engine_ui::{DialogFieldSpec, StudioSectionSpec};
use serde_json::{Value, json};

use super::types::{opt, select_spec};

fn rembg_model_choices() -> Vec<photon_painter_engine_ui::DialogChoice> {
    vec![
        opt("u2netp", "painter.ai_studio.model.u2netp"),
        opt("silueta", "painter.ai_studio.model.silueta"),
        opt("u2net", "painter.ai_studio.model.u2net"),
        opt("isnet-general-use", "painter.ai_studio.model.isnet_general"),
        opt("isnet-anime", "painter.ai_studio.model.isnet_anime"),
        opt("birefnet-general-lite", "painter.ai_studio.model.birefnet_lite"),
    ]
}

pub(crate) fn apply_field(rembg_model: &mut String, key: &str, val: &Value) -> bool {
    if key == "rembg_model"
        && let Some(raw) = val.as_str()
    {
        *rembg_model = raw.to_string();
        return true;
    }
    false
}

pub(crate) fn top_controls() -> Vec<DialogFieldSpec> {
    vec![select_spec("rembg_model", "painter.ai_studio.rembg.model", rembg_model_choices())]
}

pub(crate) fn section() -> StudioSectionSpec {
    StudioSectionSpec {
        id: "rembg".to_string(),
        title: "AI Background Remover".to_string(),
        title_key: Some("painter.ai_tool.rembg.title".to_string()),
        expanded: true,
        fields: vec![select_spec("rembg_model", "painter.ai_studio.rembg.model", rembg_model_choices())],
    }
}

pub(crate) fn insert_fields(rembg_model: &str, fields: &mut BTreeMap<String, Value>) {
    fields.insert("rembg_model".to_string(), json!(rembg_model));
}
