use photon_painter_engine_core::registry::CommandSpec;
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::selection_segment::{handle_object, handle_scan, handle_scan_result, handle_subject};

pub(super) fn commands() -> Vec<CommandSpec> {
    let common = json!({
        "op": { "type": "string", "enum": ["replace", "add", "subtract", "intersect"] },
        "sample_all_layers": { "type": "boolean" },
        "hard_edge": { "type": "boolean" }
    });
    let mut object = common.clone();
    object["mode"] = json!({ "type": "string", "enum": ["rect", "lasso", "point"], "default": "rect" });
    for key in ["x0", "y0", "x1", "y1", "x", "y"] {
        object[key] = json!({ "type": "number" });
    }
    object["points"] = json!({ "type": "array", "items": {
        "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "number" }
    } });
    let mut scan = cmd_schema(
        "painter.select.objectFinder.scan",
        "Scan Object Finder",
        "Queue a cancellable scan for objects under the pointer",
        json!({"type": "object", "properties": {
            "x": { "type": "number" }, "y": { "type": "number" },
            "all": { "type": "boolean" }, "sample_all_layers": { "type": "boolean" }
        }}),
        has_active_doc,
        handle_scan,
        false,
    );
    scan.journal = false;
    let mut result = cmd(
        "painter.select.objectFinder.result",
        "Read Object Finder Result",
        "Read bounds of the latest background scan",
        has_active_doc,
        handle_scan_result,
        false,
    );
    result.journal = false;
    vec![
        cmd_schema(
            "painter.select.brush",
            "Selection Brush",
            "Paint or erase selection coverage using the current brush",
            json!({ "type": "object", "required": ["points"], "properties": {
                "points": { "type": "array" }, "size": { "type": "number", "minimum": 1, "maximum": 1000 },
                "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
                "op": { "type": "string", "enum": ["add", "subtract"] }
            }}),
            has_active_doc,
            crate::selection_brush::handle_brush,
            true,
        ),
        cmd_schema(
            "painter.select.object",
            "Object Selection",
            "Select an object inside a rectangle, lasso or under a point",
            json!({ "type": "object", "properties": object }),
            has_active_doc,
            handle_object,
            true,
        ),
        cmd_schema(
            "painter.select.subject",
            "Select Subject",
            "Select the salient foreground with classical image segmentation",
            json!({ "type": "object", "properties": common }),
            has_active_doc,
            handle_subject,
            true,
        ),
        scan,
        result,
    ]
}
