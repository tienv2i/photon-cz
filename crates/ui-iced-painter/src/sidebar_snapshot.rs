//! Tool rail, options bar and right sidebar snapshot builders.

use photon_cz_engine::painter::{BlurBrushMode, HealMode, RetouchState, ToneMode, ToneRange};
use photon_cz_engine::{
    ActiveTransformSession, AdjustmentData, BlendMode, ChannelMask, GradientKind, GradientPreset, IconId,
    LayerEditTarget, LayerKind, LayerNode, PainterDocument, PainterDocumentSlot, PainterState, PainterTool, PathOp,
    RgbHistogram256, Rgba8, ScreenMode, ShapeKind, TOOL_SECTIONS, TextAlign, TransformResample, flatten_document,
};
use photon_cz_ui_kit::{
    BrushPresetEntrySpec, BrushesPanelSpec, ChannelRowSpec, ChannelsPanelSpec, ColorPanelSpec, HistoryEntrySpec,
    HistoryPanelSpec, LayerRowSpec, LayersPanelSpec, NavigatorPanelSpec, OptionControlSpec, OptionsBarSpec,
    PathRowSpec, PathsPanelSpec, RightSidebarSpec, SidebarGroupSpec, SidebarPanelTab, SwatchEntrySpec,
    SwatchesPanelSpec, ToolItemSpec, ToolRailSpec, ToolSectionSpec, ToolSlotSpec, format_hex_rgb, rgb_to_hsv,
};
use serde_json::json;

use crate::snapshot::ActiveDocSummary;

