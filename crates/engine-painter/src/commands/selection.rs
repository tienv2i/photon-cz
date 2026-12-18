use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::{float_selection, handlers, selection_extra_handlers, selection_handlers};

pub(super) fn commands() -> Vec<CommandSpec> {
    let radius_schema = |min: f64, max: f64, default: f64| {
        json!({
            "type": "object",
            "properties": {
                "radius": { "type": "number", "minimum": min, "maximum": max, "default": default }
            }
        })
    };
    let shape_schema = |geometry: serde_json::Value, required: serde_json::Value| {
        let mut properties = json!({
            "mode": { "type": "string", "enum": ["replace", "add", "subtract", "intersect"] },
            "feather": { "type": "number", "minimum": 0, "maximum": 250 },
            "anti_alias": { "type": "boolean" }
        });
        if let (Some(props), Some(extra)) = (properties.as_object_mut(), geometry.as_object()) {
            props.extend(extra.clone());
        }
        json!({ "type": "object", "properties": properties, "required": required })
    };
    vec![
        cmd(
            "painter.view.toggleSelectionEdges",
            "Show Selection Edges",
            "Toggle display of the selection outline",
            has_active_doc,
            selection_extra_handlers::handle_toggle_selection_edges,
            false,
        ),
        cmd(
            "painter.select.all",
            "Select All",
            "Select entire document bounds",
            has_active_doc,
            selection_handlers::handle_select_all,
            true,
        ),
        cmd(
            "painter.select.deselect",
            "Deselect",
            "Clear active selection mask",
            has_active_doc,
            selection_handlers::handle_select_deselect,
            true,
        ),
        cmd(
            "painter.select.invert",
            "Invert Selection",
            "Invert active selection mask",
            has_active_doc,
            selection_handlers::handle_select_invert,
            true,
        ),
        cmd_schema(
            "painter.select.rect",
            "Rectangular Marquee",
            "Set or combine rectangular selection region",
            shape_schema(
                json!({
                    "x0": { "type": "number" }, "y0": { "type": "number" },
                    "x1": { "type": "number" }, "y1": { "type": "number" },
                    "x": { "type": "number" }, "y": { "type": "number" },
                    "width": { "type": "number" }, "height": { "type": "number" },
                    "shape": { "type": "string", "enum": ["rect", "ellipse"] }
                }),
                json!([]),
            ),
            has_active_doc,
            selection_handlers::handle_select_rect,
            true,
        ),
        cmd_schema(
            "painter.select.lasso",
            "Lasso Selection",
            "Set or combine polygon lasso selection",
            shape_schema(json!({ "points": { "type": "array" } }), json!(["points"])),
            has_active_doc,
            selection_handlers::handle_select_lasso,
            true,
        ),
        cmd(
            "painter.select.delete",
            "Clear Selection",
            "Erase selected pixels on active raster layer",
            has_active_doc,
            selection_handlers::handle_select_delete,
            true,
        ),
        cmd(
            "painter.edit.copy",
            "Copy",
            "Copy selected pixels from active layer to clipboard",
            has_active_doc,
            selection_handlers::handle_edit_copy,
            false,
        ),
        cmd(
            "painter.edit.copyMerged",
            "Copy Merged",
            "Copy merged visible pixels across all layers to clipboard",
            has_active_doc,
            selection_handlers::handle_edit_copy_merged,
            false,
        ),
        cmd(
            "painter.edit.cut",
            "Cut",
            "Copy selected pixels and erase them from active raster layer",
            has_active_doc,
            selection_handlers::handle_edit_cut,
            true,
        ),
        cmd(
            "painter.edit.paste",
            "Paste",
            "Paste clipboard pixels as a new raster layer above active layer",
            has_active_doc,
            selection_handlers::handle_edit_paste,
            true,
        ),
        cmd(
            "painter.edit.pasteInPlace",
            "Paste in Place",
            "Paste clipboard pixels at their original pixel coordinates as a new layer",
            has_active_doc,
            selection_handlers::handle_edit_paste_in_place,
            true,
        ),
        cmd_schema(
            "painter.clipboard.set",
            "Set Clipboard Pixels",
            "Populate the raster clipboard buffer with straight RGBA8 pixels",
            json!({
                "type": "object",
                "required": ["width", "height", "rgba"],
                "properties": {
                    "width": { "type": "integer", "minimum": 1 },
                    "height": { "type": "integer", "minimum": 1 },
                    "rgba": { "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 255 } },
                    "offset_x": { "type": "integer", "default": 0 },
                    "offset_y": { "type": "integer", "default": 0 },
                    "from_system": { "type": "boolean", "default": true }
                }
            }),
            |_| Ok(()),
            selection_handlers::handle_clipboard_set,
            false,
        ),
        cmd_schema(
            "painter.select.magic_wand",
            "Magic Wand",
            "Select pixels matching seed color within tolerance",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "tolerance": { "type": "integer", "minimum": 0, "maximum": 255, "default": 32 },
                    "contiguous": { "type": "boolean", "default": true },
                    "anti_alias": { "type": "boolean", "default": true },
                    "sample_all_layers": { "type": "boolean", "default": false },
                    "op": { "type": "string", "enum": ["replace", "add", "subtract", "intersect"], "default": "replace" }
                }
            }),
            has_active_doc,
            selection_extra_handlers::handle_select_magic_wand,
            true,
        ),
        cmd_schema(
            "painter.select.quick",
            "Quick Select",
            "Brush-seeded tolerance-adaptive selection grow along stroke points",
            json!({
                "type": "object",
                "properties": {
                    "points": { "type": "array" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number", "minimum": 1.0, "maximum": 500.0 },
                    "size": { "type": "number", "minimum": 1.0, "maximum": 1000.0, "default": 30.0 },
                    "tolerance": { "type": "integer", "minimum": 0, "maximum": 255, "default": 32 },
                    "anti_alias": { "type": "boolean" },
                    "sample_all_layers": { "type": "boolean", "default": false },
                    "op": { "type": "string", "enum": ["add", "subtract", "replace", "intersect"], "default": "add" }
                }
            }),
            has_active_doc,
            selection_extra_handlers::handle_select_quick,
            true,
        ),
        cmd_schema(
            "painter.select.options.set",
            "Selection Options",
            "Update persistent Quick Select / Magic Wand options",
            json!({
                "type": "object",
                "properties": {
                    "tolerance": { "type": "integer", "minimum": 0, "maximum": 255 },
                    "contiguous": { "type": "boolean" },
                    "anti_alias": { "type": "boolean" },
                    "sample_all_layers": { "type": "boolean" },
                    "op": { "type": "string", "enum": ["replace", "add", "subtract", "intersect"] },
                    "feather": { "type": "number", "minimum": 0, "maximum": 250 },
                    "marquee_style": { "type": "string", "enum": ["normal", "fixed_ratio", "fixed_size"] },
                    "ratio_w": { "type": "number", "minimum": 0.1, "maximum": 100 },
                    "ratio_h": { "type": "number", "minimum": 0.1, "maximum": 100 },
                    "fixed_w": { "type": "number", "minimum": 1, "maximum": 32768 },
                    "fixed_h": { "type": "number", "minimum": 1, "maximum": 32768 },
                    "wand_mode": { "type": "string", "enum": ["quick_select", "magic_wand", "object_selection"] },
                    "object_finder": { "type": "boolean" },
                    "object_lasso": { "type": "boolean" },
                    "object_show_all": { "type": "boolean" },
                    "tint": { "type": "array", "minItems": 3, "maxItems": 3, "items": { "type": "integer", "minimum": 0, "maximum": 255 } },
                    "tint_preset": { "type": "string", "enum": crate::SELECTION_TINT_PRESETS.map(|(id, _, _)| id) },
                    "tint_opacity": { "type": "integer", "minimum": 0, "maximum": 255 },
                    "marquee_mode": { "type": "string", "enum": ["rect", "ellipse"] },
                    "lasso_mode": { "type": "string", "enum": ["freehand", "polygonal", "magnetic"] },
                    "magnetic_width": { "type": "number", "minimum": 4, "maximum": 64 },
                    "magnetic_contrast": { "type": "number", "minimum": 0, "maximum": 1 },
                    "magnetic_frequency": { "type": "number", "minimum": 0, "maximum": 100 }
                }
            }),
            always_enabled,
            selection_extra_handlers::handle_select_options_set,
            false,
        ),
        cmd(
            "painter.select.quick_mask.toggle",
            "Toggle Quick Mask",
            "Toggle Quick Mask editing mode",
            always_enabled,
            handlers::handle_toggle_quick_mask,
            false,
        ),
        cmd_schema(
            "painter.select.save_to_channel",
            "Save Selection",
            "Save current selection to a new or existing Alpha channel",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" },
                    "op": { "type": "string", "enum": ["new", "replace", "add", "subtract", "intersect"] },
                    "indicates": { "type": "string", "enum": ["masked_areas", "selected_areas"] }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_select_save_to_channel,
            true,
        ),
        cmd_schema(
            "painter.select.load_from_channel",
            "Load Selection",
            "Load selection from an Alpha channel or composite luminosity",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "source": {
                        "type": "string",
                        "enum": ["channel", "composite", "luminosity", "r", "g", "b", "c", "m", "y", "k"]
                    },
                    "op": { "type": "string", "enum": ["replace", "add", "subtract", "intersect"] },
                    "invert": { "type": "boolean" }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_select_load_from_channel,
            true,
        ),
        cmd_schema(
            "painter.select.fromLayer",
            "Select from Layer",
            "Load selection from a layer's alpha transparency or its layer mask",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "target": { "type": "string", "enum": ["content", "mask"] },
                    "op": { "type": "string", "enum": ["replace", "add", "subtract", "intersect"] }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_select_from_layer,
            true,
        ),
        cmd(
            "painter.dialog.saveSelection",
            "Save Selection Dialog",
            "Open modal dialog to save active selection into an Alpha channel",
            has_active_doc,
            crate::alpha_channel_handlers::handle_dialog_save_selection,
            false,
        ),
        cmd(
            "painter.dialog.loadSelection",
            "Load Selection Dialog",
            "Open modal dialog to load a channel or composite luminosity as selection",
            has_active_doc,
            crate::alpha_channel_handlers::handle_dialog_load_selection,
            false,
        ),
        cmd_schema(
            "painter.select.modify.feather",
            "Feather Selection",
            "Soften selection edges with a Gaussian blur",
            radius_schema(0.1, 500.0, 4.0),
            has_active_doc,
            selection_extra_handlers::handle_select_modify_feather,
            true,
        ),
        cmd_schema(
            "painter.select.modify.expand",
            "Expand Selection",
            "Grow selection outward by pixel radius",
            radius_schema(1.0, 500.0, 4.0),
            has_active_doc,
            selection_extra_handlers::handle_select_modify_expand,
            true,
        ),
        cmd_schema(
            "painter.select.modify.contract",
            "Contract Selection",
            "Shrink selection inward by pixel radius",
            radius_schema(1.0, 500.0, 4.0),
            has_active_doc,
            selection_extra_handlers::handle_select_modify_contract,
            true,
        ),
        cmd_schema(
            "painter.select.modify.smooth",
            "Smooth Selection",
            "Round jagged selection boundaries",
            radius_schema(1.0, 500.0, 4.0),
            has_active_doc,
            selection_extra_handlers::handle_select_modify_smooth,
            true,
        ),
        cmd_schema(
            "painter.select.modify.border",
            "Border Selection",
            "Convert selection into a soft border band",
            radius_schema(1.0, 200.0, 4.0),
            has_active_doc,
            selection_extra_handlers::handle_select_modify_border,
            true,
        ),
        cmd(
            "painter.dialog.select.feather",
            "Feather Selection Dialog",
            "Open numeric Feather Selection dialog",
            has_active_doc,
            selection_extra_handlers::handle_dialog_select_feather,
            false,
        ),
        cmd(
            "painter.dialog.select.expand",
            "Expand Selection Dialog",
            "Open numeric Expand Selection dialog",
            has_active_doc,
            selection_extra_handlers::handle_dialog_select_expand,
            false,
        ),
        cmd(
            "painter.dialog.select.contract",
            "Contract Selection Dialog",
            "Open numeric Contract Selection dialog",
            has_active_doc,
            selection_extra_handlers::handle_dialog_select_contract,
            false,
        ),
        cmd(
            "painter.dialog.select.smooth",
            "Smooth Selection Dialog",
            "Open numeric Smooth Selection dialog",
            has_active_doc,
            selection_extra_handlers::handle_dialog_select_smooth,
            false,
        ),
        cmd(
            "painter.dialog.select.border",
            "Border Selection Dialog",
            "Open numeric Border Selection dialog",
            has_active_doc,
            selection_extra_handlers::handle_dialog_select_border,
            false,
        ),
        cmd_schema(
            "painter.view.rotate",
            "Rotate View",
            "Set or adjust non-destructive canvas view rotation",
            json!({
                "type": "object",
                "properties": {
                    "angle_deg": { "type": "number" },
                    "delta_deg": { "type": "number" }
                }
            }),
            has_active_doc,
            handlers::handle_view_rotate,
            false,
        ),
        cmd(
            "painter.view.rotate.reset",
            "Reset View Rotation",
            "Reset canvas view rotation to 0 degrees",
            has_active_doc,
            handlers::handle_view_rotate_reset,
            false,
        ),
        cmd_schema(
            "painter.select.float",
            "Float Selection",
            "Cut or copy selected pixels into a live floating offset",
            json!({
                "type": "object",
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "copy": { "type": "boolean" },
                    "absolute": { "type": "boolean" },
                    "preview": { "type": "boolean" }
                }
            }),
            has_active_doc,
            float_selection::handle_select_float,
            false,
        ),
        cmd(
            "painter.select.drop",
            "Drop Floating Selection",
            "Commit floating selection pixels into active layer as one Undo step",
            has_active_doc,
            float_selection::handle_select_drop,
            true,
        ),
        cmd(
            "painter.select.floatCancel",
            "Cancel Floating Selection",
            "Restore layer pixels and selection before floating drag",
            has_active_doc,
            float_selection::handle_select_float_cancel,
            false,
        ),
        cmd_schema(
            "painter.select.translate",
            "Move Selection",
            "Translate active selection outline without altering layer pixels",
            json!({
                "type": "object",
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" }
                }
            }),
            has_active_doc,
            float_selection::handle_select_translate,
            true,
        ),
        cmd_schema(
            "painter.select.outlineMoveBegin",
            "Begin Selection Outline Drag",
            "Start dragging selection outline without touching layer pixels",
            json!({
                "type": "object",
                "properties": { "preview": { "type": "boolean" } }
            }),
            has_active_doc,
            float_selection::handle_select_outline_move_begin,
            false,
        ),
        cmd_schema(
            "painter.select.outlineMoveStep",
            "Step Selection Outline Drag",
            "Translate selection outline live during drag",
            json!({
                "type": "object",
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "absolute": { "type": "boolean" }
                }
            }),
            has_active_doc,
            float_selection::handle_select_outline_move_step,
            false,
        ),
        cmd(
            "painter.select.outlineMoveEnd",
            "Move Selection",
            "Commit selection outline drag as one Undo step",
            has_active_doc,
            float_selection::handle_select_outline_move_end,
            true,
        ),
        cmd(
            "painter.select.outlineMoveCancel",
            "Cancel Selection Outline Drag",
            "Restore selection outline before drag",
            has_active_doc,
            float_selection::handle_select_outline_move_cancel,
            false,
        ),
    ]
}
