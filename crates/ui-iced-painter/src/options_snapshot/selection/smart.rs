use photon_painter_engine::painter::SELECTION_TINT_PRESETS;
use photon_painter_engine::{PainterState, SelectOp};
use photon_painter_ui_kit::OptionControlSpec;
use serde_json::json;

use super::{OPTIONS, SELECTION_OPS};

pub(super) fn object_controls(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> Vec<OptionControlSpec> {
    [
        ("object_lasso", "painter.select.object_lasso", ws.object_lasso),
        ("object_finder", "painter.select.object_finder", ws.object_finder),
        ("object_show_all", "painter.select.object_all", ws.object_show_all),
        ("sample_all_layers", "painter.select.sample_all", ws.quick_select_sample_all),
    ]
    .map(|(key, label, checked)| OptionControlSpec::Toggle {
        id: format!("selection.{key}"),
        label: tr(label),
        command_id: OPTIONS.to_string(),
        params: json!({ key: !checked }),
        checked,
        enabled: true,
    })
    .to_vec()
}

pub(super) fn brush_controls(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> Vec<OptionControlSpec> {
    let mut controls: Vec<_> = SELECTION_OPS
        .iter()
        .filter(|(op, _, _)| matches!(op, SelectOp::Add | SelectOp::Subtract))
        .map(|&(op, icon, key)| OptionControlSpec::IconAction {
            id: key.to_string(),
            icon,
            tooltip: tr(key),
            command_id: OPTIONS.to_string(),
            params: json!({ "op": op }),
            active: (op == SelectOp::Subtract) == (ws.selection_op == SelectOp::Subtract),
            enabled: true,
        })
        .collect();
    let color = ws.selection_brush_tint;
    let selected = SELECTION_TINT_PRESETS
        .iter()
        .find(|(_, rgb, _)| *rgb == [color.r, color.g, color.b])
        .map_or("", |(id, _, _)| *id)
        .to_string();
    controls.extend([
        super::super::brush_scrubber(
            "selection_brush.size",
            tr("painter.options.size"),
            format!("{:.0} px", ws.brush_size),
            ws.brush_size,
            (1.0, 500.0, 1.0),
            96.0,
            "size",
        ),
        OptionControlSpec::Dropdown {
            id: "selection.tint".to_string(),
            selected,
            options: SELECTION_TINT_PRESETS.iter().map(|(id, _, label)| (id.to_string(), tr(label))).collect(),
            width: 124.0,
            command_id: OPTIONS.to_string(),
            param_key: "tint_preset".to_string(),
            tooltip: tr("painter.select.tint"),
            enabled: true,
        },
        super::scrubber(
            "tint_opacity",
            tr("painter.select.tint.opacity"),
            f32::from(color.a),
            (0.0, 255.0, 1.0),
            false,
        ),
    ]);
    controls
}