pub(crate) fn build_options_bar(
    ws: &PainterState,
    retouch: &RetouchState,
    doc: Option<&ActiveDocSummary>,
    active_font: &str,
    tr: &dyn Fn(&str) -> String,
) -> OptionsBarSpec {
    let has_doc = doc.is_some();
    if let Some(sess) = ws.active_transform.as_ref()
        && doc.is_some_and(|d| d.id == sess.doc_id)
    {
        return build_transform_options_bar(sess, tr);
    }
    let has_vector = doc.is_some_and(|d| d.has_vector_layer);
    let can_rasterize = doc.is_some_and(|d| d.can_rasterize);
    let zoom_label = match doc.and_then(|d| d.zoom_override) {
        Some(z) => format!("{:.0}%", z * 100.0),
        None => "Fit".to_string(),
    };
    let mut controls = match ws.active_tool {
        PainterTool::Brush | PainterTool::Eraser => {
            vec![
                brush_slider(
                    "brush.size",
                    tr("painter.options.size"),
                    format!("{:.0} px", ws.brush_size),
                    ws.brush_size,
                    (1.0, 200.0, 1.0),
                    "size",
                ),
                brush_slider(
                    "brush.hardness",
                    tr("painter.options.hardness"),
                    format!("{:.0}%", ws.brush_hardness),
                    ws.brush_hardness,
                    (0.0, 100.0, 1.0),
                    "hardness",
                ),
                brush_slider(
                    "brush.opacity",
                    tr("painter.options.opacity"),
                    format!("{:.0}%", ws.brush_opacity),
                    ws.brush_opacity,
                    (1.0, 100.0, 1.0),
                    "opacity",
                ),
                brush_slider(
                    "brush.flow",
                    tr("painter.options.flow"),
                    format!("{:.0}%", ws.brush_flow),
                    ws.brush_flow,
                    (1.0, 100.0, 1.0),
                    "flow",
                ),
            ]
        }
        PainterTool::CloneStamp => build_clone_stamp_options(ws, retouch, tr),
        PainterTool::SpotHealing => build_spot_healing_options(ws, retouch, tr),
        PainterTool::Blur => build_blur_options(ws, retouch, tr),
        PainterTool::Dodge => build_dodge_options(ws, retouch, tr),
        PainterTool::QuickSelect => build_quick_select_options(ws, doc, tr),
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
        PainterTool::FillBucket => vec![brush_slider(
            "fill.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.brush_opacity),
            ws.brush_opacity,
            (1.0, 100.0, 1.0),
            "opacity",
        )],
        PainterTool::Gradient => build_gradient_options(ws, tr),
        PainterTool::MarqueeRect | PainterTool::Lasso => {
            let has_sel = doc.is_some_and(|d| d.has_selection);
            vec![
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
        PainterTool::Type => build_type_options(ws, active_font, has_doc, can_rasterize, tr),
        _ => vec![OptionControlSpec::Label { text: tr(ws.active_tool.label_key()) }],
    };
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Action {
        id: "zoom.out".to_string(),
        label: "-".to_string(),
        command_id: "painter.view.zoomStep".to_string(),
        params: json!({ "delta": -120.0 }),
        active: false,
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Label { text: zoom_label });
    controls.push(OptionControlSpec::Action {
        id: "zoom.in".to_string(),
        label: "+".to_string(),
        command_id: "painter.view.zoomStep".to_string(),
        params: json!({ "delta": 120.0 }),
        active: false,
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Action {
        id: "zoom.fit".to_string(),
        label: "Fit".to_string(),
        command_id: "painter.view.zoomReset".to_string(),
        params: json!({ "fit": true }),
        active: doc.is_some_and(|d| d.zoom_override.is_none()),
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Action {
        id: "zoom.100".to_string(),
        label: "100%".to_string(),
        command_id: "painter.view.zoomReset".to_string(),
        params: json!({ "fit": false }),
        active: doc.is_some_and(|d| d.zoom_override.is_some_and(|z| (z - 1.0).abs() < 0.01)),
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Action {
        id: "doc.export".to_string(),
        label: tr("painter.menu.file.export"),
        command_id: "painter.dialog.export".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc,
    });

    OptionsBarSpec {
        home_tooltip: tr("painter.splash.home"),
        active_tool_icon: ws.active_tool.icon(),
        active_tool_label: tr(ws.active_tool.label_key()),
        controls,
        show_commit_cancel: matches!(ws.active_tool, PainterTool::Crop) || ws.active_pen.is_some(),
        commit_label: "Commit".to_string(),
        cancel_label: "Cancel".to_string(),
    }
}

fn build_transform_options_bar(sess: &ActiveTransformSession, tr: &dyn Fn(&str) -> String) -> OptionsBarSpec {
    let p = sess.params;
    let next_resample = match p.resample {
        TransformResample::Bilinear => TransformResample::Bicubic,
        TransformResample::Bicubic => TransformResample::Bilinear,
    };
    let resample_label = match p.resample {
        TransformResample::Bilinear => tr("painter.transform.bilinear"),
        TransformResample::Bicubic => tr("painter.transform.bicubic"),
    };
    let controls = vec![
        OptionControlSpec::Slider {
            id: "transform.scale_x".to_string(),
            label: tr("painter.transform.scale_x"),
            value_text: format!("{:.0}%", p.scale_x * 100.0),
            value: p.scale_x as f32,
            min: 0.1,
            max: 4.0,
            step: 0.05,
            command_id: "painter.transform.update".to_string(),
            param_key: "scale_x".to_string(),
            enabled: true,
        },
        OptionControlSpec::Slider {
            id: "transform.scale_y".to_string(),
            label: tr("painter.transform.scale_y"),
            value_text: format!("{:.0}%", p.scale_y * 100.0),
            value: p.scale_y as f32,
            min: 0.1,
            max: 4.0,
            step: 0.05,
            command_id: "painter.transform.update".to_string(),
            param_key: "scale_y".to_string(),
            enabled: true,
        },
        OptionControlSpec::Slider {
            id: "transform.rotate".to_string(),
            label: tr("painter.transform.rotate"),
            value_text: format!("{:.0}°", p.rotation_deg),
            value: p.rotation_deg as f32,
            min: -180.0,
            max: 180.0,
            step: 1.0,
            command_id: "painter.transform.update".to_string(),
            param_key: "rotation_deg".to_string(),
            enabled: true,
        },
        OptionControlSpec::Slider {
            id: "transform.skew_x".to_string(),
            label: tr("painter.transform.skew_x"),
            value_text: format!("{:.0}°", p.skew_x_deg),
            value: p.skew_x_deg as f32,
            min: -60.0,
            max: 60.0,
            step: 1.0,
            command_id: "painter.transform.update".to_string(),
            param_key: "skew_x_deg".to_string(),
            enabled: true,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::Action {
            id: "transform.flip_h".to_string(),
            label: tr("painter.transform.flip_h"),
            command_id: "painter.transform.flip".to_string(),
            params: json!({ "axis": "horizontal" }),
            active: p.flip_h,
            enabled: true,
        },
        OptionControlSpec::Action {
            id: "transform.flip_v".to_string(),
            label: tr("painter.transform.flip_v"),
            command_id: "painter.transform.flip".to_string(),
            params: json!({ "axis": "vertical" }),
            active: p.flip_v,
            enabled: true,
        },
        OptionControlSpec::Action {
            id: "transform.resample".to_string(),
            label: resample_label,
            command_id: "painter.transform.update".to_string(),
            params: json!({ "resample": next_resample.id() }),
            active: p.resample == TransformResample::Bicubic,
            enabled: true,
        },
        OptionControlSpec::Action {
            id: "transform.reset".to_string(),
            label: tr("painter.transform.reset"),
            command_id: "painter.transform.update".to_string(),
            params: json!({ "reset": true }),
            active: false,
            enabled: !p.is_identity(),
        },
    ];
    OptionsBarSpec {
        home_tooltip: tr("painter.splash.home"),
        active_tool_icon: IconId::Crop,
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
    let modes = [(ToneMode::Dodge, "painter.retouch.tone.dodge"), (ToneMode::Burn, "painter.retouch.tone.burn")];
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
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let mut controls = vec![
        OptionControlSpec::Label { text: active_font.to_string() },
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

pub(crate) fn build_tool_rail(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> ToolRailSpec {
    let sections = TOOL_SECTIONS
        .iter()
        .map(|sec| {
            let slots = sec
                .iter()
                .map(|&t| {
                    let item = ToolItemSpec {
                        id: t.id().to_string(),
                        label: tr(t.label_key()),
                        shortcut: t.shortcut().to_string(),
                        icon: t.icon(),
                    };
                    ToolSlotSpec { active: t == ws.active_tool, active_item: item.clone(), group_items: vec![item] }
                })
                .collect();
            ToolSectionSpec { slots }
        })
        .collect();

    let screen_mode_label = match ws.screen_mode {
        ScreenMode::Standard => "Standard Screen Mode (F)",
        ScreenMode::FullScreenWithMenu => "Full Screen with Menu Bar (F)",
        ScreenMode::FullScreen => "Full Screen Mode (F)",
    };

    ToolRailSpec {
        two_columns: ws.tool_rail_two_columns,
        toggle_tooltip: tr("painter.rail.columns_tip"),
        sections,
        fg_color: ws.fg_color,
        bg_color: ws.bg_color,
        quick_mask_active: ws.quick_mask,
        quick_mask_label: "Quick Mask Mode (Q)".to_string(),
        screen_mode_label: screen_mode_label.to_string(),
    }
}

pub(crate) fn build_layers_panel(doc: Option<&PainterDocument>, tr: &dyn Fn(&str) -> String) -> LayersPanelSpec {
    let Some(doc) = doc else {
        return LayersPanelSpec {
            add_label: tr("painter.layers.add"),
            delete_label: tr("painter.layers.delete_tip"),
            visibility_tooltip: tr("painter.layers.visibility_tip"),
            blend_prev_tooltip: tr("painter.layers.blend_prev_tip"),
            blend_next_tooltip: tr("painter.layers.blend_next_tip"),
            opacity_dec_tooltip: tr("painter.layers.opacity_dec_tip"),
            opacity_inc_tooltip: tr("painter.layers.opacity_inc_tip"),
            add_mask_tooltip: tr("painter.layers.add_mask_tip"),
            toggle_clip_tooltip: tr("painter.menu.layer.clipping_mask"),
            add_adjustment_tooltip: tr("painter.menu.layer.new_adjustment"),
            effects_tooltip: tr("painter.menu.layer.style"),
            lock_tooltip: tr("painter.layers.lock_tip"),
            lock_alpha_tooltip: tr("painter.layers.lock_alpha_tip"),
            move_up_tooltip: tr("painter.layers.move_up_tip"),
            move_down_tooltip: tr("painter.layers.move_down_tip"),
            group_tooltip: tr("painter.layers.group_tip"),
            ungroup_tooltip: tr("painter.layers.ungroup_tip"),
            active_has_mask: false,
            active_clipped: false,
            active_locked: false,
            active_lock_alpha: false,
            active_can_ungroup: false,
            active_blend_label: BlendMode::Normal.label().to_string(),
            active_opacity_pct: 100,
            active_layer_id: None,
            can_delete: false,
            rows: Vec::new(),
        };
    };

    let active_layer = doc.active_layer();
    let active_blend_label = active_layer.map_or("Normal", |l| l.blend.label()).to_string();
    let active_opacity_pct = active_layer.map_or(100, |l| (l.opacity * 100.0).round().clamp(0.0, 100.0) as u8);
    let editing_mask = doc.edit_target == LayerEditTarget::Mask;
    let active_can_ungroup = active_layer.is_some_and(|l| matches!(l.kind, LayerKind::Group { .. }))
        || doc.active_layer_id.is_some_and(|id| photon_cz_engine::painter::is_layer_in_group(doc, id));
    let mut rows = Vec::new();
    collect_layer_rows(&doc.layers, doc.active_layer_id, editing_mask, 0, &mut rows);

    LayersPanelSpec {
        add_label: tr("painter.layers.add"),
        delete_label: tr("painter.layers.delete_tip"),
        visibility_tooltip: tr("painter.layers.visibility_tip"),
        blend_prev_tooltip: tr("painter.layers.blend_prev_tip"),
        blend_next_tooltip: tr("painter.layers.blend_next_tip"),
        opacity_dec_tooltip: tr("painter.layers.opacity_dec_tip"),
        opacity_inc_tooltip: tr("painter.layers.opacity_inc_tip"),
        add_mask_tooltip: tr("painter.layers.add_mask_tip"),
        toggle_clip_tooltip: tr("painter.menu.layer.clipping_mask"),
        add_adjustment_tooltip: tr("painter.menu.layer.new_adjustment"),
        effects_tooltip: tr("painter.menu.layer.style"),
        lock_tooltip: tr("painter.layers.lock_tip"),
        lock_alpha_tooltip: tr("painter.layers.lock_alpha_tip"),
        move_up_tooltip: tr("painter.layers.move_up_tip"),
        move_down_tooltip: tr("painter.layers.move_down_tip"),
        group_tooltip: tr("painter.layers.group_tip"),
        ungroup_tooltip: tr("painter.layers.ungroup_tip"),
        active_has_mask: active_layer.is_some_and(|l| l.mask.is_some()),
        active_clipped: active_layer.is_some_and(|l| l.clip_to_below),
        active_locked: active_layer.is_some_and(|l| l.locked),
        active_lock_alpha: active_layer.is_some_and(|l| l.lock_alpha),
        active_can_ungroup,
        active_blend_label,
        active_opacity_pct,
        active_layer_id: doc.active_layer_id,
        can_delete: doc.layers.len() > 1 && doc.active_layer_id.is_some() && !active_layer.is_some_and(|l| l.locked),
        rows,
    }
}

pub(crate) fn collect_layer_rows(
    layers: &[LayerNode],
    active_id: Option<u64>,
    editing_mask: bool,
    depth: usize,
    out: &mut Vec<LayerRowSpec>,
) {
    for l in layers.iter().rev() {
        let is_active = Some(l.id) == active_id;
        out.push(LayerRowSpec {
            id: l.id,
            name: l.name.clone(),
            kind_label: l.kind.kind_name().to_string(),
            blend_label: l.blend.label().to_string(),
            opacity_pct: (l.opacity * 100.0).round().clamp(0.0, 100.0) as u8,
            visible: l.visible,
            active: is_active,
            locked: l.locked,
            lock_alpha: l.lock_alpha,
            is_group: matches!(l.kind, LayerKind::Group { .. }),
            depth: depth.min(255) as u8,
            has_mask: l.mask.is_some(),
            mask_enabled: l.mask.as_ref().is_some_and(|m| m.enabled),
            editing_mask: is_active && editing_mask && l.mask.is_some(),
            clip_to_below: l.clip_to_below,
            has_effects: l.effects.has_any_enabled(),
        });
        if let LayerKind::Group { children, .. } = &l.kind {
            collect_layer_rows(children, active_id, editing_mask, depth + 1, out);
        }
    }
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

pub(crate) fn summary_tab(id: &str, label: String, icon: IconId, summary_lines: Vec<String>) -> SidebarPanelTab {
    SidebarPanelTab {
        id: id.to_string(),
        label,
        icon,
        summary_lines,
        histogram_bars: Vec::new(),
        layers_panel: None,
        color_panel: None,
        swatches_panel: None,
        brushes_panel: None,
        history_panel: None,
        channels_panel: None,
        paths_panel: None,
        navigator_panel: None,
        controls: Vec::new(),
    }
}

fn prop_slider(
    id: &str,
    label: String,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    command_id: &str,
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
        command_id: command_id.to_string(),
        param_key: param_key.to_string(),
        enabled: true,
    }
}

fn build_properties_controls(doc: Option<&PainterDocument>, tr: &dyn Fn(&str) -> String) -> Vec<OptionControlSpec> {
    let Some(d) = doc else {
        return Vec::new();
    };
    let Some(layer) = d.active_layer() else {
        return Vec::new();
    };
    let mut controls = Vec::new();

    // 1. Live non-destructive Adjustment Layer parameters
    if let LayerKind::Adjustment(ref adj) = layer.kind {
        controls.push(OptionControlSpec::Divider);
        match adj {
            AdjustmentData::BrightnessContrast { brightness, contrast } => {
                controls.push(prop_slider(
                    "prop.adj.b",
                    tr("painter.filter.brightness"),
                    format!("{brightness:.0}"),
                    *brightness,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "brightness",
                ));
                controls.push(prop_slider(
                    "prop.adj.c",
                    tr("painter.filter.contrast"),
                    format!("{contrast:.0}"),
                    *contrast,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "contrast",
                ));
            }
            AdjustmentData::Levels { black_in, gamma, white_in, .. } => {
                controls.push(prop_slider(
                    "prop.adj.blk",
                    tr("painter.filter.black_in"),
                    format!("{black_in:.0}"),
                    *black_in,
                    (0.0, 253.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "black_in",
                ));
                controls.push(prop_slider(
                    "prop.adj.gam",
                    tr("painter.filter.gamma"),
                    format!("{gamma:.2}"),
                    *gamma,
                    (0.1, 5.0, 0.05),
                    "painter.layer.updateAdjustment",
                    "gamma",
                ));
                controls.push(prop_slider(
                    "prop.adj.wht",
                    tr("painter.filter.white_in"),
                    format!("{white_in:.0}"),
                    *white_in,
                    (2.0, 255.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "white_in",
                ));
            }
            AdjustmentData::HueSaturation { hue, saturation, lightness } => {
                controls.push(prop_slider(
                    "prop.adj.hue",
                    tr("painter.filter.hue"),
                    format!("{hue:.0}°"),
                    *hue,
                    (-180.0, 180.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "hue",
                ));
                controls.push(prop_slider(
                    "prop.adj.sat",
                    tr("painter.filter.saturation"),
                    format!("{saturation:.0}%"),
                    *saturation,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "saturation",
                ));
                controls.push(prop_slider(
                    "prop.adj.lgt",
                    tr("painter.filter.lightness"),
                    format!("{lightness:.0}%"),
                    *lightness,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "lightness",
                ));
            }
            AdjustmentData::Curves { points } => {
                let s = points.first().map_or(0.0, |p| p[1]);
                let m = points.get(1).map_or(0.5, |p| p[1]);
                let h = points.last().map_or(1.0, |p| p[1]);
                controls.push(prop_slider(
                    "prop.adj.c0",
                    tr("painter.props.shadows"),
                    format!("{:.0}%", s * 100.0),
                    s,
                    (0.0, 1.0, 0.02),
                    "painter.layer.updateAdjustment",
                    "shadows",
                ));
                controls.push(prop_slider(
                    "prop.adj.c1",
                    tr("painter.props.midtones"),
                    format!("{:.0}%", m * 100.0),
                    m,
                    (0.0, 1.0, 0.02),
                    "painter.layer.updateAdjustment",
                    "midtones",
                ));
                controls.push(prop_slider(
                    "prop.adj.c2",
                    tr("painter.props.highlights"),
                    format!("{:.0}%", h * 100.0),
                    h,
                    (0.0, 1.0, 0.02),
                    "painter.layer.updateAdjustment",
                    "highlights",
                ));
            }
            AdjustmentData::Invert => {
                controls.push(OptionControlSpec::Label { text: tr("painter.menu.image.adj_invert") });
            }
        }
    }

    // 2. Layer Mask live controls
    if let Some(ref mask) = layer.mask {
        controls.push(OptionControlSpec::Divider);
        controls.push(prop_slider(
            "prop.mask.density",
            tr("painter.mask.density"),
            format!("{:.0}%", mask.density * 100.0),
            mask.density * 100.0,
            (0.0, 100.0, 1.0),
            "painter.mask.update",
            "density",
        ));
        controls.push(OptionControlSpec::Toggle {
            id: "prop.mask.enabled".to_string(),
            label: tr("painter.menu.layer.mask.enable"),
            command_id: "painter.mask.toggle".to_string(),
            params: json!({ "enabled": !mask.enabled }),
            checked: mask.enabled,
            enabled: true,
        });
        controls.push(OptionControlSpec::Action {
            id: "prop.mask.invert".to_string(),
            label: tr("painter.menu.layer.mask.invert"),
            command_id: "painter.mask.invert".to_string(),
            params: json!({}),
            active: false,
            enabled: true,
        });
        controls.push(OptionControlSpec::Action {
            id: "prop.mask.apply".to_string(),
            label: tr("painter.menu.layer.mask.apply"),
            command_id: "painter.mask.apply".to_string(),
            params: json!({}),
            active: false,
            enabled: matches!(layer.kind, LayerKind::Raster(_) | LayerKind::Vector(_) | LayerKind::Text(_)),
        });
        controls.push(OptionControlSpec::Action {
            id: "prop.mask.remove".to_string(),
            label: tr("painter.menu.layer.mask.remove"),
            command_id: "painter.mask.remove".to_string(),
            params: json!({}),
            active: false,
            enabled: true,
        });
    }

    // 3. Clipping Mask & Layer Style quick actions
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Toggle {
        id: "prop.clip".to_string(),
        label: tr("painter.menu.layer.clipping_mask"),
        command_id: "painter.layer.toggleClippingMask".to_string(),
        params: json!({}),
        checked: layer.clip_to_below,
        enabled: true,
    });
    controls.push(OptionControlSpec::Action {
        id: "prop.fx".to_string(),
        label: tr("painter.menu.layer.style"),
        command_id: "painter.effectsDialog.open".to_string(),
        params: json!({}),
        active: layer.effects.has_any_enabled(),
        enabled: true,
    });
    controls
}

pub(crate) fn build_right_sidebar(
    docs: &PainterDocumentSlot,
    ws: &PainterState,
    history_entries: &[photon_cz_engine::HistoryEntryInfo],
    tr: &dyn Fn(&str) -> String,
) -> RightSidebarSpec {
    let [_computed_hue, sat, val] = rgb_to_hsv(ws.fg_color);
    let color_spec = ColorPanelSpec {
        fg_color: ws.fg_color,
        bg_color: ws.bg_color,
        hue_deg: ws.picker_hue_deg,
        sat,
        val,
        hex_label: format_hex_rgb(ws.fg_color),
        fg_label: tr("painter.colors.fg"),
        bg_label: tr("painter.colors.bg"),
        swap_label: tr("painter.colors.swap"),
    };
    let swatches_spec = SwatchesPanelSpec {
        active_fg: ws.fg_color,
        add_current_label: tr("painter.swatches.add"),
        swatches: ws.swatches.iter().map(|s| SwatchEntrySpec { name: s.name.clone(), color: s.color }).collect(),
    };

    let doc = docs.active_doc();
    let props_lines = match doc {
        Some(d) => vec![
            format!("Canvas: {} × {} px", d.size.width, d.size.height),
            format!("Resolution: {} DPI", d.dpi),
            format!("Color: {}", d.color_mode.label()),
            format!("Layers: {}", d.layers.len()),
        ],
        None => vec!["Open or create a canvas to inspect properties.".to_string()],
    };

    let layers_tab = SidebarPanelTab {
        layers_panel: Some(build_layers_panel(doc, tr)),
        ..summary_tab("layers", tr("painter.panel.layers"), IconId::Layers, Vec::new())
    };

    let brushes_spec = BrushesPanelSpec {
        add_tooltip: tr("painter.brushes.add_tip"),
        delete_tooltip: tr("painter.brushes.delete_tip"),
        reset_tooltip: tr("painter.brushes.reset_tip"),
        active_summary: format!(
            "{:.0}px · {:.0}% · {:.0}% sp",
            ws.brush_size,
            ws.brush_hardness,
            ws.brush_spacing * 100.0
        ),
        presets: ws
            .brush_presets
            .iter()
            .map(|p| BrushPresetEntrySpec {
                id: p.id.clone(),
                name: p.name.clone(),
                size: p.size,
                hardness: p.hardness,
                opacity: p.opacity,
                flow: p.flow,
                spacing: p.spacing,
                selected: ws.active_brush_preset_id.as_deref() == Some(p.id.as_str()),
                builtin: p.builtin,
            })
            .collect(),
    };
    let brushes_tab = SidebarPanelTab {
        brushes_panel: Some(brushes_spec),
        ..summary_tab("brushes", tr("painter.panel.brushes"), IconId::Brushes, Vec::new())
    };

    let cur_hist_idx = history_entries.iter().position(|h| h.is_current).unwrap_or(0);
    let history_spec = HistoryPanelSpec {
        empty_label: tr("painter.history.empty"),
        entries: history_entries
            .iter()
            .enumerate()
            .map(|(index, h)| HistoryEntrySpec {
                index,
                label: h.label.clone(),
                is_current: h.is_current,
                is_future: index > cur_hist_idx,
            })
            .collect(),
    };
    let history_tab = SidebarPanelTab {
        history_panel: Some(history_spec),
        ..summary_tab("history", tr("painter.panel.history"), IconId::History, Vec::new())
    };

    let mask = doc.map_or(ChannelMask::all(), |d| d.channel_mask);
    let channels_spec = ChannelsPanelSpec {
        has_doc: doc.is_some(),
        reset_label: tr("painter.channels.reset"),
        channels: vec![
            ChannelRowSpec {
                key: "r".to_string(),
                label: tr("painter.channels.red"),
                visible: mask.r,
                swatch: Rgba8::rgb(232, 68, 68),
            },
            ChannelRowSpec {
                key: "g".to_string(),
                label: tr("painter.channels.green"),
                visible: mask.g,
                swatch: Rgba8::rgb(64, 198, 96),
            },
            ChannelRowSpec {
                key: "b".to_string(),
                label: tr("painter.channels.blue"),
                visible: mask.b,
                swatch: Rgba8::rgb(68, 136, 240),
            },
            ChannelRowSpec {
                key: "a".to_string(),
                label: tr("painter.channels.alpha"),
                visible: mask.a,
                swatch: Rgba8::rgb(200, 204, 214),
            },
        ],
    };
    let channels_tab = SidebarPanelTab {
        channels_panel: Some(channels_spec),
        ..summary_tab("channels", tr("painter.panel.channels"), IconId::Channels, Vec::new())
    };

    let paths_spec = PathsPanelSpec {
        has_doc: doc.is_some(),
        empty_label: tr("painter.paths.empty"),
        save_tooltip: tr("painter.paths.save_tip"),
        fill_tooltip: tr("painter.paths.fill_tip"),
        stroke_tooltip: tr("painter.paths.stroke_tip"),
        to_selection_tooltip: tr("painter.paths.to_selection_tip"),
        delete_tooltip: tr("painter.paths.delete_tip"),
        vis_tooltip: tr("painter.paths.vis_tip"),
        active_path_id: doc.and_then(|d| d.active_path_id),
        rows: doc
            .map(|d| {
                d.saved_paths
                    .iter()
                    .map(|p| PathRowSpec {
                        id: p.id,
                        name: p.name.clone(),
                        visible: p.visible,
                        active: d.active_path_id == Some(p.id),
                        subpath_count: p.path.subpaths.len(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let paths_tab = SidebarPanelTab {
        paths_panel: Some(paths_spec),
        ..summary_tab("paths", tr("painter.panel.paths"), IconId::Paths, Vec::new())
    };

    let nav_zoom = doc.and_then(|d| d.zoom_override).unwrap_or(1.0);
    let nav_zoom_label =
        doc.and_then(|d| d.zoom_override).map_or_else(|| "Fit".to_string(), |z| format!("{:.0}%", z * 100.0));
    let navigator_spec = NavigatorPanelSpec {
        has_doc: doc.is_some(),
        doc_width: doc.map_or(0, |d| d.size.width),
        doc_height: doc.map_or(0, |d| d.size.height),
        zoom: nav_zoom,
        zoom_label: nav_zoom_label,
        pan: doc.map_or([0.0, 0.0], |d| d.pan),
        zoom_in_tooltip: tr("painter.menu.view.zoom_in"),
        zoom_out_tooltip: tr("painter.menu.view.zoom_out"),
        zoom_fit_tooltip: tr("painter.menu.view.fit"),
        zoom_actual_tooltip: tr("painter.menu.view.actual"),
        center_tooltip: tr("painter.navigator.center_tip"),
    };
    let navigator_tab = SidebarPanelTab {
        navigator_panel: Some(navigator_spec),
        ..summary_tab("navigator", tr("painter.panel.navigator"), IconId::Navigator, Vec::new())
    };

    let histogram_tab = if docs.right_flyout.as_deref() == Some("histogram")
        && let Some(d) = doc
    {
        let rgba = flatten_document(d);
        let hist = RgbHistogram256::from_rgba8(&rgba);
        SidebarPanelTab {
            histogram_bars: hist.normalized_luma_bars(32),
            ..summary_tab(
                "histogram",
                tr("painter.sidebar.histogram"),
                IconId::Histogram,
                vec![
                    format!("Samples: {} px", hist.sample_count),
                    format!("Mean Luma: {:.1}", hist.mean_luma),
                    format!("Clip S/H: {:.1}% / {:.1}%", hist.shadow_clip_pct, hist.highlight_clip_pct),
                ],
            )
        }
    } else {
        summary_tab(
            "histogram",
            tr("painter.sidebar.histogram"),
            IconId::Histogram,
            vec!["Open a document to sample its luminance histogram.".to_string()],
        )
    };

    let expanded_groups = vec![
        SidebarGroupSpec {
            group_id: "top".to_string(),
            active_tab: docs.right_active_group_tab[0].min(1),
            tabs: vec![
                SidebarPanelTab {
                    color_panel: Some(color_spec),
                    ..summary_tab("color", tr("painter.panel.color"), IconId::ColorPalette, Vec::new())
                },
                SidebarPanelTab {
                    swatches_panel: Some(swatches_spec),
                    ..summary_tab("swatches", tr("painter.panel.swatches"), IconId::Swatches, Vec::new())
                },
            ],
        },
        SidebarGroupSpec {
            group_id: "bottom".to_string(),
            active_tab: docs.right_active_group_tab[1].min(2),
            tabs: vec![layers_tab.clone(), channels_tab, paths_tab],
        },
    ];

    let props_tab = SidebarPanelTab {
        controls: build_properties_controls(doc, tr),
        ..summary_tab("properties", tr("painter.panel.properties"), IconId::Properties, props_lines)
    };

    let collapsed_icons = vec![navigator_tab, history_tab, histogram_tab, props_tab, brushes_tab, layers_tab];

    RightSidebarSpec {
        visible: docs.right_sidebar_open,
        workspace_label: "Essentials".to_string(),
        expanded_groups,
        collapsed_icons,
        active_flyout_id: docs.right_flyout.clone(),
    }
}
