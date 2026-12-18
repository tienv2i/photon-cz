//! Modal Live-Preview dialog openers, direct commands, and `Last Filter` (`Ctrl+F`)
//! for the Wave 5 Core Filter Pack (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec};
use serde_json::{Value, json};

use crate::filter_handlers::{apply_direct_raster, eval_filter_surface, num_spec, open_filter_modal};
use crate::tools::{ActiveFilterOp, PainterState};

fn toggle_spec(key: &str, label: &str, label_key: &str) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Toggle,
        disabled: false,
    }
}

fn choice_spec(key: &str, label: &str, label_key: &str, choices: Vec<(&str, &str)>) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::LocalizedSelect {
            options: choices
                .into_iter()
                .map(|(v, l)| DialogChoice { value: v.to_string(), label: l.to_string() })
                .collect(),
        },
        disabled: false,
    }
}

pub fn handle_dialog_box_blur(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::BoxBlur,
        "painter.filter.box_blur",
        "painter.menu.filter.box_blur",
        json!({ "radius": 3 }),
        vec![num_spec("radius", "Radius (px)", "painter.filter.radius", 1.0, 100.0, 1.0)],
    )
}

pub fn handle_dialog_motion_blur(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::MotionBlur,
        "painter.filter.motion_blur",
        "painter.menu.filter.motion_blur",
        json!({ "angle": 0.0, "distance": 12.0 }),
        vec![
            num_spec("angle", "Angle (°)", "painter.filter.angle", -180.0, 180.0, 1.0),
            num_spec("distance", "Distance (px)", "painter.filter.distance", 1.0, 200.0, 1.0),
        ],
    )
}

pub fn handle_dialog_radial_blur(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::RadialBlur,
        "painter.filter.radial_blur",
        "painter.menu.filter.radial_blur",
        json!({ "amount": 15.0, "mode": "spin" }),
        vec![
            num_spec("amount", "Amount", "painter.filter.amount", 1.0, 100.0, 1.0),
            choice_spec(
                "mode",
                "Blur Method",
                "painter.filter.radial_mode",
                vec![("spin", "painter.filter.radial.spin"), ("zoom", "painter.filter.radial.zoom")],
            ),
        ],
    )
}

pub fn handle_dialog_surface_blur(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::SurfaceBlur,
        "painter.filter.surface_blur",
        "painter.menu.filter.surface_blur",
        json!({ "radius": 5, "threshold": 15 }),
        vec![
            num_spec("radius", "Radius (px)", "painter.filter.radius", 1.0, 32.0, 1.0),
            num_spec("threshold", "Threshold", "painter.filter.threshold", 1.0, 255.0, 1.0),
        ],
    )
}

pub fn handle_dialog_high_pass(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::HighPass,
        "painter.filter.high_pass",
        "painter.menu.filter.high_pass",
        json!({ "radius": 3.0 }),
        vec![num_spec("radius", "Radius (px)", "painter.filter.radius", 0.1, 64.0, 0.25)],
    )
}

pub fn handle_dialog_add_noise(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::AddNoise,
        "painter.filter.add_noise",
        "painter.menu.filter.add_noise",
        json!({ "amount": 12.0, "distribution": "uniform", "monochromatic": false }),
        vec![
            num_spec("amount", "Amount (%)", "painter.filter.amount", 0.0, 400.0, 1.0),
            choice_spec(
                "distribution",
                "Distribution",
                "painter.filter.distribution",
                vec![("uniform", "painter.filter.noise.uniform"), ("gaussian", "painter.filter.noise.gaussian")],
            ),
            toggle_spec("monochromatic", "Monochromatic", "painter.filter.monochromatic"),
        ],
    )
}

pub fn handle_dialog_median(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Median,
        "painter.filter.median",
        "painter.menu.filter.median",
        json!({ "radius": 2 }),
        vec![num_spec("radius", "Radius (px)", "painter.filter.radius", 1.0, 16.0, 1.0)],
    )
}

pub fn handle_dialog_minimum(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Minimum,
        "painter.filter.minimum",
        "painter.menu.filter.minimum",
        json!({ "radius": 2.0 }),
        vec![num_spec("radius", "Radius (px)", "painter.filter.radius", 0.5, 32.0, 0.5)],
    )
}

pub fn handle_dialog_maximum(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Maximum,
        "painter.filter.maximum",
        "painter.menu.filter.maximum",
        json!({ "radius": 2.0 }),
        vec![num_spec("radius", "Radius (px)", "painter.filter.radius", 0.5, 32.0, 0.5)],
    )
}

pub fn handle_dialog_offset(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::Offset,
        "painter.filter.offset",
        "painter.menu.filter.offset",
        json!({ "dx": 0, "dy": 0, "wrap": true }),
        vec![
            num_spec("dx", "Horizontal (px)", "painter.filter.offset_x", -4096.0, 4096.0, 1.0),
            num_spec("dy", "Vertical (px)", "painter.filter.offset_y", -4096.0, 4096.0, 1.0),
            toggle_spec("wrap", "Wrap Around", "painter.filter.wrap"),
        ],
    )
}

fn run_direct_filter(session: &mut Session, op: ActiveFilterOp, args: &Value) -> Result<Value> {
    let (doc_id, lid) =
        apply_direct_raster(session, |surf, size, mask| eval_filter_surface(op, surf, size, mask, args))?;
    if op.is_repeatable_filter() {
        session.slot_mut::<PainterState>()?.last_filter = Some((op, args.clone()));
    }
    Ok(json!({ "doc_id": doc_id, "layer_id": lid, "op": op.key() }))
}

