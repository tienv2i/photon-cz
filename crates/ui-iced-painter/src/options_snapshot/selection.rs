use photon_painter_engine::{IconId, MarqueeStyle, PainterState, PainterTool, SelectOp, WandToolMode};
use photon_painter_ui_kit::OptionControlSpec;
use serde_json::json;

pub(crate) const SELECTION_OPS: [(SelectOp, IconId, &str); 4] = [
    (SelectOp::Replace, IconId::SelectReplace, "painter.select.op.replace"),
    (SelectOp::Add, IconId::SelectAdd, "painter.select.op.add"),
    (SelectOp::Subtract, IconId::SelectSubtract, "painter.select.op.subtract"),
    (SelectOp::Intersect, IconId::SelectIntersect, "painter.select.op.intersect"),
];

pub(crate) const MARQUEE_STYLES: [(MarqueeStyle, &str, &str); 3] = [
    (MarqueeStyle::Normal, "normal", "painter.select.style.normal"),
    (MarqueeStyle::FixedRatio, "fixed_ratio", "painter.select.style.fixed_ratio"),
    (MarqueeStyle::FixedSize, "fixed_size", "painter.select.style.fixed_size"),
];

mod smart;

const OPTIONS: &str = "painter.select.options.set";

pub(super) fn controls(ws: &PainterState, has_doc: bool, tr: &dyn Fn(&str) -> String) -> Vec<OptionControlSpec> {
    if ws.active_tool == PainterTool::SelectionBrush {
        let mut controls = smart::brush_controls(ws, tr);
        controls.push(subject_action(has_doc, tr));
        controls.push(refine_action(has_doc, tr));
        return controls;
    }
    let mut out = SELECTION_OPS
        .map(|(op, icon, key)| OptionControlSpec::IconAction {
            id: key.to_string(),
            icon,
            tooltip: tr(key),
            command_id: OPTIONS.to_string(),
            params: json!({ "op": op }),
            active: ws.selection_op == op,
            enabled: true,
        })
        .to_vec();
    out.push(OptionControlSpec::Toggle {
        id: "selection.anti_alias".to_string(),
        label: tr("painter.select.anti_alias"),
        command_id: OPTIONS.to_string(),
        params: json!({ "anti_alias": !ws.selection_anti_alias }),
        checked: ws.selection_anti_alias,
        enabled: true,
    });
    match ws.active_tool {
        PainterTool::MarqueeRect => out.extend(marquee_controls(ws, tr)),
        PainterTool::Lasso => {
            out.push(feather(ws, tr));
            if ws.lasso_mode == photon_painter_engine::LassoMode::Magnetic {
                out.extend([
                    scrubber(
                        "magnetic_width",
                        tr("painter.select.width"),
                        ws.magnetic_width_px,
                        (4.0, 64.0, 1.0),
                        true,
                    ),
                    scrubber(
                        "magnetic_contrast",
                        tr("painter.select.magnetic.contrast"),
                        ws.magnetic_contrast,
                        (0.0, 1.0, 0.01),
                        false,
                    ),
                    scrubber(
                        "magnetic_frequency",
                        tr("painter.select.magnetic.frequency"),
                        f32::from(ws.magnetic_frequency),
                        (0.0, 100.0, 1.0),
                        false,
                    ),
                ]);
            }
        }
        PainterTool::QuickSelect => {
            if ws.wand_mode == WandToolMode::QuickSelect {
                out.push(super::brush_scrubber(
                    "qsel.size",
                    tr("painter.options.size"),
                    format!("{:.0} px", ws.brush_size.clamp(1.0, 500.0)),
                    ws.brush_size.clamp(1.0, 500.0),
                    (1.0, 500.0, 1.0),
                    96.0,
                    "size",
                ));
            }
            out.push(OptionControlSpec::Action {
                id: "sel.invert".to_string(),
                label: tr("painter.menu.select.inverse"),
                command_id: "painter.select.invert".to_string(),
                params: json!({}),
                active: false,
                enabled: has_doc,
            });
        }
        _ => {}
    }
    out.push(subject_action(has_doc, tr));
    out.push(refine_action(has_doc, tr));
    if ws.active_tool == PainterTool::QuickSelect && ws.wand_mode == WandToolMode::ObjectSelection {
        out.extend(smart::object_controls(ws, tr));
    }
    out
}

