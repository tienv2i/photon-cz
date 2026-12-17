use photon_painter_engine_core::{Result, Session};
use serde::Deserialize;
use serde_json::{Value, json};

use super::invalid;
use crate::selection::SelectOp;
use crate::tools::{LassoMode, MarqueeMode, MarqueeStyle, PainterState, WandToolMode};

#[derive(Deserialize)]
struct SelectionOptions {
    op: Option<SelectOp>,
    feather: Option<f32>,
    anti_alias: Option<bool>,
    tolerance: Option<f32>,
    contiguous: Option<bool>,
    sample_all_layers: Option<bool>,
    marquee_mode: Option<String>,
    lasso_mode: Option<String>,
    marquee_style: Option<MarqueeStyle>,
    ratio_w: Option<f32>,
    ratio_h: Option<f32>,
    fixed_w: Option<f32>,
    fixed_h: Option<f32>,
    wand_mode: Option<WandToolMode>,
    magnetic_width: Option<f32>,
    magnetic_contrast: Option<f32>,
    magnetic_frequency: Option<f32>,
    object_finder: Option<bool>,
    object_lasso: Option<bool>,
    object_show_all: Option<bool>,
    tint: Option<[u8; 3]>,
    tint_preset: Option<String>,
    tint_opacity: Option<f32>,
}

pub fn handle_select_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.select.options.set";
    let opts: SelectionOptions = serde_json::from_value(args.clone()).map_err(|err| invalid(cmd, err.to_string()))?;
    let preset = opts
        .tint_preset
        .as_deref()
        .map(|id| {
            crate::SELECTION_TINT_PRESETS
                .iter()
                .find(|(name, _, _)| *name == id)
                .map(|(_, rgb, _)| *rgb)
                .ok_or_else(|| invalid(cmd, format!("unknown selection tint {id}")))
        })
        .transpose()?;
    let ws = session.slot_mut::<PainterState>()?;
    let marquee = opts.marquee_mode.as_deref().map_or(Ok(ws.marquee_mode), |raw| {
        MarqueeMode::from_id(raw).ok_or_else(|| invalid(cmd, format!("unknown marquee_mode `{raw}`")))
    })?;
    let lasso = opts.lasso_mode.as_deref().map_or(Ok(ws.lasso_mode), |raw| {
        LassoMode::from_id(raw).ok_or_else(|| invalid(cmd, format!("unknown lasso_mode `{raw}`")))
    })?;

    ws.selection_op = opts.op.unwrap_or(ws.selection_op);
    ws.selection_feather_px = opts.feather.map_or(ws.selection_feather_px, |v| v.clamp(0.0, 250.0));
    ws.selection_anti_alias = opts.anti_alias.unwrap_or(ws.selection_anti_alias);
    ws.quick_select_tolerance = opts.tolerance.map_or(ws.quick_select_tolerance, |v| v.round().clamp(0.0, 255.0) as u8);
    ws.quick_select_contiguous = opts.contiguous.unwrap_or(ws.quick_select_contiguous);
    ws.quick_select_sample_all = opts.sample_all_layers.unwrap_or(ws.quick_select_sample_all);
    ws.marquee_mode = marquee;
    ws.lasso_mode = lasso;
    ws.magnetic_width_px = opts.magnetic_width.map_or(ws.magnetic_width_px, |px| px.clamp(4.0, 64.0));
    ws.magnetic_contrast = opts.magnetic_contrast.map_or(ws.magnetic_contrast, |v| v.clamp(0.0, 1.0));
    ws.magnetic_frequency =
        opts.magnetic_frequency.map_or(ws.magnetic_frequency, |v| v.round().clamp(0.0, 100.0) as u8);
    ws.marquee_style = opts.marquee_style.unwrap_or(ws.marquee_style);
    ws.marquee_ratio_w = opts.ratio_w.map_or(ws.marquee_ratio_w, |v| v.clamp(0.1, 100.0));
    ws.marquee_ratio_h = opts.ratio_h.map_or(ws.marquee_ratio_h, |v| v.clamp(0.1, 100.0));
    ws.marquee_fixed_w = opts.fixed_w.map_or(ws.marquee_fixed_w, fixed_dimension);
    ws.marquee_fixed_h = opts.fixed_h.map_or(ws.marquee_fixed_h, fixed_dimension);
    ws.wand_mode = opts.wand_mode.unwrap_or(ws.wand_mode);
    ws.object_finder = opts.object_finder.unwrap_or(ws.object_finder);
    ws.object_lasso = opts.object_lasso.unwrap_or(ws.object_lasso);
    ws.object_show_all = opts.object_show_all.unwrap_or(ws.object_show_all);
    if let Some([r, g, b]) = opts.tint.or(preset) {
        ws.selection_brush_tint = photon_painter_engine_ui::Rgba8::rgba(r, g, b, ws.selection_brush_tint.a);
    }
    if let Some(alpha) = opts.tint_opacity {
        ws.selection_brush_tint.a = alpha.round().clamp(0.0, 255.0) as u8;
    }

    Ok(json!({
        "op": ws.selection_op,
        "feather": ws.selection_feather_px,
        "anti_alias": ws.selection_anti_alias,
        "tolerance": ws.quick_select_tolerance,
        "contiguous": ws.quick_select_contiguous,
        "sample_all_layers": ws.quick_select_sample_all,
        "marquee_mode": ws.marquee_mode.id(),
        "lasso_mode": ws.lasso_mode.id(),
        "magnetic_width": ws.magnetic_width_px,
        "magnetic_contrast": ws.magnetic_contrast,
        "magnetic_frequency": ws.magnetic_frequency,
        "marquee_style": ws.marquee_style,
        "ratio_w": ws.marquee_ratio_w,
        "ratio_h": ws.marquee_ratio_h,
        "fixed_w": ws.marquee_fixed_w,
        "fixed_h": ws.marquee_fixed_h,
        "wand_mode": ws.wand_mode,
        "object_finder": ws.object_finder,
        "object_lasso": ws.object_lasso,
        "object_show_all": ws.object_show_all,
        "tint": [ws.selection_brush_tint.r, ws.selection_brush_tint.g, ws.selection_brush_tint.b],
        "tint_opacity": ws.selection_brush_tint.a,
    }))
}

fn fixed_dimension(value: f32) -> u32 {
    value.round().clamp(1.0, 32768.0) as u32
}

pub fn handle_toggle_selection_edges(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.show_selection_edges = !ws.show_selection_edges;
    Ok(json!({ "show_selection_edges": ws.show_selection_edges }))
}
