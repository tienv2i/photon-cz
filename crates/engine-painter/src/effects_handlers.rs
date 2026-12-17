//! Command handlers for non-destructive `LayerKind::Adjustment` and `LayerEffects` (`L2`, zero GUI).

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{
    ButtonVariant, DialogButton, DialogButtonSlot, DialogChoice, DialogFieldKind, DialogFieldSpec, DialogTabSpec, Rgba8,
};
use serde_json::{Map, Value, json};

use crate::adjustment_layer::AdjustmentData;
use crate::color::BlendMode;
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::effects::{LayerEffects, StrokePosition};
use crate::paint_handlers::parse_rgba;
use crate::tools::PainterState;

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

fn target_layer_id(doc: &crate::doc::PainterDocument, args: &Value) -> Result<u64> {
    args.get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no layer selected".to_string()))
}

pub fn handle_layer_add_adjustment(session: &mut Session, args: &Value) -> Result<Value> {
    let kind_raw = args
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.layer.addAdjustment", "missing `kind` string"))?;
    let mut data = AdjustmentData::default_for_kind(kind_raw).ok_or_else(|| {
        invalid(
            "painter.layer.addAdjustment",
            format!("unknown adjustment kind `{kind_raw}` (expected brightness_contrast, levels, hue_saturation, curves, invert)"),
        )
    })?;
    data.patch_from_json(args);
    let custom_name = args.get("name").and_then(Value::as_str).map(str::to_string);

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let kind_key = data.kind_key();
    let id = doc.add_adjustment_layer(data, custom_name);
    Ok(json!({ "layer_id": id, "kind": kind_key, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_update_adjustment(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    let kind_key = {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Adjustment(ref mut adj) = layer.kind else {
            return Err(EngineError::Failed(format!("layer `{}` is not an Adjustment layer", layer.name)));
        };
        if let Some(data_val) = args.get("data") {
            if let Ok(parsed) = serde_json::from_value::<AdjustmentData>(data_val.clone()) {
                *adj = parsed;
            } else {
                adj.patch_from_json(data_val);
            }
        } else {
            adj.patch_from_json(args);
        }
        adj.kind_key()
    };
    doc.touch();
    Ok(json!({ "layer_id": lid, "kind": kind_key }))
}

pub fn handle_layer_set_effects(session: &mut Session, args: &Value) -> Result<Value> {
    let preview_snap = session.slot_mut::<PainterState>()?.active_effects_preview.take();
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let doc_id = doc.id;
    let lid = target_layer_id(doc, args)?;
    let has_any = {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        if let Some((snap_doc, snap_lid, orig_fill, orig_fx)) = preview_snap
            && snap_doc == doc_id
            && snap_lid == lid
        {
            layer.fill_opacity = orig_fill;
            layer.effects = orig_fx;
        }
        if let Some(fo) = arg_opacity(args, "fill_opacity") {
            layer.fill_opacity = fo;
        }
        patch_effects(&mut layer.effects, args);
        layer.effects.has_any_enabled()
    };
    doc.touch();
    Ok(json!({ "layer_id": lid, "has_effects": has_any }))
}

/// Non-undoable live preview of `Layer Style` and `Blending Options` from the saved pre-dialog snapshot.
pub fn handle_effects_preview(session: &mut Session, args: &Value) -> Result<Value> {
    let Some((doc_id, lid, orig_fill, orig_fx)) = session.slot::<PainterState>()?.active_effects_preview else {
        return Ok(json!({ "previewed": false }));
    };
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let Some(doc) = slot.active_doc_mut().filter(|d| d.id == doc_id) else {
        return Ok(json!({ "previewed": false }));
    };
    let Some(layer) = doc.layer_mut(lid) else {
        return Ok(json!({ "previewed": false }));
    };
    let mut next_fx = orig_fx;
    patch_effects(&mut next_fx, args);
    layer.effects = next_fx;
    layer.fill_opacity = arg_opacity(args, "fill_opacity").unwrap_or(orig_fill);
    doc.touch();
    Ok(json!({ "previewed": true, "layer_id": lid }))
}

/// Restores pre-dialog `Layer Style` and `Fill Opacity` when canceling the modal dialog.
pub fn handle_effects_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some((doc_id, lid, orig_fill, orig_fx)) = session.slot_mut::<PainterState>()?.active_effects_preview.take()
    else {
        return Ok(json!({ "restored": false }));
    };
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    if let Some(doc) = slot.active_doc_mut().filter(|d| d.id == doc_id)
        && let Some(layer) = doc.layer_mut(lid)
    {
        layer.fill_opacity = orig_fill;
        layer.effects = orig_fx;
        doc.touch();
        return Ok(json!({ "restored": true, "layer_id": lid }));
    }
    Ok(json!({ "restored": false }))
}

pub fn handle_layer_clear_effects(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = target_layer_id(doc, args)?;
    {
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        layer.effects = LayerEffects::default();
    }
    doc.touch();
    Ok(json!({ "layer_id": lid, "cleared": true }))
}

fn arg_f32(obj: &Value, key: &str, min: f32, max: f32) -> Option<f32> {
    obj.get(key)
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
        .map(|v| (v as f32).clamp(min, max))
}

fn arg_opacity(obj: &Value, key: &str) -> Option<f32> {
    arg_f32(obj, key, 0.0, 100.0).map(|v| if v > 1.0 { (v / 100.0).clamp(0.0, 1.0) } else { v.clamp(0.0, 1.0) })
}

fn patch_effects(fx: &mut LayerEffects, args: &Value) {
    if let Some(en) = args.get("enabled").and_then(Value::as_bool) {
        fx.enabled = en;
    }
    patch_drop_shadow(fx, args);
    patch_inner_shadow(fx, args);
    patch_stroke(fx, args);
    patch_color_overlay(fx, args);
    patch_gradient_overlay(fx, args);
    patch_outer_glow(fx, args);
    patch_inner_glow(fx, args);
    patch_bevel_emboss(fx, args);
    patch_blend_if(fx, args);
}

fn patch_inner_shadow(fx: &mut LayerEffects, args: &Value) {
    if let Some(is) = args.get("inner_shadow") {
        if let Some(v) = is.get("enabled").and_then(Value::as_bool) {
            fx.inner_shadow.enabled = v;
        }
        if let Some(c) = is.get("color").and_then(parse_rgba) {
            fx.inner_shadow.color = c;
        }
        if let Some(v) = arg_opacity(is, "opacity") {
            fx.inner_shadow.opacity = v;
        }
        if let Some(v) = arg_f32(is, "angle_deg", -180.0, 180.0) {
            fx.inner_shadow.angle_deg = v;
        }
        if let Some(v) = arg_f32(is, "distance", 0.0, 100.0) {
            fx.inner_shadow.distance = v;
        }
        if let Some(v) = arg_f32(is, "blur_radius", 0.0, 64.0) {
            fx.inner_shadow.blur_radius = v;
        }
    }
    if let Some(v) = args.get("is_enabled").and_then(Value::as_bool) {
        fx.inner_shadow.enabled = v;
    }
    if let Some(c) = args.get("is_color").and_then(parse_rgba) {
        fx.inner_shadow.color = c;
    }
    if let Some(v) = arg_opacity(args, "is_opacity") {
        fx.inner_shadow.opacity = v;
    }
    if let Some(v) = arg_f32(args, "is_angle", -180.0, 180.0) {
        fx.inner_shadow.angle_deg = v;
    }
    if let Some(v) = arg_f32(args, "is_distance", 0.0, 100.0) {
        fx.inner_shadow.distance = v;
    }
    if let Some(v) = arg_f32(args, "is_blur", 0.0, 64.0) {
        fx.inner_shadow.blur_radius = v;
    }
}

fn patch_inner_glow(fx: &mut LayerEffects, args: &Value) {
    if let Some(ig) = args.get("inner_glow") {
        if let Some(v) = ig.get("enabled").and_then(Value::as_bool) {
            fx.inner_glow.enabled = v;
        }
        if let Some(c) = ig.get("color").and_then(parse_rgba) {
            fx.inner_glow.color = c;
        }
        if let Some(v) = arg_opacity(ig, "opacity") {
            fx.inner_glow.opacity = v;
        }
        if let Some(v) = arg_f32(ig, "blur_radius", 0.0, 64.0) {
            fx.inner_glow.blur_radius = v;
        }
        if let Some(v) = arg_f32(ig, "choke", 0.0, 32.0) {
            fx.inner_glow.choke = v;
        }
    }
    if let Some(v) = args.get("ig_enabled").and_then(Value::as_bool) {
        fx.inner_glow.enabled = v;
    }
    if let Some(c) = args.get("ig_color").and_then(parse_rgba) {
        fx.inner_glow.color = c;
    }
    if let Some(v) = arg_opacity(args, "ig_opacity") {
        fx.inner_glow.opacity = v;
    }
    if let Some(v) = arg_f32(args, "ig_blur", 0.0, 64.0) {
        fx.inner_glow.blur_radius = v;
    }
    if let Some(v) = arg_f32(args, "ig_choke", 0.0, 32.0) {
        fx.inner_glow.choke = v;
    }
}

fn patch_gradient_overlay(fx: &mut LayerEffects, args: &Value) {
    if let Some(go) = args.get("gradient_overlay") {
        if let Some(v) = go.get("enabled").and_then(Value::as_bool) {
            fx.gradient_overlay.enabled = v;
        }
        if let Some(c) = go.get("start_color").and_then(parse_rgba) {
            fx.gradient_overlay.start_color = c;
        }
        if let Some(c) = go.get("end_color").and_then(parse_rgba) {
            fx.gradient_overlay.end_color = c;
        }
        if let Some(v) = arg_opacity(go, "opacity") {
            fx.gradient_overlay.opacity = v;
        }
        if let Some(v) = arg_f32(go, "angle_deg", -180.0, 180.0) {
            fx.gradient_overlay.angle_deg = v;
        }
    }
    if let Some(v) = args.get("go_enabled").and_then(Value::as_bool) {
        fx.gradient_overlay.enabled = v;
    }
    if let Some(c) = args.get("go_start_color").and_then(parse_rgba) {
        fx.gradient_overlay.start_color = c;
    }
    if let Some(c) = args.get("go_end_color").and_then(parse_rgba) {
        fx.gradient_overlay.end_color = c;
    }
    if let Some(v) = arg_opacity(args, "go_opacity") {
        fx.gradient_overlay.opacity = v;
    }
    if let Some(v) = arg_f32(args, "go_angle", -180.0, 180.0) {
        fx.gradient_overlay.angle_deg = v;
    }
}

fn patch_bevel_emboss(fx: &mut LayerEffects, args: &Value) {
    if let Some(bv) = args.get("bevel_emboss") {
        if let Some(v) = bv.get("enabled").and_then(Value::as_bool) {
            fx.bevel_emboss.enabled = v;
        }
        if let Some(v) = arg_f32(bv, "depth", 1.0, 500.0) {
            fx.bevel_emboss.depth = v;
        }
        if let Some(v) = arg_f32(bv, "size", 1.0, 32.0) {
            fx.bevel_emboss.size = v;
        }
        if let Some(v) = arg_f32(bv, "angle_deg", -180.0, 180.0) {
            fx.bevel_emboss.angle_deg = v;
        }
        if let Some(v) = arg_opacity(bv, "highlight_opacity") {
            fx.bevel_emboss.highlight_opacity = v;
        }
        if let Some(v) = arg_opacity(bv, "shadow_opacity") {
            fx.bevel_emboss.shadow_opacity = v;
        }
    }
    if let Some(v) = args.get("bv_enabled").and_then(Value::as_bool) {
        fx.bevel_emboss.enabled = v;
    }
    if let Some(v) = arg_f32(args, "bv_depth", 1.0, 500.0) {
        fx.bevel_emboss.depth = v;
    }
    if let Some(v) = arg_f32(args, "bv_size", 1.0, 32.0) {
        fx.bevel_emboss.size = v;
    }
    if let Some(v) = arg_f32(args, "bv_angle", -180.0, 180.0) {
        fx.bevel_emboss.angle_deg = v;
    }
    if let Some(v) = arg_opacity(args, "bv_hi_opacity") {
        fx.bevel_emboss.highlight_opacity = v;
    }
    if let Some(v) = arg_opacity(args, "bv_sh_opacity") {
        fx.bevel_emboss.shadow_opacity = v;
    }
}

fn patch_blend_if(fx: &mut LayerEffects, args: &Value) {
    if let Some(v) = arg_f32(args, "bif_this_black", 0.0, 255.0) {
        let u = v.round() as u8;
        fx.blend_if.this_black = [u, u];
    }
    if let Some(v) = arg_f32(args, "bif_this_white", 0.0, 255.0) {
        let u = v.round() as u8;
        fx.blend_if.this_white = [u, u];
    }
    if let Some(v) = arg_f32(args, "bif_under_black", 0.0, 255.0) {
        let u = v.round() as u8;
        fx.blend_if.under_black = [u, u];
    }
    if let Some(v) = arg_f32(args, "bif_under_white", 0.0, 255.0) {
        let u = v.round() as u8;
        fx.blend_if.under_white = [u, u];
    }
    if let Some(v) = args.get("bif_ch_r").and_then(Value::as_bool) {
        fx.blend_if.channel_mask[0] = v;
    }
    if let Some(v) = args.get("bif_ch_g").and_then(Value::as_bool) {
        fx.blend_if.channel_mask[1] = v;
    }
    if let Some(v) = args.get("bif_ch_b").and_then(Value::as_bool) {
        fx.blend_if.channel_mask[2] = v;
    }
}

fn patch_drop_shadow(fx: &mut LayerEffects, args: &Value) {
    if let Some(ds) = args.get("drop_shadow") {
        if let Some(v) = ds.get("enabled").and_then(Value::as_bool) {
            fx.drop_shadow.enabled = v;
        }
        if let Some(c) = ds.get("color").and_then(parse_rgba) {
            fx.drop_shadow.color = c;
        }
        if let Some(v) = arg_opacity(ds, "opacity") {
            fx.drop_shadow.opacity = v;
        }
        if let Some(v) = arg_f32(ds, "angle_deg", -180.0, 180.0) {
            fx.drop_shadow.angle_deg = v;
        }
        if let Some(v) = arg_f32(ds, "distance", 0.0, 100.0) {
            fx.drop_shadow.distance = v;
        }
        if let Some(v) = arg_f32(ds, "blur_radius", 0.0, 64.0) {
            fx.drop_shadow.blur_radius = v;
        }
        if let Some(b) = ds.get("blend").and_then(Value::as_str).and_then(BlendMode::parse) {
            fx.drop_shadow.blend = b;
        }
    }
    if let Some(v) = args.get("ds_enabled").and_then(Value::as_bool) {
        fx.drop_shadow.enabled = v;
    }
    if let Some(c) = args.get("ds_color").and_then(parse_rgba) {
        fx.drop_shadow.color = c;
    }
    if let Some(v) = arg_opacity(args, "ds_opacity") {
        fx.drop_shadow.opacity = v;
    }
    if let Some(v) = arg_f32(args, "ds_angle", -180.0, 180.0) {
        fx.drop_shadow.angle_deg = v;
    }
    if let Some(v) = arg_f32(args, "ds_distance", 0.0, 100.0) {
        fx.drop_shadow.distance = v;
    }
    if let Some(v) = arg_f32(args, "ds_blur", 0.0, 64.0) {
        fx.drop_shadow.blur_radius = v;
    }
}

fn patch_stroke(fx: &mut LayerEffects, args: &Value) {
    if let Some(st) = args.get("stroke") {
        if let Some(v) = st.get("enabled").and_then(Value::as_bool) {
            fx.stroke.enabled = v;
        }
        if let Some(c) = st.get("color").and_then(parse_rgba) {
            fx.stroke.color = c;
        }
        if let Some(v) = arg_opacity(st, "opacity") {
            fx.stroke.opacity = v;
        }
        if let Some(v) = arg_f32(st, "size", 1.0, 64.0) {
            fx.stroke.size = v;
        }
        if let Some(p) = st.get("position").and_then(Value::as_str).and_then(StrokePosition::parse) {
            fx.stroke.position = p;
        }
        if let Some(b) = st.get("blend").and_then(Value::as_str).and_then(BlendMode::parse) {
            fx.stroke.blend = b;
        }
    }
    if let Some(v) = args.get("st_enabled").and_then(Value::as_bool) {
        fx.stroke.enabled = v;
    }
    if let Some(c) = args.get("st_color").and_then(parse_rgba) {
        fx.stroke.color = c;
    }
    if let Some(v) = arg_opacity(args, "st_opacity") {
        fx.stroke.opacity = v;
    }
    if let Some(v) = arg_f32(args, "st_size", 1.0, 64.0) {
        fx.stroke.size = v;
    }
    if let Some(p) = args.get("st_position").and_then(Value::as_str).and_then(StrokePosition::parse) {
        fx.stroke.position = p;
    }
}

fn patch_color_overlay(fx: &mut LayerEffects, args: &Value) {
    if let Some(co) = args.get("color_overlay") {
        if let Some(v) = co.get("enabled").and_then(Value::as_bool) {
            fx.color_overlay.enabled = v;
        }
        if let Some(c) = co.get("color").and_then(parse_rgba) {
            fx.color_overlay.color = c;
        }
        if let Some(v) = arg_opacity(co, "opacity") {
            fx.color_overlay.opacity = v;
        }
        if let Some(b) = co.get("blend").and_then(Value::as_str).and_then(BlendMode::parse) {
            fx.color_overlay.blend = b;
        }
    }
    if let Some(v) = args.get("co_enabled").and_then(Value::as_bool) {
        fx.color_overlay.enabled = v;
    }
    if let Some(c) = args.get("co_color").and_then(parse_rgba) {
        fx.color_overlay.color = c;
    }
    if let Some(v) = arg_opacity(args, "co_opacity") {
        fx.color_overlay.opacity = v;
    }
}

fn patch_outer_glow(fx: &mut LayerEffects, args: &Value) {
    if let Some(og) = args.get("outer_glow") {
        if let Some(v) = og.get("enabled").and_then(Value::as_bool) {
            fx.outer_glow.enabled = v;
        }
        if let Some(c) = og.get("color").and_then(parse_rgba) {
            fx.outer_glow.color = c;
        }
        if let Some(v) = arg_opacity(og, "opacity") {
            fx.outer_glow.opacity = v;
        }
        if let Some(v) = arg_f32(og, "blur_radius", 0.0, 64.0) {
            fx.outer_glow.blur_radius = v;
        }
        if let Some(v) = arg_f32(og, "spread", 0.0, 32.0) {
            fx.outer_glow.spread = v;
        }
        if let Some(b) = og.get("blend").and_then(Value::as_str).and_then(BlendMode::parse) {
            fx.outer_glow.blend = b;
        }
    }
    if let Some(v) = args.get("og_enabled").and_then(Value::as_bool) {
        fx.outer_glow.enabled = v;
    }
    if let Some(c) = args.get("og_color").and_then(parse_rgba) {
        fx.outer_glow.color = c;
    }
    if let Some(v) = arg_opacity(args, "og_opacity") {
        fx.outer_glow.opacity = v;
    }
    if let Some(v) = arg_f32(args, "og_blur", 0.0, 64.0) {
        fx.outer_glow.blur_radius = v;
    }
    if let Some(v) = arg_f32(args, "og_spread", 0.0, 32.0) {
        fx.outer_glow.spread = v;
    }
}

fn hex_of(c: Rgba8) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn toggle_spec(key: &str, label: &str, label_key: &str) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Toggle,
        disabled: false,
    }
}

fn num_spec(key: &str, label: &str, label_key: &str, min: f64, max: f64, step: f64) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Number { min, max, step },
        disabled: false,
    }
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

