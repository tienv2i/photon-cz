//! Options bar snapshot builders (tool options & Free Transform options).

use photon_cz_engine::painter::{BlurBrushMode, BrushBlendMode, HealMode, RetouchState, ToneMode, ToneRange};
use photon_cz_engine::{
    ActiveTransformSession, GradientKind, GradientPreset, IconId, LassoMode, MarqueeMode, PainterState, PainterTool,
    PathOp, ShapeKind, SymmetryMode, TextAlign, TransformAnchor, TransformMode, TransformParams, WarpStyle,
};
use photon_cz_ui_kit::{OptionControlSpec, OptionsBarSpec};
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
        PainterTool::CloneStamp => build_clone_stamp_options(ws, retouch, tr),
        PainterTool::SpotHealing => build_spot_healing_options(ws, retouch, tr),
        PainterTool::Blur => build_blur_options(ws, retouch, tr),
        PainterTool::Dodge => build_dodge_options(ws, retouch, tr),
        PainterTool::QuickSelect if ws.wand_mode != photon_cz_engine::WandToolMode::ObjectSelection => {
            build_quick_select_options(ws, doc, tr)
        }
        PainterTool::Zoom | PainterTool::Hand => build_zoom_options(doc, &zoom_label, has_doc, tr),
        PainterTool::RotateView => {
            let deg = doc.map_or(0.0, |d| d.view_rotation_deg);
            vec![
                OptionControlSpec::Label { text: format!("{deg:.1}°") },
                OptionControlSpec::Action {
                    id: "view.rotate_reset".to_string(),
                    label: "0°".to_string(),
                    command_id: "painter.view.rotate.reset".to_string(),
                    params: json!({}),
                    active: deg.abs() < 0.05,
                    enabled: has_doc,
                },
            ]
        }
        PainterTool::FillBucket => vec![brush_scrubber(
            "fill.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.brush_opacity),
            ws.brush_opacity,
            (1.0, 100.0, 1.0),
            88.0,
            "opacity",
        )],
        PainterTool::Gradient => build_gradient_options(ws, tr),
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
        PainterTool::Shape => build_shape_options(ws, has_doc, has_vector, tr),
        PainterTool::Pen => build_pen_options(ws, has_doc, has_vector, can_rasterize, tr),
        PainterTool::PathSelect => {
            let has_node = has_doc && has_vector && ws.selected_path_node.is_some();
            vec![
                OptionControlSpec::Action {
                    id: "path.smooth".to_string(),
                    label: tr("painter.path.toggle_smooth"),
                    command_id: "painter.path.toggleSmooth".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::Action {
                    id: "path.del_node".to_string(),
                    label: tr("painter.path.delete_node"),
                    command_id: "painter.path.deleteNode".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_node,
                },
                OptionControlSpec::Action {
                    id: "path.to_sel".to_string(),
                    label: tr("painter.pen.to_selection"),
                    command_id: "painter.path.toSelection".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc && has_vector,
                },
                OptionControlSpec::Action {
                    id: "path.rasterize".to_string(),
                    label: tr("painter.menu.layer.rasterize"),
                    command_id: "painter.layer.rasterize".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc && can_rasterize,
                },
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
    OptionsBarSpec {
        home_tooltip: tr("painter.splash.home"),
        active_tool_icon,
        active_tool_label,
        controls,
        show_commit_cancel: matches!(ws.active_tool, PainterTool::Crop)
            || ws.active_pen.is_some()
            || ws.active_inline_text.is_some(),
        commit_label: tr("painter.options.commit"),
        cancel_label: tr("painter.options.cancel"),
    }
}

fn active_tool_header(ws: &PainterState, retouch: &RetouchState, tr: &dyn Fn(&str) -> String) -> (IconId, String) {
    match ws.active_tool {
        PainterTool::MarqueeRect => (ws.marquee_mode.icon(), tr(ws.marquee_mode.label_key())),
        PainterTool::Lasso => (ws.lasso_mode.icon(), tr(ws.lasso_mode.label_key())),
        PainterTool::QuickSelect if ws.wand_mode == photon_cz_engine::WandToolMode::MagicWand => {
            (IconId::Wand, tr("painter.tool.magic_wand"))
        }
        PainterTool::QuickSelect if ws.wand_mode == photon_cz_engine::WandToolMode::ObjectSelection => {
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

fn brush_scrubber(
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
        command_id: "painter.brush.set".to_string(),
        param_key: param_key.to_string(),
        preview_on_drag: false,
        enabled: true,
    }
}

fn build_brush_options(
    ws: &PainterState,
    doc: Option<&ActiveDocSummary>,
    right_flyout: Option<&str>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let has_doc = doc.is_some();
    let sym = doc.map_or(SymmetryMode::Off, |d| d.symmetry_mode);
    let preset_opts: Vec<(String, String)> = ws.brush_presets.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
    let active_preset = ws
        .active_brush_preset_id
        .clone()
        .unwrap_or_else(|| ws.brush_presets.first().map_or_else(String::new, |p| p.id.clone()));

    let is_eraser = ws.active_tool == PainterTool::Eraser;
    let mut controls = vec![
        OptionControlSpec::Dropdown {
            id: "brush.preset".to_string(),
            selected: active_preset,
            options: preset_opts,
            width: 122.0,
            command_id: "painter.brushes.select".to_string(),
            param_key: "id".to_string(),
            tooltip: tr("painter.panel.brushes"),
            enabled: true,
        },
        OptionControlSpec::IconAction {
            id: "brush.settings".to_string(),
            icon: IconId::Settings,
            tooltip: tr("painter.panel.brushes"),
            command_id: "painter.view.toggleSidebarFlyout".to_string(),
            params: json!({ "id": "brushes" }),
            active: right_flyout == Some("brushes"),
            enabled: true,
        },
        OptionControlSpec::IconAction {
            id: "brush.eraser_toggle".to_string(),
            icon: IconId::Eraser,
            tooltip: tr("painter.brush.eraser_mode"),
            command_id: "painter.tool.select".to_string(),
            params: json!({ "tool": if is_eraser { "brush" } else { "eraser" } }),
            active: is_eraser,
            enabled: true,
        },
        OptionControlSpec::Divider,
    ];

    if ws.active_tool == PainterTool::Brush {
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
            "brush.smoothing",
            tr("painter.options.smoothing"),
            format!("{:.0}%", ws.brush_smoothing),
            ws.brush_smoothing,
            (0.0, 100.0, 1.0),
            106.0,
            "smoothing",
        ),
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
        OptionControlSpec::Slider {
            id: "qsel.tolerance".to_string(),
            label: tr("painter.select.tolerance"),
            value_text: ws.quick_select_tolerance.to_string(),
            value: f32::from(ws.quick_select_tolerance),
            min: 0.0,
            max: 255.0,
            step: 1.0,
            command_id: "painter.select.options.set".to_string(),
            param_key: "tolerance".to_string(),
            enabled: true,
        },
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
        brush_slider(
            "clone.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 200.0, 1.0),
            "size",
        ),
        brush_slider(
            "clone.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            "hardness",
        ),
        brush_slider(
            "clone.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.brush_opacity),
            ws.brush_opacity,
            (1.0, 100.0, 1.0),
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
    let modes = [
        (HealMode::ContentAware, "painter.retouch.heal.content_aware"),
        (HealMode::ProximityMatch, "painter.retouch.heal.proximity_match"),
        (HealMode::CreateTexture, "painter.retouch.heal.create_texture"),
    ];
    let mut controls = vec![
        brush_slider(
            "heal.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 200.0, 1.0),
            "size",
        ),
        brush_slider(
            "heal.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            "hardness",
        ),
        OptionControlSpec::Divider,
    ];
    for (mode, key) in modes {
        controls.push(OptionControlSpec::Action {
            id: format!("heal.mode.{}", mode.id()),
            label: tr(key),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "heal_mode": mode.id() }),
            active: retouch.heal_mode == mode,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Toggle {
        id: "heal.sample_all".to_string(),
        label: tr("painter.retouch.sample_all"),
        command_id: "painter.retouch.options.set".to_string(),
        params: json!({ "heal_sample_all": !retouch.heal_sample_all }),
        checked: retouch.heal_sample_all,
        enabled: true,
    });
    controls
}

fn build_blur_options(
    ws: &PainterState,
    retouch: &RetouchState,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let modes = [
        (BlurBrushMode::Blur, "painter.retouch.blur.blur"),
        (BlurBrushMode::Sharpen, "painter.retouch.blur.sharpen"),
        (BlurBrushMode::Smudge, "painter.retouch.blur.smudge"),
    ];
    let mut controls = vec![
        brush_slider(
            "blur.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 200.0, 1.0),
            "size",
        ),
        brush_slider(
            "blur.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            "hardness",
        ),
        OptionControlSpec::Divider,
    ];
    for (mode, key) in modes {
        controls.push(OptionControlSpec::Action {
            id: format!("blur.mode.{}", mode.id()),
            label: tr(key),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "blur_mode": mode.id() }),
            active: retouch.blur_mode == mode,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Slider {
        id: "blur.strength".to_string(),
        label: tr("painter.retouch.strength"),
        value_text: format!("{:.0}%", retouch.blur_strength * 100.0),
        value: retouch.blur_strength,
        min: 0.01,
        max: 1.0,
        step: 0.01,
        command_id: "painter.retouch.options.set".to_string(),
        param_key: "blur_strength".to_string(),
        enabled: true,
    });
    controls.push(OptionControlSpec::Toggle {
        id: "blur.sample_all".to_string(),
        label: tr("painter.retouch.sample_all"),
        command_id: "painter.retouch.options.set".to_string(),
        params: json!({ "blur_sample_all": !retouch.blur_sample_all }),
        checked: retouch.blur_sample_all,
        enabled: true,
    });
    controls
}

fn build_dodge_options(
    ws: &PainterState,
    retouch: &RetouchState,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let modes = [
        (ToneMode::Dodge, "painter.retouch.tone.dodge"),
        (ToneMode::Burn, "painter.retouch.tone.burn"),
        (ToneMode::Sponge, "painter.retouch.tone.sponge"),
    ];
    let ranges = [
        (ToneRange::Shadows, "painter.retouch.range.shadows"),
        (ToneRange::Midtones, "painter.retouch.range.midtones"),
        (ToneRange::Highlights, "painter.retouch.range.highlights"),
    ];
    let mut controls = vec![
        brush_slider(
            "dodge.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 200.0, 1.0),
            "size",
        ),
        brush_slider(
            "dodge.hardness",
            tr("painter.options.hardness"),
            format!("{:.0}%", ws.brush_hardness),
            ws.brush_hardness,
            (0.0, 100.0, 1.0),
            "hardness",
        ),
        OptionControlSpec::Divider,
    ];
    for (mode, key) in modes {
        controls.push(OptionControlSpec::Action {
            id: format!("dodge.mode.{}", mode.id()),
            label: tr(key),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "dodge_mode": mode.id() }),
            active: retouch.dodge_mode == mode,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    for (range, key) in ranges {
        controls.push(OptionControlSpec::Action {
            id: format!("dodge.range.{}", range.id()),
            label: tr(key),
            command_id: "painter.retouch.options.set".to_string(),
            params: json!({ "dodge_range": range.id() }),
            active: retouch.dodge_range == range,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Slider {
        id: "dodge.exposure".to_string(),
        label: tr("painter.retouch.exposure"),
        value_text: format!("{:.0}%", retouch.dodge_exposure * 100.0),
        value: retouch.dodge_exposure,
        min: 0.01,
        max: 1.0,
        step: 0.01,
        command_id: "painter.retouch.options.set".to_string(),
        param_key: "dodge_exposure".to_string(),
        enabled: true,
    });
    controls.push(OptionControlSpec::Toggle {
        id: "dodge.protect_tones".to_string(),
        label: tr("painter.retouch.protect_tones"),
        command_id: "painter.retouch.options.set".to_string(),
        params: json!({ "dodge_protect_tones": !retouch.dodge_protect_tones }),
        checked: retouch.dodge_protect_tones,
        enabled: true,
    });
    controls
}

pub(crate) fn build_gradient_options(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> Vec<OptionControlSpec> {
    let cur_k_idx = GradientKind::ALL.iter().position(|&k| k == ws.gradient_kind).unwrap_or(0);
    let next_kind = GradientKind::ALL[(cur_k_idx + 1) % GradientKind::ALL.len()];
    let cur_p_idx = GradientPreset::ALL.iter().position(|&p| p == ws.gradient_preset).unwrap_or(0);
    let next_preset = GradientPreset::ALL[(cur_p_idx + 1) % GradientPreset::ALL.len()];
    vec![
        OptionControlSpec::Action {
            id: "grad.kind".to_string(),
            label: format!("{}: {}", tr("painter.gradient.style"), ws.gradient_kind.label()),
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "kind": next_kind.id() }),
            active: true,
            enabled: true,
        },
        OptionControlSpec::Action {
            id: "grad.preset".to_string(),
            label: ws.gradient_preset.label().to_string(),
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "preset": next_preset.id() }),
            active: false,
            enabled: true,
        },
        OptionControlSpec::Toggle {
            id: "grad.reverse".to_string(),
            label: tr("painter.gradient.reverse"),
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "reverse": !ws.gradient_reverse }),
            checked: ws.gradient_reverse,
            enabled: true,
        },
        OptionControlSpec::Slider {
            id: "grad.opacity".to_string(),
            label: tr("painter.options.opacity"),
            value_text: format!("{:.0}%", ws.gradient_opacity),
            value: ws.gradient_opacity,
            min: 1.0,
            max: 100.0,
            step: 1.0,
            command_id: "painter.gradient.set".to_string(),
            param_key: "opacity".to_string(),
            enabled: true,
        },
    ]
}

pub(crate) fn build_shape_options(
    ws: &PainterState,
    has_doc: bool,
    has_vector: bool,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let mut controls = Vec::new();
    for &kind in ShapeKind::ALL {
        controls.push(OptionControlSpec::Action {
            id: format!("shape.kind.{}", kind.id()),
            label: kind.label().to_string(),
            command_id: "painter.shape.set".to_string(),
            params: json!({ "kind": kind.id() }),
            active: ws.shape_kind == kind,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    for &op in PathOp::ALL {
        controls.push(OptionControlSpec::Action {
            id: format!("shape.op.{}", op.key()),
            label: op.label().to_string(),
            command_id: "painter.shape.set".to_string(),
            params: json!({ "path_op": op.key() }),
            active: ws.shape_path_op == op,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Toggle {
        id: "shape.add_active".to_string(),
        label: tr("painter.shape.add_active"),
        command_id: "painter.shape.set".to_string(),
        params: json!({ "add_to_active": !ws.shape_add_to_active }),
        checked: ws.shape_add_to_active,
        enabled: true,
    });
    controls.push(OptionControlSpec::Divider);
    let stroke_val = if ws.shape_stroke_enabled { ws.shape_stroke_width } else { 0.0 };
    controls.push(OptionControlSpec::Slider {
        id: "shape.stroke".to_string(),
        label: tr("painter.shape.stroke"),
        value_text: format!("{stroke_val:.0} px"),
        value: stroke_val,
        min: 0.0,
        max: 40.0,
        step: 1.0,
        command_id: "painter.shape.set".to_string(),
        param_key: "stroke_width".to_string(),
        enabled: true,
    });
    if ws.shape_kind == ShapeKind::RoundedRect {
        controls.push(OptionControlSpec::Slider {
            id: "shape.radius".to_string(),
            label: tr("painter.shape.radius"),
            value_text: format!("{:.0} px", ws.shape_corner_radius),
            value: ws.shape_corner_radius,
            min: 0.0,
            max: 80.0,
            step: 2.0,
            command_id: "painter.shape.set".to_string(),
            param_key: "corner_radius".to_string(),
            enabled: true,
        });
    } else if matches!(ws.shape_kind, ShapeKind::Polygon | ShapeKind::Star) {
        controls.push(OptionControlSpec::Slider {
            id: "shape.sides".to_string(),
            label: tr("painter.shape.sides"),
            value_text: ws.shape_sides.to_string(),
            value: ws.shape_sides as f32,
            min: 3.0,
            max: 16.0,
            step: 1.0,
            command_id: "painter.shape.set".to_string(),
            param_key: "sides".to_string(),
            enabled: true,
        });
    }
    if has_vector && has_doc {
        controls.push(OptionControlSpec::Action {
            id: "shape.to_sel".to_string(),
            label: tr("painter.pen.to_selection"),
            command_id: "painter.path.toSelection".to_string(),
            params: json!({}),
            active: false,
            enabled: true,
        });
    }
    controls
}

pub(crate) fn build_pen_options(
    ws: &PainterState,
    has_doc: bool,
    has_vector: bool,
    can_rasterize: bool,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let mut controls = Vec::new();
    for &op in PathOp::ALL {
        controls.push(OptionControlSpec::Action {
            id: format!("pen.op.{}", op.key()),
            label: op.label().to_string(),
            command_id: "painter.shape.set".to_string(),
            params: json!({ "path_op": op.key() }),
            active: ws.shape_path_op == op,
            enabled: true,
        });
    }
    controls.push(OptionControlSpec::Divider);
    let can_close = ws.active_pen.as_ref().is_some_and(|p| p.points.len() >= 2);
    controls.push(OptionControlSpec::Action {
        id: "pen.close".to_string(),
        label: tr("painter.pen.close"),
        command_id: "painter.pen.close".to_string(),
        params: json!({ "closed": true }),
        active: false,
        enabled: has_doc && can_close,
    });
    controls.push(OptionControlSpec::Action {
        id: "pen.to_sel".to_string(),
        label: tr("painter.pen.to_selection"),
        command_id: "painter.path.toSelection".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc && has_vector,
    });
    controls.push(OptionControlSpec::Action {
        id: "pen.rasterize".to_string(),
        label: tr("painter.menu.layer.rasterize"),
        command_id: "painter.layer.rasterize".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc && can_rasterize,
    });
    controls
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
        OptionControlSpec::IconAction {
            id: "type.color".to_string(),
            icon: IconId::ColorPalette,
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
            active: false,
            enabled: has_doc && active_text.is_some(),
        },
        OptionControlSpec::Slider {
            id: "type.size".to_string(),
            label: tr("painter.options.size"),
            value_text: format!("{:.0} pt", ws.type_size_pt),
            value: ws.type_size_pt,
            min: 6.0,
            max: 200.0,
            step: 1.0,
            command_id: "painter.text.setStyle".to_string(),
            param_key: "size_pt".to_string(),
            enabled: true,
        },
        OptionControlSpec::Slider {
            id: "type.leading".to_string(),
            label: tr("painter.type.leading"),
            value_text: format!("{:.2}x", ws.type_line_height),
            value: ws.type_line_height,
            min: 0.5,
            max: 4.0,
            step: 0.05,
            command_id: "painter.text.setStyle".to_string(),
            param_key: "line_height".to_string(),
            enabled: true,
        },
        OptionControlSpec::Slider {
            id: "type.tracking".to_string(),
            label: tr("painter.type.tracking"),
            value_text: format!("{:.0} px", ws.type_tracking),
            value: ws.type_tracking,
            min: -20.0,
            max: 100.0,
            step: 1.0,
            command_id: "painter.text.setStyle".to_string(),
            param_key: "tracking".to_string(),
            enabled: true,
        },
        OptionControlSpec::Divider,
    ];
    for &align in TextAlign::ALL {
        controls.push(OptionControlSpec::Action {
            id: format!("type.align.{}", align.id()),
            label: align.label().to_string(),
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

pub(crate) fn brush_slider(
    id: &str,
    label: String,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    param_key: &str,
) -> OptionControlSpec {
    OptionControlSpec::Slider {
        id: id.to_string(),
        label,
        value_text,
        value,
        min: range.0,
        max: range.1,
        step: range.2,
        command_id: "painter.brush.set".to_string(),
        param_key: param_key.to_string(),
        enabled: true,
    }
}
