use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::{cmd, cmd_quiet_schema, cmd_schema, has_active_doc};
use crate::{inline_text_handlers, path_edit_handlers, path_multi_ops, sidebar_ops_handlers, vector_handlers};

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
        cmd_schema(
            "painter.shape.updateLive",
            "Update Live Shape",
            "Live-update active parametric shape parameters and stroke/fill styling (undoable)",
            json!({
                "type": "object",
                "properties": {
                    "corner_radius": { "type": "number" },
                    "corners_linked": { "type": "boolean" },
                    "corner_radii": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 },
                    "corner_tl": { "type": "number" },
                    "corner_tr": { "type": "number" },
                    "corner_br": { "type": "number" },
                    "corner_bl": { "type": "number" },
                    "sides": { "type": "integer", "minimum": 3, "maximum": 64 },
                    "star_inner_ratio": { "type": "number", "minimum": 0.1, "maximum": 0.95 },
                    "fill_enabled": { "type": "boolean" },
                    "stroke_enabled": { "type": "boolean" },
                    "stroke_width": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "stroke_cap": { "type": "string", "enum": ["butt", "round", "square"] },
                    "stroke_join": { "type": "string", "enum": ["miter", "round", "bevel"] },
                    "stroke_align": { "type": "string", "enum": ["center", "inside", "outside"] },
                    "stroke_dash": { "type": "string", "enum": ["solid", "dashed", "dotted", "dash_dot"] },
                    "arrowhead": { "type": "string", "enum": ["none", "end", "both"] }
                }
            }),
            has_active_vector_layer,
            vector_handlers::handle_shape_update_live,
            true,
        ),
        cmd_schema(
            "painter.shape.convertToPath",
            "Convert Shape to Path",
            "Convert the active live parametric shape into a free editable Bézier path",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            vector_handlers::handle_shape_convert_to_path,
            true,
        ),
        cmd_schema(
            "painter.path.setFillRule",
            "Set Path Fill Rule",
            "Set Non-Zero or Even-Odd winding fill rule on the active Vector layer",
            json!({
                "type": "object",
                "required": ["rule"],
                "properties": { "rule": { "type": "string", "enum": ["non_zero", "even_odd"] } }
            }),
            has_active_vector_layer,
            crate::vector_ops::handle_path_set_fill_rule,
            true,
        ),
        cmd_schema(
            "painter.path.toggleClosed",
            "Toggle Open / Closed Path",
            "Close open subpaths or open closed subpaths on the active Vector layer",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::vector_ops::handle_path_toggle_closed,
            true,
        ),
        cmd_schema(
            "painter.path.boolean",
            "Vector Boolean Operation",
            "Apply Union/Subtract/Intersect/Exclude across selected vector layers or subpaths",
            json!({
                "type": "object",
                "required": ["op"],
                "properties": { "op": { "type": "string", "enum": ["combine", "subtract", "intersect", "exclude"] } }
            }),
            has_active_vector_layer,
            crate::vector_ops::handle_path_boolean,
            true,
        ),
        cmd_schema(
            "painter.path.combineLayers",
            "Combine Vector Layers",
            "Merge selected vector layers into a single compound vector path layer",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::vector_ops::handle_path_combine_layers,
            true,
        ),
        cmd_schema(
            "painter.path.breakApart",
            "Break Apart Compound Path",
            "Split a multi-subpath vector layer into individual vector objects",
            json!({ "type": "object", "properties": {} }),
            |session| {
                let Some(doc) = session.slot::<crate::doc::PainterDocumentSlot>().ok().and_then(|s| s.active_doc())
                else {
                    return Err("no active document".to_string());
                };
                if crate::vector_ops::can_break_apart_vector(doc) {
                    Ok(())
                } else {
                    Err("active vector object must have at least 2 subpaths".to_string())
                }
            },
            crate::vector_ops::handle_path_break_apart,
            true,
        ),
        cmd_schema(
            "painter.path.strokeToPath",
            "Stroke to Path",
            "Convert the active vector layer's stroke into filled closed outline subpaths",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::vector_geom_ops::handle_path_stroke_to_path,
            true,
        ),
        cmd_schema(
            "painter.path.simplify",
            "Simplify Path",
            "Reduce redundant anchor knots on the active vector layer using RDP simplification",
            json!({
                "type": "object",
                "properties": { "tolerance": { "type": "number", "minimum": 0.25, "maximum": 64.0, "default": 2.0 } }
            }),
            has_active_vector_layer,
            crate::vector_geom_ops::handle_path_simplify,
            true,
        ),
        cmd_schema(
            "painter.path.offset",
            "Offset Path",
            "Expand or inset subpaths on the active vector layer by distance in pixels",
            json!({
                "type": "object",
                "properties": { "distance": { "type": "number", "minimum": -500.0, "maximum": 500.0, "default": 4.0 } }
            }),
            has_active_vector_layer,
            crate::vector_geom_ops::handle_path_offset,
            true,
        ),
        cmd_schema(
            "painter.dialog.path.offset",
            "Offset / Inset Path Dialog",
            "Open numeric Offset / Inset Path dialog",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::vector_geom_ops::handle_dialog_path_offset,
            false,
        ),
        cmd_schema(
            "painter.path.blend",
            "Make Live Blend",
            "Create a live vector Blend layer interpolating between 2+ selected vector layers or subpaths",
            json!({
                "type": "object",
                "properties": {
                    "spacing": { "type": "string", "enum": ["smooth", "steps", "distance"] },
                    "steps": { "type": "integer", "minimum": 1, "maximum": 1000, "default": 5 },
                    "distance": { "type": "number", "minimum": 0.5, "maximum": 1000.0, "default": 10.0 },
                    "orientation": { "type": "string", "enum": ["page", "path"] },
                    "easing_type": { "type": "string", "enum": ["easeIn", "easeOut", "easeInOut", "easeOutIn"] },
                    "ramp": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "color_shift": { "type": "number", "minimum": -100.0, "maximum": 100.0 },
                    "no_spine": { "type": "boolean" }
                }
            }),
            has_active_vector_layer,
            crate::vector_blend::handle_path_blend,
            true,
        ),
        cmd_schema(
            "painter.path.blend.options",
            "Blend Options",
            "Update spacing, orientation, easing, or color shift on the active live Blend layer",
            json!({
                "type": "object",
                "properties": {
                    "spacing": { "type": "string", "enum": ["smooth", "steps", "distance"] },
                    "steps": { "type": "integer", "minimum": 1, "maximum": 1000 },
                    "distance": { "type": "number", "minimum": 0.5, "maximum": 1000.0 },
                    "orientation": { "type": "string", "enum": ["page", "path"] },
                    "easing_type": { "type": "string", "enum": ["easeIn", "easeOut", "easeInOut", "easeOutIn"] },
                    "ramp": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "color_shift": { "type": "number", "minimum": -100.0, "maximum": 100.0 }
                }
            }),
            has_active_blend_layer,
            crate::vector_blend::handle_path_blend_options,
            true,
        ),
        cmd_quiet_schema(
            "painter.path.blend.preview",
            "Preview Blend Options",
            "Non-undoable live preview of Blend Options on the active live Blend layer",
            json!({ "type": "object", "properties": {} }),
            has_active_blend_layer,
            crate::vector_blend::handle_path_blend_preview,
        ),
        cmd_quiet_schema(
            "painter.path.blend.cancelPreview",
            "Cancel Blend Preview",
            "Restore pre-dialog Blend Options when canceling the Blend Options dialog",
            json!({ "type": "object", "properties": {} }),
            always_enabled,
            crate::vector_blend::handle_path_blend_cancel_preview,
        ),
        cmd_schema(
            "painter.path.blend.click",
            "Blend Tool Click",
            "Pick first vector/blend object or click a second vector object/anchor to create or extend a live Blend",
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
            crate::blend_tool::handle_path_blend_click,
            true,
        ),
        cmd_quiet_schema(
            "painter.path.blend.widgetPreview",
            "Preview Blend Spine Widget",
            "Live preview dragging the on-canvas Easing Ramp or Color Shift widget handle",
            json!({
                "type": "object",
                "required": ["control", "value"],
                "properties": {
                    "control": { "type": "string", "enum": ["ramp", "color_shift"] },
                    "value": { "type": "number" }
                }
            }),
            has_active_blend_layer,
            crate::blend_tool::handle_path_blend_widget_preview,
        ),
        cmd_schema(
            "painter.path.blend.widgetCommit",
            "Commit Blend Spine Widget",
            "Commit on-canvas Easing Ramp or Color Shift widget drag as one undoable step",
            json!({
                "type": "object",
                "required": ["control", "value"],
                "properties": {
                    "control": { "type": "string", "enum": ["ramp", "color_shift"] },
                    "value": { "type": "number" }
                }
            }),
            has_active_blend_layer,
            crate::blend_tool::handle_path_blend_widget_commit,
            true,
        ),
        cmd_schema(
            "painter.path.blend.expand",
            "Expand Blend",
            "Convert the active live Blend layer into a group of editable vector step layers",
            json!({ "type": "object", "properties": {} }),
            has_active_blend_layer,
            crate::vector_blend::handle_path_blend_expand,
            true,
        ),
        cmd_schema(
            "painter.path.blend.release",
            "Release Blend",
            "Dissolve the active live Blend layer back into its original key vector layers",
            json!({ "type": "object", "properties": {} }),
            has_active_blend_layer,
            crate::vector_blend::handle_path_blend_release,
            true,
        ),
        cmd_schema(
            "painter.path.blend.replaceSpine",
            "Replace Blend Spine",
            "Replace the active live Blend spine with another selected vector path layer",
            json!({ "type": "object", "properties": {} }),
            can_replace_blend_spine,
            crate::vector_blend::handle_path_blend_replace_spine,
            true,
        ),
        cmd_schema(
            "painter.path.blend.reverseSpine",
            "Reverse Blend Spine",
            "Reverse key order and spine direction on the active live Blend layer",
            json!({ "type": "object", "properties": {} }),
            has_active_blend_layer,
            crate::vector_blend::handle_path_blend_reverse_spine,
            true,
        ),
        cmd_schema(
            "painter.path.blend.reverseFrontToBack",
            "Reverse Blend Front to Back",
            "Reverse Z-order stacking of generated steps on the active live Blend layer",
            json!({ "type": "object", "properties": {} }),
            has_active_blend_layer,
            crate::vector_blend::handle_path_blend_reverse_stack,
            true,
        ),
        cmd_schema(
            "painter.dialog.path.blend",
            "Blend Options Dialog",
            "Open Blend Options dialog to configure or create a live Blend layer",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_or_blend_layer,
            crate::vector_blend::handle_dialog_path_blend,
            false,
        ),
        cmd_schema(
            "painter.path.fromSelection",
            "Selection to Path",
            "Trace the active selection mask contour into a new editable vector layer",
            json!({
                "type": "object",
                "properties": { "tolerance": { "type": "number", "minimum": 0.25, "maximum": 16.0, "default": 1.5 } }
            }),
            has_active_doc,
            crate::vector_geom_ops::handle_path_from_selection,
            true,
        ),
        cmd_schema(
            "painter.shape.swapFillStroke",
            "Swap Fill & Stroke",
            "Swap Fill and Stroke colors and enabled flags on tool defaults and active Vector layer",
            json!({ "type": "object", "properties": {} }),
            |_| Ok(()),
            vector_handlers::handle_shape_swap_fill_stroke,
            true,
        ),
        cmd_schema(
            "painter.shape.recolor",
            "Recolor Vector Fill or Stroke",
            "Live-recolor Fill or Stroke on the active or specified Vector layer",
            json!({
                "type": "object",
                "required": ["color"],
                "properties": {
                    "target": { "type": "string", "enum": ["fill", "stroke"] },
                    "color": { "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 255 }, "minItems": 4, "maxItems": 4 },
                    "layer": { "type": "integer", "minimum": 1 }
                }
            }),
            has_active_doc,
            crate::path_paint_ops::handle_shape_recolor,
            true,
        ),
        cmd_schema(
            "painter.shape.setGradient",
            "Set Vector Gradient",
            "Apply or clear a linear/radial gradient on the active Vector layer's fill or stroke",
            json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "enum": ["fill", "stroke"] },
                    "enabled": { "type": "boolean" },
                    "kind": { "type": "string", "enum": ["linear", "radial", "reflected", "angle", "diamond"] },
                    "x0": { "type": "number" },
                    "y0": { "type": "number" },
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "stops": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "pos": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                                "color": { "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 255 }, "minItems": 4, "maxItems": 4 }
                            }
                        }
                    },
                    "layer": { "type": "integer", "minimum": 1 }
                }
            }),
            has_active_doc,
            crate::path_paint_ops::handle_shape_set_gradient,
            true,
        ),
        cmd_schema(
            "painter.path.strokeWithBrush",
            "Stroke Path with Brush",
            "Paint the active Vector layer or Work Path along its Bézier contour using the live Brush Engine",
            json!({
                "type": "object",
                "properties": {
                    "simulate_pressure": { "type": "boolean" },
                    "new_layer": { "type": "boolean" },
                    "path_id": { "type": "integer", "minimum": 1 },
                    "size": { "type": "number" },
                    "opacity": { "type": "number" },
                    "hardness": { "type": "number" }
                }
            }),
            has_active_doc,
            crate::path_paint_ops::handle_path_stroke_with_brush,
            true,
        ),
        cmd_schema(
            "painter.path.fillToRaster",
            "Fill Path to Raster Layer",
            "Fill the active Vector layer or Work Path onto a Raster layer without modifying the Vector layer",
            json!({
                "type": "object",
                "properties": {
                    "new_layer": { "type": "boolean" },
                    "path_id": { "type": "integer", "minimum": 1 },
                    "color": { "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 255 }, "minItems": 4, "maxItems": 4 }
                }
            }),
            has_active_doc,
            crate::path_paint_ops::handle_path_fill_to_raster,
            true,
        ),
        cmd_schema(
            "painter.vectorBrush.commit",
            "Commit Vector Brush Stroke",
            "Fit freehand brush samples to a smooth editable cubic Bézier subpath with live brush texture",
            json!({
                "type": "object",
                "required": ["points"],
                "properties": {
                    "points": { "type": "array", "minItems": 1, "items": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 } },
                    "tolerance": { "type": "number", "minimum": 0.4, "maximum": 24.0 },
                    "taper_start": { "type": "number", "minimum": 0.0, "maximum": 0.5 },
                    "taper_end": { "type": "number", "minimum": 0.0, "maximum": 0.5 },
                    "add_to_active": { "type": "boolean" },
                    "quick_shape": { "type": "boolean" }
                }
            }),
            has_active_doc,
            crate::vector_brush::handle_vector_brush_commit,
            true,
        ),
        cmd_schema(
            "painter.vectorBrush.set",
            "Vector Brush Options",
            "Configure Vector Brush curve fitting smoothness, taper, and layer append behavior",
            json!({
                "type": "object",
                "properties": {
                    "tolerance": { "type": "number", "minimum": 0.4, "maximum": 24.0 },
                    "taper_start": { "type": "number", "minimum": 0.0, "maximum": 0.5 },
                    "taper_end": { "type": "number", "minimum": 0.0, "maximum": 0.5 },
                    "add_to_active": { "type": "boolean" },
                    "quick_shape": { "type": "boolean" }
                }
            }),
            always_enabled,
            crate::vector_brush::handle_vector_brush_set,
            false,
        ),
        cmd_schema(
            "painter.path.setWidth",
            "Set Path Knot Width",
            "Adjust variable stroke width scale on the nearest vector knot or segment",
            json!({
                "type": "object",
                "required": ["x", "y", "width_scale"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width_scale": { "type": "number", "minimum": 0.05, "maximum": 4.0 },
                    "tolerance": { "type": "number", "minimum": 2.0, "maximum": 128.0 }
                }
            }),
            has_active_vector_layer,
            crate::vector_hybrid_ops::handle_path_set_width,
            true,
        ),
        cmd_schema(
            "painter.vectorEraser.set",
            "Vector Eraser Mode",
            "Configure context-aware Vector Eraser mode (segment, intersection, whole_stroke)",
            json!({
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["segment", "intersection", "whole_stroke"] }
                }
            }),
            always_enabled,
            crate::vector_hybrid_ops::handle_vector_eraser_set,
            false,
        ),
        cmd_schema(
            "painter.vectorEraser.apply",
            "Vector Eraser Apply",
            "Erase vector stroke segment, up-to-intersection span, or whole stroke at pointer position",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "radius": { "type": "number", "minimum": 2.0, "maximum": 256.0 },
                    "mode": { "type": "string", "enum": ["segment", "intersection", "whole_stroke"] }
                }
            }),
            has_active_vector_layer,
            crate::vector_hybrid_ops::handle_vector_eraser_apply,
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
        cmd_schema(
            "painter.text.toPath",
            "Convert Text to Path",
            "Convert the active Text layer into an editable cubic Bézier Vector layer",
            json!({
                "type": "object",
                "properties": {
                    "layer": { "type": "integer", "minimum": 1 }
                }
            }),
            has_active_doc,
            vector_handlers::handle_text_to_path,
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
        cmd_schema(
            "painter.path.selectNode",
            "Select Path Anchor",
            "Hit-test and select a vector anchor point or Bézier handle, optionally toggling it",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "tolerance": { "type": "number" },
                    "additive": { "type": "boolean" },
                    "subpath_idx": { "type": "integer" },
                    "knot_idx": { "type": "integer" }
                }
            }),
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
        cmd_schema(
            "painter.path.deleteNode",
            "Delete Path Anchor",
            "Remove the selected (or explicitly targeted) vector anchor knot(s)",
            json!({
                "type": "object",
                "properties": {
                    "subpath_idx": { "type": "integer", "minimum": 0 },
                    "knot_idx": { "type": "integer", "minimum": 0 }
                }
            }),
            has_active_doc,
            path_edit_handlers::handle_path_delete_node,
            true,
        ),
        cmd_quiet_schema(
            "painter.path.setEditMode",
            "Set Path Edit Sub-Mode",
            "Switch or toggle PathSelect interactive sub-mode (`select`, `add_node`, `delete_node`)",
            json!({
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["select", "add_node", "delete_node"] },
                    "toggle": { "type": "string", "enum": ["select", "add_node", "delete_node"] },
                    "all_layers": { "type": "boolean" },
                    "scope": { "type": "string", "enum": ["all_layers", "active_layers"] }
                }
            }),
            has_active_doc,
            path_edit_handlers::handle_path_set_edit_mode,
        ),
        cmd(
            "painter.path.toggleSmooth",
            "Toggle Smooth Anchor",
            "Switch selected vector anchors between corner and smooth Bézier handles",
            has_active_doc,
            path_edit_handlers::handle_path_toggle_smooth,
            true,
        ),
        cmd_schema(
            "painter.path.setNodeMode",
            "Set Node Tangent Mode",
            "Set selected vector anchors to sharp, cusp (broken tangent), smooth (collinear), or symmetric",
            json!({
                "type": "object",
                "required": ["mode"],
                "properties": {
                    "mode": { "type": "string", "enum": ["sharp", "cusp", "smooth", "symmetric"] }
                }
            }),
            has_active_vector_layer,
            crate::path_topology_ops::handle_path_set_node_mode,
            true,
        ),
        cmd_schema(
            "painter.path.subdivide",
            "Add Node (Subdivide Segment)",
            "Insert de Casteljau midpoint anchors on selected segments while preserving curve shape",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::path_topology_ops::handle_path_subdivide,
            true,
        ),
        cmd_schema(
            "painter.path.cutAtNode",
            "Cut Path at Node",
            "Open a closed path or split an open path into two subpaths at the selected anchor",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::path_topology_ops::handle_path_cut_at_node,
            true,
        ),
        cmd_schema(
            "painter.path.breakSegment",
            "Break Segment",
            "Remove the segment connecting two selected adjacent anchors",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::path_topology_ops::handle_path_break_segment,
            true,
        ),
        cmd_schema(
            "painter.path.joinNodes",
            "Join Two Nodes",
            "Close an open subpath or join two open subpaths at their selected endpoints",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::path_topology_ops::handle_path_join_nodes,
            true,
        ),
        cmd_schema(
            "painter.path.reverse",
            "Reverse Path Direction",
            "Reverse knot direction and swap Bézier handles on selected subpaths",
            json!({ "type": "object", "properties": {} }),
            has_active_vector_layer,
            crate::path_topology_ops::handle_path_reverse,
            true,
        ),
        cmd_quiet_schema(
            "painter.path.hitTest",
            "Hit Test Path",
            "Classify a document point as a node, Bézier segment body, or empty canvas",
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
            path_multi_ops::handle_path_hit_test,
        ),
        cmd_quiet_schema(
            "painter.path.setHoverSegment",
            "Hover Path Segment",
            "Track the hovered Bézier segment for live canvas overlay feedback",
            json!({
                "type": "object",
                "properties": {
                    "layer_id": { "type": "integer" },
                    "subpath_idx": { "type": "integer" },
                    "segment_idx": { "type": "integer" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_set_hover,
        ),
        cmd_schema(
            "painter.path.bendSegmentBegin",
            "Begin Segment Bend",
            "Start bending a cubic Bézier segment from its hit parameter",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "subpath_idx": { "type": "integer" },
                    "segment_idx": { "type": "integer" },
                    "t": { "type": "number" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_bend_begin,
            false,
        ),
        cmd_schema(
            "painter.path.bendSegmentStep",
            "Step Segment Bend",
            "Live-preview a cubic Bézier segment bend on the GPU vector overlay",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "preview": { "type": "boolean" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_bend_step,
            false,
        ),
        cmd_schema(
            "painter.path.bendSegmentEnd",
            "Commit Segment Bend",
            "Commit a Bézier segment bend as one undoable vector edit",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_bend_end,
            false,
        ),
        cmd(
            "painter.path.bendSegmentCancel",
            "Cancel Segment Bend",
            "Restore the vector path before a segment bend drag",
            has_active_doc,
            path_multi_ops::handle_path_bend_cancel,
            false,
        ),
        cmd_schema(
            "painter.path.commitBendSegment",
            "Bend Bézier Segment",
            "Apply a bounded Bézier segment bend and rebuild the vector raster cache",
            json!({
                "type": "object",
                "required": ["subpath_idx", "segment_idx"],
                "properties": {
                    "layer_id": { "type": "integer" },
                    "subpath_idx": { "type": "integer" },
                    "segment_idx": { "type": "integer" },
                    "t": { "type": "number" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_commit_bend,
            true,
        ),
        cmd_schema(
            "painter.path.selectNodesInRect",
            "Marquee Select Path Anchors",
            "Select all anchors inside a document-space rectangle, optionally toggling an existing selection",
            json!({
                "type": "object",
                "required": ["x0", "y0", "x1", "y1"],
                "properties": {
                    "x0": { "type": "number" },
                    "y0": { "type": "number" },
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "additive": { "type": "boolean" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_select_nodes_in_rect,
            false,
        ),
        cmd(
            "painter.path.selectAll",
            "Select All Path Anchors",
            "Select every anchor on the active vector layer",
            has_active_doc,
            path_multi_ops::handle_path_select_all,
            false,
        ),
        cmd(
            "painter.path.deselectNodes",
            "Deselect Path Anchors",
            "Clear the active multi-anchor selection",
            always_enabled,
            path_multi_ops::handle_path_deselect_nodes,
            false,
        ),
        cmd_schema(
            "painter.path.moveNodesBegin",
            "Begin Multi-Anchor Move",
            "Start dragging all currently selected vector anchors",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "nodes": { "type": "array" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_move_nodes_begin,
            false,
        ),
        cmd_schema(
            "painter.path.moveNodesStep",
            "Step Multi-Anchor Move",
            "Live-preview a multi-anchor drag without touching the document revision",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "preview": { "type": "boolean" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_move_nodes_step,
            false,
        ),
        cmd_schema(
            "painter.path.moveNodesEnd",
            "Commit Multi-Anchor Move",
            "Commit a multi-anchor drag as one undoable vector edit",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_move_nodes_end,
            false,
        ),
        cmd(
            "painter.path.moveNodesCancel",
            "Cancel Multi-Anchor Move",
            "Restore the vector path before a multi-anchor drag",
            has_active_doc,
            path_multi_ops::handle_path_move_nodes_cancel,
            false,
        ),
        cmd_schema(
            "painter.path.commitMultiNodeMove",
            "Move Path Anchors",
            "Translate all selected anchors as one undoable vector edit",
            json!({
                "type": "object",
                "properties": {
                    "layer_id": { "type": "integer" },
                    "nodes": { "type": "array" },
                    "dx": { "type": "number" },
                    "dy": { "type": "number" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_commit_multi_move,
            true,
        ),
        cmd_schema(
            "painter.path.nudgeSelected",
            "Nudge Path Anchors",
            "Nudge all selected anchors by one document-space step",
            json!({
                "type": "object",
                "required": ["dx", "dy"],
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" }
                }
            }),
            has_active_doc,
            path_multi_ops::handle_path_nudge_selected,
            false,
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

fn has_active_vector_layer(s: &photon_painter_engine_core::Session) -> std::result::Result<(), String> {
    let docs = s.slot::<crate::PainterDocumentSlot>().map_err(|e| e.to_string())?;
    let doc = docs.active_doc().ok_or_else(|| "no active document".to_string())?;
    let lid = doc.active_layer_id.ok_or_else(|| "no active layer".to_string())?;
    let layer = doc.layer(lid).ok_or_else(|| "active layer not found".to_string())?;
    if matches!(layer.kind, crate::LayerKind::Vector(_)) {
        Ok(())
    } else {
        Err("active layer is not a Vector layer".to_string())
    }
}

fn has_active_blend_layer(s: &photon_painter_engine_core::Session) -> std::result::Result<(), String> {
    let docs = s.slot::<crate::PainterDocumentSlot>().map_err(|e| e.to_string())?;
    let doc = docs.active_doc().ok_or_else(|| "no active document".to_string())?;
    if crate::vector_blend::has_active_blend(doc) {
        Ok(())
    } else {
        Err("active layer is not a Blend layer".to_string())
    }
}

fn has_active_vector_or_blend_layer(s: &photon_painter_engine_core::Session) -> std::result::Result<(), String> {
    has_active_blend_layer(s).or_else(|_| has_active_vector_layer(s))
}

fn can_replace_blend_spine(s: &photon_painter_engine_core::Session) -> std::result::Result<(), String> {
    let docs = s.slot::<crate::PainterDocumentSlot>().map_err(|e| e.to_string())?;
    let doc = docs.active_doc().ok_or_else(|| "no active document".to_string())?;
    if crate::vector_blend::can_replace_spine(doc) {
        Ok(())
    } else {
        Err("select one Blend layer and one Vector path layer".to_string())
    }
}