/// Opens the tabbed `Layer Style...` modal dialog with Live Preview for the active layer.
pub fn handle_effects_dialog_open(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_effects_cancel(session, &json!({}));
    let (doc_id, lid, fill_opacity, fx) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(no_doc)?;
        let lid = target_layer_id(doc, args)?;
        let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        (doc.id, lid, layer.fill_opacity, layer.effects)
    };
    session.slot_mut::<PainterState>()?.active_effects_preview = Some((doc_id, lid, fill_opacity, fx));

    let mut initial = Map::new();
    initial.insert("fill_opacity".to_string(), json!((fill_opacity * 100.0).round()));
    initial.insert("bif_this_black".to_string(), json!(fx.blend_if.this_black[0]));
    initial.insert("bif_this_white".to_string(), json!(fx.blend_if.this_white[0]));
    initial.insert("bif_under_black".to_string(), json!(fx.blend_if.under_black[0]));
    initial.insert("bif_under_white".to_string(), json!(fx.blend_if.under_white[0]));
    initial.insert("bif_ch_r".to_string(), json!(fx.blend_if.channel_mask[0]));
    initial.insert("bif_ch_g".to_string(), json!(fx.blend_if.channel_mask[1]));
    initial.insert("bif_ch_b".to_string(), json!(fx.blend_if.channel_mask[2]));

    initial.insert("ds_enabled".to_string(), json!(fx.drop_shadow.enabled));
    initial.insert("ds_color".to_string(), json!(hex_of(fx.drop_shadow.color)));
    initial.insert("ds_opacity".to_string(), json!((fx.drop_shadow.opacity * 100.0).round()));
    initial.insert("ds_angle".to_string(), json!(fx.drop_shadow.angle_deg.round()));
    initial.insert("ds_distance".to_string(), json!(fx.drop_shadow.distance.round()));
    initial.insert("ds_blur".to_string(), json!(fx.drop_shadow.blur_radius.round()));

    initial.insert("is_enabled".to_string(), json!(fx.inner_shadow.enabled));
    initial.insert("is_color".to_string(), json!(hex_of(fx.inner_shadow.color)));
    initial.insert("is_opacity".to_string(), json!((fx.inner_shadow.opacity * 100.0).round()));
    initial.insert("is_angle".to_string(), json!(fx.inner_shadow.angle_deg.round()));
    initial.insert("is_distance".to_string(), json!(fx.inner_shadow.distance.round()));
    initial.insert("is_blur".to_string(), json!(fx.inner_shadow.blur_radius.round()));

    initial.insert("st_enabled".to_string(), json!(fx.stroke.enabled));
    initial.insert("st_color".to_string(), json!(hex_of(fx.stroke.color)));
    initial.insert("st_opacity".to_string(), json!((fx.stroke.opacity * 100.0).round()));
    initial.insert("st_size".to_string(), json!(fx.stroke.size.round()));
    initial.insert("st_position".to_string(), json!(fx.stroke.position.key()));

    initial.insert("co_enabled".to_string(), json!(fx.color_overlay.enabled));
    initial.insert("co_color".to_string(), json!(hex_of(fx.color_overlay.color)));
    initial.insert("co_opacity".to_string(), json!((fx.color_overlay.opacity * 100.0).round()));

    initial.insert("go_enabled".to_string(), json!(fx.gradient_overlay.enabled));
    initial.insert("go_start_color".to_string(), json!(hex_of(fx.gradient_overlay.start_color)));
    initial.insert("go_end_color".to_string(), json!(hex_of(fx.gradient_overlay.end_color)));
    initial.insert("go_opacity".to_string(), json!((fx.gradient_overlay.opacity * 100.0).round()));
    initial.insert("go_angle".to_string(), json!(fx.gradient_overlay.angle_deg.round()));

    initial.insert("og_enabled".to_string(), json!(fx.outer_glow.enabled));
    initial.insert("og_color".to_string(), json!(hex_of(fx.outer_glow.color)));
    initial.insert("og_opacity".to_string(), json!((fx.outer_glow.opacity * 100.0).round()));
    initial.insert("og_blur".to_string(), json!(fx.outer_glow.blur_radius.round()));
    initial.insert("og_spread".to_string(), json!(fx.outer_glow.spread.round()));

    initial.insert("ig_enabled".to_string(), json!(fx.inner_glow.enabled));
    initial.insert("ig_color".to_string(), json!(hex_of(fx.inner_glow.color)));
    initial.insert("ig_opacity".to_string(), json!((fx.inner_glow.opacity * 100.0).round()));
    initial.insert("ig_blur".to_string(), json!(fx.inner_glow.blur_radius.round()));
    initial.insert("ig_choke".to_string(), json!(fx.inner_glow.choke.round()));

    initial.insert("bv_enabled".to_string(), json!(fx.bevel_emboss.enabled));
    initial.insert("bv_depth".to_string(), json!(fx.bevel_emboss.depth.round()));
    initial.insert("bv_size".to_string(), json!(fx.bevel_emboss.size.round()));
    initial.insert("bv_angle".to_string(), json!(fx.bevel_emboss.angle_deg.round()));
    initial.insert("bv_hi_opacity".to_string(), json!((fx.bevel_emboss.highlight_opacity * 100.0).round()));
    initial.insert("bv_sh_opacity".to_string(), json!((fx.bevel_emboss.shadow_opacity * 100.0).round()));

    let tabs = vec![
        DialogTabSpec {
            id: "blending".to_string(),
            label: "Blending".to_string(),
            label_key: Some("painter.fx.blending".to_string()),
            fields: vec![
                "fill_opacity".into(),
                "bif_this_black".into(),
                "bif_this_white".into(),
                "bif_under_black".into(),
                "bif_under_white".into(),
                "bif_ch_r".into(),
                "bif_ch_g".into(),
                "bif_ch_b".into(),
            ],
        },
        DialogTabSpec {
            id: "drop_shadow".to_string(),
            label: "Drop Shadow".to_string(),
            label_key: Some("painter.fx.drop_shadow".to_string()),
            fields: vec![
                "ds_enabled".into(),
                "ds_color".into(),
                "ds_opacity".into(),
                "ds_angle".into(),
                "ds_distance".into(),
                "ds_blur".into(),
            ],
        },
        DialogTabSpec {
            id: "inner_shadow".to_string(),
            label: "Inner Shadow".to_string(),
            label_key: Some("painter.fx.inner_shadow".to_string()),
            fields: vec![
                "is_enabled".into(),
                "is_color".into(),
                "is_opacity".into(),
                "is_angle".into(),
                "is_distance".into(),
                "is_blur".into(),
            ],
        },
        DialogTabSpec {
            id: "stroke".to_string(),
            label: "Stroke".to_string(),
            label_key: Some("painter.fx.stroke".to_string()),
            fields: vec![
                "st_enabled".into(),
                "st_color".into(),
                "st_opacity".into(),
                "st_size".into(),
                "st_position".into(),
            ],
        },
        DialogTabSpec {
            id: "color_overlay".to_string(),
            label: "Color Overlay".to_string(),
            label_key: Some("painter.fx.color_overlay".to_string()),
            fields: vec!["co_enabled".into(), "co_color".into(), "co_opacity".into()],
        },
        DialogTabSpec {
            id: "gradient_overlay".to_string(),
            label: "Gradient Overlay".to_string(),
            label_key: Some("painter.fx.gradient_overlay".to_string()),
            fields: vec![
                "go_enabled".into(),
                "go_start_color".into(),
                "go_end_color".into(),
                "go_opacity".into(),
                "go_angle".into(),
            ],
        },
        DialogTabSpec {
            id: "outer_glow".to_string(),
            label: "Outer Glow".to_string(),
            label_key: Some("painter.fx.outer_glow".to_string()),
            fields: vec![
                "og_enabled".into(),
                "og_color".into(),
                "og_opacity".into(),
                "og_blur".into(),
                "og_spread".into(),
            ],
        },
        DialogTabSpec {
            id: "inner_glow".to_string(),
            label: "Inner Glow".to_string(),
            label_key: Some("painter.fx.inner_glow".to_string()),
            fields: vec![
                "ig_enabled".into(),
                "ig_color".into(),
                "ig_opacity".into(),
                "ig_blur".into(),
                "ig_choke".into(),
            ],
        },
        DialogTabSpec {
            id: "bevel_emboss".to_string(),
            label: "Bevel & Emboss".to_string(),
            label_key: Some("painter.fx.bevel_emboss".to_string()),
            fields: vec![
                "bv_enabled".into(),
                "bv_depth".into(),
                "bv_size".into(),
                "bv_angle".into(),
                "bv_hi_opacity".into(),
                "bv_sh_opacity".into(),
            ],
        },
    ];

    let fields = vec![
        num_spec("fill_opacity", "Fill Opacity (%)", "painter.fx.fill_opacity", 0.0, 100.0, 1.0),
        num_spec("bif_this_black", "This Layer Black", "painter.fx.this_black", 0.0, 255.0, 1.0),
        num_spec("bif_this_white", "This Layer White", "painter.fx.this_white", 0.0, 255.0, 1.0),
        num_spec("bif_under_black", "Underlying Black", "painter.fx.under_black", 0.0, 255.0, 1.0),
        num_spec("bif_under_white", "Underlying White", "painter.fx.under_white", 0.0, 255.0, 1.0),
        toggle_spec("bif_ch_r", "Channel R", "painter.fx.channel_r"),
        toggle_spec("bif_ch_g", "Channel G", "painter.fx.channel_g"),
        toggle_spec("bif_ch_b", "Channel B", "painter.fx.channel_b"),
        toggle_spec("ds_enabled", "Enable Drop Shadow", "painter.fx.enable"),
        text_spec("ds_color", "Color (#RRGGBB)", "painter.fx.color"),
        num_spec("ds_opacity", "Opacity (%)", "painter.options.opacity", 0.0, 100.0, 1.0),
        num_spec("ds_angle", "Angle (°)", "painter.fx.angle", -180.0, 180.0, 5.0),
        num_spec("ds_distance", "Distance (px)", "painter.fx.distance", 0.0, 100.0, 1.0),
        num_spec("ds_blur", "Blur (px)", "painter.fx.blur", 0.0, 64.0, 1.0),
        toggle_spec("is_enabled", "Enable Inner Shadow", "painter.fx.enable"),
        text_spec("is_color", "Color (#RRGGBB)", "painter.fx.color"),
        num_spec("is_opacity", "Opacity (%)", "painter.options.opacity", 0.0, 100.0, 1.0),
        num_spec("is_angle", "Angle (°)", "painter.fx.angle", -180.0, 180.0, 5.0),
        num_spec("is_distance", "Distance (px)", "painter.fx.distance", 0.0, 100.0, 1.0),
        num_spec("is_blur", "Blur (px)", "painter.fx.blur", 0.0, 64.0, 1.0),
        toggle_spec("st_enabled", "Enable Stroke", "painter.fx.enable"),
        text_spec("st_color", "Color (#RRGGBB)", "painter.fx.color"),
        num_spec("st_opacity", "Opacity (%)", "painter.options.opacity", 0.0, 100.0, 1.0),
        num_spec("st_size", "Size (px)", "painter.options.size", 1.0, 64.0, 1.0),
        DialogFieldSpec {
            key: "st_position".to_string(),
            label: "Position".to_string(),
            label_key: Some("painter.fx.position".to_string()),
            kind: DialogFieldKind::LocalizedSelect {
                options: vec![
                    DialogChoice { value: "outside".into(), label: "painter.edit.stroke.outside".into() },
                    DialogChoice { value: "inside".into(), label: "painter.edit.stroke.inside".into() },
                    DialogChoice { value: "center".into(), label: "painter.edit.stroke.center".into() },
                ],
            },
            disabled: false,
        },
        toggle_spec("co_enabled", "Enable Color Overlay", "painter.fx.enable"),
        text_spec("co_color", "Color (#RRGGBB)", "painter.fx.color"),
        num_spec("co_opacity", "Opacity (%)", "painter.options.opacity", 0.0, 100.0, 1.0),
        toggle_spec("go_enabled", "Enable Gradient Overlay", "painter.fx.enable"),
        text_spec("go_start_color", "Start Color", "painter.fx.start_color"),
        text_spec("go_end_color", "End Color", "painter.fx.end_color"),
        num_spec("go_opacity", "Opacity (%)", "painter.options.opacity", 0.0, 100.0, 1.0),
        num_spec("go_angle", "Angle (°)", "painter.fx.angle", -180.0, 180.0, 5.0),
        toggle_spec("og_enabled", "Enable Outer Glow", "painter.fx.enable"),
        text_spec("og_color", "Color (#RRGGBB)", "painter.fx.color"),
        num_spec("og_opacity", "Opacity (%)", "painter.options.opacity", 0.0, 100.0, 1.0),
        num_spec("og_blur", "Blur (px)", "painter.fx.blur", 0.0, 64.0, 1.0),
        num_spec("og_spread", "Spread (px)", "painter.fx.spread", 0.0, 32.0, 1.0),
        toggle_spec("ig_enabled", "Enable Inner Glow", "painter.fx.enable"),
        text_spec("ig_color", "Color (#RRGGBB)", "painter.fx.color"),
        num_spec("ig_opacity", "Opacity (%)", "painter.options.opacity", 0.0, 100.0, 1.0),
        num_spec("ig_blur", "Blur (px)", "painter.fx.blur", 0.0, 64.0, 1.0),
        num_spec("ig_choke", "Choke (px)", "painter.fx.choke", 0.0, 32.0, 1.0),
        toggle_spec("bv_enabled", "Enable Bevel & Emboss", "painter.fx.enable"),
        num_spec("bv_depth", "Depth (%)", "painter.fx.depth", 1.0, 500.0, 5.0),
        num_spec("bv_size", "Size (px)", "painter.options.size", 1.0, 32.0, 1.0),
        num_spec("bv_angle", "Angle (°)", "painter.fx.angle", -180.0, 180.0, 5.0),
        num_spec("bv_hi_opacity", "Highlight (%)", "painter.fx.highlight_opacity", 0.0, 100.0, 1.0),
        num_spec("bv_sh_opacity", "Shadow (%)", "painter.fx.shadow_opacity", 0.0, 100.0, 1.0),
    ];

    let buttons = vec![
        DialogButton {
            id: "cancel".to_string(),
            label: "Cancel".to_string(),
            label_key: Some("ui.button.cancel".to_string()),
            command_id: "ui.dialog.cancel".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "confirm".to_string(),
            label: "Apply".to_string(),
            label_key: Some("ui.button.apply".to_string()),
            command_id: "painter.layer.setEffects".to_string(),
            params: json!({ "id": lid }),
            use_dialog_fields: true,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
    ];

    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.layer_style",
            "title": "Layer Style",
            "title_key": "painter.menu.layer.style",
            "confirm_command": "painter.layer.setEffects",
            "preview_command": "painter.effects.preview",
            "cancel_command": "painter.effects.cancel",
            "show_live_preview": true,
            "live_preview": true,
            "fields": Value::Object(initial),
            "field_specs": fields,
            "tabs": tabs,
            "active_tab": "drop_shadow",
            "buttons": buttons,
        }),
    ))?;

    Ok(json!({ "dialog": "painter.layer_style", "layer_id": lid }))
}