fn feather(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> OptionControlSpec {
    scrubber("feather", tr("painter.select.feather"), ws.selection_feather_px, (0.0, 250.0, 0.1), true)
}

fn marquee_controls(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> Vec<OptionControlSpec> {
    let mut out = vec![
        feather(ws, tr),
        OptionControlSpec::Dropdown {
            id: "selection.marquee_style".to_string(),
            selected: MARQUEE_STYLES
                .iter()
                .find(|(style, _, _)| *style == ws.marquee_style)
                .map_or("normal", |(_, id, _)| *id)
                .to_string(),
            options: MARQUEE_STYLES.iter().map(|(_, id, key)| (id.to_string(), tr(key))).collect(),
            width: 166.0,
            command_id: OPTIONS.to_string(),
            param_key: "marquee_style".to_string(),
            tooltip: tr("painter.select.style"),
            enabled: true,
        },
    ];
    let width = tr("painter.select.width");
    let height = tr("painter.select.height");
    match ws.marquee_style {
        MarqueeStyle::FixedRatio => {
            out.push(scrubber("ratio_w", width, ws.marquee_ratio_w, (0.1, 100.0, 0.1), false));
            out.push(scrubber("ratio_h", height, ws.marquee_ratio_h, (0.1, 100.0, 0.1), false));
        }
        MarqueeStyle::FixedSize => {
            out.push(scrubber("fixed_w", width, ws.marquee_fixed_w as f32, (1.0, 32768.0, 1.0), true));
            out.push(scrubber("fixed_h", height, ws.marquee_fixed_h as f32, (1.0, 32768.0, 1.0), true));
        }
        MarqueeStyle::Normal => {}
    }
    out
}

fn scrubber(
    key: &str,
    label: String,
    value: f32,
    (min, max, step): (f32, f32, f32),
    pixels: bool,
) -> OptionControlSpec {
    let unit = if pixels { " px" } else { "" };
    let value_text = if step < 0.05 {
        format!("{value:.2}{unit}")
    } else if step < 1.0 {
        format!("{value:.1}{unit}")
    } else {
        format!("{value:.0}{unit}")
    };
    let width = (24.0 + (label.chars().count() + value_text.chars().count().max(5)) as f32 * 6.8).ceil().max(96.0);
    OptionControlSpec::Scrubber {
        id: format!("selection.{key}"),
        tooltip: label.clone(),
        label,
        value_text,
        value,
        min,
        max,
        step,
        width,
        command_id: OPTIONS.to_string(),
        param_key: key.to_string(),
        preview_on_drag: false,
        enabled: true,
    }
}

fn subject_action(has_doc: bool, tr: &dyn Fn(&str) -> String) -> OptionControlSpec {
    OptionControlSpec::Action {
        id: "select.subject".to_string(),
        label: tr("painter.select.subject"),
        command_id: "painter.select.subject".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc,
    }
}

fn refine_action(has_doc: bool, tr: &dyn Fn(&str) -> String) -> OptionControlSpec {
    OptionControlSpec::Action {
        id: "select.refine_edge".to_string(),
        label: tr("painter.menu.select.refine_edge"),
        command_id: "painter.dialog.select.refineEdge".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc,
    }
}

#[cfg(test)]
mod tests {
    use photon_painter_engine::{
        LassoMode, Locale, MarqueeStyle, PainterState, PainterTool, Session, UiState, WandToolMode,
    };
    use photon_painter_ui_kit::OptionControlSpec;

    use super::controls;

    #[test]
    fn selection_scrubbers_accommodate_en_and_vi_labels() {
        let session = Session::painter();
        let Ok(ui) = session.slot::<UiState>() else { return };
        let mut ws = PainterState::default();
        ws.marquee_style = MarqueeStyle::FixedSize;
        ws.lasso_mode = LassoMode::Magnetic;
        let tools = [
            (PainterTool::MarqueeRect, WandToolMode::QuickSelect),
            (PainterTool::Lasso, WandToolMode::QuickSelect),
            (PainterTool::QuickSelect, WandToolMode::QuickSelect),
            (PainterTool::QuickSelect, WandToolMode::ObjectSelection),
            (PainterTool::SelectionBrush, WandToolMode::QuickSelect),
        ];
        for locale in [Locale::En, Locale::Vi] {
            let tr = |key: &str| ui.i18n.tr(locale, key);
            for (tool, wand) in tools {
                ws.active_tool = tool;
                ws.wand_mode = wand;
                let items = controls(&ws, true, &tr);
                assert!(
                    items
                        .iter()
                        .any(|c| matches!(c, OptionControlSpec::Action { id, .. } if id == "select.refine_edge"))
                );
                for item in items {
                    if let OptionControlSpec::Scrubber { label, value_text, width, .. } = item {
                        let min_needed = 20.0 + (label.chars().count() + value_text.chars().count()) as f32 * 6.5;
                        assert!(
                            width >= min_needed,
                            "scrubber `{label}` ({value_text}) too narrow: {width} < {min_needed}"
                        );
                    }
                }
            }
        }
    }
}
