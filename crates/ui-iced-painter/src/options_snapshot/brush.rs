use super::{
    ActiveDocSummary, BRUSH_SETTINGS_FLYOUT_ID, BrushBlendMode, BrushTipPreviewSpec, IconId, OptionControlSpec,
    PainterState, PainterTool, SymmetryMode, brush_scrubber, json,
};
use photon_painter_engine::painter::{raster_geometry::Geometry, stabilizer::StabilizerMode};

pub(super) fn build_brush_options(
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
        OptionControlSpec::Divider,
    ]);
    let geometry_icon = match ws.geometry {
        Geometry::Line => IconId::GradientLinear,
        Geometry::Rectangle => IconId::Shape,
        Geometry::Ellipse => IconId::MarqueeEllipse,
        Geometry::Polyline => IconId::LassoPoly,
        Geometry::Bezier => IconId::Pen,
        Geometry::Freehand => IconId::Pencil,
    };
    controls.push(OptionControlSpec::OptionGroup {
        id: "brush.geometry".into(),
        icon: geometry_icon,
        active: ws.geometry != Geometry::Freehand,
        open: false,
        enabled: has_doc,
        controls: vec![OptionControlSpec::Dropdown {
            id: "brush.geometry_kind".into(),
            options: Geometry::ALL
                .into_iter()
                .map(|g| (g.id().into(), tr(&format!("painter.geometry.{}", g.id()))))
                .collect(),
            selected: ws.geometry.id().into(),
            command_id: "painter.brush.geometry".into(),
            param_key: "kind".into(),
            width: 148.0,
            tooltip: tr("painter.geometry.tip"),
            enabled: has_doc,
        }],
    });
    let mut stabilization = vec![OptionControlSpec::Dropdown {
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
    }];
    match ws.brush_stabilizer_mode {
        StabilizerMode::None => {}
        StabilizerMode::Basic => {
            stabilization.push(brush_scrubber(
                "brush.smoothing",
                tr("painter.options.smoothing"),
                format!("{:.0}%", ws.brush_smoothing),
                ws.brush_smoothing,
                (0.0, 100.0, 1.0),
                204.0,
                "smoothing",
            ));
        }
        StabilizerMode::Weighted => {
            stabilization.push(brush_scrubber(
                "brush.stabilizer_distance",
                tr("painter.stabilizer.distance"),
                format!("{:.0} px", ws.brush_stabilizer_distance),
                ws.brush_stabilizer_distance,
                (
                    photon_painter_engine::painter::stabilizer::MIN_STABILIZER_DISTANCE,
                    photon_painter_engine::painter::stabilizer::MAX_STABILIZER_DISTANCE,
                    1.0,
                ),
                204.0,
                "stabilizer_distance",
            ));
            stabilization.push(brush_scrubber(
                "brush.stabilizer_delay",
                tr("painter.stabilizer.delay"),
                format!("{:.0} px", ws.brush_stabilizer_delay),
                ws.brush_stabilizer_delay,
                (0.0, photon_painter_engine::painter::stabilizer::MAX_STABILIZER_DELAY, 1.0),
                204.0,
                "stabilizer_delay",
            ));
        }
    }
    controls.push(OptionControlSpec::OptionGroup {
        id: "brush.stabilizer".into(),
        icon: IconId::CurvaturePen,
        active: ws.brush_stabilizer_mode != StabilizerMode::None,
        open: false,
        enabled: true,
        controls: stabilization,
    });
    let mut symmetry = vec![OptionControlSpec::Dropdown {
        id: "brush.symmetry_mode".to_string(),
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
    }];
    if let SymmetryMode::Radial { segments } = sym {
        symmetry.push(OptionControlSpec::Scrubber {
            id: "brush.symmetry_segments".to_string(),
            label: tr("painter.symmetry.segments"),
            value_text: format!("{segments}"),
            value: f32::from(segments),
            min: 2.0,
            max: 16.0,
            step: 1.0,
            width: 204.0,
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
        symmetry.push(OptionControlSpec::IconAction {
            id: "brush.symmetry_visible".to_string(),
            icon: if sym_visible { IconId::Eye } else { IconId::EyeOff },
            tooltip: tr("painter.symmetry.visible"),
            command_id: "painter.symmetry.set".to_string(),
            params: json!({ "toggle_visible": true }),
            active: sym_visible,
            enabled: has_doc,
        });
        symmetry.push(OptionControlSpec::IconAction {
            id: "brush.symmetry_lock".to_string(),
            icon: IconId::Lock,
            tooltip: tr("painter.symmetry.lock"),
            command_id: "painter.symmetry.set".to_string(),
            params: json!({ "toggle_lock": true }),
            active: sym_locked,
            enabled: has_doc,
        });
        symmetry.push(OptionControlSpec::IconAction {
            id: "brush.symmetry_reset".to_string(),
            icon: IconId::ResetColors,
            tooltip: tr("painter.symmetry.reset_center"),
            command_id: "painter.symmetry.set".to_string(),
            params: json!({ "reset_center": true }),
            active: false,
            enabled: has_doc,
        });
    }
    controls.push(OptionControlSpec::OptionGroup {
        id: "brush.symmetry".into(),
        icon: IconId::MirrorHorizontal,
        active: sym.is_active(),
        open: false,
        enabled: has_doc,
        controls: symmetry,
    });
    controls
}
