use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::{
    gradient_handlers, gradient_layer, gradient_presets, handlers, outline_fill, paint_handlers, transform_handlers,
};

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        cmd_schema(
            "painter.tool.select",
            "Select Tool",
            "Select active painter tool",
            json!({
                "type": "object",
                "required": ["tool"],
                "properties": {
                    "tool": { "type": "string" },
                    "sub_mode": { "type": "string" },
                    "cycle": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_tool_select,
            false,
        ),
        cmd(
            "painter.tool.toggleTwoColumn",
            "Toggle Tool Columns",
            "Toggle 1-col / 2-col tool rail",
            always_enabled,
            handlers::handle_tool_toggle_two_col,
            false,
        ),
        cmd(
            "painter.colors.swap",
            "Swap FG/BG",
            "Swap foreground and background colors",
            always_enabled,
            handlers::handle_colors_swap,
            false,
        ),
        cmd(
            "painter.colors.reset",
            "Reset Colors",
            "Reset foreground/background colors to black/white",
            always_enabled,
            handlers::handle_colors_reset,
            false,
        ),
        cmd(
            "painter.colors.set",
            "Set Color",
            "Set foreground or background RGBA/hex color",
            always_enabled,
            handlers::handle_colors_set,
            false,
        ),
        cmd(
            "painter.swatches.add",
            "Add Swatch",
            "Save foreground or explicit color into Studio Swatches",
            always_enabled,
            handlers::handle_swatches_add,
            false,
        ),
        cmd_schema(
            "painter.swatches.import",
            "Import GPL Palette",
            "Import swatches from a GIMP/Krita .gpl palette file",
            json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string" },
                    "replace": { "type": "boolean" }
                }
            }),
            always_enabled,
            crate::gpl::handle_swatches_import,
            false,
        ),
        cmd_schema(
            "painter.swatches.export",
            "Export GPL Palette",
            "Export Studio Swatches to a GIMP/Krita .gpl palette file",
            json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string" },
                    "name": { "type": "string" }
                }
            }),
            always_enabled,
            crate::gpl::handle_swatches_export,
            false,
        ),
        cmd_schema(
            "painter.stroke.begin",
            "Begin Stroke",
            "Start an interactive paint/eraser stroke on active raster layer",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "pressure": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "tool": { "type": "string", "enum": ["brush", "eraser", "selection_brush"] },
                    "erase": { "type": "boolean" }
                }
            }),
            has_active_doc,
            paint_handlers::handle_stroke_begin,
            false,
        ),
        cmd_schema(
            "painter.stroke.move",
            "Continue Stroke",
            "Extend active stroke across pointer points",
            json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "pressure": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "points": { "type": "array", "description": "Array of {x, y, pressure?} or [x, y, pressure?]" }
                }
            }),
            has_active_doc,
            paint_handlers::handle_stroke_move,
            false,
        ),
        cmd(
            "painter.stroke.end",
            "Paint Stroke",
            "Commit active stroke as a single Undo step",
            has_active_doc,
            paint_handlers::handle_stroke_end,
            true,
        ),
        cmd(
            "painter.stroke.cancel",
            "Cancel Stroke",
            "Restore pre-stroke tiles without recording history",
            has_active_doc,
            paint_handlers::handle_stroke_cancel,
            false,
        ),
        cmd_schema(
            "painter.stroke.apply",
            "Apply Stroke",
            "Execute a complete stroke from a point array in one undoable step",
            json!({
                "type": "object",
                "required": ["points"],
                "properties": {
                    "points": { "type": "array", "description": "Array of {x, y, pressure?} or [x, y, pressure?]" },
                    "tool": { "type": "string", "enum": ["brush", "eraser", "selection_brush"] },
                    "erase": { "type": "boolean" },
                    "size": { "type": "number", "minimum": 0.5 },
                    "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "color": { "type": "array", "description": "[r, g, b, a] RGBA8" }
                }
            }),
            has_active_doc,
            paint_handlers::handle_stroke_apply,
            true,
        ),
        cmd_schema(
            "painter.tool.fill",
            "Paint Bucket Fill",
            "Flood fill with grow/shrink and feather on the active raster layer",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "color": { "type": "array", "description": "[r, g, b, a] RGBA8" },
                    "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "tolerance": { "type": "integer", "minimum": 0, "maximum": 255 },
                    "grow_px": {"type":"integer","minimum":-250,"maximum":250},
                    "feather_px": {"type":"number","minimum":0,"maximum":250},
                    "contiguous": { "type": "boolean" },
                    "sample_all_layers": { "type": "boolean" }
                }
            }),
            has_active_doc,
            paint_handlers::handle_tool_fill,
            true,
        ),
        cmd_schema(
            "painter.fill.set",
            "Set Fill Bucket Options",
            "Configure Paint Bucket grow/shrink, feather, tolerance, contiguous, anti-alias, and sample-all-layers",
            json!({
                "type": "object",
                "properties": {
                    "tolerance": { "type": "integer", "minimum": 0, "maximum": 255 },
                    "grow_px": {"type":"integer","minimum":-250,"maximum":250},
                    "feather_px": {"type":"number","minimum":0,"maximum":250},
                    "contiguous": { "type": "boolean" },
                    "anti_alias": { "type": "boolean" },
                    "sample_all_layers": { "type": "boolean" }
                }
            }),
            always_enabled,
            paint_handlers::handle_fill_options_set,
            false,
        ),
        cmd_schema(
            "painter.tool.outlineFill",
            "Outline Fill",
            "Enclose and fill lineart regions or fill/stroke a drawn polygon outline on the active raster layer or mask in one undoable step",
            json!({
                "type": "object",
                "required": ["points"],
                "properties": {
                    "points": { "type": "array", "description": "Array of {x, y} or [x, y] polygon vertices (min 3)" },
                    "mode": { "type": "string", "enum": ["fill", "stroke", "fill_and_stroke", "enclose"] },
                    "stroke_width": { "type": "number", "minimum": 1.0, "maximum": 250.0 },
                    "opacity": { "type": "number", "minimum": 1.0, "maximum": 100.0 },
                    "feather": { "type": "number", "minimum": 0.0, "maximum": 250.0 },
                    "anti_alias": { "type": "boolean" },
                    "fill_color": { "type": "array", "description": "[r, g, b, a] RGBA8" },
                    "stroke_color": { "type": "array", "description": "[r, g, b, a] RGBA8" }
                }
            }),
            has_active_doc,
            outline_fill::handle_outline_fill,
            true,
        ),
        cmd_schema(
            "painter.outlineFill.set",
            "Set Outline Fill Options",
            "Configure Outline Fill mode (fill, stroke, fill_and_stroke, enclose), stroke width, feather, and anti-alias",
            json!({
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["fill", "stroke", "fill_and_stroke", "enclose"] },
                    "stroke_width": { "type": "number", "minimum": 1.0, "maximum": 250.0 },
                    "feather": { "type": "number", "minimum": 0.0, "maximum": 250.0 },
                    "anti_alias": { "type": "boolean" }
                }
            }),
            always_enabled,
            outline_fill::handle_outline_fill_options_set,
            false,
        ),
        cmd_schema(
            "painter.colors.mix",
            "Mix Colors",
            "Blend two colors (default FG to BG) using RGB or Kubelka-Munk pigment mixing",
            json!({
                "type": "object",
                "properties": {
                    "a": { "type": "array", "description": "[r, g, b, a] RGBA8" },
                    "b": { "type": "array", "description": "[r, g, b, a] RGBA8" },
                    "t": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "mode": { "type": "string", "enum": ["rgb", "pigment"] },
                    "steps": { "type": "integer", "minimum": 2, "maximum": 16 },
                    "apply": { "type": "string", "enum": ["none", "fg", "bg"] }
                }
            }),
            always_enabled,
            crate::color_mix::handle_colors_mix,
            false,
        ),
        cmd_schema(
            "painter.eyedrop.set",
            "Set Eyedropper Options",
            "Configure Eyedropper sample size (1x1, 3x3, 5x5), sample-all-layers, blend-with-FG, and mix mode",
            json!({
                "type": "object",
                "properties": {
                    "sample_size": { "type": "string", "enum": ["1", "3", "5", "1x1", "3x3", "5x5"] },
                    "sample_all_layers": { "type": "boolean" },
                    "blend": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "mix_mode": { "type": "string", "enum": ["rgb", "pigment"] }
                }
            }),
            always_enabled,
            paint_handlers::handle_eyedrop_options_set,
            false,
        ),
        cmd_schema(
            "painter.crop.set",
            "Set Crop Options",
            "Configure Crop bounds (x, y, width, height), units (px/percent), locks (width, height, ratio), fraction/decimal aspect ratio, and allow_outside mode",
            json!({
                "type": "object",
                "properties": {
                    "ratio": { "type": "string" },
                    "allow_outside": { "type": "boolean" },
                    "preserve_pixels": { "type": "boolean" },
                    "width_unit": { "type": "string", "enum": ["px", "percent"] },
                    "height_unit": { "type": "string", "enum": ["px", "percent"] },
                    "lock_width": { "type": "boolean" },
                    "lock_height": { "type": "boolean" },
                    "lock_ratio": { "type": "boolean" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width": { "type": "number", "minimum": 0.01 },
                    "height": { "type": "number", "minimum": 0.01 },
                    "rect": { "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4 },
                    "clear": { "type": "boolean" }
                }
            }),
            always_enabled,
            paint_handlers::handle_crop_options_set,
            false,
        ),
        cmd_schema(
            "painter.tool.eyedrop",
            "Eyedropper",
            "Sample document pixel color into Foreground or Background Color",
            json!({
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "sample_size": { "type": "integer", "enum": [1, 3, 5] },
                    "sample_all_layers": { "type": "boolean" },
                    "blend": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "target": { "type": "string", "enum": ["fg", "bg"] }
                }
            }),
            has_active_doc,
            paint_handlers::handle_tool_eyedrop,
            false,
        ),
        cmd(
            "painter.brush.toggleEraserMode",
            "Toggle Brush Eraser Mode",
            "Toggle Krita-style eraser mode on the active Brush tool (keeping its tip and dynamics)",
            always_enabled,
            paint_handlers::handle_brush_toggle_eraser_mode,
            false,
        ),
        cmd_schema(
            "painter.brush.set",
            "Set Brush Options",
            "Update brush size, hardness, opacity, flow, spacing, smoothing, dynamics, taper, or FG color",
            json!({
                "type": "object",
                "properties": {
                    "size": { "type": "number" },
                    "delta_size": { "type": "number" },
                    "scale_size": { "type": "number" },
                    "hardness": { "type": "number" },
                    "delta_hardness": { "type": "number" },
                    "opacity": { "type": "number" },
                    "delta_opacity": { "type": "number" },
                    "flow": { "type": "number" },
                    "spacing": { "type": "number" },
                    "tip_shape": { "type": "string", "enum": ["round", "square", "soft_star", "chalk"] },
                    "eraser_mode": { "type": "boolean" },
                    "toggle_eraser_mode": { "type": "boolean" },
                    "blend_mode": { "type": "string", "enum": ["normal", "multiply", "screen", "overlay", "darken", "lighten", "soft_light", "behind", "clear"] },
                    "stabilizer_mode": { "type": "string", "enum": ["none", "basic", "weighted"] },
                    "smoothing": { "type": "number" },
                    "stabilizer_distance": { "type": "number", "minimum": 5.0, "maximum": 200.0 },
                    "stabilizer_delay": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "catch_up": { "type": "boolean" },
                    "angle_deg": { "type": "number" },
                    "roundness": { "type": "number" },
                    "scatter": { "type": "number" },
                    "scatter_count": { "type": "integer", "minimum": 1, "maximum": 16 },
                    "size_jitter": { "type": "number" },
                    "opacity_jitter": { "type": "number" },
                    "angle_jitter": { "type": "number" },
                    "roundness_jitter": { "type": "number" },
                    "follow_direction": { "type": "boolean" },
                    "hue_jitter": { "type": "number" },
                    "fg_bg_jitter": { "type": "number" },
                    "taper_start": { "type": "number", "minimum": 0.0, "maximum": 200.0 },
                    "taper_end": { "type": "number", "minimum": 0.0, "maximum": 200.0 },
                    "taper_tip_size": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "taper_opacity": { "type": "boolean" },
                    "pressure_curve_gamma": { "type": "number", "minimum": 0.25, "maximum": 4.0 },
                    "pressure_size": { "type": "boolean" },
                    "pressure_opacity": { "type": "boolean" },
                    "tilt_angle": { "type": "boolean" },
                    "smudge_length": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "smudge_color_rate": { "type": "number", "minimum": 0.0, "maximum": 100.0 }
                }
            }),
            always_enabled,
            paint_handlers::handle_brush_set,
            false,
        ),
        cmd_schema(
            "painter.symmetry.set",
            "Set Symmetry Mode",
            "Configure document symmetry painting mode (off, vertical, horizontal, dual_axes, radial) and center",
            json!({
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["off", "vertical", "horizontal", "dual_axes", "radial"] },
                    "segments": { "type": "integer", "minimum": 2, "maximum": 16 },
                    "cycle": { "type": "boolean" },
                    "center_x": { "type": "number" },
                    "center_y": { "type": "number" },
                    "reset_center": { "type": "boolean" },
                    "locked": { "type": "boolean" },
                    "toggle_lock": { "type": "boolean" },
                    "visible": { "type": "boolean" },
                    "toggle_visible": { "type": "boolean" }
                }
            }),
            has_active_doc,
            paint_handlers::handle_symmetry_set,
            false,
        ),
        cmd_schema(
            "painter.brushes.select",
            "Select Brush Preset",
            "Apply a named brush preset to active brush settings",
            json!({"type":"object","required":["id"],"properties":{"id":{"type":"string","minLength":1},"keep_size":{"type":"boolean"}}}),
            always_enabled,
            paint_handlers::handle_brushes_select,
            false,
        ),
        cmd_schema(
            "painter.brushes.add",
            "Save Brush Preset",
            "Save current brush settings as a custom preset",
            json!({"type":"object","properties":{"name":{"type":"string"}}}),
            always_enabled,
            paint_handlers::handle_brushes_add,
            false,
        ),
        cmd_schema(
            "painter.brushes.setTagFilter",
            "Filter Brush Presets by Tag",
            "Filter visible brush presets by tag (all, favorites, sketch, ink, paint, smudge, eraser)",
            json!({
                "type": "object",
                "properties": {
                    "tag": { "type": ["string", "null"] }
                }
            }),
            always_enabled,
            paint_handlers::handle_brushes_set_tag_filter,
            false,
        ),
        cmd_schema(
            "painter.brushes.setTags",
            "Set Brush Preset Tags",
            "Replace the tag list on a brush preset",
            json!({
                "type": "object",
                "required": ["id", "tags"],
                "properties": {
                    "id": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                }
            }),
            always_enabled,
            paint_handlers::handle_brushes_set_tags,
            false,
        ),
        cmd(
            "painter.brushes.duplicate",
            "Duplicate Brush Preset",
            "Duplicate active or specified brush preset into a custom preset",
            always_enabled,
            paint_handlers::handle_brushes_duplicate,
            false,
        ),
        cmd(
            "painter.brushes.delete",
            "Delete Brush Preset",
            "Remove a custom brush preset",
            always_enabled,
            paint_handlers::handle_brushes_delete,
            false,
        ),
        cmd(
            "painter.brushes.reset",
            "Reset Brush Presets",
            "Restore default built-in brush presets",
            always_enabled,
            paint_handlers::handle_brushes_reset,
            false,
        ),
        cmd_schema(
            "painter.gradient.set",
            "Set Gradient Options",
            "Update gradient kind, mode, preset, stops, alpha stops, reverse, opacity, dither, transparency, method, or blend mode",
            json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["linear", "radial", "angle", "reflected", "diamond"] },
                    "mode": { "type": "string", "enum": ["gradient", "classic"] },
                    "preset": { "type": "string" },
                    "reverse": { "type": "boolean" },
                    "opacity": { "type": "number", "minimum": 1.0, "maximum": 100.0 },
                    "dither": { "type": "boolean" },
                    "transparency": { "type": "boolean" },
                    "method": { "type": "string", "enum": ["perceptual", "linear", "classic"] },
                    "blend_mode": { "type": "string", "enum": ["normal", "multiply", "screen", "overlay", "darken", "lighten", "soft_light", "behind", "clear"] },
                    "stops": { "type": "array" },
                    "alpha_stops": { "type": "array" }
                }
            }),
            always_enabled,
            gradient_handlers::handle_gradient_set,
            false,
        ),
        cmd_schema(
            "painter.gradient.preset.select",
            "Select Gradient Preset",
            "Apply a built-in or custom gradient preset to active gradient stops",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }),
            always_enabled,
            gradient_presets::handle_gradient_preset_select,
            false,
        ),
        cmd_schema(
            "painter.gradient.preset.save",
            "Save Gradient Preset",
            "Save current gradient stops as a custom preset",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "category": { "type": "string", "enum": ["basics", "sky", "warm", "neon", "monochrome", "custom"] }
                }
            }),
            always_enabled,
            gradient_presets::handle_gradient_preset_save,
            false,
        ),
        cmd_schema(
            "painter.gradient.preset.delete",
            "Delete Gradient Preset",
            "Delete a custom gradient preset",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "string" } }
            }),
            always_enabled,
            gradient_presets::handle_gradient_preset_delete,
            false,
        ),
        cmd_schema(
            "painter.gradient.preset.rename",
            "Rename Gradient Preset",
            "Rename a custom gradient preset",
            json!({
                "type": "object",
                "required": ["id", "name"],
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" }
                }
            }),
            always_enabled,
            gradient_presets::handle_gradient_preset_rename,
            false,
        ),
        cmd_schema(
            "painter.tool.gradient",
            "Gradient Fill",
            "Apply a multi-stop linear, radial, angle, reflected, or diamond gradient on active raster layer or mask",
            json!({
                "type": "object",
                "required": ["x0", "y0", "x1", "y1"],
                "properties": {
                    "x0": { "type": "number" },
                    "y0": { "type": "number" },
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "kind": { "type": "string", "enum": ["linear", "radial", "angle", "reflected", "diamond"] },
                    "opacity": { "type": "number", "minimum": 0.0, "maximum": 100.0 },
                    "reverse": { "type": "boolean" },
                    "dither": { "type": "boolean" }
                }
            }),
            has_active_doc,
            gradient_handlers::handle_tool_gradient,
            true,
        ),
        cmd(
            "painter.layer.addGradientFill",
            "New Gradient Fill Layer",
            "Insert a non-destructive live Gradient Fill layer above the active layer",
            has_active_doc,
            gradient_layer::handle_gradient_layer_new,
            true,
        ),
        cmd(
            "painter.layer.updateGradientFill",
            "Update Gradient Fill Layer",
            "Update endpoints, kind, stops, or options of a non-destructive Gradient Fill layer",
            has_active_doc,
            gradient_layer::handle_gradient_layer_update,
            true,
        ),
        cmd(
            "painter.layer.previewGradientFill",
            "Preview Gradient Fill Layer",
            "Live hot-path preview update of a non-destructive Gradient Fill layer during drag (no Undo entry)",
            has_active_doc,
            gradient_layer::handle_gradient_layer_update,
            false,
        ),
        cmd(
            "painter.gradient.layer.setStopColor",
            "Set Gradient Layer Stop Color",
            "Update a single color stop of a Gradient Fill layer",
            has_active_doc,
            gradient_layer::handle_gradient_layer_set_stop_color,
            true,
        ),
        cmd(
            "painter.gradient.editor.acceptStopColor",
            "Accept Gradient Editor Stop Color",
            "Commit receiver for picking a gradient editor stop color without mutating FG/BG",
            always_enabled,
            gradient_handlers::handle_gradient_editor_accept_stop_color,
            false,
        ),
        cmd_schema(
            "painter.transform.begin",
            "Free Transform",
            "Start an interactive Free Transform session on the active layer or selection",
            json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "enum": ["layer", "selection"] },
                    "mode": { "type": "string", "enum": ["free_transform", "scale", "rotate", "skew", "distort", "perspective", "warp"] },
                    "anchor": { "type": "string", "enum": ["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"] },
                    "link_scale": { "type": "boolean" },
                    "resample": { "type": "string", "enum": ["nearest", "bilinear", "bicubic"] },
                    "warp_style": { "type": "string", "enum": ["custom", "arc", "arc_lower", "arc_upper", "arch", "bulge", "shell_lower", "shell_upper", "flag", "wave", "fish", "rise", "fisheye", "inflate", "squeeze", "twist", "cylinder"] },
                    "warp_bend": { "type": "number", "minimum": -100.0, "maximum": 100.0 }
                }
            }),
            has_active_doc,
            transform_handlers::handle_transform_begin,
            false,
        ),
        cmd_schema(
            "painter.transform.update",
            "Update Free Transform",
            "Update live Free Transform parameters (scale, rotate, skew, distort, perspective, warp, translate, anchor, pivot, resample, preview)",
            json!({
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["free_transform", "scale", "rotate", "skew", "distort", "perspective", "warp"] },
                    "anchor": { "type": "string", "enum": ["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"] },
                    "link_scale": { "type": "boolean" },
                    "tx": { "type": "number" },
                    "ty": { "type": "number" },
                    "delta_tx": { "type": "number" },
                    "delta_ty": { "type": "number" },
                    "scale_x": { "type": "number" },
                    "scale_y": { "type": "number" },
                    "rotation_deg": { "type": "number" },
                    "delta_rotation_deg": { "type": "number" },
                    "skew_x_deg": { "type": "number" },
                    "skew_y_deg": { "type": "number" },
                    "flip_h": { "type": "boolean" },
                    "flip_v": { "type": "boolean" },
                    "pivot_x": { "type": "number" },
                    "pivot_y": { "type": "number" },
                    "corner_offsets": { "type": "array" },
                    "warp_style": { "type": "string", "enum": ["custom", "arc", "arc_lower", "arc_upper", "arch", "bulge", "shell_lower", "shell_upper", "flag", "wave", "fish", "rise", "fisheye", "inflate", "squeeze", "twist", "cylinder"] },
                    "warp_bend": { "type": "number", "minimum": -100.0, "maximum": 100.0 },
                    "warp_points": { "type": "array" },
                    "warp_points_doc": { "type": "array" },
                    "warp_point_idx": { "type": "integer", "minimum": 0, "maximum": 15 },
                    "warp_point_doc": { "type": "array" },
                    "warp_point_uv": { "type": "array" },
                    "resample": { "type": "string", "enum": ["nearest", "bilinear", "bicubic"] },
                    "preview": { "type": "boolean" },
                    "interactive": { "type": "boolean" },
                    "reset": { "type": "boolean" }
                }
            }),
            has_active_doc,
            transform_handlers::handle_transform_update,
            false,
        ),
        cmd_schema(
            "painter.transform.flip",
            "Flip Free Transform",
            "Flip the active Free Transform horizontally or vertically around its pivot",
            json!({
                "type": "object",
                "properties": {
                    "axis": { "type": "string", "enum": ["horizontal", "vertical", "h", "v"] },
                    "preview": { "type": "boolean" }
                },
                "required": ["axis"]
            }),
            has_active_doc,
            transform_handlers::handle_transform_flip,
            false,
        ),
        cmd_schema(
            "painter.transform.commit",
            "Commit Free Transform",
            "Commit the active Free Transform session as one atomic Undo step",
            json!({
                "type": "object",
                "properties": {
                    "resample": { "type": "string", "enum": ["nearest", "bilinear", "bicubic"] }
                }
            }),
            has_active_doc,
            transform_handlers::handle_transform_commit,
            true,
        ),
        cmd(
            "painter.transform.cancel",
            "Cancel Free Transform",
            "Cancel the active Free Transform session and restore the original content",
            has_active_doc,
            transform_handlers::handle_transform_cancel,
            false,
        ),
        cmd_schema(
            "painter.transform.setLive",
            "Toggle Live Transform Preview",
            "Enable, disable, or toggle live canvas preview during Free Transform",
            json!({
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean" }
                }
            }),
            always_enabled,
            transform_handlers::handle_transform_set_live,
            false,
        ),
    ]
}
