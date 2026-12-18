use super::{cmd_schema, has_active_doc};
use crate::{brush_workflow, raster_geometry, scratchpad};
use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

pub(super) fn commands() -> Vec<CommandSpec> {
    let points = json!({"type":"array","minItems":1,"maxItems":4096,"items":{"oneOf":[
    {"type":"array","minItems":2,"maxItems":3,"items":{"type":"number"}},
    {"type":"object","required":["x","y"],"properties":{"x":{"type":"number"},"y":{"type":"number"},"pressure":{"type":"number","minimum":0,"maximum":1},"tilt_x":{"type":"number","minimum":-1,"maximum":1},"tilt_y":{"type":"number","minimum":-1,"maximum":1}}}
    ]}});
    vec![
        cmd_schema(
            "painter.brushes.slot",
            "Ten Brushes",
            "Assign a preset ID (default current brush) or select quick slot 1..10",
            json!({"type":"object","required":["slot","action"],"properties":{"slot":{"type":"integer","minimum":1,"maximum":10},"action":{"type":"string","enum":["assign","select"]},"id":{"type":"string","minLength":1}}}),
            always_enabled,
            brush_workflow::slot,
            false,
        ),
        cmd_schema(
            "painter.brushes.tweaks",
            "Temporary brush settings",
            "Save or reset temporary brush tweaks, remember changes when switching presets, return recent brush history and slots",
            json!({"type":"object","required":["action"],"properties":{"action":{"type":"string","enum":["save","reset","remember"]},"enabled":{"type":"boolean"}},"if":{"properties":{"action":{"const":"remember"}}},"then":{"required":["enabled"]}}),
            always_enabled,
            brush_workflow::tweaks,
            false,
        ),
        cmd_schema(
            "painter.brush.geometry",
            "Brush geometry",
            "Select freehand or raster shape drawing with the active brush",
            json!({"type":"object","required":["kind"],"properties":{"kind":{"type":"string","enum":["freehand","line","rectangle","ellipse","polyline","bezier"]}}}),
            always_enabled,
            raster_geometry::select,
            false,
        ),
        cmd_schema(
            "painter.stroke.geometry",
            "Raster brush geometry",
            "Stroke line, rectangle or ellipse (two corners), polyline (2+ vertices), cubic Bezier (start, two handles, end) with active brush dynamics",
            json!({"type":"object","required":["kind","points"],"properties":{"kind":{"type":"string","enum":["line","rectangle","ellipse","polyline","bezier"]},"points":points,"seed":{"type":"integer","minimum":0}}}),
            has_active_doc,
            raster_geometry::apply,
            true,
        ),
        cmd_schema(
            "painter.brush.scratchpad",
            "Brush scratchpad",
            "Test active brush strokes on an isolated 432 x 64 surface, clear or inspect pixel hash",
            json!({"type":"object","required":["action"],"properties":{"action":{"type":"string","enum":["stroke","clear","inspect"]},"points":points},"if":{"properties":{"action":{"const":"stroke"}}},"then":{"required":["points"]}}),
            always_enabled,
            scratchpad::run,
            false,
        ),
    ]
}
