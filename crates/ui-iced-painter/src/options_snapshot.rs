//! Options bar snapshot builders (tool options & Free Transform options).

use photon_painter_engine::painter::{
    AlphaStop, BlurBrushMode, BrushBlendMode, GradientStop, HealMode, RetouchState, ToneMode, ToneRange,
    sample_gradient_stops,
};
use photon_painter_engine::{
    ActiveTransformSession, GradientKind, GradientMethod, GradientToolMode, IconId, LassoMode, MarqueeMode,
    PainterState, PainterTool, PathOp, ShapeKind, SymmetryMode, TextAlign, TransformAnchor, TransformMode,
    TransformParams, WarpStyle,
};
use photon_painter_ui_kit::{
    BRUSH_SETTINGS_FLYOUT_ID, BrushTipPreviewSpec, GradientPopoverSpec, GradientPresetItemSpec, GradientSwatchStopSpec,
    OptionControlSpec, OptionsBarSpec, SegmentedIconItemSpec,
};
use serde_json::json;

use crate::snapshot::ActiveDocSummary;

pub(crate) mod selection;

pub(crate) fn build_options_bar(
    ws: &PainterState,
    retouch: &RetouchState,
    doc: Option<&ActiveDocSummary>,
    active_font: &str,
    right_flyout: Option<&str>,
    tr: &dyn Fn(&str) -> String,
) -> OptionsBarSpec {
    let has_doc = doc.is_some();
    if let Some(sess) = ws.active_transform.as_ref()
        && doc.is_some_and(|d| d.id == sess.doc_id)
    {
        return build_transform_options_bar(ws, sess, tr);
    }
    let has_vector = doc.is_some_and(|d| d.has_vector_layer);
    let can_rasterize = doc.is_some_and(|d| d.can_rasterize);
    let zoom_label = match doc.and_then(|d| d.zoom_override) {
        Some(z) => format!("{:.0}%", z * 100.0),
        None => tr("painter.options.fit"),
    };
    let mut controls = match ws.active_tool {
        PainterTool::Move => build_move_options(ws, doc, tr),
        PainterTool::Brush | PainterTool::Eraser => build_brush_options(ws, doc, right_flyout, tr),
        PainterTool::VectorBrush => build_vector_brush_options(ws, doc, right_flyout, tr),
        PainterTool::Width => build_width_tool_options(ws, tr),
        PainterTool::CloneStamp => build_clone_stamp_options(ws, retouch, tr),
        PainterTool::SpotHealing => build_spot_healing_options(ws, retouch, tr),
        PainterTool::Blur => build_blur_options(ws, retouch, tr),
        PainterTool::Dodge => build_dodge_options(ws, retouch, tr),
        PainterTool::QuickSelect if ws.wand_mode != photon_painter_engine::WandToolMode::ObjectSelection => {
            build_quick_select_options(ws, doc, tr)
        }
        PainterTool::Zoom => build_zoom_options(doc, &zoom_label, has_doc, tr),
        PainterTool::Hand => build_hand_options(doc, has_doc, tr),
        PainterTool::RotateView => build_rotate_view_options(doc, has_doc, tr),
        PainterTool::FillBucket => vec![
            fg_bg_swatch_btn("fill.color", true, tr("painter.options.color_short"), ws, tr),
            OptionControlSpec::Divider,
            brush_scrubber(
                "fill.opacity",
                tr("painter.options.opacity"),
                format!("{:.0}%", ws.brush_opacity),
                ws.brush_opacity,
                (1.0, 100.0, 1.0),
                88.0,
                "opacity",
            ),
            sized_scrubber(
                "fill.tolerance",
                tr("painter.select.tolerance"),
                format!("{}", ws.fill_tolerance),
                (f32::from(ws.fill_tolerance), 0.0, 255.0, 1.0),
                96.0,
                ("painter.fill.set", "tolerance"),
                true,
            ),
            sized_scrubber(
                "fill.grow",
                tr("painter.fill.grow"),
                format!("{} px", ws.fill_grow_px),
                (ws.fill_grow_px as f32, -250.0, 250.0, 1.0),
                96.0,
                ("painter.fill.set", "grow_px"),
                true,
            ),
            sized_scrubber(
                "fill.feather",
                tr("painter.fill.feather"),
                format!("{:.0} px", ws.fill_feather_px),
                (ws.fill_feather_px, 0.0, 250.0, 1.0),
                96.0,
                ("painter.fill.set", "feather_px"),
                true,
            ),
            OptionControlSpec::Toggle {
                id: "fill.contiguous".to_string(),
                label: tr("painter.select.contiguous"),
                command_id: "painter.fill.set".to_string(),
                params: json!({ "contiguous": !ws.fill_contiguous }),
                checked: ws.fill_contiguous,
                enabled: true,
            },
            OptionControlSpec::Toggle {
                id: "fill.anti_alias".to_string(),
                label: tr("painter.select.anti_alias"),
                command_id: "painter.fill.set".to_string(),
                params: json!({ "anti_alias": !ws.fill_anti_alias }),
                checked: ws.fill_anti_alias,
                enabled: true,
            },
            OptionControlSpec::Toggle {
                id: "fill.sample_all".to_string(),
                label: tr("painter.retouch.sample_all"),
                command_id: "painter.fill.set".to_string(),
                params: json!({ "sample_all_layers": !ws.fill_sample_all_layers }),
                checked: ws.fill_sample_all_layers,
                enabled: true,
            },
        ],
        PainterTool::OutlineFill => vec![
            fg_bg_swatch_btn("outline_fill.color", true, tr("painter.options.color_short"), ws, tr),
            OptionControlSpec::Divider,
            OptionControlSpec::Dropdown {
                id: "outline_fill.mode".to_string(),
                options: vec![
                    ("fill".to_string(), tr("painter.outline_fill.fill")),
                    ("stroke".to_string(), tr("painter.outline_fill.stroke")),
                    ("enclose".to_string(), tr("painter.outline_fill.enclose")),
                    ("fill_and_stroke".to_string(), tr("painter.outline_fill.fill_and_stroke")),
                ],
                selected: ws.outline_fill_mode.id().to_string(),
                command_id: "painter.outlineFill.set".to_string(),
                param_key: "mode".to_string(),
                width: 176.0,
                tooltip: tr("painter.outline_fill.mode"),
                enabled: true,
            },
            brush_scrubber(
                "outline_fill.opacity",
                tr("painter.options.opacity"),
                format!("{:.0}%", ws.brush_opacity),
                ws.brush_opacity,
                (1.0, 100.0, 1.0),
                88.0,
                "opacity",
            ),
            sized_scrubber(
                "outline_fill.stroke_width",
                tr("painter.outline_fill.stroke_width"),
                format!("{:.0} px", ws.outline_fill_stroke_width),
                (ws.outline_fill_stroke_width, 1.0, 250.0, 1.0),
                96.0,
                ("painter.outlineFill.set", "stroke_width"),
                matches!(
                    ws.outline_fill_mode,
                    photon_painter_engine::OutlineFillMode::Stroke
                        | photon_painter_engine::OutlineFillMode::FillAndStroke
                ),
            ),
            sized_scrubber(
                "outline_fill.feather",
                tr("painter.select.feather"),
                format!("{:.0} px", ws.outline_fill_feather),
                (ws.outline_fill_feather, 0.0, 250.0, 1.0),
                118.0,
                ("painter.outlineFill.set", "feather"),
                true,
            ),
            OptionControlSpec::Toggle {
                id: "outline_fill.anti_alias".to_string(),
                label: tr("painter.select.anti_alias"),
                command_id: "painter.outlineFill.set".to_string(),
                params: json!({ "anti_alias": !ws.outline_fill_anti_alias }),
                checked: ws.outline_fill_anti_alias,
                enabled: true,
            },
        ],
        PainterTool::Eyedropper => vec![
            OptionControlSpec::Dropdown {
                id: "eyedrop.sample_size".to_string(),
                options: vec![
                    ("1".to_string(), tr("painter.eyedrop.point")),
                    ("3".to_string(), tr("painter.eyedrop.avg3")),
                    ("5".to_string(), tr("painter.eyedrop.avg5")),
                ],
                selected: ws.eyedrop_sample_size.to_string(),
                command_id: "painter.eyedrop.set".to_string(),
                param_key: "sample_size".to_string(),
                width: 136.0,
                tooltip: tr("painter.eyedrop.sample_size"),
                enabled: true,
            },
            OptionControlSpec::Divider,
            OptionControlSpec::Toggle {
                id: "eyedrop.sample_all".to_string(),
                label: tr("painter.retouch.sample_all"),
                command_id: "painter.eyedrop.set".to_string(),
                params: json!({ "sample_all_layers": !ws.eyedrop_sample_all_layers }),
                checked: ws.eyedrop_sample_all_layers,
                enabled: true,
            },
        ],
        PainterTool::Crop => vec![OptionControlSpec::Dropdown {
            id: "crop.ratio".to_string(),
            options: vec![
                ("free".to_string(), tr("painter.crop.ratio_free")),
                ("1:1".to_string(), "1:1".to_string()),
                ("4:3".to_string(), "4:3".to_string()),
                ("16:9".to_string(), "16:9".to_string()),
                ("3:2".to_string(), "3:2".to_string()),
            ],
            selected: ws.crop_ratio.clone(),
            command_id: "painter.crop.set".to_string(),
            param_key: "ratio".to_string(),
            width: 92.0,
            tooltip: tr("painter.crop.ratio"),
            enabled: true,
        }],
        PainterTool::Gradient => build_gradient_options(ws, doc.is_some_and(|d| d.editing_mask), tr),
        PainterTool::MarqueeRect => {
            let has_sel = doc.is_some_and(|d| d.has_selection);
            vec![
                OptionControlSpec::IconAction {
                    id: "marquee.rect".to_string(),
                    icon: IconId::Marquee,
                    tooltip: tr("painter.tool.marquee"),
                    command_id: "painter.select.options.set".to_string(),
                    params: json!({ "marquee_mode": "rect" }),
                    active: ws.marquee_mode == MarqueeMode::Rect,
                    enabled: true,
                },
                OptionControlSpec::IconAction {
                    id: "marquee.ellipse".to_string(),
                    icon: IconId::MarqueeEllipse,
                    tooltip: tr("painter.tool.marquee_ellipse"),
                    command_id: "painter.select.options.set".to_string(),
                    params: json!({ "marquee_mode": "ellipse" }),
                    active: ws.marquee_mode == MarqueeMode::Ellipse,
                    enabled: true,
                },
                OptionControlSpec::Divider,
                OptionControlSpec::Action {
                    id: "sel.all".to_string(),
                    label: tr("painter.cmd.select_all"),
                    command_id: "painter.select.all".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc,
                },
                OptionControlSpec::Action {
                    id: "sel.invert".to_string(),
                    label: tr("painter.menu.select.inverse"),
                    command_id: "painter.select.invert".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc,
                },
                OptionControlSpec::Action {
                    id: "sel.deselect".to_string(),
                    label: tr("painter.cmd.deselect"),
                    command_id: "painter.select.deselect".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_sel,
                },
            ]
        }
        PainterTool::Lasso => {
            let has_sel = doc.is_some_and(|d| d.has_selection);
            vec![
                OptionControlSpec::IconAction {
                    id: "lasso.freehand".to_string(),
                    icon: IconId::Lasso,
                    tooltip: tr("painter.tool.lasso"),
                    command_id: "painter.select.options.set".to_string(),
                    params: json!({ "lasso_mode": "freehand" }),
                    active: ws.lasso_mode == LassoMode::Freehand,
                    enabled: true,
                },
                OptionControlSpec::IconAction {
                    id: "lasso.polygonal".to_string(),
                    icon: IconId::LassoPoly,
                    tooltip: tr("painter.tool.lasso_poly"),
                    command_id: "painter.select.options.set".to_string(),
                    params: json!({ "lasso_mode": "polygonal" }),
                    active: ws.lasso_mode == LassoMode::Polygonal,
                    enabled: true,
                },
                OptionControlSpec::IconAction {
                    id: "lasso.magnetic".to_string(),
                    icon: IconId::LassoMagnetic,
                    tooltip: tr("painter.tool.lasso_magnetic"),
                    command_id: "painter.select.options.set".to_string(),
                    params: json!({ "lasso_mode": "magnetic" }),
                    active: ws.lasso_mode == LassoMode::Magnetic,
                    enabled: true,
                },
                OptionControlSpec::Divider,
                OptionControlSpec::Action {
                    id: "sel.all".to_string(),
                    label: tr("painter.cmd.select_all"),
                    command_id: "painter.select.all".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc,
                },
                OptionControlSpec::Action {
                    id: "sel.invert".to_string(),
                    label: tr("painter.menu.select.inverse"),
                    command_id: "painter.select.invert".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc,
                },
                OptionControlSpec::Action {
                    id: "sel.deselect".to_string(),
                    label: tr("painter.cmd.deselect"),
                    command_id: "painter.select.deselect".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_sel,
                },
            ]
        }
        PainterTool::Shape => {
            let has_live = doc.is_some_and(|d| d.has_live_shape);
            build_shape_options(ws, has_doc, has_vector, has_live, doc.and_then(|d| d.active_vector), tr)
        }
        PainterTool::Pen => {
            build_pen_options(ws, has_doc, has_vector, can_rasterize, false, doc.and_then(|d| d.active_vector), tr)
        }
        PainterTool::CurvaturePen => {
            build_pen_options(ws, has_doc, has_vector, can_rasterize, true, doc.and_then(|d| d.active_vector), tr)
        }
        PainterTool::AddAnchor | PainterTool::DeleteAnchor | PainterTool::ConvertPoint => {
            let vec_ready = has_doc && has_vector;
            vec![
                OptionControlSpec::IconAction {
                    id: "pen.sub.swap".to_string(),
                    icon: IconId::Swap,
                    tooltip: tr("painter.shape.swap_fill_stroke"),
                    command_id: "painter.shape.swapFillStroke".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: true,
                },
                OptionControlSpec::IconAction {
                    id: "pen.sub.brush".to_string(),
                    icon: IconId::Brush,
                    tooltip: tr("painter.path.stroke_with_brush"),
                    command_id: "painter.path.strokeWithBrush".to_string(),
                    params: json!({ "simulate_pressure": true }),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "pen.sub.to_sel".to_string(),
                    icon: IconId::Marquee,
                    tooltip: tr("painter.pen.to_selection"),
                    command_id: "painter.path.toSelection".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "pen.sub.rasterize".to_string(),
                    icon: IconId::Layers,
                    tooltip: tr("painter.menu.layer.rasterize"),
                    command_id: "painter.layer.rasterize".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc && can_rasterize,
                },
            ]
        }
        PainterTool::PathSelect => {
            let vec_ready = has_doc && has_vector;
            let can_bool = has_doc && doc.is_some_and(|d| d.can_boolean_vector);
            let active_vec = doc.and_then(|d| d.active_vector);
            let live_cmd = if vec_ready { "painter.shape.updateLive" } else { "painter.shape.set" };
            let stroke_val = active_vec.and_then(|v| v.stroke_width).unwrap_or(if ws.shape_stroke_enabled {
                ws.shape_stroke_width
            } else {
                0.0
            });
            let mut controls = vec![
                path_select_scope_dropdown("path.select_scope", ws.path_select_all_layers, tr),
                OptionControlSpec::Divider,
                OptionControlSpec::IconAction {
                    id: "path.fill_toggle".to_string(),
                    icon: IconId::Fill,
                    tooltip: tr("painter.shape.toggle_fill"),
                    command_id: live_cmd.to_string(),
                    params: json!({ "fill_enabled": !ws.shape_fill_enabled }),
                    active: ws.shape_fill_enabled,
                    enabled: true,
                },
                vector_color_picker_btn("path.fill_color", true, ws, active_vec, tr),
                OptionControlSpec::IconAction {
                    id: "path.fill_gradient".to_string(),
                    icon: IconId::GradientLinear,
                    tooltip: tr("painter.shape.gradient_fill"),
                    command_id: "painter.shape.setGradient".to_string(),
                    params: json!({
                        "target": "fill",
                        "enabled": !active_vec.is_some_and(|v| v.has_fill_gradient),
                        "kind": "linear"
                    }),
                    active: active_vec.is_some_and(|v| v.has_fill_gradient),
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.stroke_toggle".to_string(),
                    icon: IconId::Paths,
                    tooltip: tr("painter.shape.toggle_stroke"),
                    command_id: live_cmd.to_string(),
                    params: json!({ "stroke_enabled": !ws.shape_stroke_enabled }),
                    active: ws.shape_stroke_enabled,
                    enabled: true,
                },
                vector_color_picker_btn("path.stroke_color", false, ws, active_vec, tr),
                OptionControlSpec::IconAction {
                    id: "path.swap_fill_stroke".to_string(),
                    icon: IconId::Swap,
                    tooltip: tr("painter.shape.swap_fill_stroke"),
                    command_id: "painter.shape.swapFillStroke".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: true,
                },
                sized_scrubber(
                    "path.stroke_width",
                    tr("painter.shape.stroke"),
                    format!("{stroke_val:.0} px"),
                    (stroke_val, 0.0, 64.0, 1.0),
                    92.0,
                    (live_cmd, "stroke_width"),
                    true,
                ),
                OptionControlSpec::Divider,
                path_op_dropdown("path.op", ws.shape_path_op, tr),
                OptionControlSpec::Divider,
            ];
            let bool_ops = [
                ("combine", IconId::SelectAdd, "painter.menu.path.union"),
                ("subtract", IconId::SelectSubtract, "painter.menu.path.subtract"),
                ("intersect", IconId::SelectIntersect, "painter.menu.path.intersect"),
                ("exclude", IconId::SelectReplace, "painter.menu.path.exclude"),
            ];
            for (op, icon, tip_key) in bool_ops {
                controls.push(OptionControlSpec::IconAction {
                    id: format!("path.bool.{op}"),
                    icon,
                    tooltip: tr(tip_key),
                    command_id: "painter.path.boolean".to_string(),
                    params: json!({ "op": op }),
                    active: false,
                    enabled: can_bool,
                });
            }
            controls.push(OptionControlSpec::Divider);
            let align_ops = [
                ("left", IconId::AlignLeft, "painter.move.align.left"),
                ("center_x", IconId::AlignCenterH, "painter.move.align.center_x"),
                ("right", IconId::AlignRight, "painter.move.align.right"),
                ("top", IconId::AlignTop, "painter.move.align.top"),
                ("center_y", IconId::AlignCenterV, "painter.move.align.center_y"),
                ("bottom", IconId::AlignBottom, "painter.move.align.bottom"),
            ];
            for (mode, icon, tip_key) in align_ops {
                controls.push(OptionControlSpec::IconAction {
                    id: format!("path.align.{mode}"),
                    icon,
                    tooltip: tr(tip_key),
                    command_id: "painter.layer.align".to_string(),
                    params: json!({ "mode": mode }),
                    active: false,
                    enabled: has_doc,
                });
            }
            controls.extend([
                OptionControlSpec::Divider,
                OptionControlSpec::IconAction {
                    id: "path.stroke_brush".to_string(),
                    icon: IconId::Brush,
                    tooltip: tr("painter.path.stroke_with_brush"),
                    command_id: "painter.path.strokeWithBrush".to_string(),
                    params: json!({ "simulate_pressure": true }),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.fill_raster".to_string(),
                    icon: IconId::Fill,
                    tooltip: tr("painter.path.fill_to_raster"),
                    command_id: "painter.path.fillToRaster".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.to_sel".to_string(),
                    icon: IconId::Marquee,
                    tooltip: tr("painter.pen.to_selection"),
                    command_id: "painter.path.toSelection".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.rasterize".to_string(),
                    icon: IconId::Layers,
                    tooltip: tr("painter.menu.layer.rasterize"),
                    command_id: "painter.layer.rasterize".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc && can_rasterize,
                },
            ]);
            controls
        }
        PainterTool::Blend => {
            let has_blend = has_doc && doc.is_some_and(|d| d.has_blend_layer);
            vec![
                OptionControlSpec::Action {
                    id: "blend.options".to_string(),
                    label: tr("painter.menu.path.blend_options"),
                    command_id: "painter.dialog.path.blend".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc,
                },
                OptionControlSpec::Divider,
                OptionControlSpec::Action {
                    id: "blend.reverse_spine".to_string(),
                    label: tr("painter.menu.path.blend_reverse_spine"),
                    command_id: "painter.path.blend.reverseSpine".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_blend,
                },
                OptionControlSpec::Action {
                    id: "blend.expand".to_string(),
                    label: tr("painter.menu.path.blend_expand"),
                    command_id: "painter.path.blend.expand".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_blend,
                },
                OptionControlSpec::Action {
                    id: "blend.release".to_string(),
                    label: tr("painter.menu.path.blend_release"),
                    command_id: "painter.path.blend.release".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_blend,
                },
            ]
        }
        PainterTool::DirectSelect => {
            let has_node = has_doc && has_vector && ws.selected_path_node.is_some();
            let vec_ready = has_doc && has_vector;
            vec![
                path_select_scope_dropdown("direct.select_scope", ws.path_select_all_layers, tr),
                OptionControlSpec::Divider,
                OptionControlSpec::IconAction {
                    id: "path.mode.sharp".to_string(),
                    icon: IconId::Shape,
                    tooltip: tr("painter.path.mode.sharp"),
                    command_id: "painter.path.setNodeMode".to_string(),
                    params: json!({ "mode": "sharp" }),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::IconAction {
                    id: "path.mode.cusp".to_string(),
                    icon: IconId::TransformDistort,
                    tooltip: tr("painter.path.mode.cusp"),
                    command_id: "painter.path.setNodeMode".to_string(),
                    params: json!({ "mode": "cusp" }),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::IconAction {
                    id: "path.mode.smooth".to_string(),
                    icon: IconId::Pen,
                    tooltip: tr("painter.path.mode.smooth"),
                    command_id: "painter.path.setNodeMode".to_string(),
                    params: json!({ "mode": "smooth" }),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::IconAction {
                    id: "path.mode.symmetric".to_string(),
                    icon: IconId::MirrorHorizontal,
                    tooltip: tr("painter.path.mode.symmetric"),
                    command_id: "painter.path.setNodeMode".to_string(),
                    params: json!({ "mode": "symmetric" }),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::Divider,
                OptionControlSpec::IconAction {
                    id: "path.add_node".to_string(),
                    icon: IconId::Plus,
                    tooltip: tr("painter.path.add_node"),
                    command_id: "painter.path.setEditMode".to_string(),
                    params: json!({ "toggle": "add_node" }),
                    active: ws.path_edit_mode == photon_painter_engine::painter::PathEditSubMode::AddNode,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.del_node".to_string(),
                    icon: IconId::Trash,
                    tooltip: format!("{} (Del)", tr("painter.path.delete_node")),
                    command_id: if has_node
                        && ws.path_edit_mode == photon_painter_engine::painter::PathEditSubMode::Select
                    {
                        "painter.path.deleteNode".to_string()
                    } else {
                        "painter.path.setEditMode".to_string()
                    },
                    params: if has_node && ws.path_edit_mode == photon_painter_engine::painter::PathEditSubMode::Select
                    {
                        json!({})
                    } else {
                        json!({ "toggle": "delete_node" })
                    },
                    active: ws.path_edit_mode == photon_painter_engine::painter::PathEditSubMode::DeleteNode,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.cut_node".to_string(),
                    icon: IconId::Crop,
                    tooltip: tr("painter.path.cut_at_node"),
                    command_id: "painter.path.cutAtNode".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::IconAction {
                    id: "path.break_seg".to_string(),
                    icon: IconId::Minus,
                    tooltip: tr("painter.path.break_segment"),
                    command_id: "painter.path.breakSegment".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::IconAction {
                    id: "path.join_nodes".to_string(),
                    icon: IconId::LinkChain,
                    tooltip: format!("{} (Ctrl+J)", tr("painter.path.join_nodes")),
                    command_id: "painter.path.joinNodes".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.reverse".to_string(),
                    icon: IconId::RotateLeft,
                    tooltip: tr("painter.path.reverse"),
                    command_id: "painter.path.reverse".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::Divider,
                OptionControlSpec::IconAction {
                    id: "path.select_all".to_string(),
                    icon: IconId::SelectAdd,
                    tooltip: tr("painter.path.select_all_nodes"),
                    command_id: "painter.path.selectAll".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: vec_ready,
                },
                OptionControlSpec::IconAction {
                    id: "path.deselect".to_string(),
                    icon: IconId::Cancel,
                    tooltip: tr("painter.path.deselect_nodes"),
                    command_id: "painter.path.deselectNodes".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: vec_ready && has_node,
                },
                OptionControlSpec::Divider,
                vector_color_picker_btn("direct.fill_color", true, ws, doc.and_then(|d| d.active_vector), tr),
                vector_color_picker_btn("direct.stroke_color", false, ws, doc.and_then(|d| d.active_vector), tr),
            ]
        }
        PainterTool::Type => {
            build_type_options(ws, active_font, has_doc, can_rasterize, doc.and_then(|d| d.active_text), tr)
        }
        _ => Vec::new(),
    };

    if matches!(
        ws.active_tool,
        PainterTool::MarqueeRect | PainterTool::Lasso | PainterTool::QuickSelect | PainterTool::SelectionBrush
    ) {
        let mut selection = selection::controls(ws, has_doc, tr);
        selection.append(&mut controls);
        controls = selection;
    }
    let (active_tool_icon, active_tool_label) = active_tool_header(ws, retouch, tr);
    let is_pen_tool = matches!(ws.active_tool, PainterTool::Pen | PainterTool::CurvaturePen);
    let can_finish_pen = has_doc && ws.active_pen.as_ref().is_some_and(|p| p.knots.len() >= 2);
    let can_cancel_pen = has_doc && ws.active_pen.is_some();
    let (show_commit_cancel, commit_label, commit_enabled, cancel_enabled, secondary_commit) = if is_pen_tool {
        let curve = ws.active_tool == PainterTool::CurvaturePen;
        (
            true,
            tr("painter.pen.finish_open"),
            can_finish_pen,
            can_cancel_pen,
            Some(photon_painter_ui_kit::SessionExtraActionSpec {
                icon: IconId::Paths,
                label: tr("painter.pen.close"),
                command_id: "painter.pen.close".to_string(),
                params: json!({ "closed": true, "curve": curve }),
                enabled: can_finish_pen,
            }),
        )
    } else {
        (
            matches!(ws.active_tool, PainterTool::Crop) || ws.active_pen.is_some() || ws.active_inline_text.is_some(),
            tr("painter.options.commit"),
            true,
            true,
            None,
        )
    };
    OptionsBarSpec {
        home_tooltip: tr("painter.splash.home"),
        active_tool_icon,
        active_tool_label,
        controls,
        show_commit_cancel,
        commit_label,
        cancel_label: tr("painter.options.cancel"),
        commit_enabled,
        cancel_enabled,
        secondary_commit,
    }
}

fn active_tool_header(ws: &PainterState, retouch: &RetouchState, tr: &dyn Fn(&str) -> String) -> (IconId, String) {
    match ws.active_tool {
        PainterTool::MarqueeRect => (ws.marquee_mode.icon(), tr(ws.marquee_mode.label_key())),
        PainterTool::Lasso => (ws.lasso_mode.icon(), tr(ws.lasso_mode.label_key())),
        PainterTool::QuickSelect if ws.wand_mode == photon_painter_engine::WandToolMode::MagicWand => {
            (IconId::Wand, tr("painter.tool.magic_wand"))
        }
        PainterTool::QuickSelect if ws.wand_mode == photon_painter_engine::WandToolMode::ObjectSelection => {
            (IconId::Marquee, tr("painter.tool.object_selection"))
        }
        PainterTool::QuickSelect => (IconId::Brush, tr("painter.tool.quick_select")),
        PainterTool::Blur => match retouch.blur_mode {
            BlurBrushMode::Blur => (IconId::Blur, tr("painter.retouch.blur.blur")),
            BlurBrushMode::Sharpen => (IconId::Sharpen, tr("painter.retouch.blur.sharpen")),
            BlurBrushMode::Smudge => (IconId::Smudge, tr("painter.retouch.blur.smudge")),
        },
        PainterTool::Dodge => match retouch.dodge_mode {
            ToneMode::Dodge => (IconId::Dodge, tr("painter.retouch.tone.dodge")),
            ToneMode::Burn => (IconId::Burn, tr("painter.retouch.tone.burn")),
            ToneMode::Sponge => (IconId::Sponge, tr("painter.retouch.tone.sponge")),
        },
        t => (t.icon(), tr(t.label_key())),
    }
}

fn build_move_options(
    ws: &PainterState,
    doc: Option<&ActiveDocSummary>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let target_opts = vec![
        ("layer".to_string(), tr("painter.move.target.layer")),
        ("group".to_string(), tr("painter.move.target.group")),
    ];
    let transform_modes = [
        ("move.free_transform", TransformMode::FreeTransform, IconId::FreeTransform, "painter.move.free_transform_tip"),
        ("move.transform.skew", TransformMode::Skew, IconId::TransformSkew, "painter.transform.mode.skew"),
        ("move.transform.distort", TransformMode::Distort, IconId::TransformDistort, "painter.transform.mode.distort"),
        (
            "move.transform.perspective",
            TransformMode::Perspective,
            IconId::TransformPerspective,
            "painter.transform.mode.perspective",
        ),
        ("move.transform.warp", TransformMode::Warp, IconId::TransformWarp, "painter.transform.mode.warp"),
    ];
    let align_modes = [
        ("left", IconId::AlignLeft, "painter.move.align.left"),
        ("center_x", IconId::AlignCenterH, "painter.move.align.center_x"),
        ("right", IconId::AlignRight, "painter.move.align.right"),
        ("top", IconId::AlignTop, "painter.move.align.top"),
        ("center_y", IconId::AlignCenterV, "painter.move.align.center_y"),
        ("bottom", IconId::AlignBottom, "painter.move.align.bottom"),
    ];
    let distribute_modes = [
        ("distribute_x", IconId::DistributeH, "painter.move.distribute_x"),
        ("distribute_y", IconId::DistributeV, "painter.move.distribute_y"),
    ];
    let can_transform = doc.is_some_and(|d| d.move_transformable);
    let can_align = doc.is_some();
    let can_distribute = doc.is_some_and(|d| d.move_layer_count >= 2);
    let mut controls = vec![
        OptionControlSpec::Toggle {
            id: "move.auto_select".to_string(),
            label: tr("painter.move.auto_select"),
            command_id: "painter.move.options.set".to_string(),
            params: json!({ "auto_select": !ws.move_auto_select }),
            checked: ws.move_auto_select,
            enabled: true,
        },
        OptionControlSpec::Dropdown {
            id: "move.target".to_string(),
            selected: ws.move_auto_target.id().to_string(),
            options: target_opts,
            width: 92.0,
            command_id: "painter.move.options.set".to_string(),
            param_key: "target".to_string(),
            tooltip: tr("painter.move.auto_select_tip"),
            enabled: ws.move_auto_select,
        },
        OptionControlSpec::Divider,
    ];
    for (id, mode, icon, tip_key) in transform_modes {
        controls.push(OptionControlSpec::IconAction {
            id: id.to_string(),
            icon,
            tooltip: tr(tip_key),
            command_id: "painter.transform.begin".to_string(),
            params: json!({ "mode": mode.id() }),
            active: false,
            enabled: can_transform,
        });
    }
    controls.push(OptionControlSpec::Divider);
    for (mode, icon, key) in align_modes {
        controls.push(OptionControlSpec::IconAction {
            id: format!("move.align.{mode}"),
            icon,
            tooltip: tr(key),
            command_id: "painter.layer.align".to_string(),
            params: json!({ "mode": mode }),
            active: false,
            enabled: can_align,
        });
    }
    controls.push(OptionControlSpec::Divider);
    for (mode, icon, key) in distribute_modes {
        controls.push(OptionControlSpec::IconAction {
            id: format!("move.align.{mode}"),
            icon,
            tooltip: tr(key),
            command_id: "painter.layer.align".to_string(),
            params: json!({ "mode": mode }),
            active: false,
            enabled: can_distribute,
        });
    }
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Toggle {
        id: "move.show_transform".to_string(),
        label: tr("painter.move.show_transform"),
        command_id: "painter.move.options.set".to_string(),
        params: json!({ "show_transform": !ws.move_show_transform }),
        checked: ws.move_show_transform,
        enabled: true,
    });
    controls.push(OptionControlSpec::Toggle {
        id: "move.snap".to_string(),
        label: tr("painter.move.snap"),
        command_id: "painter.view.toggleSnap".to_string(),
        params: json!({}),
        checked: ws.snap_enabled,
        enabled: true,
    });
    controls
}

fn build_zoom_options(
    doc: Option<&ActiveDocSummary>,
    zoom_label: &str,
    has_doc: bool,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    vec![
        OptionControlSpec::IconAction {
            id: "zoom.out".to_string(),
            icon: IconId::ZoomOut,
            tooltip: tr("painter.menu.view.zoom_out"),
            command_id: "painter.view.zoomStep".to_string(),
            params: json!({ "delta": -120.0 }),
            active: false,
            enabled: has_doc,
        },
        OptionControlSpec::Label { text: zoom_label.to_string() },
        OptionControlSpec::IconAction {
            id: "zoom.in".to_string(),
            icon: IconId::ZoomIn,
            tooltip: tr("painter.menu.view.zoom_in"),
            command_id: "painter.view.zoomStep".to_string(),
            params: json!({ "delta": 120.0 }),
            active: false,
            enabled: has_doc,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::Action {
            id: "zoom.fit".to_string(),
            label: tr("painter.menu.view.fit"),
            command_id: "painter.view.zoomReset".to_string(),
            params: json!({ "fit": true }),
            active: doc.is_some_and(|d| d.zoom_override.is_none()),
            enabled: has_doc,
        },
        OptionControlSpec::Action {
            id: "zoom.100".to_string(),
            label: "100%".to_string(),
            command_id: "painter.view.zoomReset".to_string(),
            params: json!({ "fit": false }),
            active: doc.is_some_and(|d| d.zoom_override.is_some_and(|z| (z - 1.0).abs() < 0.01)),
            enabled: has_doc,
        },
    ]
}

fn build_hand_options(
    doc: Option<&ActiveDocSummary>,
    has_doc: bool,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    vec![
        OptionControlSpec::Action {
            id: "hand.fit".to_string(),
            label: tr("painter.menu.view.fit"),
            command_id: "painter.view.zoomReset".to_string(),
            params: json!({ "fit": true }),
            active: doc.is_some_and(|d| d.zoom_override.is_none()),
            enabled: has_doc,
        },
        OptionControlSpec::Action {
            id: "hand.100".to_string(),
            label: "100%".to_string(),
            command_id: "painter.view.zoomReset".to_string(),
            params: json!({ "fit": false }),
            active: doc.is_some_and(|d| d.zoom_override.is_some_and(|z| (z - 1.0).abs() < 0.01)),
            enabled: has_doc,
        },
    ]
}

fn build_rotate_view_options(
    doc: Option<&ActiveDocSummary>,
    has_doc: bool,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let deg = doc.map_or(0.0, |d| d.view_rotation_deg);
    let mirrored = doc.is_some_and(|d| d.view_mirror_h);
    vec![
        sized_scrubber(
            "view.rotate_angle",
            tr("painter.view.rotate_angle"),
            format!("{deg:.0}°"),
            (deg, -180.0, 180.0, 1.0),
            92.0,
            ("painter.view.rotate", "angle_deg"),
            has_doc,
        ),
        OptionControlSpec::IconAction {
            id: "view.rotate_ccw".to_string(),
            icon: IconId::RotateLeft,
            tooltip: tr("painter.menu.view.rotate_left"),
            command_id: "painter.view.rotate".to_string(),
            params: json!({ "delta_deg": -15.0, "respect_mirror": true }),
            active: false,
            enabled: has_doc,
        },
        OptionControlSpec::IconAction {
            id: "view.rotate_cw".to_string(),
            icon: IconId::RotateRight,
            tooltip: tr("painter.menu.view.rotate_right"),
            command_id: "painter.view.rotate".to_string(),
            params: json!({ "delta_deg": 15.0, "respect_mirror": true }),
            active: false,
            enabled: has_doc,
        },
        OptionControlSpec::IconAction {
            id: "view.rotate_reset".to_string(),
            icon: IconId::RotateReset,
            tooltip: tr("painter.menu.view.rotate_reset"),
            command_id: "painter.view.rotate.reset".to_string(),
            params: json!({}),
            active: deg.abs() < 0.05,
            enabled: has_doc,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::IconAction {
            id: "view.mirror_h".to_string(),
            icon: IconId::MirrorHorizontal,
            tooltip: tr("painter.menu.view.mirror_h"),
            command_id: "painter.view.toggleMirror".to_string(),
            params: json!({}),
            active: mirrored,
            enabled: has_doc,
        },
    ]
}

fn scrubber_width(label: &str, value_text: &str, min_width: f32) -> f32 {
    let computed = (24.0 + (label.chars().count() + value_text.chars().count().max(5)) as f32 * 6.8).ceil();
    computed.max(min_width)
}

fn sized_scrubber(
    id: &str,
    label: String,
    value_text: String,
    (value, min, max, step): (f32, f32, f32, f32),
    min_width: f32,
    (command_id, param_key): (&str, &str),
    enabled: bool,
) -> OptionControlSpec {
    let width = scrubber_width(&label, &value_text, min_width);
    OptionControlSpec::Scrubber {
        id: id.to_string(),
        tooltip: label.clone(),
        label,
        value_text,
        value,
        min,
        max,
        step,
        width,
        command_id: command_id.to_string(),
        param_key: param_key.to_string(),
        preview_on_drag: false,
        enabled,
    }
}

fn brush_scrubber(
    id: &str,
    label: String,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    width: f32,
    param_key: &str,
) -> OptionControlSpec {
    sized_scrubber(
        id,
        label,
        value_text,
        (value, range.0, range.1, range.2),
        width,
        ("painter.brush.set", param_key),
        true,
    )
}

fn build_vector_brush_options(
    ws: &PainterState,
    doc: Option<&ActiveDocSummary>,
    right_flyout: Option<&str>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let active_preset = photon_painter_engine::painter::brush_workflow::current(ws)
        .map(str::to_string)
        .unwrap_or_else(|| ws.brush_presets.first().map_or_else(String::new, |p| p.id.clone()));
    let active_preset_name = ws
        .brush_presets
        .iter()
        .find(|p| p.id == active_preset)
        .map_or_else(|| active_preset.clone(), |p| p.name.clone());
    vec![
        OptionControlSpec::PopoverTrigger {
            id: "brush.preset".to_string(),
            label: active_preset_name,
            tooltip: tr("painter.brush.popover.picker_tooltip"),
            width: 146.0,
            open: false,
            enabled: true,
            brush_tip: Some(BrushTipPreviewSpec {
                tip_shape: ws.brush_tip_shape.id().to_string(),
                hardness: (ws.brush_hardness / 100.0).clamp(0.0, 1.0),
                roundness: ws.brush_roundness,
                angle_deg: ws.brush_angle_deg,
                size_px: ws.brush_size,
                is_eraser: false,
            }),
        },
        OptionControlSpec::IconAction {
            id: "brush.settings".to_string(),
            icon: IconId::Settings,
            tooltip: tr("painter.panel.brush_settings"),
            command_id: "painter.view.toggleSidebarFlyout".to_string(),
            params: json!({ "id": BRUSH_SETTINGS_FLYOUT_ID }),
            active: right_flyout == Some(BRUSH_SETTINGS_FLYOUT_ID),
            enabled: true,
        },
        OptionControlSpec::Divider,
        fg_bg_swatch_btn("vbrush.color", true, tr("painter.options.color_short"), ws, tr),
        OptionControlSpec::Divider,
        brush_scrubber(
            "vbrush.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 1000.0, 1.0),
            92.0,
            "size",
        ),
        brush_scrubber(
            "vbrush.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.brush_opacity),
            ws.brush_opacity,
            (0.0, 100.0, 1.0),
            96.0,
            "opacity",
        ),
        OptionControlSpec::Divider,
        sized_scrubber(
            "vbrush.smooth",
            tr("painter.vector_brush.smoothness"),
            format!("{:.1} px", ws.vector_brush_tolerance),
            (ws.vector_brush_tolerance, 0.5, 16.0, 0.5),
            98.0,
            ("painter.vectorBrush.set", "tolerance"),
            true,
        ),
        sized_scrubber(
            "vbrush.taper_start",
            tr("painter.vector_brush.taper_start"),
            format!("{:.0}%", ws.vector_brush_taper_start * 100.0),
            (ws.vector_brush_taper_start, 0.0, 0.5, 0.02),
            106.0,
            ("painter.vectorBrush.set", "taper_start"),
            true,
        ),
        sized_scrubber(
            "vbrush.taper_end",
            tr("painter.vector_brush.taper_end"),
            format!("{:.0}%", ws.vector_brush_taper_end * 100.0),
            (ws.vector_brush_taper_end, 0.0, 0.5, 0.02),
            106.0,
            ("painter.vectorBrush.set", "taper_end"),
            true,
        ),
        OptionControlSpec::Toggle {
            id: "vbrush.add_active".to_string(),
            label: tr("painter.vector_brush.add_active"),
            command_id: "painter.vectorBrush.set".to_string(),
            params: json!({ "add_to_active": !ws.vector_brush_add_to_active }),
            checked: ws.vector_brush_add_to_active,
            enabled: true,
        },
        OptionControlSpec::IconAction {
            id: "vbrush.break_apart".to_string(),
            icon: IconId::Ungroup,
            tooltip: tr("painter.menu.path.break_apart"),
            command_id: "painter.path.breakApart".to_string(),
            params: json!({}),
            active: false,
            enabled: doc.is_some_and(|d| d.can_break_apart_vector),
        },
        OptionControlSpec::Toggle {
            id: "vbrush.quick_shape".to_string(),
            label: tr("painter.vector_brush.quick_shape"),
            command_id: "painter.vectorBrush.set".to_string(),
            params: json!({ "quick_shape": !ws.vector_brush_quick_shape }),
            checked: ws.vector_brush_quick_shape,
            enabled: true,
        },
    ]
}

fn build_width_tool_options(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> Vec<OptionControlSpec> {
    vec![brush_scrubber(
        "width.size",
        tr("painter.options.size"),
        format!("{:.0} px", ws.brush_size),
        ws.brush_size,
        (1.0, 1000.0, 1.0),
        92.0,
        "size",
    )]
}

fn build_brush_options(
    ws: &PainterState,
    doc: Option<&ActiveDocSummary>,
    right_flyout: Option<&str>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let has_doc = doc.is_some();
    let sym = doc.map_or(SymmetryMode::Off, |d| d.symmetry_mode);
    let active_preset = photon_painter_engine::painter::brush_workflow::current(ws)
        .map(str::to_string)
        .unwrap_or_else(|| ws.brush_presets.first().map_or_else(String::new, |p| p.id.clone()));
    let active_preset_name = ws
        .brush_presets
        .iter()
        .find(|p| p.id == active_preset)
        .map_or_else(|| active_preset.clone(), |p| p.name.clone());

    let is_eraser =
        ws.active_tool == PainterTool::Eraser || (ws.active_tool == PainterTool::Brush && ws.brush_eraser_mode);
    let mut controls = vec![
        OptionControlSpec::PopoverTrigger {
            id: "brush.preset".to_string(),
            label: active_preset_name,
            tooltip: tr("painter.brush.popover.picker_tooltip"),
            width: 146.0,
            open: false,
            enabled: true,
            brush_tip: Some(BrushTipPreviewSpec {
                tip_shape: ws.brush_tip_shape.id().to_string(),
                hardness: (ws.brush_hardness / 100.0).clamp(0.0, 1.0),
                roundness: ws.brush_roundness,
                angle_deg: ws.brush_angle_deg,
                size_px: ws.brush_size,
                is_eraser,
            }),
        },
        OptionControlSpec::IconAction {
            id: "brush.settings".to_string(),
            icon: IconId::Settings,
            tooltip: tr("painter.panel.brush_settings"),
            command_id: "painter.view.toggleSidebarFlyout".to_string(),
            params: json!({ "id": BRUSH_SETTINGS_FLYOUT_ID }),
            active: right_flyout == Some(BRUSH_SETTINGS_FLYOUT_ID),
            enabled: true,
        },
        OptionControlSpec::Dropdown {
            id: "brush.geometry".into(),
            options: photon_painter_engine::painter::raster_geometry::Geometry::ALL
                .into_iter()
                .map(|g| (g.id().into(), tr(&format!("painter.geometry.{}", g.id()))))
                .collect(),
            selected: ws.geometry.id().into(),
            command_id: "painter.brush.geometry".into(),
            param_key: "kind".into(),
            width: 148.0,
            tooltip: tr("painter.geometry.tip"),
            enabled: has_doc,
        },
        OptionControlSpec::IconAction {
            id: "brush.eraser_toggle".to_string(),
            icon: IconId::Eraser,
            tooltip: tr("painter.brush.eraser_mode_tip"),
            command_id: "painter.brush.toggleEraserMode".to_string(),
            params: json!({}),
            active: is_eraser,
            enabled: true,
        },
        OptionControlSpec::Divider,
    ];

    if is_eraser && doc.is_some_and(|d| d.has_vector_layer && !d.editing_mask) {
        use photon_painter_engine::painter::vector_hybrid_ops::VectorEraserMode;
        let mode_opts: Vec<(String, String)> = VectorEraserMode::ALL
            .iter()
            .map(|m| (m.id().to_string(), tr(&format!("painter.vector_eraser.{}", m.id()))))
            .collect();
        controls.push(OptionControlSpec::Dropdown {
            id: "eraser.vector_mode".to_string(),
            selected: ws.vector_eraser_mode.id().to_string(),
            options: mode_opts,
            width: 146.0,
            command_id: "painter.vectorEraser.set".to_string(),
            param_key: "mode".to_string(),
            tooltip: tr("painter.vector_eraser.mode"),
            enabled: true,
        });
        controls.push(OptionControlSpec::Divider);
    }

    if ws.active_tool == PainterTool::Brush {
        controls.push(fg_bg_swatch_btn("brush.color", true, tr("painter.options.color_short"), ws, tr));
        controls.push(OptionControlSpec::Divider);
        let mode_opts: Vec<(String, String)> = BrushBlendMode::ALL
            .iter()
            .map(|m| {
                let key = format!("painter.brush.blend.{}", m.id());
                (m.id().to_string(), tr(&key))
            })
            .collect();
        controls.push(OptionControlSpec::Dropdown {
            id: "brush.mode".to_string(),
            selected: ws.brush_blend_mode.id().to_string(),
            options: mode_opts,
            width: 102.0,
            command_id: "painter.brush.set".to_string(),
            param_key: "blend_mode".to_string(),
            tooltip: tr("painter.brush.blend_mode"),
            enabled: true,
        });
        controls.push(OptionControlSpec::Divider);
    }

    controls.extend([
        brush_scrubber(
            "brush.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 1000.0, 1.0),
            92.0,
            "size",
        ),
        brush_scrubber(
            "brush.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            92.0,
            "hardness",
        ),
        brush_scrubber(
            "brush.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.brush_opacity),
            ws.brush_opacity,
            (0.0, 100.0, 1.0),
            98.0,
            "opacity",
        ),
        brush_scrubber(
            "brush.flow",
            tr("painter.options.flow"),
            format!("{:.0}%", ws.brush_flow),
            ws.brush_flow,
            (1.0, 100.0, 1.0),
            106.0,
            "flow",
        ),
        brush_scrubber(
            "brush.smudge",
            tr("painter.options.smudge"),
            format!("{:.0}%", ws.brush_smudge_length),
            ws.brush_smudge_length,
            (0.0, 100.0, 1.0),
            116.0,
            "smudge_length",
        ),
        OptionControlSpec::Dropdown {
            id: "brush.stabilizer_mode".to_string(),
            selected: ws.brush_stabilizer_mode.id().to_string(),
            options: vec![
                ("none".to_string(), tr("painter.stabilizer.none")),
                ("basic".to_string(), tr("painter.stabilizer.basic")),
                ("weighted".to_string(), tr("painter.stabilizer.weighted")),
            ],
            width: 108.0,
            command_id: "painter.brush.set".to_string(),
            param_key: "stabilizer_mode".to_string(),
            tooltip: tr("painter.stabilizer.mode"),
            enabled: true,
        },
    ]);
    match ws.brush_stabilizer_mode {
        photon_painter_engine::painter::stabilizer::StabilizerMode::None => {}
        photon_painter_engine::painter::stabilizer::StabilizerMode::Basic => {
            controls.push(brush_scrubber(
                "brush.smoothing",
                tr("painter.options.smoothing"),
                format!("{:.0}%", ws.brush_smoothing),
                ws.brush_smoothing,
                (0.0, 100.0, 1.0),
                106.0,
                "smoothing",
            ));
        }
        photon_painter_engine::painter::stabilizer::StabilizerMode::Weighted => {
            controls.push(brush_scrubber(
                "brush.stabilizer_distance",
                tr("painter.stabilizer.distance"),
                format!("{:.0} px", ws.brush_stabilizer_distance),
                ws.brush_stabilizer_distance,
                (
                    photon_painter_engine::painter::stabilizer::MIN_STABILIZER_DISTANCE,
                    photon_painter_engine::painter::stabilizer::MAX_STABILIZER_DISTANCE,
                    1.0,
                ),
                128.0,
                "stabilizer_distance",
            ));
            controls.push(brush_scrubber(
                "brush.stabilizer_delay",
                tr("painter.stabilizer.delay"),
                format!("{:.0} px", ws.brush_stabilizer_delay),
                ws.brush_stabilizer_delay,
                (0.0, photon_painter_engine::painter::stabilizer::MAX_STABILIZER_DELAY, 1.0),
                112.0,
                "stabilizer_delay",
            ));
        }
    }
    controls.extend([
        OptionControlSpec::Divider,
        OptionControlSpec::Dropdown {
            id: "brush.symmetry".to_string(),
            selected: sym.id().to_string(),
            options: vec![
                ("off".to_string(), tr("painter.symmetry.off")),
                ("vertical".to_string(), tr("painter.symmetry.vertical")),
                ("horizontal".to_string(), tr("painter.symmetry.horizontal")),
                ("dual_axes".to_string(), tr("painter.symmetry.dual_axes")),
                ("radial".to_string(), tr("painter.symmetry.radial")),
            ],
            width: 102.0,
            command_id: "painter.symmetry.set".to_string(),
            param_key: "mode".to_string(),
            tooltip: tr("painter.options.symmetry"),
            enabled: has_doc,
        },
    ]);
    if let SymmetryMode::Radial { segments } = sym {
        controls.push(OptionControlSpec::Scrubber {
            id: "brush.symmetry_segments".to_string(),
            label: "N".to_string(),
            value_text: format!("{segments}"),
            value: f32::from(segments),
            min: 2.0,
            max: 16.0,
            step: 1.0,
            width: 56.0,
            command_id: "painter.symmetry.set".to_string(),
            param_key: "segments".to_string(),
            tooltip: tr("painter.symmetry.radial"),
            preview_on_drag: false,
            enabled: has_doc,
        });
    }
    if sym.is_active() {
        let sym_visible = doc.is_none_or(|d| d.symmetry_visible);
        let sym_locked = doc.is_some_and(|d| d.symmetry_locked);
        controls.push(OptionControlSpec::IconAction {
            id: "brush.symmetry_visible".to_string(),
            icon: if sym_visible { IconId::Eye } else { IconId::EyeOff },
            tooltip: tr("painter.symmetry.visible"),
            command_id: "painter.symmetry.set".to_string(),
            params: json!({ "toggle_visible": true }),
            active: sym_visible,
            enabled: has_doc,
        });
        controls.push(OptionControlSpec::IconAction {
            id: "brush.symmetry_lock".to_string(),
            icon: IconId::Lock,
            tooltip: tr("painter.symmetry.lock"),
            command_id: "painter.symmetry.set".to_string(),
            params: json!({ "toggle_lock": true }),
            active: sym_locked,
            enabled: has_doc,
        });
        controls.push(OptionControlSpec::IconAction {
            id: "brush.symmetry_reset".to_string(),
            icon: IconId::ResetColors,
            tooltip: tr("painter.symmetry.reset_center"),
            command_id: "painter.symmetry.set".to_string(),
            params: json!({ "reset_center": true }),
            active: false,
            enabled: has_doc,
        });
    }
    controls
}

fn transform_scrubber(
    id: &str,
    label: String,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    width: f32,
    param_key: &str,
) -> OptionControlSpec {
    OptionControlSpec::Scrubber {
        id: id.to_string(),
        tooltip: label.clone(),
        label,
        value_text,
        value,
        min: range.0,
        max: range.1,
        step: range.2,
        width,
        command_id: "painter.transform.update".to_string(),
        param_key: param_key.to_string(),
        preview_on_drag: true,
        enabled: true,
    }
}

fn append_warp_transform_controls(
    controls: &mut Vec<OptionControlSpec>,
    p: TransformParams,
    tr: &dyn Fn(&str) -> String,
) {
    let mesh = p.warp_mesh.unwrap_or_default();
    let warp_style = mesh.style;
    let warp_bend = mesh.bend;
    let style_opts: Vec<(String, String)> = WarpStyle::ALL
        .iter()
        .map(|s| (s.id().to_string(), tr(&format!("painter.transform.warp.{}", s.id()))))
        .collect();
    controls.push(OptionControlSpec::Dropdown {
        id: "transform.warp_style".to_string(),
        selected: warp_style.id().to_string(),
        options: style_opts,
        width: 144.0,
        command_id: "painter.transform.update".to_string(),
        param_key: "warp_style".to_string(),
        tooltip: tr("painter.transform.warp_style"),
        enabled: true,
    });
    let bend_label = tr("painter.transform.warp_bend");
    controls.push(OptionControlSpec::Scrubber {
        id: "transform.warp_bend".to_string(),
        tooltip: bend_label.clone(),
        label: bend_label,
        value_text: format!("{warp_bend:.0}%"),
        value: warp_bend as f32,
        min: -100.0,
        max: 100.0,
        step: 1.0,
        width: 118.0,
        command_id: "painter.transform.update".to_string(),
        param_key: "warp_bend".to_string(),
        preview_on_drag: true,
        enabled: warp_style != WarpStyle::Custom,
    });
}

fn append_affine_transform_controls(
    controls: &mut Vec<OptionControlSpec>,
    p: TransformParams,
    tr: &dyn Fn(&str) -> String,
) {
    let anchor_opts = [
        (TransformAnchor::TopLeft, "painter.transform.anchor.top_left"),
        (TransformAnchor::Top, "painter.transform.anchor.top"),
        (TransformAnchor::TopRight, "painter.transform.anchor.top_right"),
        (TransformAnchor::Left, "painter.transform.anchor.left"),
        (TransformAnchor::Center, "painter.transform.anchor.center"),
        (TransformAnchor::Right, "painter.transform.anchor.right"),
        (TransformAnchor::BottomLeft, "painter.transform.anchor.bottom_left"),
        (TransformAnchor::Bottom, "painter.transform.anchor.bottom"),
        (TransformAnchor::BottomRight, "painter.transform.anchor.bottom_right"),
    ]
    .into_iter()
    .map(|(a, key)| (a.id().to_string(), tr(key)))
    .collect();
    controls.push(OptionControlSpec::Dropdown {
        id: "transform.anchor".to_string(),
        selected: p.anchor.id().to_string(),
        options: anchor_opts,
        width: 108.0,
        command_id: "painter.transform.update".to_string(),
        param_key: "anchor".to_string(),
        tooltip: tr("painter.transform.anchor"),
        enabled: true,
    });
    controls.push(OptionControlSpec::Divider);
    controls.push(transform_scrubber(
        "transform.tx",
        tr("painter.transform.x"),
        format!("{:.0} px", p.tx),
        p.tx as f32,
        (-8192.0, 8192.0, 1.0),
        84.0,
        "tx",
    ));
    controls.push(transform_scrubber(
        "transform.ty",
        tr("painter.transform.y"),
        format!("{:.0} px", p.ty),
        p.ty as f32,
        (-8192.0, 8192.0, 1.0),
        84.0,
        "ty",
    ));
    controls.push(OptionControlSpec::Divider);
    controls.push(transform_scrubber(
        "transform.scale_x",
        tr("painter.transform.scale_x"),
        format!("{:.0}%", p.scale_x * 100.0),
        p.scale_x as f32,
        (0.05, 8.0, 0.05),
        96.0,
        "scale_x",
    ));
    controls.push(OptionControlSpec::IconAction {
        id: "transform.link_scale".to_string(),
        icon: IconId::LinkChain,
        tooltip: tr("painter.transform.link_scale"),
        command_id: "painter.transform.update".to_string(),
        params: json!({ "link_scale": !p.link_scale }),
        active: p.link_scale,
        enabled: true,
    });
    controls.push(transform_scrubber(
        "transform.scale_y",
        tr("painter.transform.scale_y"),
        format!("{:.0}%", p.scale_y * 100.0),
        p.scale_y as f32,
        (0.05, 8.0, 0.05),
        92.0,
        "scale_y",
    ));
    controls.push(OptionControlSpec::Divider);
    controls.push(transform_scrubber(
        "transform.rotate",
        tr("painter.transform.rotate"),
        format!("{:.0}°", p.rotation_deg),
        p.rotation_deg as f32,
        (-180.0, 180.0, 1.0),
        94.0,
        "rotation_deg",
    ));
    controls.push(transform_scrubber(
        "transform.skew_x",
        tr("painter.transform.skew_x"),
        format!("{:.0}°", p.skew_x_deg),
        p.skew_x_deg as f32,
        (-60.0, 60.0, 1.0),
        114.0,
        "skew_x_deg",
    ));
}

fn build_transform_options_bar(
    ws: &PainterState,
    sess: &ActiveTransformSession,
    tr: &dyn Fn(&str) -> String,
) -> OptionsBarSpec {
    let p = sess.params;
    let mode_buttons = [
        (TransformMode::FreeTransform, IconId::FreeTransform, "painter.transform.mode.free_transform"),
        (TransformMode::Skew, IconId::TransformSkew, "painter.transform.mode.skew"),
        (TransformMode::Distort, IconId::TransformDistort, "painter.transform.mode.distort"),
        (TransformMode::Perspective, IconId::TransformPerspective, "painter.transform.mode.perspective"),
        (TransformMode::Warp, IconId::TransformWarp, "painter.transform.mode.warp"),
    ];
    let resample_opts = vec![
        ("nearest".to_string(), tr("painter.transform.nearest")),
        ("bilinear".to_string(), tr("painter.transform.bilinear")),
        ("bicubic".to_string(), tr("painter.transform.bicubic")),
    ];

    let mut controls = Vec::with_capacity(24);
    for (mode, icon, tip_key) in mode_buttons {
        let is_active = p.mode == mode;
        let next_mode =
            if is_active && mode != TransformMode::FreeTransform { TransformMode::FreeTransform } else { mode };
        controls.push(OptionControlSpec::IconAction {
            id: format!("transform.mode.{}", mode.id()),
            icon,
            tooltip: tr(tip_key),
            command_id: "painter.transform.update".to_string(),
            params: json!({ "mode": next_mode.id() }),
            active: is_active,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    if p.mode == TransformMode::Warp {
        append_warp_transform_controls(&mut controls, p, tr);
    } else {
        append_affine_transform_controls(&mut controls, p, tr);
    }
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Dropdown {
        id: "transform.resample".to_string(),
        selected: p.resample.id().to_string(),
        options: resample_opts,
        width: 128.0,
        command_id: "painter.transform.update".to_string(),
        param_key: "resample".to_string(),
        tooltip: tr("painter.transform.resample"),
        enabled: true,
    });
    controls.push(OptionControlSpec::IconAction {
        id: "transform.flip_h".to_string(),
        icon: IconId::MirrorHorizontal,
        tooltip: tr("painter.transform.flip_h"),
        command_id: "painter.transform.flip".to_string(),
        params: json!({ "axis": "horizontal" }),
        active: p.flip_h,
        enabled: true,
    });
    controls.push(OptionControlSpec::IconAction {
        id: "transform.flip_v".to_string(),
        icon: IconId::FlipV,
        tooltip: tr("painter.transform.flip_v"),
        command_id: "painter.transform.flip".to_string(),
        params: json!({ "axis": "vertical" }),
        active: p.flip_v,
        enabled: true,
    });
    controls.push(OptionControlSpec::IconAction {
        id: "transform.reset".to_string(),
        icon: IconId::RotateReset,
        tooltip: tr("painter.transform.reset"),
        command_id: "painter.transform.update".to_string(),
        params: json!({ "reset": true }),
        active: false,
        enabled: !p.is_identity() || p.has_warp(),
    });
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Toggle {
        id: "transform.live_preview".to_string(),
        label: tr("painter.transform.live_preview"),
        command_id: "painter.transform.setLive".to_string(),
        params: json!({ "enabled": !ws.transform_live_preview }),
        checked: ws.transform_live_preview,
        enabled: true,
    });

    let active_icon = match p.mode {
        TransformMode::Skew => IconId::TransformSkew,
        TransformMode::Distort => IconId::TransformDistort,
        TransformMode::Perspective => IconId::TransformPerspective,
        TransformMode::Warp => IconId::TransformWarp,
        _ => IconId::FreeTransform,
    };
    OptionsBarSpec {
        home_tooltip: tr("painter.splash.home"),
        active_tool_icon: active_icon,
        active_tool_label: tr("painter.transform.label"),
        controls,
        show_commit_cancel: true,
        commit_label: tr("painter.transform.commit"),
        cancel_label: tr("painter.transform.cancel"),
        commit_enabled: true,
        cancel_enabled: true,
        secondary_commit: None,
    }
}

fn build_quick_select_options(
    ws: &PainterState,
    doc: Option<&ActiveDocSummary>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let has_doc = doc.is_some();
    let has_sel = doc.is_some_and(|d| d.has_selection);
    vec![
        sized_scrubber(
            "qsel.tolerance",
            tr("painter.select.tolerance"),
            ws.quick_select_tolerance.to_string(),
            (f32::from(ws.quick_select_tolerance), 0.0, 255.0, 1.0),
            96.0,
            ("painter.select.options.set", "tolerance"),
            true,
        ),
        OptionControlSpec::Toggle {
            id: "qsel.contiguous".to_string(),
            label: tr("painter.select.contiguous"),
            command_id: "painter.select.options.set".to_string(),
            params: json!({ "contiguous": !ws.quick_select_contiguous }),
            checked: ws.quick_select_contiguous,
            enabled: true,
        },
        OptionControlSpec::Toggle {
            id: "qsel.sample_all".to_string(),
            label: tr("painter.select.sample_all"),
            command_id: "painter.select.options.set".to_string(),
            params: json!({ "sample_all_layers": !ws.quick_select_sample_all }),
            checked: ws.quick_select_sample_all,
            enabled: true,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::Action {
            id: "sel.all".to_string(),
            label: tr("painter.cmd.select_all"),
            command_id: "painter.select.all".to_string(),
            params: json!({}),
            active: false,
            enabled: has_doc,
        },
        OptionControlSpec::Action {
            id: "sel.deselect".to_string(),
            label: tr("painter.cmd.deselect"),
            command_id: "painter.select.deselect".to_string(),
            params: json!({}),
            active: false,
            enabled: has_sel,
        },
    ]
}

fn build_clone_stamp_options(
    ws: &PainterState,
    retouch: &RetouchState,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    vec![
        brush_scrubber(
            "clone.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 1000.0, 1.0),
            92.0,
            "size",
        ),
        brush_scrubber(
            "clone.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            92.0,
            "hardness",
        ),
        brush_scrubber(
            "clone.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.brush_opacity),
            ws.brush_opacity,
            (1.0, 100.0, 1.0),
            96.0,
            "opacity",
        ),
        OptionControlSpec::Divider,
        OptionControlSpec::Toggle {
            id: "clone.aligned".to_string(),
            label: tr("painter.retouch.aligned"),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "clone_aligned": !retouch.clone_aligned }),
            checked: retouch.clone_aligned,
            enabled: true,
        },
        OptionControlSpec::Toggle {
            id: "clone.sample_all".to_string(),
            label: tr("painter.retouch.sample_all"),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "clone_sample_all": !retouch.clone_sample_all }),
            checked: retouch.clone_sample_all,
            enabled: true,
        },
    ]
}

fn build_spot_healing_options(
    ws: &PainterState,
    retouch: &RetouchState,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let mode_opts = [
        (HealMode::ContentAware, "painter.retouch.heal.content_aware"),
        (HealMode::ProximityMatch, "painter.retouch.heal.proximity_match"),
        (HealMode::CreateTexture, "painter.retouch.heal.create_texture"),
    ]
    .into_iter()
    .map(|(mode, key)| (mode.id().to_string(), tr(key)))
    .collect();
    vec![
        brush_scrubber(
            "heal.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 1000.0, 1.0),
            92.0,
            "size",
        ),
        brush_scrubber(
            "heal.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            92.0,
            "hardness",
        ),
        OptionControlSpec::Divider,
        OptionControlSpec::Dropdown {
            id: "heal.mode".to_string(),
            selected: retouch.heal_mode.id().to_string(),
            options: mode_opts,
            width: 148.0,
            command_id: "painter.retouch.options.set".to_string(),
            param_key: "heal_mode".to_string(),
            tooltip: tr("painter.retouch.heal_mode"),
            enabled: true,
        },
        OptionControlSpec::Toggle {
            id: "heal.sample_all".to_string(),
            label: tr("painter.retouch.sample_all"),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "heal_sample_all": !retouch.heal_sample_all }),
            checked: retouch.heal_sample_all,
            enabled: true,
        },
    ]
}

fn build_blur_options(
    ws: &PainterState,
    retouch: &RetouchState,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let modes = [
        (BlurBrushMode::Blur, IconId::Blur, "painter.retouch.blur.blur"),
        (BlurBrushMode::Sharpen, IconId::Sharpen, "painter.retouch.blur.sharpen"),
        (BlurBrushMode::Smudge, IconId::Smudge, "painter.retouch.blur.smudge"),
    ];
    let mut controls = vec![
        brush_scrubber(
            "blur.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 1000.0, 1.0),
            92.0,
            "size",
        ),
        brush_scrubber(
            "blur.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            92.0,
            "hardness",
        ),
        OptionControlSpec::Divider,
    ];
    for (mode, icon, key) in modes {
        controls.push(OptionControlSpec::IconAction {
            id: format!("blur.mode.{}", mode.id()),
            icon,
            tooltip: tr(key),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "blur_mode": mode.id() }),
            active: retouch.blur_mode == mode,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    controls.push(sized_scrubber(
        "blur.strength",
        tr("painter.retouch.strength"),
        format!("{:.0}%", retouch.blur_strength * 100.0),
        (retouch.blur_strength, 0.01, 1.0, 0.01),
        104.0,
        ("painter.retouch.options.set", "blur_strength"),
        true,
    ));
    controls.push(OptionControlSpec::Toggle {
        id: "blur.sample_all".to_string(),
        label: tr("painter.retouch.sample_all"),
        command_id: "painter.retouch.options.set".to_string(),
        params: json!({ "blur_sample_all": !retouch.blur_sample_all }),
        checked: retouch.blur_sample_all,
        enabled: true,
    });
    if retouch.blur_mode == BlurBrushMode::Smudge {
        controls.push(OptionControlSpec::Toggle {
            id: "blur.finger_painting".to_string(),
            label: tr("painter.retouch.finger_painting"),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "smudge_finger_painting": !retouch.smudge_finger_painting }),
            checked: retouch.smudge_finger_painting,
            enabled: true,
        });
    }
    controls
}

fn build_dodge_options(
    ws: &PainterState,
    retouch: &RetouchState,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let modes = [
        (ToneMode::Dodge, IconId::Dodge, "painter.retouch.tone.dodge"),
        (ToneMode::Burn, IconId::Burn, "painter.retouch.tone.burn"),
        (ToneMode::Sponge, IconId::Sponge, "painter.retouch.tone.sponge"),
    ];
    let range_opts = [
        (ToneRange::Shadows, "painter.retouch.range.shadows"),
        (ToneRange::Midtones, "painter.retouch.range.midtones"),
        (ToneRange::Highlights, "painter.retouch.range.highlights"),
    ]
    .into_iter()
    .map(|(range, key)| (range.id().to_string(), tr(key)))
    .collect();
    let mut controls = vec![
        brush_scrubber(
            "dodge.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 1000.0, 1.0),
            92.0,
            "size",
        ),
        brush_scrubber(
            "dodge.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            92.0,
            "hardness",
        ),
        OptionControlSpec::Divider,
    ];
    for (mode, icon, key) in modes {
        controls.push(OptionControlSpec::IconAction {
            id: format!("dodge.mode.{}", mode.id()),
            icon,
            tooltip: tr(key),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "dodge_mode": mode.id() }),
            active: retouch.dodge_mode == mode,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Dropdown {
        id: "dodge.range".to_string(),
        selected: retouch.dodge_range.id().to_string(),
        options: range_opts,
        width: 112.0,
        command_id: "painter.retouch.options.set".to_string(),
        param_key: "dodge_range".to_string(),
        tooltip: tr("painter.retouch.range_label"),
        enabled: retouch.dodge_mode != ToneMode::Sponge,
    });
    controls.push(sized_scrubber(
        "dodge.exposure",
        tr("painter.retouch.exposure"),
        format!("{:.0}%", retouch.dodge_exposure * 100.0),
        (retouch.dodge_exposure, 0.01, 1.0, 0.01),
        108.0,
        ("painter.retouch.options.set", "dodge_exposure"),
        true,
    ));
    if retouch.dodge_mode == ToneMode::Sponge {
        controls.push(OptionControlSpec::Dropdown {
            id: "dodge.sponge_mode".to_string(),
            options: vec![
                ("desaturate".to_string(), tr("painter.retouch.desaturate")),
                ("saturate".to_string(), tr("painter.retouch.saturate")),
            ],
            selected: retouch.sponge_mode.id().to_string(),
            command_id: "painter.retouch.options.set".to_string(),
            param_key: "sponge_mode".to_string(),
            width: 124.0,
            tooltip: tr("painter.retouch.sponge_mode"),
            enabled: true,
        });
    } else {
        controls.push(OptionControlSpec::Toggle {
            id: "dodge.protect_tones".to_string(),
            label: tr("painter.retouch.protect_tones"),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "dodge_protect_tones": !retouch.dodge_protect_tones }),
            checked: retouch.dodge_protect_tones,
            enabled: true,
        });
    }
    controls
}

pub(crate) fn resolve_gradient_swatch_stops(
    stops: &[GradientStop],
    alpha_stops: &[AlphaStop],
    fg: photon_painter_engine::Rgba8,
    bg: photon_painter_engine::Rgba8,
    method: GradientMethod,
    transparency: bool,
) -> Vec<GradientSwatchStopSpec> {
    const SAMPLES: usize = 16;
    (0..=SAMPLES)
        .map(|i| {
            let t = i as f32 / SAMPLES as f32;
            let c = sample_gradient_stops(stops, alpha_stops, fg, bg, t, method, transparency);
            GradientSwatchStopSpec {
                pos: t,
                rgba: photon_painter_engine::Rgba8::rgba(
                    (c[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (c[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (c[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (c[3] * 255.0).round().clamp(0.0, 255.0) as u8,
                ),
                midpoint: 0.5,
            }
        })
        .collect()
}

pub(crate) fn build_gradient_popover_spec(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> GradientPopoverSpec {
    let presets = ws
        .gradient_presets
        .iter()
        .map(|p| GradientPresetItemSpec {
            id: p.id.clone(),
            name: p.name.clone(),
            category_id: p.category.id().to_string(),
            category_label: tr(p.category.label_key()),
            stops: resolve_gradient_swatch_stops(
                &p.stops,
                &p.alpha_stops,
                ws.fg_color,
                ws.bg_color,
                ws.gradient_method,
                ws.gradient_transparency,
            ),
            active: ws.active_gradient_preset_id.as_deref() == Some(p.id.as_str()),
            builtin: p.builtin,
        })
        .collect();
    GradientPopoverSpec {
        title: tr("painter.gradient.presets.open"),
        search_query: String::new(),
        search_placeholder: tr("painter.gradient.presets.search"),
        new_preset_label: tr("painter.gradient.presets.new"),
        manage_label: tr("painter.gradient.presets.manage"),
        reverse: ws.gradient_reverse,
        presets,
    }
}

fn gradient_kind_icon(kind: GradientKind) -> IconId {
    match kind {
        GradientKind::Linear => IconId::GradientLinear,
        GradientKind::Radial => IconId::GradientRadial,
        GradientKind::Angle => IconId::GradientAngle,
        GradientKind::Reflected => IconId::GradientReflected,
        GradientKind::Diamond => IconId::GradientDiamond,
    }
}

pub(crate) fn build_gradient_options(
    ws: &PainterState,
    editing_mask: bool,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let mode_opts: Vec<(String, String)> = GradientToolMode::ALL
        .iter()
        .map(|m| (m.id().to_string(), tr(&format!("painter.gradient.mode.{}", m.id()))))
        .collect();
    let swatch_stops = resolve_gradient_swatch_stops(
        &ws.gradient_stops,
        &ws.gradient_alpha_stops,
        ws.fg_color,
        ws.bg_color,
        ws.gradient_method,
        ws.gradient_transparency,
    );
    let style_items: Vec<SegmentedIconItemSpec> = GradientKind::ALL
        .iter()
        .map(|&k| SegmentedIconItemSpec {
            id: format!("grad.kind.{}", k.id()),
            icon: gradient_kind_icon(k),
            tooltip: tr(&format!("painter.gradient.kind.{}", k.id())),
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "kind": k.id() }),
            active: ws.gradient_kind == k,
            enabled: true,
        })
        .collect();
    let blend_opts: Vec<(String, String)> = BrushBlendMode::ALL
        .iter()
        .filter(|m| !editing_mask || !matches!(m, BrushBlendMode::Behind | BrushBlendMode::Clear))
        .map(|m| (m.id().to_string(), tr(&format!("painter.brush.blend.{}", m.id()))))
        .collect();
    let selected_blend =
        if editing_mask && matches!(ws.gradient_blend_mode, BrushBlendMode::Behind | BrushBlendMode::Clear) {
            BrushBlendMode::Normal.id().to_string()
        } else {
            ws.gradient_blend_mode.id().to_string()
        };
    let method_opts: Vec<(String, String)> = GradientMethod::ALL
        .iter()
        .map(|m| (m.id().to_string(), tr(&format!("painter.gradient.method.{}", m.id()))))
        .collect();

    vec![
        OptionControlSpec::Dropdown {
            id: "grad.mode".to_string(),
            selected: ws.gradient_mode.id().to_string(),
            options: mode_opts,
            width: 98.0,
            command_id: "painter.gradient.set".to_string(),
            param_key: "mode".to_string(),
            tooltip: tr("painter.gradient.mode.label"),
            enabled: true,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::GradientSwatchTrigger {
            id: "grad.preset".to_string(),
            stops: swatch_stops,
            reverse: ws.gradient_reverse,
            open: false,
            tooltip: tr("painter.gradient.presets.open"),
            edit_tooltip: tr("painter.gradient.editor.open"),
            width: 112.0,
            enabled: true,
        },
        OptionControlSpec::SegmentedIcons { id: "grad.styles".to_string(), items: style_items },
        OptionControlSpec::Divider,
        OptionControlSpec::Dropdown {
            id: "grad.blend".to_string(),
            selected: selected_blend,
            options: blend_opts,
            width: 102.0,
            command_id: "painter.gradient.set".to_string(),
            param_key: "blend_mode".to_string(),
            tooltip: tr("painter.brush.blend_mode"),
            enabled: true,
        },
        sized_scrubber(
            "grad.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.gradient_opacity),
            (ws.gradient_opacity, 1.0, 100.0, 1.0),
            96.0,
            ("painter.gradient.set", "opacity"),
            true,
        ),
        OptionControlSpec::Divider,
        OptionControlSpec::IconAction {
            id: "grad.reverse".to_string(),
            icon: IconId::Swap,
            tooltip: tr("painter.gradient.reverse"),
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "reverse": !ws.gradient_reverse }),
            active: ws.gradient_reverse,
            enabled: true,
        },
        OptionControlSpec::Toggle {
            id: "grad.dither".to_string(),
            label: tr("painter.gradient.dither"),
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "dither": !ws.gradient_dither }),
            checked: ws.gradient_dither,
            enabled: true,
        },
        OptionControlSpec::Toggle {
            id: "grad.transparency".to_string(),
            label: tr("painter.gradient.transparency"),
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "transparency": !ws.gradient_transparency }),
            checked: ws.gradient_transparency,
            enabled: true,
        },
        OptionControlSpec::Dropdown {
            id: "grad.method".to_string(),
            selected: ws.gradient_method.id().to_string(),
            options: method_opts,
            width: 102.0,
            command_id: "painter.gradient.set".to_string(),
            param_key: "method".to_string(),
            tooltip: tr("painter.gradient.method.label"),
            enabled: true,
        },
        OptionControlSpec::Divider,
        fg_bg_swatch_btn("grad.fg", true, tr("painter.options.fg_short"), ws, tr),
        fg_bg_swatch_btn("grad.bg", false, tr("painter.options.bg_short"), ws, tr),
    ]
}

fn path_select_scope_dropdown(id: &str, all_layers: bool, tr: &dyn Fn(&str) -> String) -> OptionControlSpec {
    OptionControlSpec::Dropdown {
        id: id.to_string(),
        selected: if all_layers { "all_layers" } else { "active_layers" }.to_string(),
        options: vec![
            ("all_layers".to_string(), tr("painter.path.select_all_layers")),
            ("active_layers".to_string(), tr("painter.path.select_active_layers")),
        ],
        width: 112.0,
        command_id: "painter.path.setEditMode".to_string(),
        param_key: "scope".to_string(),
        tooltip: tr("painter.path.select_scope"),
        enabled: true,
    }
}

fn path_op_dropdown(id: &str, selected: PathOp, tr: &dyn Fn(&str) -> String) -> OptionControlSpec {
    let op_opts: Vec<(String, String)> =
        PathOp::ALL.iter().map(|op| (op.key().to_string(), tr(&format!("painter.path.op.{}", op.key())))).collect();
    OptionControlSpec::Dropdown {
        id: id.to_string(),
        selected: selected.key().to_string(),
        options: op_opts,
        width: 108.0,
        command_id: "painter.shape.set".to_string(),
        param_key: "path_op".to_string(),
        tooltip: tr("painter.shape.op_label"),
        enabled: true,
    }
}

fn fg_bg_swatch_btn(
    id: &str,
    is_fg: bool,
    label: String,
    ws: &PainterState,
    tr: &dyn Fn(&str) -> String,
) -> OptionControlSpec {
    let target = if is_fg { "fg" } else { "bg" };
    let color = if is_fg { ws.fg_color } else { ws.bg_color };
    let tip_key = if is_fg { "painter.colorPicker.open_fg" } else { "painter.colorPicker.open_bg" };
    OptionControlSpec::ColorSwatch {
        id: id.to_string(),
        label,
        color: Some(color),
        is_stroke_ring: false,
        tooltip: tr(tip_key),
        command_id: "painter.colorPicker.open".to_string(),
        params: json!({ "target": target }),
        enabled: true,
    }
}

fn vector_color_picker_btn(
    id: &str,
    is_fill: bool,
    ws: &PainterState,
    active_vector: Option<crate::snapshot::ActiveVectorSummary>,
    tr: &dyn Fn(&str) -> String,
) -> OptionControlSpec {
    let title_key = if is_fill { "painter.shape.fill_color" } else { "painter.shape.stroke_color" };
    let label_key = if is_fill { "painter.options.fill_short" } else { "painter.options.stroke_short" };
    let target_name = if is_fill { "fill" } else { "stroke" };
    let fallback_target = if is_fill { "fg" } else { "bg" };
    let (shown_color, params) = match active_vector {
        Some(v) => {
            let shown = if is_fill { v.fill_color } else { v.stroke_color };
            let c = shown.unwrap_or(if is_fill { ws.fg_color } else { ws.bg_color });
            (
                shown,
                json!({
                    "target": fallback_target,
                    "color": [c.r, c.g, c.b, c.a],
                    "title": tr(title_key),
                    "title_key": title_key,
                    "preview_command": "painter.shape.recolor",
                    "preview_params": { "layer": v.layer_id, "target": target_name },
                }),
            )
        }
        None => {
            let shown = if is_fill {
                ws.shape_fill_enabled.then_some(ws.fg_color)
            } else {
                ws.shape_stroke_enabled.then_some(ws.bg_color)
            };
            let c = shown.unwrap_or(if is_fill { ws.fg_color } else { ws.bg_color });
            (
                shown,
                json!({
                    "target": fallback_target,
                    "color": [c.r, c.g, c.b, c.a],
                    "title": tr(title_key),
                    "title_key": title_key,
                    "preview_command": "painter.shape.recolor",
                    "preview_params": { "target": target_name },
                }),
            )
        }
    };
    OptionControlSpec::ColorSwatch {
        id: id.to_string(),
        label: tr(label_key),
        color: shown_color,
        is_stroke_ring: !is_fill,
        tooltip: tr(title_key),
        command_id: "painter.colorPicker.open".to_string(),
        params,
        enabled: true,
    }
}

pub(crate) fn build_shape_options(
    ws: &PainterState,
    has_doc: bool,
    has_vector: bool,
    has_live_shape: bool,
    active_vector: Option<crate::snapshot::ActiveVectorSummary>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    use photon_painter_engine::painter::{ArrowheadKind, StrokeAlign, StrokeCap, StrokeDash, StrokeJoin};
    let live_cmd = if has_doc && has_vector { "painter.shape.updateLive" } else { "painter.shape.set" };
    let kind_opts: Vec<(String, String)> =
        ShapeKind::ALL.iter().map(|k| (k.id().to_string(), tr(&format!("painter.shape.kind.{}", k.id())))).collect();
    let cap_opts: Vec<(String, String)> =
        StrokeCap::ALL.iter().map(|k| (k.id().to_string(), tr(&format!("painter.shape.cap.{}", k.id())))).collect();
    let join_opts: Vec<(String, String)> =
        StrokeJoin::ALL.iter().map(|k| (k.id().to_string(), tr(&format!("painter.shape.join.{}", k.id())))).collect();
    let align_opts: Vec<(String, String)> =
        StrokeAlign::ALL.iter().map(|k| (k.id().to_string(), tr(&format!("painter.shape.align.{}", k.id())))).collect();
    let dash_opts: Vec<(String, String)> =
        StrokeDash::ALL.iter().map(|k| (k.id().to_string(), tr(&format!("painter.shape.dash.{}", k.id())))).collect();
    let mut controls = vec![
        OptionControlSpec::Dropdown {
            id: "shape.kind".to_string(),
            selected: ws.shape_kind.id().to_string(),
            options: kind_opts,
            width: 142.0,
            command_id: "painter.shape.set".to_string(),
            param_key: "kind".to_string(),
            tooltip: tr("painter.shape.kind_label"),
            enabled: true,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::IconAction {
            id: "shape.fill".to_string(),
            icon: IconId::Fill,
            tooltip: tr("painter.shape.toggle_fill"),
            command_id: live_cmd.to_string(),
            params: json!({ "fill_enabled": !ws.shape_fill_enabled }),
            active: ws.shape_fill_enabled,
            enabled: true,
        },
        vector_color_picker_btn("shape.fill_color", true, ws, active_vector, tr),
        OptionControlSpec::IconAction {
            id: "shape.fill_gradient".to_string(),
            icon: IconId::GradientLinear,
            tooltip: tr("painter.shape.gradient_fill"),
            command_id: "painter.shape.setGradient".to_string(),
            params: json!({
                "target": "fill",
                "enabled": !active_vector.is_some_and(|v| v.has_fill_gradient),
                "kind": "linear"
            }),
            active: active_vector.is_some_and(|v| v.has_fill_gradient),
            enabled: has_doc && has_vector,
        },
        OptionControlSpec::IconAction {
            id: "shape.stroke_toggle".to_string(),
            icon: IconId::Paths,
            tooltip: tr("painter.shape.toggle_stroke"),
            command_id: live_cmd.to_string(),
            params: json!({ "stroke_enabled": !ws.shape_stroke_enabled }),
            active: ws.shape_stroke_enabled,
            enabled: true,
        },
        vector_color_picker_btn("shape.stroke_color", false, ws, active_vector, tr),
        OptionControlSpec::IconAction {
            id: "shape.swap_fill_stroke".to_string(),
            icon: IconId::Swap,
            tooltip: tr("painter.shape.swap_fill_stroke"),
            command_id: "painter.shape.swapFillStroke".to_string(),
            params: json!({}),
            active: false,
            enabled: true,
        },
    ];
    let stroke_val = active_vector.and_then(|v| v.stroke_width).unwrap_or(if ws.shape_stroke_enabled {
        ws.shape_stroke_width
    } else {
        0.0
    });
    controls.push(sized_scrubber(
        "shape.stroke",
        tr("painter.shape.stroke"),
        format!("{stroke_val:.0} px"),
        (stroke_val, 0.0, 64.0, 1.0),
        96.0,
        (live_cmd, "stroke_width"),
        true,
    ));
    controls.push(OptionControlSpec::Dropdown {
        id: "shape.dash".to_string(),
        selected: ws.shape_stroke_dash.id().to_string(),
        options: dash_opts,
        width: 102.0,
        command_id: live_cmd.to_string(),
        param_key: "stroke_dash".to_string(),
        tooltip: tr("painter.shape.dash_label"),
        enabled: true,
    });
    controls.push(OptionControlSpec::Dropdown {
        id: "shape.cap".to_string(),
        selected: ws.shape_stroke_cap.id().to_string(),
        options: cap_opts,
        width: 86.0,
        command_id: live_cmd.to_string(),
        param_key: "stroke_cap".to_string(),
        tooltip: tr("painter.shape.cap_label"),
        enabled: true,
    });
    controls.push(OptionControlSpec::Dropdown {
        id: "shape.join".to_string(),
        selected: ws.shape_stroke_join.id().to_string(),
        options: join_opts,
        width: 88.0,
        command_id: live_cmd.to_string(),
        param_key: "stroke_join".to_string(),
        tooltip: tr("painter.shape.join_label"),
        enabled: true,
    });
    controls.push(OptionControlSpec::Dropdown {
        id: "shape.align".to_string(),
        selected: ws.shape_stroke_align.id().to_string(),
        options: align_opts,
        width: 86.0,
        command_id: live_cmd.to_string(),
        param_key: "stroke_align".to_string(),
        tooltip: tr("painter.shape.align_label"),
        enabled: true,
    });
    controls.push(OptionControlSpec::Divider);
    controls.push(path_op_dropdown("shape.op", ws.shape_path_op, tr));
    controls.push(OptionControlSpec::Toggle {
        id: "shape.add_active".to_string(),
        label: tr("painter.shape.add_active"),
        command_id: "painter.shape.set".to_string(),
        params: json!({ "add_to_active": !ws.shape_add_to_active }),
        checked: ws.shape_add_to_active,
        enabled: true,
    });
    if matches!(ws.shape_kind, ShapeKind::Rectangle | ShapeKind::RoundedRect) {
        controls.push(OptionControlSpec::IconAction {
            id: "shape.corners_linked".to_string(),
            icon: IconId::LinkChain,
            tooltip: tr("painter.shape.corners_linked"),
            command_id: live_cmd.to_string(),
            params: json!({ "corners_linked": !ws.shape_corners_linked }),
            active: ws.shape_corners_linked,
            enabled: true,
        });
        if ws.shape_corners_linked {
            controls.push(sized_scrubber(
                "shape.radius",
                tr("painter.shape.radius"),
                format!("{:.0} px", ws.shape_corner_radius),
                (ws.shape_corner_radius, 0.0, 200.0, 2.0),
                96.0,
                (live_cmd, "corner_radius"),
                true,
            ));
        } else {
            let corners = [
                ("shape.corner_tl", "painter.shape.corner.tl", "corner_tl", ws.shape_corner_radii[0]),
                ("shape.corner_tr", "painter.shape.corner.tr", "corner_tr", ws.shape_corner_radii[1]),
                ("shape.corner_br", "painter.shape.corner.br", "corner_br", ws.shape_corner_radii[2]),
                ("shape.corner_bl", "painter.shape.corner.bl", "corner_bl", ws.shape_corner_radii[3]),
            ];
            for (id, label_key, param_key, val) in corners {
                controls.push(sized_scrubber(
                    id,
                    tr(label_key),
                    format!("{val:.0}"),
                    (val, 0.0, 200.0, 2.0),
                    82.0,
                    (live_cmd, param_key),
                    true,
                ));
            }
        }
    } else if matches!(ws.shape_kind, ShapeKind::Polygon | ShapeKind::Star) {
        controls.push(sized_scrubber(
            "shape.sides",
            tr("painter.shape.sides"),
            ws.shape_sides.to_string(),
            (ws.shape_sides as f32, 3.0, 16.0, 1.0),
            88.0,
            (live_cmd, "sides"),
            true,
        ));
        if ws.shape_kind == ShapeKind::Star {
            controls.push(sized_scrubber(
                "shape.star_ratio",
                tr("painter.shape.star_ratio"),
                format!("{:.0}%", ws.shape_star_inner_ratio * 100.0),
                (ws.shape_star_inner_ratio, 0.1, 0.9, 0.05),
                96.0,
                (live_cmd, "star_inner_ratio"),
                true,
            ));
        }
    } else if ws.shape_kind == ShapeKind::Line {
        let arrow_opts: Vec<(String, String)> = ArrowheadKind::ALL
            .iter()
            .map(|k| (k.id().to_string(), tr(&format!("painter.shape.arrow.{}", k.id()))))
            .collect();
        controls.push(OptionControlSpec::Dropdown {
            id: "shape.arrow".to_string(),
            selected: ws.shape_arrowhead.id().to_string(),
            options: arrow_opts,
            width: 118.0,
            command_id: live_cmd.to_string(),
            param_key: "arrowhead".to_string(),
            tooltip: tr("painter.shape.arrow_label"),
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::IconAction {
        id: "shape.convert_path".to_string(),
        icon: IconId::Pen,
        tooltip: tr("painter.shape.convert_to_path"),
        command_id: "painter.shape.convertToPath".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc && has_live_shape,
    });
    controls.push(OptionControlSpec::IconAction {
        id: "shape.stroke_brush".to_string(),
        icon: IconId::Brush,
        tooltip: tr("painter.path.stroke_with_brush"),
        command_id: "painter.path.strokeWithBrush".to_string(),
        params: json!({ "simulate_pressure": true }),
        active: false,
        enabled: has_doc && has_vector,
    });
    controls.push(OptionControlSpec::IconAction {
        id: "shape.to_sel".to_string(),
        icon: IconId::Marquee,
        tooltip: tr("painter.pen.to_selection"),
        command_id: "painter.path.toSelection".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc && has_vector,
    });
    controls
}

pub(crate) fn build_pen_options(
    ws: &PainterState,
    has_doc: bool,
    has_vector: bool,
    can_rasterize: bool,
    _curve: bool,
    active_vector: Option<crate::snapshot::ActiveVectorSummary>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let stroke_val = if ws.shape_stroke_enabled { ws.shape_stroke_width } else { 0.0 };
    vec![
        OptionControlSpec::IconAction {
            id: "pen.fill".to_string(),
            icon: IconId::Fill,
            tooltip: tr("painter.shape.toggle_fill"),
            command_id: "painter.shape.set".to_string(),
            params: json!({ "fill_enabled": !ws.shape_fill_enabled }),
            active: ws.shape_fill_enabled,
            enabled: true,
        },
        vector_color_picker_btn("pen.fill_color", true, ws, active_vector, tr),
        OptionControlSpec::IconAction {
            id: "pen.stroke_toggle".to_string(),
            icon: IconId::Paths,
            tooltip: tr("painter.shape.toggle_stroke"),
            command_id: "painter.shape.set".to_string(),
            params: json!({ "stroke_enabled": !ws.shape_stroke_enabled }),
            active: ws.shape_stroke_enabled,
            enabled: true,
        },
        vector_color_picker_btn("pen.stroke_color", false, ws, active_vector, tr),
        OptionControlSpec::IconAction {
            id: "pen.swap_fill_stroke".to_string(),
            icon: IconId::Swap,
            tooltip: tr("painter.shape.swap_fill_stroke"),
            command_id: "painter.shape.swapFillStroke".to_string(),
            params: json!({}),
            active: false,
            enabled: true,
        },
        sized_scrubber(
            "pen.stroke_width",
            tr("painter.shape.stroke"),
            format!("{stroke_val:.0} px"),
            (stroke_val, 1.0, 64.0, 1.0),
            96.0,
            ("painter.shape.set", "stroke_width"),
            true,
        ),
        OptionControlSpec::Divider,
        path_op_dropdown("pen.op", ws.shape_path_op, tr),
        OptionControlSpec::IconAction {
            id: "pen.rubber_band".to_string(),
            icon: IconId::Pen,
            tooltip: tr("painter.pen.rubber_band"),
            command_id: "painter.pen.setOptions".to_string(),
            params: json!({ "rubber_band": !ws.pen_rubber_band }),
            active: ws.pen_rubber_band,
            enabled: true,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::IconAction {
            id: "pen.stroke_brush".to_string(),
            icon: IconId::Brush,
            tooltip: tr("painter.path.stroke_with_brush"),
            command_id: "painter.path.strokeWithBrush".to_string(),
            params: json!({ "simulate_pressure": true }),
            active: false,
            enabled: has_doc && has_vector,
        },
        OptionControlSpec::IconAction {
            id: "pen.fill_raster".to_string(),
            icon: IconId::Fill,
            tooltip: tr("painter.path.fill_to_raster"),
            command_id: "painter.path.fillToRaster".to_string(),
            params: json!({}),
            active: false,
            enabled: has_doc && has_vector,
        },
        OptionControlSpec::IconAction {
            id: "pen.to_sel".to_string(),
            icon: IconId::Marquee,
            tooltip: tr("painter.pen.to_selection"),
            command_id: "painter.path.toSelection".to_string(),
            params: json!({}),
            active: false,
            enabled: has_doc && has_vector,
        },
        OptionControlSpec::IconAction {
            id: "pen.rasterize".to_string(),
            icon: IconId::Layers,
            tooltip: tr("painter.menu.layer.rasterize"),
            command_id: "painter.layer.rasterize".to_string(),
            params: json!({}),
            active: false,
            enabled: has_doc && can_rasterize,
        },
    ]
}

pub(crate) fn build_type_options(
    ws: &PainterState,
    active_font: &str,
    has_doc: bool,
    can_rasterize: bool,
    active_text: Option<crate::snapshot::ActiveTextSummary>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let mut controls = vec![
        OptionControlSpec::Label { text: active_font.to_string() },
        OptionControlSpec::ColorSwatch {
            id: "type.color".to_string(),
            label: tr("painter.options.color_short"),
            color: Some(active_text.map_or(ws.fg_color, |t| t.color)),
            is_stroke_ring: false,
            tooltip: tr("painter.colorPicker.open_text"),
            command_id: "painter.colorPicker.open".to_string(),
            params: match active_text {
                Some(text) => json!({
                    "target": "fg",
                    "color": [text.color.r, text.color.g, text.color.b, text.color.a],
                    "title": tr("painter.colorPicker.title_text"),
                    "title_key": "painter.colorPicker.title_text",
                    "preview_command": "painter.text.recolor",
                    "preview_params": { "layer": text.layer_id },
                }),
                None => json!({ "target": "fg" }),
            },
            enabled: true,
        },
        sized_scrubber(
            "type.size",
            tr("painter.options.size"),
            format!("{:.0} pt", ws.type_size_pt),
            (ws.type_size_pt, 6.0, 200.0, 1.0),
            92.0,
            ("painter.text.setStyle", "size_pt"),
            true,
        ),
        sized_scrubber(
            "type.leading",
            tr("painter.type.leading"),
            format!("{:.2}x", ws.type_line_height),
            (ws.type_line_height, 0.5, 4.0, 0.05),
            104.0,
            ("painter.text.setStyle", "line_height"),
            true,
        ),
        sized_scrubber(
            "type.tracking",
            tr("painter.type.tracking"),
            format!("{:.0} px", ws.type_tracking),
            (ws.type_tracking, -20.0, 100.0, 1.0),
            104.0,
            ("painter.text.setStyle", "tracking"),
            true,
        ),
        OptionControlSpec::Divider,
    ];
    let align_items = [
        (TextAlign::Left, IconId::AlignLeft, "painter.type.align.left"),
        (TextAlign::Center, IconId::AlignCenterH, "painter.type.align.center"),
        (TextAlign::Right, IconId::AlignRight, "painter.type.align.right"),
    ];
    for (align, icon, key) in align_items {
        controls.push(OptionControlSpec::IconAction {
            id: format!("type.align.{}", align.id()),
            icon,
            tooltip: tr(key),
            command_id: "painter.text.setStyle".to_string(),
            params: json!({ "align": align.id() }),
            active: ws.type_align == align,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Action {
        id: "type.create".to_string(),
        label: tr("painter.menu.type.create"),
        command_id: "painter.dialog.type".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::IconAction {
        id: "type.to_path".to_string(),
        icon: IconId::ConvertPoint,
        tooltip: tr("painter.text.to_path"),
        command_id: "painter.text.toPath".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc && active_text.is_some(),
    });
    controls.push(OptionControlSpec::Action {
        id: "type.rasterize".to_string(),
        label: tr("painter.menu.layer.rasterize"),
        command_id: "painter.layer.rasterize".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc && can_rasterize,
    });
    controls
}

#[cfg(test)]
mod wave25_options_tests {
    use super::*;

    #[test]
    fn pen_and_path_select_options_follow_icon_first_and_session_taxonomy() {
        let tr = |k: &str| k.to_string();
        let mut ws = PainterState::default();
        ws.active_tool = PainterTool::Pen;
        let retouch = RetouchState::default();
        let spec = build_options_bar(&ws, &retouch, None, "Noto Sans", None, &tr);
        assert!(spec.show_commit_cancel, "Pen keeps session actions pinned on right without layout jump");
        assert!(!spec.commit_enabled, "Finish Open Path disabled until >= 2 knots");
        assert!(!spec.cancel_enabled, "Cancel disabled when no active pen");
        assert!(spec.secondary_commit.as_ref().is_some_and(|s| !s.enabled));
        assert!(
            spec.controls.iter().all(|c| !matches!(c, OptionControlSpec::Action { .. })),
            "Pen toolbar should not contain bulky text Action buttons"
        );
        assert!(
            spec.controls.iter().any(|c| matches!(c, OptionControlSpec::IconAction { id, .. } if id == "pen.fill"))
        );
        assert!(
            spec.controls
                .iter()
                .any(|c| matches!(c, OptionControlSpec::IconAction { id, .. } if id == "pen.stroke_toggle"))
        );
        assert!(
            spec.controls
                .iter()
                .any(|c| matches!(c, OptionControlSpec::Scrubber { id, .. } if id == "pen.stroke_width"))
        );

        ws.active_tool = PainterTool::PathSelect;
        let path_spec = build_options_bar(&ws, &retouch, None, "Noto Sans", None, &tr);
        assert!(!path_spec.show_commit_cancel);
        assert!(
            path_spec.controls.iter().all(|c| !matches!(c, OptionControlSpec::Action { .. })),
            "PathSelect toolbar should use IconAction/ColorSwatch buttons"
        );
        for tool in [
            PainterTool::Brush,
            PainterTool::FillBucket,
            PainterTool::OutlineFill,
            PainterTool::Gradient,
            PainterTool::Type,
            PainterTool::Shape,
            PainterTool::Pen,
            PainterTool::CurvaturePen,
            PainterTool::PathSelect,
            PainterTool::DirectSelect,
        ] {
            ws.active_tool = tool;
            let bar = build_options_bar(&ws, &retouch, None, "Noto Sans", None, &tr);
            assert!(
                bar.controls.iter().any(|c| matches!(c, OptionControlSpec::ColorSwatch { .. })),
                "expected ColorSwatch on {tool:?} options toolbar"
            );
        }
    }
}
