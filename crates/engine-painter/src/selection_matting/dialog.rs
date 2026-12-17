use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;

use super::command::KIND;

pub(crate) fn handle_dialog(session: &mut Session, _args: &Value) -> Result<Value> {
    let doc_id = session
        .slot::<PainterDocumentSlot>()?
        .active_id
        .ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let fields = json!({
        "doc_id": doc_id, "view": "overlay", "show_edge": false, "show_original": false, "preview_opacity": 55,
        "radius": 0, "smart_radius": false, "smooth": 0, "feather": 0, "contrast": 0, "shift_edge": 0,
        "invert": false, "decontaminate": false, "decontaminate_amount": 100, "output": "selection",
        "tool": "edge_brush", "brush_size": 24, "edits": []
    });
    let specs = [
        choices("tool", "painter.refine.tool", &["quick_select", "edge_brush", "brush", "lasso", "pan", "zoom"]),
        number("brush_size", "painter.options.size", 1.0, 500.0),
        choices(
            "view",
            "painter.refine.view",
            &["marching_ants", "overlay", "on_black", "on_white", "black_and_white", "on_layers", "onion_skin"],
        ),
        field("show_edge", "painter.refine.show_edge", DialogFieldKind::Toggle),
        field("show_original", "painter.refine.show_original", DialogFieldKind::Toggle),
        number("preview_opacity", "painter.refine.preview_opacity", 0.0, 100.0),
        number("radius", "painter.refine.radius", 0.0, 64.0),
        field("smart_radius", "painter.refine.smart_radius", DialogFieldKind::Toggle),
        number("smooth", "painter.refine.smooth", 0.0, 100.0),
        number("feather", "painter.select.feather", 0.0, 250.0),
        number("contrast", "painter.select.magnetic.contrast", 0.0, 100.0),
        number("shift_edge", "painter.refine.shift_edge", -100.0, 100.0),
        field("invert", "painter.menu.select.inverse", DialogFieldKind::Toggle),
        field("decontaminate", "painter.refine.decontaminate", DialogFieldKind::Toggle),
        number("decontaminate_amount", "painter.refine.decontaminate_amount", 0.0, 100.0),
        choices("output", "painter.refine.output", &["selection", "layer_mask", "new_layer", "new_layer_with_mask"]),
    ];
    let tabs = [
        json!({ "id": "view", "label": "", "label_key": "painter.refine.view", "fields": [
            "tool", "brush_size", "view", "show_edge", "show_original", "preview_opacity"
        ] }),
        json!({ "id": "edge", "label": "", "label_key": "painter.refine.edge", "fields": [
            "tool", "brush_size", "radius", "smart_radius", "smooth", "feather", "contrast", "shift_edge", "invert"
        ] }),
        json!({ "id": "output", "label": "", "label_key": "painter.refine.output", "fields": [
            "tool", "brush_size", "decontaminate", "decontaminate_amount", "output"
        ] }),
    ];
    session.execute(CommandInvocation::new("painter.select.refineEdge.preview", fields.clone()))?;
    session.execute(CommandInvocation::new("ui.dialog.open", json!({
        "kind": KIND, "title_key": "painter.menu.select.refine_edge", "confirm_command": KIND, "fields": fields,
        "field_specs": specs, "tabs": tabs, "active_tab": "edge", "live_preview": true,
        "preview_command": "painter.select.refineEdge.preview", "cancel_command": "painter.select.refineEdge.cancel",
    })))?;
    Ok(json!({ "opened": KIND }))
}

fn number(key: &str, label: &str, min: f64, max: f64) -> DialogFieldSpec {
    field(key, label, DialogFieldKind::Number { min, max, step: 1.0 })
}

fn choices(key: &str, label: &str, ids: &[&str]) -> DialogFieldSpec {
    let options =
        ids.iter().map(|id| DialogChoice { value: (*id).to_string(), label: format!("painter.refine.{id}") }).collect();
    field(key, label, DialogFieldKind::LocalizedSelect { options })
}

fn field(key: &str, label: &str, kind: DialogFieldKind) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: String::new(),
        label_key: Some(label.to_string()),
        kind,
        disabled: false,
    }
}
