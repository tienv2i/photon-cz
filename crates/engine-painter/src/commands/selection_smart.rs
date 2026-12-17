use photon_painter_engine_core::registry::CommandSpec;
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::{selection_color_range as color, selection_magnetic as magnetic};

pub(super) fn commands() -> Vec<CommandSpec> {
    let point = json!({ "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "number" } });
    let rgb = json!({ "type": "array", "minItems": 3, "maxItems": 3, "items": { "type": "integer", "minimum": 0, "maximum": 255 } });
    let range = json!({
        "type": "object",
        "properties": {
            "preset": { "type": "string", "enum": ["sampled_colors", "reds", "yellows", "greens", "cyans", "blues", "magentas", "highlights", "midtones", "shadows", "skin_tones"] },
            "samples": { "type": "array", "items": rgb },
            "exclude_samples": { "type": "array", "items": rgb },
            "sample_points": { "type": "array", "items": point },
            "fuzziness": { "type": "number", "minimum": 0, "maximum": 200 },
            "localized": { "type": "boolean" },
            "range_px": { "type": "number", "minimum": 1, "maximum": 500 },
            "invert": { "type": "boolean" },
            "op": { "type": "string", "enum": ["replace", "add", "subtract", "intersect"] },
            "sample_all_layers": { "type": "boolean" },
            "include_pixels": { "type": "boolean" }
        }
    });
    let mut trace = cmd_schema(
        "painter.select.magnetic.trace",
        "Trace Magnetic Lasso",
        "Trace an edge-snapping path through the guide corridor",
        json!({ "type": "object", "required": ["from", "to"], "properties": {
            "from": point, "to": point, "guide": { "type": "array", "items": point }, "straight": { "type": "boolean" },
            "snap": { "type": "boolean" }, "width": { "type": "number", "minimum": 4, "maximum": 64 },
            "contrast": { "type": "number", "minimum": 0, "maximum": 1 }, "sample_all_layers": { "type": "boolean" }
        }}),
        has_active_doc,
        magnetic::handle_trace,
        false,
    );
    trace.journal = false;
    let mut preview = cmd_schema(
        "painter.select.colorRange.preview",
        "Preview Color Range",
        "Return a low-resolution mask",
        range.clone(),
        has_active_doc,
        color::handle_preview,
        false,
    );
    preview.journal = false;
    vec![
        cmd(
            "painter.select.colorRange.cancel",
            "Cancel Color Range Preview",
            "Discard background Color Range preview requests",
            has_active_doc,
            color::handle_cancel,
            false,
        ),
        trace,
        preview,
        cmd_schema(
            "painter.select.colorRange",
            "Color Range",
            "Select sampled colors, hue families or tones",
            range,
            has_active_doc,
            color::handle_apply,
            true,
        ),
        cmd(
            "painter.dialog.select.colorRange",
            "Color Range Dialog",
            "Open the Color Range panel with a proxy preview",
            has_active_doc,
            color::handle_dialog,
            false,
        ),
        cmd_schema(
            "painter.select.colorRange.pick",
            "Sample Color Range",
            "Sample a document pixel while the Color Range panel is open",
            json!({ "type": "object", "required": ["x", "y"], "properties": {
                "x": { "type": "number" }, "y": { "type": "number" }, "mode": { "type": "string", "enum": ["replace", "add", "subtract"] }
            }}),
            has_active_doc,
            color::handle_pick,
            false,
        ),
    ]
}