pub fn handle_filter_box_blur(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::BoxBlur, args)
}

pub fn handle_filter_motion_blur(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::MotionBlur, args)
}

pub fn handle_filter_radial_blur(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::RadialBlur, args)
}

pub fn handle_filter_surface_blur(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::SurfaceBlur, args)
}

pub fn handle_filter_high_pass(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::HighPass, args)
}

pub fn handle_filter_add_noise(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::AddNoise, args)
}

pub fn handle_filter_median(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::Median, args)
}

pub fn handle_filter_minimum(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::Minimum, args)
}

pub fn handle_filter_maximum(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::Maximum, args)
}

pub fn handle_filter_offset(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::Offset, args)
}

/// Repeats the most recently applied filter with its exact saved parameters (`Ctrl+F`).
pub fn handle_filter_repeat_last(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some((op, saved_args)) = session.slot::<PainterState>()?.last_filter.clone() else {
        return Err(EngineError::Failed("no previous filter to repeat".to_string()));
    };
    run_direct_filter(session, op, &saved_args)
}

fn text_spec(key: &str, label: &str, label_key: &str) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Text,
        disabled: false,
    }
}

pub fn handle_dialog_black_and_white(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::BlackAndWhite,
        "painter.adjust.black_and_white",
        "painter.menu.image.adj.black_and_white",
        json!({ "reds": 40, "yellows": 60, "greens": 40, "cyans": 60, "blues": 20, "magentas": 80, "tint_enabled": false, "tint_color": "#E1C8A0" }),
        vec![
            num_spec("reds", "Reds (%)", "painter.adj.bw.reds", -200.0, 300.0, 1.0),
            num_spec("yellows", "Yellows (%)", "painter.adj.bw.yellows", -200.0, 300.0, 1.0),
            num_spec("greens", "Greens (%)", "painter.adj.bw.greens", -200.0, 300.0, 1.0),
            num_spec("cyans", "Cyans (%)", "painter.adj.bw.cyans", -200.0, 300.0, 1.0),
            num_spec("blues", "Blues (%)", "painter.adj.bw.blues", -200.0, 300.0, 1.0),
            num_spec("magentas", "Magentas (%)", "painter.adj.bw.magentas", -200.0, 300.0, 1.0),
            toggle_spec("tint_enabled", "Tint", "painter.adj.bw.tint"),
            text_spec("tint_color", "Tint Color", "painter.fx.color"),
        ],
    )
}

pub fn handle_dialog_photo_filter(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::PhotoFilter,
        "painter.adjust.photo_filter",
        "painter.menu.image.adj.photo_filter",
        json!({ "color": "#EC8A00", "density": 25, "preserve_luminosity": true }),
        vec![
            text_spec("color", "Color (#RRGGBB)", "painter.fx.color"),
            num_spec("density", "Density (%)", "painter.adj.photo.density", 0.0, 100.0, 1.0),
            toggle_spec("preserve_luminosity", "Preserve Luminosity", "painter.adj.preserve_luma"),
        ],
    )
}

pub fn handle_dialog_gradient_map(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::GradientMap,
        "painter.adjust.gradient_map",
        "painter.menu.image.adj.gradient_map",
        json!({ "shadow_color": "#000000", "highlight_color": "#FFFFFF", "reverse": false }),
        vec![
            text_spec("shadow_color", "Shadow Color", "painter.adj.gmap.shadow"),
            text_spec("highlight_color", "Highlight Color", "painter.adj.gmap.highlight"),
            toggle_spec("reverse", "Reverse", "painter.adj.gmap.reverse"),
        ],
    )
}

pub fn handle_dialog_channel_mixer(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::ChannelMixer,
        "painter.adjust.channel_mixer",
        "painter.menu.image.adj.channel_mixer",
        json!({ "red_r": 100, "red_g": 0, "red_b": 0, "green_r": 0, "green_g": 100, "green_b": 0, "blue_r": 0, "blue_g": 0, "blue_b": 100, "monochrome": false }),
        vec![
            num_spec("red_r", "Red → R (%)", "painter.adj.cm.red_r", -200.0, 200.0, 1.0),
            num_spec("red_g", "Green → R (%)", "painter.adj.cm.red_g", -200.0, 200.0, 1.0),
            num_spec("red_b", "Blue → R (%)", "painter.adj.cm.red_b", -200.0, 200.0, 1.0),
            toggle_spec("monochrome", "Monochrome", "painter.adj.cm.monochrome"),
        ],
    )
}

pub fn handle_dialog_shadows_highlights(session: &mut Session, _args: &Value) -> Result<Value> {
    open_filter_modal(
        session,
        ActiveFilterOp::ShadowsHighlights,
        "painter.adjust.shadows_highlights",
        "painter.menu.image.adj.shadows_highlights",
        json!({ "shadows": 35, "highlights": 0 }),
        vec![
            num_spec("shadows", "Shadows (%)", "painter.adj.sh.shadows", 0.0, 100.0, 1.0),
            num_spec("highlights", "Highlights (%)", "painter.adj.sh.highlights", 0.0, 100.0, 1.0),
        ],
    )
}

pub fn handle_adjust_black_and_white(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::BlackAndWhite, args)
}

pub fn handle_adjust_photo_filter(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::PhotoFilter, args)
}

pub fn handle_adjust_gradient_map(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::GradientMap, args)
}

pub fn handle_adjust_channel_mixer(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::ChannelMixer, args)
}

pub fn handle_adjust_shadows_highlights(session: &mut Session, args: &Value) -> Result<Value> {
    run_direct_filter(session, ActiveFilterOp::ShadowsHighlights, args)
}
