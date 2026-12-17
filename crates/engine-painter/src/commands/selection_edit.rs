use photon_painter_engine_core::registry::CommandSpec;
use serde_json::{Value, json};

use super::{cmd, cmd_schema};
use crate::{selection_extra_handlers as select, selection_stroke_fill as edit};

pub(super) fn commands() -> Vec<CommandSpec> {
    let related = json!({
        "type": "object",
        "properties": {
            "tolerance": { "type": "integer", "minimum": 0, "maximum": 255 },
            "anti_alias": { "type": "boolean" },
            "sample_all_layers": { "type": "boolean" }
        }
    });
    vec![
        cmd(
            "painter.select.reselect",
            "Reselect",
            "Restore the most recently deselected region",
            select::can_reselect,
            select::handle_reselect,
            true,
        ),
        cmd_schema(
            "painter.select.grow",
            "Grow Selection",
            "Expand selection into contiguous matching colors",
            related.clone(),
            edit::has_selection,
            select::handle_grow,
            true,
        ),
        cmd_schema(
            "painter.select.similar",
            "Select Similar",
            "Select matching colors across the canvas",
            related,
            edit::has_selection,
            select::handle_similar,
            true,
        ),
        cmd_schema(
            "painter.edit.fill",
            "Fill Selection",
            "Fill the selection or active layer",
            edit_schema(false),
            edit::can_fill,
            edit::handle_fill,
            true,
        ),
        cmd_schema(
            "painter.edit.stroke",
            "Stroke Selection",
            "Paint an outline around the selection",
            edit_schema(true),
            edit::can_stroke,
            edit::handle_stroke,
            true,
        ),
        cmd(
            "painter.dialog.edit.fill",
            "Fill Selection Dialog",
            "Open Fill options",
            edit::can_fill,
            edit::handle_fill_dialog,
            false,
        ),
        cmd(
            "painter.dialog.edit.stroke",
            "Stroke Selection Dialog",
            "Open Stroke options",
            edit::can_stroke,
            edit::handle_stroke_dialog,
            false,
        ),
    ]
}

fn edit_schema(stroke: bool) -> Value {
    let blend_modes: Vec<_> = crate::paint::BrushBlendMode::ALL.iter().map(|mode| mode.id()).collect();
    let mut properties = json!({
        "color": { "anyOf": [{ "type": "string" }, { "type": "array", "minItems": 3, "maxItems": 4,
            "items": { "type": "integer", "minimum": 0, "maximum": 255 } }] },
        "opacity": { "type": "number", "minimum": 1, "maximum": 100 },
        "blend_mode": { "type": "string", "enum": blend_modes },
        "preserve_transparency": { "type": "boolean" }
    });
    if stroke {
        properties["width"] = json!({ "type": "number", "minimum": 1, "maximum": 250 });
        properties["location"] = json!({ "type": "string", "enum": ["inside", "center", "outside"] });
        properties["mode"] = json!({ "type": "string", "enum": ["line", "brush"] });
    } else {
        properties["contents"] = json!({ "type": "string", "enum": ["foreground", "background", "color", "pattern"] });
    }
    json!({ "type": "object", "properties": properties })
}
