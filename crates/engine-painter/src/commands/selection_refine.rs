use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::selection_matting::{
    handle_apply, handle_cancel, handle_dialog, handle_edit, handle_preview, handle_preview_result,
};

pub(super) fn commands() -> Vec<CommandSpec> {
    let edit = json!({
        "type": "object", "required": ["tool", "points"],
        "properties": {
            "tool": { "type": "string", "enum": ["edge_brush", "brush", "lasso", "quick_select"] },
            "points": { "type": "array", "items": { "type": "array", "minItems": 2, "maxItems": 2, "items": { "type": "number" } } },
            "size": { "type": "number", "minimum": 1, "maximum": 500 }, "subtract": { "type": "boolean" }
        }
    });
    let mut properties = json!({
        "radius": { "type": "number", "minimum": 0, "maximum": 64 },
        "smart_radius": { "type": "boolean" },
        "smooth": { "type": "number", "minimum": 0, "maximum": 100 },
        "feather": { "type": "number", "minimum": 0, "maximum": 250 },
        "contrast": { "type": "number", "minimum": 0, "maximum": 100 },
        "shift_edge": { "type": "number", "minimum": -100, "maximum": 100 },
        "invert": { "type": "boolean" },
        "decontaminate": { "type": "boolean" },
        "decontaminate_amount": { "type": "number", "minimum": 0, "maximum": 100 },
        "output": { "type": "string", "enum": ["selection", "layer_mask", "new_layer", "new_layer_with_mask"] },
        "edits": { "type": "array", "maxItems": 128, "items": edit }
    });
    let apply = cmd_schema(
        "painter.select.refineEdge",
        "Refine Edge",
        "Refine a selection and write the chosen output",
        json!({ "type": "object", "properties": properties }),
        has_active_doc,
        handle_apply,
        true,
    );
    properties["view"] = json!({ "type": "string", "enum": [
        "marching_ants", "overlay", "on_black", "on_white", "black_and_white", "on_layers", "onion_skin"
    ] });
    properties["preview_opacity"] = json!({ "type": "number", "minimum": 0, "maximum": 100 });
    properties["show_edge"] = json!({ "type": "boolean" });
    properties["show_original"] = json!({ "type": "boolean" });
    let mut preview = cmd_schema(
        "painter.select.refineEdge.preview",
        "Preview Refine Edge",
        "Compute the latest proxy preview",
        json!({ "type": "object", "properties": properties }),
        has_active_doc,
        handle_preview,
        false,
    );
    preview.journal = false;
    let mut draft = cmd_schema(
        "painter.select.refineEdge.edit",
        "Edit Refine Edge Draft",
        "Queue a draft selection edit and update its preview",
        edit,
        has_active_doc,
        handle_edit,
        false,
    );
    draft.journal = false;
    let mut preview_result = cmd_schema(
        "painter.select.refineEdge.previewResult",
        "Read Refine Edge Preview",
        "Read the completed proxy preview",
        json!({ "type": "object", "properties": { "include_pixels": { "type": "boolean" } } }),
        has_active_doc,
        handle_preview_result,
        false,
    );
    preview_result.journal = false;
    vec![
        apply,
        preview,
        draft,
        preview_result,
        cmd(
            "painter.select.refineEdge.cancel",
            "Cancel Refine Edge Preview",
            "Discard pending edge previews",
            always_enabled,
            handle_cancel,
            false,
        ),
        cmd(
            "painter.dialog.select.refineEdge",
            "Select and Mask",
            "Open the Select and Mask workspace",
            has_active_doc,
            handle_dialog,
            false,
        ),
    ]
}
