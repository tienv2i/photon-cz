use photon_cz_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::{inline_text_handlers, path_edit_handlers, sidebar_ops_handlers, vector_handlers};

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        cmd(
            "painter.shape.set",
            "Shape Options",
            "Configure active Shape/Pen primitive, stroke width, corners, and boolean path op",
            always_enabled,
            vector_handlers::handle_shape_set,
            false,
        ),
        cmd(
            "painter.shape.create",
            "Create Shape Layer",
            "Rasterize a parametric vector shape onto a new or active Vector layer",
            has_active_doc,
            vector_handlers::handle_shape_create,
            true,
        ),
        cmd(
            "painter.pen.begin",
            "Begin Pen Path",
            "Start a vector anchor path session with the Pen tool",
            has_active_doc,
            vector_handlers::handle_pen_begin,
            false,
        ),
        cmd_schema(
            "painter.pen.addPoint",
            "Add Pen Anchor",
            "Append an anchor knot (with optional Bézier handles) to the live Pen path",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "in_ctrl": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "out_ctrl": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "smooth": { "type": "boolean" },
                    "snap_deg": { "type": "number" }
                }
            }),
            has_active_doc,
            vector_handlers::handle_pen_add_point,
            false,
        ),
        cmd_schema(
            "painter.pen.dragHandle",
            "Drag Pen Handle",
            "Adjust the cubic Bézier handles of the most recent Pen anchor knot",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "break_smooth": { "type": "boolean" },
                    "collapse": { "type": "boolean" },
                    "move_anchor": { "type": "boolean" },
                    "snap_deg": { "type": "number" }
                }
            }),
            has_active_doc,
            vector_handlers::handle_pen_drag_handle,
            false,
        ),
        cmd_schema(
            "painter.pen.popPoint",
            "Remove Last Pen Anchor",
            "Remove the most recently added anchor knot from the live Pen path",
            json!({ "type": "object", "properties": {} }),
            has_active_doc,
            vector_handlers::handle_pen_pop_point,
            false,
        ),
        cmd_schema(
            "painter.pen.close",
            "Commit Pen Path",
            "Commit active or supplied Pen points into a Vector layer (open unless `closed` is true)",
            json!({
                "type": "object",
                "properties": {
                    "closed": { "type": "boolean" },
                    "curve": { "type": "boolean" },
                    "points": { "type": "array" }
                }
            }),
            has_active_doc,
            vector_handlers::handle_pen_close,
            true,
        ),
        cmd_schema(
            "painter.pen.finishOpen",
            "Finish Open Path",
            "Commit the active Pen path as an open path with a visible stroke",
            json!({ "type": "object", "properties": { "curve": { "type": "boolean" } } }),
            has_active_doc,
            vector_handlers::handle_pen_finish_open,
            true,
        ),
        cmd_schema(
            "painter.pen.resumeEndpoint",
            "Resume Open Path",
            "Continue an existing open vector subpath from its nearest endpoint",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "tolerance": { "type": "number" }
                }
            }),
            has_active_doc,
            vector_handlers::handle_pen_resume_endpoint,
            false,
        ),
        cmd_schema(
            "painter.pen.setOptions",
            "Pen Options",
            "Configure Pen rubber-band live curve preview",
            json!({ "type": "object", "properties": { "rubber_band": { "type": "boolean" } } }),
            always_enabled,
            vector_handlers::handle_pen_set_options,
            false,
        ),
        cmd_schema(
            "painter.pen.toggleSmooth",
            "Toggle Pen Anchor Smoothness",
            "Switch a live Pen anchor between smooth curve and sharp corner",
            json!({ "type": "object", "properties": { "knot_idx": { "type": "integer" } } }),
            has_active_doc,
            vector_handlers::handle_pen_toggle_smooth,
            false,
        ),
        cmd_schema(
            "painter.path.insertAnchorOnSegment",
            "Insert Anchor On Segment",
            "Insert a shape-preserving anchor on a Bézier segment using de Casteljau split",
            json!({
                "type": "object",
                "properties": {
                    "subpath_idx": { "type": "integer" },
                    "segment_idx": { "type": "integer" },
                    "t": { "type": "number" },
                    "x": { "type": "number" },
                    "y": { "type": "number" }
                }
            }),
            has_active_doc,
            vector_handlers::handle_path_insert_anchor,
            true,
        ),
        cmd(
            "painter.pen.cancel",
            "Cancel Pen Path",
            "Discard the live uncommitted Pen path",
            always_enabled,
            vector_handlers::handle_pen_cancel,
            false,
        ),
        cmd(
            "painter.path.toSelection",
            "Path to Selection",
            "Convert active Vector layer geometry into a SelectionMask",
            has_active_doc,
            vector_handlers::handle_path_to_selection,
            true,
        ),
        cmd(
            "painter.text.setStyle",
            "Type Options",
            "Configure active Type font family, point size, line height, alignment, or text layer color",
            always_enabled,
            vector_handlers::handle_text_set_style,
            false,
        ),
        cmd(
            "painter.text.recolor",
            "Recolor Text Layers",
            "Recolour named Text layers in one undoable step (used by the live Color Picker preview)",
            has_active_doc,
            vector_handlers::handle_text_recolor,
            true,
        ),
        cmd(
            "painter.text.create",
            "Create Text Layer",
            "Layout and rasterize text glyphs via LazyFontCatalog onto a Text layer",
            has_active_doc,
            vector_handlers::handle_text_create,
            true,
        ),
        cmd(
            "painter.dialog.type",
            "Type Tool Dialog",
            "Open modal Type dialog to compose and place a Text layer",
            has_active_doc,
            vector_handlers::handle_dialog_type,
            false,
        ),
        cmd_schema(
            "painter.text.inline.begin",
            "Begin Inline Text Edit",
            "Start live on-canvas inline text editing on an existing Text layer or new Text layer",
            json!({
                "type": "object",
                "properties": {
                    "layer_id": { "type": "integer" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "body": { "type": "string" }
                }
            }),
            has_active_doc,
            inline_text_handlers::handle_inline_text_begin,
            false,
        ),
        cmd_schema(
            "painter.text.inline.update",
            "Update Inline Text",
            "Live-update body, font family, size, leading, tracking, alignment, or color of the active inline text session",
            json!({
                "type": "object",
                "properties": {
                    "body": { "type": "string" },
                    "family": { "type": "string" },
                    "size_pt": { "type": "number" },
                    "line_height_mul": { "type": "number" },
                    "tracking": { "type": "number" },
                    "align": { "type": "string" },
                    "color": {}
                }
            }),
            has_active_doc,
            inline_text_handlers::handle_inline_text_update,
            false,
        ),
        cmd_schema(
            "painter.text.inline.commit",
            "Commit Inline Text",
            "Commit the active inline text editing session as one atomic Undo step",
            json!({
                "type": "object",
                "properties": {
                    "body": { "type": "string" }
                }
            }),
            has_active_doc,
            inline_text_handlers::handle_inline_text_commit,
            true,
        ),
        cmd(
            "painter.text.inline.cancel",
            "Cancel Inline Text",
            "Discard the active inline text editing session and restore pre-session state",
            always_enabled,
            inline_text_handlers::handle_inline_text_cancel,
            false,
        ),
        cmd(
            "painter.path.selectNode",
            "Select Path Anchor",
            "Hit-test and select a vector anchor point or Bézier handle",
            has_active_doc,
            path_edit_handlers::handle_path_select_node,
            false,
        ),
        cmd(
            "painter.path.moveNodeBegin",
            "Begin Path Anchor Edit",
            "Start dragging a vector anchor or Bézier control handle",
            has_active_doc,
            path_edit_handlers::handle_path_move_node_begin,
            false,
        ),
        cmd(
            "painter.path.moveNodeStep",
            "Step Path Anchor Edit",
            "Live preview dragging a vector anchor or Bézier control handle",
            has_active_doc,
            path_edit_handlers::handle_path_move_node_step,
            false,
        ),
        cmd(
            "painter.path.moveNodeEnd",
            "Commit Path Anchor Edit",
            "Commit vector anchor or Bézier handle edit as one Undo step",
            has_active_doc,
            path_edit_handlers::handle_path_move_node_end,
            false,
        ),
        cmd(
            "painter.path.commitNodeEdit",
            "Edit Path Anchor",
            "Apply vector anchor or Bézier handle offset",
            has_active_doc,
            path_edit_handlers::handle_path_commit_node_edit,
            true,
        ),
        cmd(
            "painter.path.moveNodeCancel",
            "Cancel Path Anchor Edit",
            "Restore vector path before anchor drag",
            has_active_doc,
            path_edit_handlers::handle_path_move_node_cancel,
            false,
        ),
        cmd(
            "painter.path.deleteNode",
            "Delete Path Anchor",
            "Remove the selected vector anchor knot",
            has_active_doc,
            path_edit_handlers::handle_path_delete_node,
            true,
        ),
        cmd(
            "painter.path.toggleSmooth",
            "Toggle Smooth Anchor",
            "Switch selected vector anchor between corner and smooth Bézier handles",
            has_active_doc,
            path_edit_handlers::handle_path_toggle_smooth,
            true,
        ),
        cmd_schema(
            "painter.paths.save",
            "Save Work Path",
            "Save the current pen path, vector layer path, selection bounds, or explicit points as a named work path",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "closed": { "type": "boolean" },
                    "points": { "type": "array" }
                }
            }),
            has_active_doc,
            sidebar_ops_handlers::handle_paths_save,
            true,
        ),
        cmd_schema(
            "painter.paths.select",
            "Select Saved Path",
            "Select a saved work path by ID (or null to deselect)",
            json!({ "type": "object", "properties": { "id": { "type": ["integer", "null"] } } }),
            has_active_doc,
            sidebar_ops_handlers::handle_paths_select,
            false,
        ),
        cmd_schema(
            "painter.paths.toggleVisible",
            "Toggle Path Visibility",
            "Show or hide a saved work path overlay",
            json!({
                "type": "object",
                "properties": { "id": { "type": "integer" }, "visible": { "type": "boolean" } }
            }),
            has_active_doc,
            sidebar_ops_handlers::handle_paths_toggle_visible,
            true,
        ),
        cmd_schema(
            "painter.paths.delete",
            "Delete Saved Path",
            "Delete a saved work path from the document",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            sidebar_ops_handlers::handle_paths_delete,
            true,
        ),
        cmd_schema(
            "painter.paths.fill",
            "Fill Saved Path",
            "Fill a saved work path onto the active raster layer using the foreground or specified color",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            sidebar_ops_handlers::handle_paths_fill,
            true,
        ),
        cmd_schema(
            "painter.paths.stroke",
            "Stroke Saved Path",
            "Stroke a saved work path onto the active raster layer",
            json!({
                "type": "object",
                "properties": { "id": { "type": "integer" }, "width": { "type": "number" } }
            }),
            has_active_doc,
            sidebar_ops_handlers::handle_paths_stroke,
            true,
        ),
        cmd_schema(
            "painter.paths.toSelection",
            "Saved Path to Selection",
            "Convert a saved work path into the active document selection mask",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            sidebar_ops_handlers::handle_paths_to_selection,
            true,
        ),
    ]
}
