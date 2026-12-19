//! Crop tool Options Toolbar builder (`L6` projection over `PainterState` & `ActiveDocSummary`).

use photon_painter_engine::painter::crop::{CropUnit, active_rect_for_doc, format_crop_ratio};
use photon_painter_engine::{IconId, PainterState};
use photon_painter_ui_kit::OptionControlSpec;
use serde_json::json;

use crate::snapshot::ActiveDocSummary;

pub(super) fn build_crop_options(
    ws: &PainterState,
    doc: Option<&ActiveDocSummary>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let has_doc = doc.is_some();
    let (doc_id, doc_w, doc_h) = doc.map_or((0, 1, 1), |d| (d.id, d.width.max(1), d.height.max(1)));
    let rect = active_rect_for_doc(ws, doc_id).unwrap_or([0.0, 0.0, f64::from(doc_w), f64::from(doc_h)]);
    let x0 = rect[0];
    let y0 = rect[1];
    let w_px = (rect[2] - rect[0]).abs().max(1.0);
    let h_px = (rect[3] - rect[1]).abs().max(1.0);

    let max_side = f32::from(16_384_u16);
    let (x_min, x_max) = if ws.crop_allow_outside { (-max_side, max_side) } else { (0.0, doc_w as f32) };
    let (y_min, y_max) = if ws.crop_allow_outside { (-max_side, max_side) } else { (0.0, doc_h as f32) };

    let w_val = ws.crop_width_unit.from_px(w_px, doc_w) as f32;
    let h_val = ws.crop_height_unit.from_px(h_px, doc_h) as f32;
    let (w_max, w_text) = match ws.crop_width_unit {
        CropUnit::Px => (if ws.crop_allow_outside { max_side } else { doc_w as f32 }, format!("{w_val:.0}")),
        CropUnit::Percent => (if ws.crop_allow_outside { 1000.0 } else { 100.0 }, format!("{w_val:.1}%")),
    };
    let (h_max, h_text) = match ws.crop_height_unit {
        CropUnit::Px => (if ws.crop_allow_outside { max_side } else { doc_h as f32 }, format!("{h_val:.0}")),
        CropUnit::Percent => (if ws.crop_allow_outside { 1000.0 } else { 100.0 }, format!("{h_val:.1}%")),
    };

    let ratio_display = if ws.crop_lock_ratio || !ws.crop_ratio.eq_ignore_ascii_case("free") {
        ws.crop_ratio.clone()
    } else {
        format_crop_ratio(w_px, h_px)
    };

    let unit_opts = vec![("px".to_string(), "px".to_string()), ("percent".to_string(), "%".to_string())];

    vec![
        OptionControlSpec::Toggle {
            id: "crop.allow_outside".to_string(),
            label: tr("painter.crop.allow_outside"),
            command_id: "painter.crop.set".to_string(),
            params: json!({ "allow_outside": !ws.crop_allow_outside }),
            checked: ws.crop_allow_outside,
            enabled: has_doc,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::Scrubber {
            id: "crop.x".to_string(),
            label: tr("painter.crop.x"),
            value_text: format!("{x0:.0}"),
            value: x0 as f32,
            min: x_min,
            max: x_max,
            step: 1.0,
            width: 82.0,
            command_id: "painter.crop.set".to_string(),
            param_key: "x".to_string(),
            tooltip: tr("painter.crop.x"),
            enabled: has_doc,
            preview_on_drag: false,
        },
        OptionControlSpec::Label { text: "/".to_string() },
        OptionControlSpec::Scrubber {
            id: "crop.y".to_string(),
            label: tr("painter.crop.y"),
            value_text: format!("{y0:.0}"),
            value: y0 as f32,
            min: y_min,
            max: y_max,
            step: 1.0,
            width: 82.0,
            command_id: "painter.crop.set".to_string(),
            param_key: "y".to_string(),
            tooltip: tr("painter.crop.y"),
            enabled: has_doc,
            preview_on_drag: false,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::Scrubber {
            id: "crop.width".to_string(),
            label: tr("painter.crop.width"),
            value_text: w_text,
            value: w_val,
            min: 1.0,
            max: w_max.max(1.0),
            step: 1.0,
            width: 88.0,
            command_id: "painter.crop.set".to_string(),
            param_key: "width".to_string(),
            tooltip: tr("painter.crop.width_tip"),
            enabled: has_doc && !ws.crop_lock_width,
            preview_on_drag: false,
        },
        OptionControlSpec::Dropdown {
            id: "crop.width_unit".to_string(),
            selected: ws.crop_width_unit.id().to_string(),
            options: unit_opts.clone(),
            width: 52.0,
            command_id: "painter.crop.set".to_string(),
            param_key: "width_unit".to_string(),
            tooltip: tr("painter.crop.unit_tip"),
            enabled: has_doc,
        },
        OptionControlSpec::IconAction {
            id: "crop.lock_width".to_string(),
            icon: if ws.crop_lock_width { IconId::Lock } else { IconId::Unlock },
            tooltip: tr("painter.crop.lock_width"),
            command_id: "painter.crop.set".to_string(),
            params: json!({ "lock_width": !ws.crop_lock_width }),
            active: ws.crop_lock_width,
            enabled: has_doc,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::Scrubber {
            id: "crop.height".to_string(),
            label: tr("painter.crop.height"),
            value_text: h_text,
            value: h_val,
            min: 1.0,
            max: h_max.max(1.0),
            step: 1.0,
            width: 88.0,
            command_id: "painter.crop.set".to_string(),
            param_key: "height".to_string(),
            tooltip: tr("painter.crop.height_tip"),
            enabled: has_doc && !ws.crop_lock_height,
            preview_on_drag: false,
        },
        OptionControlSpec::Dropdown {
            id: "crop.height_unit".to_string(),
            selected: ws.crop_height_unit.id().to_string(),
            options: unit_opts,
            width: 52.0,
            command_id: "painter.crop.set".to_string(),
            param_key: "height_unit".to_string(),
            tooltip: tr("painter.crop.unit_tip"),
            enabled: has_doc,
        },
        OptionControlSpec::IconAction {
            id: "crop.lock_height".to_string(),
            icon: if ws.crop_lock_height { IconId::Lock } else { IconId::Unlock },
            tooltip: tr("painter.crop.lock_height"),
            command_id: "painter.crop.set".to_string(),
            params: json!({ "lock_height": !ws.crop_lock_height }),
            active: ws.crop_lock_height,
            enabled: has_doc,
        },
        OptionControlSpec::Divider,
        OptionControlSpec::Label { text: tr("painter.crop.ratio") },
        OptionControlSpec::TextInput {
            id: "crop.ratio".to_string(),
            value: ratio_display,
            placeholder: tr("painter.crop.ratio_placeholder"),
            width: 78.0,
            command_id: "painter.crop.set".to_string(),
            param_key: "ratio".to_string(),
            tooltip: tr("painter.crop.ratio"),
            enabled: has_doc,
        },
        OptionControlSpec::IconAction {
            id: "crop.lock_ratio".to_string(),
            icon: if ws.crop_lock_ratio { IconId::Lock } else { IconId::Unlock },
            tooltip: tr("painter.crop.lock_ratio"),
            command_id: "painter.crop.set".to_string(),
            params: json!({ "lock_ratio": !ws.crop_lock_ratio }),
            active: ws.crop_lock_ratio,
            enabled: has_doc,
        },
    ]
}
