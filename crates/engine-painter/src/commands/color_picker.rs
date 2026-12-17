//! Command registrations for the full Color Picker dialog (`L2`, zero GUI).

use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::cmd_quiet_schema;
use crate::color_picker::handlers;

const MODEL_ENUM: &[&str] = &["hsb", "rgb", "cmyk", "lab", "oklch"];

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        cmd_quiet_schema(
            "painter.colorPicker.open",
            "Open Color Picker",
            "Open the full Color Picker dialog for the foreground or background color",
            json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "enum": ["fg", "bg"] },
                    "color": {},
                    "model": { "type": "string", "enum": MODEL_ENUM },
                    "only_web_colors": { "type": "boolean" },
                    "defer_tool_switch": { "type": "boolean" },
                    "preview_command": { "type": "string" },
                    "preview_params": { "type": "object" }
                }
            }),
            always_enabled,
            handlers::handle_open,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.set",
            "Set Picker Color",
            "Update the open Color Picker dialog color without changing FG/BG",
            json!({
                "type": "object",
                "properties": {
                    "dialog_id": { "type": "integer", "minimum": 0 },
                    "hex": { "type": "string" },
                    "rgba": { "type": "array", "minItems": 3, "maxItems": 4 },
                    "hsva": { "type": ["object", "array"] },
                    "model_values": { "type": "object" },
                    "model": { "type": "string", "enum": MODEL_ENUM },
                    "hue_deg": { "type": "number" },
                    "alpha": { "type": "integer", "minimum": 0, "maximum": 255 },
                    "only_web_colors": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_set,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.commit",
            "Commit Picker Color",
            "Commit the pending Color Picker color to the targeted FG/BG color",
            json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "enum": ["fg", "bg"] },
                    "color": {},
                    "hue_deg": { "type": "number" },
                    "model": { "type": "string", "enum": MODEL_ENUM },
                    "model_values": { "type": "object" },
                    "only_web_colors": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_commit,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.sample",
            "Sample Picker Color",
            "Sample a document pixel into the open Color Picker without changing FG/BG",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "dialog_id": { "type": "integer", "minimum": 0 },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "source": { "type": "string", "enum": ["all", "current"] }
                }
            }),
            always_enabled,
            handlers::handle_sample,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.close",
            "Close Color Picker",
            "Close the Color Picker dialog and restore the tool it replaced",
            json!({
                "type": "object",
                "properties": { "dialog_id": { "type": "integer", "minimum": 0 } }
            }),
            always_enabled,
            handlers::handle_close,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.syncTool",
            "Sync Picker Tool",
            "Switch to the Eyedropper once a canvas gesture that deferred the picker tool switch released",
            json!({ "type": "object", "properties": {} }),
            always_enabled,
            handlers::handle_sync_tool,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.openSwatchName",
            "Add Picker Color to Swatches",
            "Open the child dialog that names a new swatch for the pending picker color",
            json!({
                "type": "object",
                "properties": { "dialog_id": { "type": "integer", "minimum": 0 } }
            }),
            always_enabled,
            handlers::handle_open_swatch_name,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.addSwatch",
            "Create Picker Swatch",
            "Add the pending picker color as a named swatch, refusing a blank name",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "minLength": 1 },
                    "color": {},
                    "dialog_id": { "type": "integer", "minimum": 0 }
                }
            }),
            always_enabled,
            handlers::handle_add_swatch,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.snapWarning",
            "Snap Picker Warning",
            "Apply the nearest web-safe or in-gamut color for a picker warning chip",
            json!({
                "type": "object",
                "properties": {
                    "dialog_id": { "type": "integer", "minimum": 0 },
                    "which": { "type": "string", "enum": ["web", "gamut"] }
                }
            }),
            always_enabled,
            handlers::handle_snap_warning,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.preview",
            "Preview Picker Color",
            "Apply the pending picker color through the target command on a clone for a live canvas preview",
            json!({
                "type": "object",
                "properties": { "dialog_id": { "type": "integer", "minimum": 0 } }
            }),
            always_enabled,
            crate::color_picker::preview::handle_preview,
        ),
        cmd_quiet_schema(
            "painter.colorPicker.clearPreview",
            "Clear Picker Preview",
            "Drop the cloned document shown by a live picker preview",
            json!({ "type": "object", "properties": {} }),
            always_enabled,
            crate::color_picker::preview::handle_clear,
        ),
        cmd_quiet_schema(
            "painter.color.setSelector",
            "Configure Color Selector Docker",
            "Switch sidebar Color Selector mode (wheel/box) and Krita Gamut Mask preset",
            json!({
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["wheel", "box"] },
                    "gamut_mask": {
                        "type": "string",
                        "enum": ["none", "atmospheric_triad", "complementary", "warm_cool", "analogous"]
                    }
                }
            }),
            always_enabled,
            handlers::handle_set_selector,
        ),
    ]
}
