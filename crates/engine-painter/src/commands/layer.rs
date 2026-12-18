use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::{
    effects_handlers, handlers, layer_ops_handlers, mask_handlers, move_ops, selection_handlers, svg_export,
    vector_handlers,
};

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        cmd_schema(
            "painter.layer.isolate",
            "Isolate layer",
            "Solo a layer or group and its ancestors, repeat to restore visibility",
            json!({"type":"object","properties":{"id":{"type":"integer","minimum":1}}}),
            has_active_doc,
            crate::canvas_options::isolate,
            true,
        ),
        cmd_schema(
            "painter.layer.filterLabel",
            "Filter layer labels",
            "Filter layers by color label and return matching IDs",
            json!({"type":"object","required":["color"],"properties":{"color":{"type":"string","enum":["all","none","red","orange","yellow","green","blue","violet","gray"]}}}),
            has_active_doc,
            crate::canvas_options::filter,
            false,
        ),
        cmd(
            "painter.layer.add",
            "New Layer",
            "Append a blank raster layer on top",
            has_active_doc,
            handlers::handle_layer_add,
            true,
        ),
        cmd_schema(
            "painter.layer.addVector",
            "New Vector Layer",
            "Append a blank vector layer on top",
            json!({
                "type": "object",
                "properties": { "name": { "type": "string" } }
            }),
            has_active_doc,
            handlers::handle_layer_add_vector,
            true,
        ),
        cmd(
            "painter.layer.select",
            "Select Layer",
            "Set active layer by id",
            has_active_doc,
            handlers::handle_layer_select,
            false,
        ),
        cmd(
            "painter.layer.setVisibility",
            "Toggle Visibility",
            "Set or toggle layer visibility",
            has_active_doc,
            handlers::handle_layer_set_visibility,
            true,
        ),
        cmd(
            "painter.layer.setOpacity",
            "Layer Opacity",
            "Set layer opacity in [0, 1]",
            has_active_doc,
            handlers::handle_layer_set_opacity,
            true,
        ),
        cmd(
            "painter.layer.setBlend",
            "Layer Blend Mode",
            "Set layer blend mode",
            has_active_doc,
            handlers::handle_layer_set_blend,
            true,
        ),
        cmd(
            "painter.layer.delete",
            "Delete Layer",
            "Remove layer by id",
            has_active_doc,
            handlers::handle_layer_delete,
            true,
        ),
        cmd(
            "painter.layer.rasterize",
            "Rasterize Layer",
            "Convert an active Vector or Text layer into editable Raster pixels",
            has_active_doc,
            vector_handlers::handle_layer_rasterize,
            true,
        ),
        cmd(
            "painter.layer.copySvg",
            "Copy Layer SVG",
            "Serialize a Vector layer's paths, fill, and stroke as an SVG string",
            has_active_doc,
            svg_export::handle_layer_copy_svg,
            false,
        ),
        cmd(
            "painter.layer.move",
            "Move Layer",
            "Translate active raster layer by integer delta",
            has_active_doc,
            selection_handlers::handle_layer_move,
            true,
        ),
        cmd(
            "painter.layer.moveBegin",
            "Begin Layer Move",
            "Start interactive raster layer drag",
            has_active_doc,
            selection_handlers::handle_layer_move_begin,
            false,
        ),
        cmd_schema(
            "painter.layer.moveStep",
            "Step Layer Move",
            "Incrementally translate active raster layer",
            json!({
                "type": "object",
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "absolute": { "type": "boolean" },
                    "preview": { "type": "boolean" }
                }
            }),
            has_active_doc,
            selection_handlers::handle_layer_move_step,
            false,
        ),
        cmd(
            "painter.layer.moveEnd",
            "Move Layer",
            "Commit interactive raster layer drag as one Undo step",
            has_active_doc,
            selection_handlers::handle_layer_move_end,
            true,
        ),
        cmd(
            "painter.layer.moveCancel",
            "Cancel Layer Move",
            "Restore pre-drag raster layer surface",
            has_active_doc,
            selection_handlers::handle_layer_move_cancel,
            false,
        ),
        cmd_schema(
            "painter.mask.add",
            "Add Layer Mask",
            "Attach a non-destructive 8-bit layer mask to the active layer",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "mode": { "type": "string", "enum": ["reveal_all", "hide_all", "from_selection"] }
                }
            }),
            has_active_doc,
            mask_handlers::handle_mask_add,
            true,
        ),
        cmd_schema(
            "painter.mask.fromSelection",
            "Mask from Selection",
            "Create a layer mask initialized from the current selection",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            mask_handlers::handle_mask_from_selection,
            true,
        ),
        cmd_schema(
            "painter.mask.remove",
            "Remove Layer Mask",
            "Remove the non-destructive layer mask without altering layer pixels",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            mask_handlers::handle_mask_remove,
            true,
        ),
        cmd_schema(
            "painter.mask.apply",
            "Apply Layer Mask",
            "Permanently bake the layer mask into layer alpha and remove the mask",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            mask_handlers::handle_mask_apply,
            true,
        ),
        cmd_schema(
            "painter.mask.invert",
            "Invert Layer Mask",
            "Invert all pixel values in the active layer mask",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            mask_handlers::handle_mask_invert,
            true,
        ),
        cmd_schema(
            "painter.mask.toggle",
            "Toggle Layer Mask",
            "Temporarily disable or re-enable the active layer mask",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "enabled": { "type": "boolean" }
                }
            }),
            has_active_doc,
            mask_handlers::handle_mask_toggle,
            true,
        ),
        cmd_schema(
            "painter.mask.update",
            "Update Layer Mask Properties",
            "Update layer mask density, inverted, linked, or enabled flags",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "enabled": { "type": "boolean" },
                    "inverted": { "type": "boolean" },
                    "density": { "type": "number" },
                    "linked": { "type": "boolean" }
                }
            }),
            has_active_doc,
            mask_handlers::handle_mask_update,
            true,
        ),
        cmd_schema(
            "painter.mask.setTarget",
            "Set Layer Edit Target",
            "Switch active editing target between Layer Content and Layer Mask",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "target": { "type": "string", "enum": ["content", "mask"] }
                },
                "required": ["target"]
            }),
            has_active_doc,
            mask_handlers::handle_mask_set_target,
            false,
        ),
        cmd_schema(
            "painter.colorizeMask.create",
            "Create Colorize Strokes Layer",
            "Create an empty raster layer for rough color key-strokes linked to the active lineart layer",
            json!({ "type": "object", "properties": { "name": { "type": "string" } } }),
            has_active_doc,
            crate::colorize_mask::handle_colorize_create,
            true,
        ),
        cmd_schema(
            "painter.colorizeMask.solve",
            "Solve Colorize Mask",
            "Auto-flat lineart from key-stroke color seeds using multi-label geodesic propagation (sync or async)",
            json!({
                "type": "object",
                "properties": {
                    "lineart_id": { "type": "integer", "minimum": 1 },
                    "strokes_id": { "type": "integer", "minimum": 1 },
                    "output_name": { "type": "string" },
                    "threshold": { "type": "integer", "minimum": 1, "maximum": 255 },
                    "gap_close": { "type": "integer", "minimum": 0, "maximum": 8 },
                    "transparent_color": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 0, "maximum": 255 },
                        "minItems": 3,
                        "maxItems": 3
                    },
                    "async": { "type": "boolean" }
                }
            }),
            has_active_doc,
            crate::colorize_mask::handle_colorize_solve,
            true,
        ),
        cmd_schema(
            "painter.colorizeMask.status",
            "Colorize Mask Status",
            "Inspect the background Colorize Mask worker state",
            json!({ "type": "object" }),
            always_enabled,
            crate::colorize_mask::handle_colorize_status,
            false,
        ),
        cmd_schema(
            "painter.colorizeMask.apply",
            "Apply Colorize Mask Result",
            "Insert the finished background Colorize Mask output layer below the lineart layer",
            json!({ "type": "object" }),
            has_active_doc,
            crate::colorize_mask::handle_colorize_apply,
            true,
        ),
        cmd_schema(
            "painter.mask.filter.set",
            "Set Filter Mask",
            "Attach or update a non-destructive filter/adjustment mask on a layer",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "kind": { "type": "string", "minLength": 1 },
                    "filter": { "type": "object" },
                    "enabled": { "type": "boolean" },
                    "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0 }
                }
            }),
            has_active_doc,
            crate::nd_masks::handle_filter_mask_set,
            true,
        ),
        cmd_schema(
            "painter.mask.filter.remove",
            "Remove Filter Mask",
            "Remove the non-destructive filter mask from a layer",
            json!({ "type": "object", "properties": { "id": { "type": "integer", "minimum": 1 } } }),
            has_active_doc,
            crate::nd_masks::handle_filter_mask_remove,
            true,
        ),
        cmd_schema(
            "painter.mask.transform.set",
            "Set Transform Mask",
            "Attach or update a non-destructive 2D affine transform mask on a layer",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "scale_x": { "type": "number", "minimum": 0.01, "maximum": 100.0 },
                    "scale_y": { "type": "number", "minimum": 0.01, "maximum": 100.0 },
                    "rotation_deg": { "type": "number" },
                    "enabled": { "type": "boolean" }
                }
            }),
            has_active_doc,
            crate::nd_masks::handle_transform_mask_set,
            true,
        ),
        cmd_schema(
            "painter.mask.transform.remove",
            "Remove Transform Mask",
            "Remove the non-destructive transform mask from a layer",
            json!({ "type": "object", "properties": { "id": { "type": "integer", "minimum": 1 } } }),
            has_active_doc,
            crate::nd_masks::handle_transform_mask_remove,
            true,
        ),
        cmd_schema(
            "painter.layer.addClone",
            "New Clone Layer",
            "Create a non-destructive live clone layer referencing another layer by id",
            json!({
                "type": "object",
                "properties": {
                    "source_id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" }
                }
            }),
            has_active_doc,
            crate::layer_links::handle_layer_add_clone,
            true,
        ),
        cmd_schema(
            "painter.layer.addFile",
            "New File Layer",
            "Create a non-destructive linked image layer backed by an external file path",
            json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "name": { "type": "string" }
                }
            }),
            has_active_doc,
            crate::layer_links::handle_layer_add_file,
            true,
        ),
        cmd_schema(
            "painter.layer.reloadFile",
            "Reload File Layer",
            "Reload a linked file layer's cached pixels from its external path (or a new path)",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "path": { "type": "string", "minLength": 1 }
                }
            }),
            has_active_doc,
            crate::layer_links::handle_layer_reload_file,
            true,
        ),
        cmd_schema(
            "painter.layer.splitAlpha",
            "Split Alpha into Mask",
            "Extract a raster layer's alpha channel into its layer mask and make RGB pixels opaque",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            crate::layer_split::handle_layer_split_alpha,
            true,
        ),
        cmd_schema(
            "painter.layer.splitByColor",
            "Split Layer by Color",
            "Separate a raster layer's non-transparent pixels into one new raster layer per color",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "tolerance": { "type": "integer", "minimum": 0, "maximum": 64 },
                    "max_layers": { "type": "integer", "minimum": 1, "maximum": 64 },
                    "hide_source": { "type": "boolean" }
                }
            }),
            has_active_doc,
            crate::layer_split::handle_layer_split_by_color,
            true,
        ),
        cmd_schema(
            "painter.layer.toggleClippingMask",
            "Toggle Clipping Mask",
            "Clip or release the active layer to the base layer below it",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "clip": { "type": "boolean" }
                }
            }),
            has_active_doc,
            mask_handlers::handle_layer_toggle_clipping_mask,
            true,
        ),
        cmd_schema(
            "painter.layer.setInheritAlpha",
            "Set Inherit Alpha",
            "Toggle or set Krita-style Alpha Inheritance (α) to clip this layer to lower siblings in its group",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "enabled": { "type": "boolean" }
                }
            }),
            has_active_doc,
            mask_handlers::handle_layer_set_inherit_alpha,
            true,
        ),
        cmd_schema(
            "painter.layer.addAdjustment",
            "Add Adjustment Layer",
            "Add a non-destructive adjustment layer (Brightness/Contrast, Levels, Hue/Saturation, Curves, Invert)",
            json!({
                "type": "object",
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": [
                            "brightness_contrast",
                            "levels",
                            "hue_saturation",
                            "curves",
                            "vibrance",
                            "exposure",
                            "color_balance",
                            "posterize",
                            "threshold",
                            "black_and_white",
                            "photo_filter",
                            "gradient_map",
                            "channel_mixer",
                            "shadows_highlights",
                            "gaussian_blur",
                            "sharpen",
                            "pixelate",
                            "invert"
                        ]
                    },
                    "name": { "type": "string" }
                },
                "required": ["kind"]
            }),
            has_active_doc,
            effects_handlers::handle_layer_add_adjustment,
            true,
        ),
        cmd_schema(
            "painter.layer.updateAdjustment",
            "Update Adjustment Layer",
            "Update parameters on an existing non-destructive adjustment layer",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            effects_handlers::handle_layer_update_adjustment,
            true,
        ),
        cmd_schema(
            "painter.layer.setEffects",
            "Set Layer Effects",
            "Configure non-destructive layer effects (Drop Shadow, Stroke, Color Overlay, Outer Glow)",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            effects_handlers::handle_layer_set_effects,
            true,
        ),
        cmd_schema(
            "painter.layer.clearEffects",
            "Clear Layer Effects",
            "Remove all layer effects from the active layer",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            effects_handlers::handle_layer_clear_effects,
            true,
        ),
        cmd_schema(
            "painter.effectsDialog.open",
            "Layer Style Dialog",
            "Open the Layer Style modal dialog for the active layer",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            effects_handlers::handle_effects_dialog_open,
            false,
        ),
        cmd_schema(
            "painter.effects.preview",
            "Preview Layer Style",
            "Live-preview Layer Style and Blending Options without recording an Undo step",
            json!({ "type": "object" }),
            has_active_doc,
            effects_handlers::handle_effects_preview,
            false,
        ),
        cmd_schema(
            "painter.effects.cancel",
            "Cancel Layer Style Preview",
            "Restore pre-dialog Layer Style and Fill Opacity on cancel",
            json!({ "type": "object" }),
            has_active_doc,
            effects_handlers::handle_effects_cancel,
            false,
        ),
        cmd_schema(
            "painter.layer.duplicate",
            "Duplicate Layer",
            "Duplicate the active or specified layer directly above itself",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            layer_ops_handlers::handle_layer_duplicate,
            true,
        ),
        cmd_schema(
            "painter.layer.mergeDown",
            "Merge Down",
            "Merge the active or specified layer into the layer directly below it",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            layer_ops_handlers::handle_layer_merge_down,
            true,
        ),
        cmd_schema(
            "painter.layer.mergeVisible",
            "Merge Visible",
            "Merge all visible layers into one raster layer while keeping hidden layers",
            json!({ "type": "object", "properties": {} }),
            has_active_doc,
            layer_ops_handlers::handle_layer_merge_visible,
            true,
        ),
        cmd_schema(
            "painter.layer.flattenImage",
            "Flatten Image",
            "Flatten all layers into a single Background raster layer",
            json!({ "type": "object", "properties": {} }),
            has_active_doc,
            layer_ops_handlers::handle_layer_flatten_image,
            true,
        ),
        cmd_schema(
            "painter.layer.group",
            "Group Layers",
            "Wrap the active or specified layers into a new layer group",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "ids": { "type": "array", "items": { "type": "integer" } },
                    "name": { "type": "string" }
                }
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_group,
            true,
        ),
        cmd_schema(
            "painter.layer.ungroup",
            "Ungroup Layers",
            "Dissolve a layer group and move its children into the parent stack",
            json!({ "type": "object", "properties": { "id": { "type": "integer" } } }),
            has_active_doc,
            layer_ops_handlers::handle_layer_ungroup,
            true,
        ),
        cmd_schema(
            "painter.layer.toggleLock",
            "Lock Layer",
            "Lock or unlock the active or specified layer against edits",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "locked": { "type": "boolean" }
                }
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_toggle_lock,
            true,
        ),
        cmd_schema(
            "painter.layer.toggleLockAlpha",
            "Lock Alpha",
            "Lock or unlock transparent pixels on the active or specified layer",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "lock_alpha": { "type": "boolean" }
                }
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_toggle_lock_alpha,
            true,
        ),
        cmd_schema(
            "painter.layer.reorder",
            "Reorder Layer",
            "Move a layer up, down, to front/back, into/out of a group or drop at another layer position",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "direction": {
                        "type": "string",
                        "enum": ["up", "down", "top", "bottom", "into_group", "out_of_group"]
                    },
                    "drop_above": {"type":"boolean","description":"Place above drop_at, including across groups"},
                    "drop_at": {"type":"integer","minimum":1},
                    "target_group_id": { "type": "integer" },
                    "parent_id": { "type": ["integer", "null"] },
                    "index": { "type": "integer" }
                }
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_reorder,
            true,
        ),
        cmd_schema(
            "painter.layer.rename",
            "Rename Layer",
            "Rename the active or specified layer",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "name": { "type": "string" }
                },
                "required": ["name"]
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_rename,
            true,
        ),
        cmd_schema(
            "painter.layer.setExpanded",
            "Toggle Group Expanded",
            "Expand or collapse a layer group or all groups in the document",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "all": { "type": "boolean" },
                    "expanded": { "type": "boolean" }
                }
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_set_expanded,
            false,
        ),
        cmd_schema(
            "painter.layer.setLabelColor",
            "Set Layer Label Color",
            "Assign a PhotoCraft color label tag to a layer",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "color": { "type": "string", "enum": ["none", "red", "orange", "yellow", "green", "blue", "violet", "gray"] }
                },
                "required": ["color"]
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_set_label_color,
            true,
        ),
        cmd_schema(
            "painter.layer.addGroup",
            "New Layer Group",
            "Create a new empty layer group above the active layer",
            json!({
                "type": "object",
                "properties": { "name": { "type": "string" } }
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_add_group,
            true,
        ),
        cmd_schema(
            "painter.layer.moveTo",
            "Move Layer Relative",
            "Move a layer above, below, or into a target layer",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "target_id": { "type": "integer" },
                    "position": { "type": "string", "enum": ["above", "below", "into"] }
                },
                "required": ["target_id", "position"]
            }),
            has_active_doc,
            layer_ops_handlers::handle_layer_move_to,
            true,
        ),
        cmd_schema(
            "painter.move.options.set",
            "Move Options",
            "Configure Move tool Auto-Select, target mode, and Show Transform Controls",
            json!({
                "type": "object",
                "properties": {
                    "auto_select": { "type": "boolean" },
                    "target": { "type": "string", "enum": ["layer", "group"] },
                    "show_transform": { "type": "boolean" }
                }
            }),
            always_enabled,
            move_ops::handle_move_options_set,
            false,
        ),
        cmd_schema(
            "painter.layer.pickAt",
            "Auto-Select Layer at Point",
            "Hit-test visible unlocked layers or groups at canvas coordinate",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "target": { "type": "string", "enum": ["layer", "group"] },
                    "select": { "type": "boolean" },
                    "toggle": { "type": "boolean" },
                    "tol": { "type": "number" },
                    "cycle": { "type": "boolean" }
                }
            }),
            has_active_doc,
            move_ops::handle_layer_pick_at,
            false,
        ),
        cmd(
            "painter.layer.selectionUndo",
            "Undo Layer Selection",
            "Restore previous active layer / multi-layer selection (Alt+Z)",
            has_active_doc,
            move_ops::handle_layer_selection_undo,
            false,
        ),
        cmd_schema(
            "painter.layer.selectRect",
            "Select Layers in Rectangle",
            "Select visible movable layers intersecting the canvas rectangle",
            json!({
                "type": "object",
                "required": ["x0", "y0", "x1", "y1"],
                "properties": {
                    "x0": { "type": "number" },
                    "y0": { "type": "number" },
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "add": { "type": "boolean" }
                }
            }),
            has_active_doc,
            move_ops::handle_layer_select_rect,
            false,
        ),
        cmd_schema(
            "painter.layer.align",
            "Align Layer",
            "Align or distribute selected layers within selection or canvas bounds",
            json!({
                "type": "object",
                "required": ["mode"],
                "properties": {
                    "mode": { "type": "string", "enum": ["left", "center_x", "right", "top", "center_y", "bottom", "distribute_x", "distribute_y"] }
                }
            }),
            has_active_doc,
            move_ops::handle_layer_align,
            true,
        ),
        cmd_schema(
            "painter.dialog.removeBackground",
            "Remove Background Dialog",
            "Open the Remove Background dialog with live edge refinement preview",
            json!({ "type": "object", "properties": {} }),
            has_active_doc,
            crate::remove_background::handle_dialog_open,
            false,
        ),
        cmd_schema(
            "painter.layer.removeBackground",
            "Remove Background",
            "Detect the subject and apply a non-destructive refined layer mask hiding the background",
            json!({
                "type": "object",
                "properties": {
                    "layer_id": { "type": "integer" },
                    "sample_all_layers": { "type": "boolean" },
                    "refine": { "type": "boolean" },
                    "radius": { "type": "number", "minimum": 0.0, "maximum": 16.0 },
                    "smart_radius": { "type": "boolean" },
                    "smooth": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "feather": { "type": "number", "minimum": 0.0, "maximum": 50.0 },
                    "contrast": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "shift_edge": { "type": "number", "minimum": -100.0, "maximum": 100.0 }
                }
            }),
            has_active_doc,
            crate::remove_background::handle_apply,
            true,
        ),
        cmd_schema(
            "painter.layer.removeBackground.preview",
            "Preview Remove Background",
            "Live preview Remove Background mask on the active raster layer without undo",
            json!({ "type": "object" }),
            has_active_doc,
            crate::remove_background::handle_preview,
            false,
        ),
        cmd_schema(
            "painter.layer.removeBackground.cancel",
            "Cancel Remove Background",
            "Restore the pre-dialog layer mask when cancelling Remove Background",
            json!({ "type": "object" }),
            has_active_doc,
            crate::remove_background::handle_cancel,
            false,
        ),
    ]
}
