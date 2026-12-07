//! Command handlers for interactive Free Transform (`Ctrl+T`) sessions (`L2`, zero GUI).

use photon_cz_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot, normalize_deg};
use crate::geom::PixelRect;
use crate::surface::TiledSurface;
use crate::tools::PainterState;
use crate::transform::{
    ActiveTransformSession, TransformParams, TransformResample, TransformTarget, composite_over_surface,
    compute_surface_bounds, compute_text_bounds, compute_vector_bounds, transform_selection_mask, transform_surface,
    transform_text_data, transform_vector_data,
};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn num_arg(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
}

fn transform_summary(sess: &ActiveTransformSession) -> Value {
    let corners = sess.transformed_corners();
    json!({
        "doc_id": sess.doc_id,
        "target": sess.target.kind().as_str(),
        "layer_id": sess.target.layer_id(),
        "src_bounds": sess.src_bounds,
        "corners": corners,
        "params": sess.params,
    })
}

fn apply_transform_to_doc(session: &mut Session, sess: &ActiveTransformSession) -> Result<()> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let fonts_loaded = docs.fonts.system_loaded;
    let doc = docs
        .active_doc_mut()
        .filter(|d| d.id == sess.doc_id)
        .ok_or_else(|| EngineError::Failed("transform document closed".to_string()))?;
    let doc_size = doc.size;
    let doc_bounds = PixelRect::from_size(doc_size);
    let dpi = doc.dpi;
    let affine = sess.params.to_affine();

    match &sess.target {
        TransformTarget::RasterLayer { layer_id, base } => {
            let next = if sess.params.is_identity() {
                base.clone()
            } else {
                transform_surface(base, sess.src_bounds, affine, doc_bounds, sess.params.resample)
            };
            let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
            layer.kind = LayerKind::Raster(next);
        }
        TransformTarget::RasterSelection { layer_id, start_surface, cleared_base, floating, start_selection } => {
            let (next_surf, next_sel) = if sess.params.is_identity() {
                (start_surface.clone(), start_selection.clone())
            } else {
                let warped = transform_surface(floating, sess.src_bounds, affine, doc_bounds, sess.params.resample);
                let composed = composite_over_surface(cleared_base, &warped);
                let sel =
                    transform_selection_mask(start_selection, sess.src_bounds, affine, doc_size, sess.params.resample);
                (composed, sel)
            };
            let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
            layer.kind = LayerKind::Raster(next_surf);
            doc.selection = (!next_sel.is_empty()).then_some(next_sel);
        }
        TransformTarget::VectorLayer { layer_id, base } => {
            let next =
                if sess.params.is_identity() { base.clone() } else { transform_vector_data(base, affine, doc_bounds) };
            let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
            layer.kind = LayerKind::Vector(next);
        }
        TransformTarget::TextLayer { layer_id, base } => {
            let next = if sess.params.is_identity() {
                base.clone()
            } else {
                transform_text_data(base, &sess.params, sess.src_bounds, doc_bounds, dpi, fonts_loaded)
            };
            let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
            layer.kind = LayerKind::Text(next);
        }
        TransformTarget::SelectionOnly { base } => {
            let next_sel = if sess.params.is_identity() {
                base.clone()
            } else {
                transform_selection_mask(base, sess.src_bounds, affine, doc_size, sess.params.resample)
            };
            doc.selection = (!next_sel.is_empty()).then_some(next_sel);
        }
    }
    doc.touch();
    Ok(())
}

fn restore_transform_target(session: &mut Session, sess: ActiveTransformSession) -> bool {
    let Ok(docs) = session.slot_mut::<PainterDocumentSlot>() else {
        return false;
    };
    let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id) else {
        return false;
    };
    match sess.target {
        TransformTarget::RasterLayer { layer_id, base } => {
            if let Some(layer) = doc.layer_mut(layer_id) {
                layer.kind = LayerKind::Raster(base);
            }
        }
        TransformTarget::RasterSelection { layer_id, start_surface, start_selection, .. } => {
            if let Some(layer) = doc.layer_mut(layer_id) {
                layer.kind = LayerKind::Raster(start_surface);
            }
            doc.selection = Some(start_selection);
        }
        TransformTarget::VectorLayer { layer_id, base } => {
            if let Some(layer) = doc.layer_mut(layer_id) {
                layer.kind = LayerKind::Vector(base);
            }
        }
        TransformTarget::TextLayer { layer_id, base } => {
            if let Some(layer) = doc.layer_mut(layer_id) {
                layer.kind = LayerKind::Text(base);
            }
        }
        TransformTarget::SelectionOnly { base } => {
            doc.selection = Some(base);
        }
    }
    doc.touch();
    true
}

fn build_transform_session(session: &Session, args: &Value) -> Result<ActiveTransformSession> {
    let target_mode = args.get("target").and_then(Value::as_str).unwrap_or("layer").trim().to_ascii_lowercase();
    let resample = args
        .get("resample")
        .and_then(Value::as_str)
        .and_then(TransformResample::from_id)
        .unwrap_or(TransformResample::Bilinear);

    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let full_bounds = [0.0, 0.0, f64::from(doc.size.width.max(1)), f64::from(doc.size.height.max(1))];

    let (target, src_bounds) = if target_mode == "selection" {
        let sel = doc
            .selection
            .as_ref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| EngineError::Failed("no active selection to transform".to_string()))?;
        let rect = sel.bounds().ok_or_else(|| EngineError::Failed("empty selection bounds".to_string()))?;
        let bounds = [f64::from(rect.x0), f64::from(rect.y0), f64::from(rect.x1), f64::from(rect.y1)];
        (TransformTarget::SelectionOnly { base: sel.clone() }, bounds)
    } else {
        let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        match &layer.kind {
            LayerKind::Raster(surf) => {
                if let Some(sel) = doc.selection.as_ref().filter(|s| !s.is_empty())
                    && let Some(rect) = sel.bounds()
                {
                    let rgba = surf.copy_rect_rgba8(rect, Some(sel));
                    let floating =
                        TiledSurface::from_rgba8_offset(rect.x0, rect.y0, rect.width(), rect.height(), &rgba);
                    let mut cleared_base = surf.clone();
                    let _ = cleared_base.clear_masked(rect, Some(sel));
                    let bounds = [f64::from(rect.x0), f64::from(rect.y0), f64::from(rect.x1), f64::from(rect.y1)];
                    (
                        TransformTarget::RasterSelection {
                            layer_id,
                            start_surface: surf.clone(),
                            cleared_base,
                            floating,
                            start_selection: sel.clone(),
                        },
                        bounds,
                    )
                } else {
                    let bounds = compute_surface_bounds(surf).unwrap_or(full_bounds);
                    (TransformTarget::RasterLayer { layer_id, base: surf.clone() }, bounds)
                }
            }
            LayerKind::Vector(vec_data) => {
                let bounds = compute_vector_bounds(vec_data).unwrap_or(full_bounds);
                (TransformTarget::VectorLayer { layer_id, base: vec_data.clone() }, bounds)
            }
            LayerKind::Text(text_data) => {
                let bounds = compute_text_bounds(text_data);
                (TransformTarget::TextLayer { layer_id, base: text_data.clone() }, bounds)
            }
            other => {
                return Err(EngineError::Failed(format!(
                    "layer `{}` ({}) cannot be transformed",
                    layer.name,
                    other.kind_name()
                )));
            }
        }
    };

    let pivot = [(src_bounds[0] + src_bounds[2]) * 0.5, (src_bounds[1] + src_bounds[3]) * 0.5];
    let mut params = TransformParams::identity(pivot);
    params.resample = resample;
    Ok(ActiveTransformSession { doc_id: doc.id, target, src_bounds, params })
}

/// Begins a live Free Transform (`Ctrl+T`) session on the active layer or selection.
pub fn handle_transform_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_transform_cancel(session, &json!({}));
    let sess = build_transform_session(session, args)?;
    let summary = transform_summary(&sess);
    session.slot_mut::<PainterState>()?.active_transform = Some(sess);
    Ok(summary)
}

/// Updates live Free Transform parameters (`tx`, `ty`, `scale_x`, `scale_y`, `rotation_deg`, `skew_x_deg`, `skew_y_deg`, `pivot`, `resample`).
pub fn handle_transform_update(session: &mut Session, args: &Value) -> Result<Value> {
    let mut sess = session
        .slot_mut::<PainterState>()?
        .active_transform
        .take()
        .ok_or_else(|| EngineError::Failed("no active transform session".to_string()))?;

    apply_param_updates(&mut sess, args);
    let summary = transform_summary(&sess);
    let apply_res = apply_transform_to_doc(session, &sess);
    session.slot_mut::<PainterState>()?.active_transform = Some(sess);
    apply_res?;
    Ok(summary)
}

fn apply_param_updates(sess: &mut ActiveTransformSession, args: &Value) {
    if args.get("reset").and_then(Value::as_bool).unwrap_or(false) {
        let center = [(sess.src_bounds[0] + sess.src_bounds[2]) * 0.5, (sess.src_bounds[1] + sess.src_bounds[3]) * 0.5];
        let resample = sess.params.resample;
        sess.params = TransformParams::identity(center);
        sess.params.resample = resample;
        return;
    }
    if let Some(v) = num_arg(args, "tx") {
        sess.params.tx = v;
    } else if let Some(dv) = num_arg(args, "delta_tx") {
        sess.params.tx += dv;
    }
    if let Some(v) = num_arg(args, "ty") {
        sess.params.ty = v;
    } else if let Some(dv) = num_arg(args, "delta_ty") {
        sess.params.ty += dv;
    }
    if let Some(v) = num_arg(args, "scale_x") {
        sess.params.scale_x = v.clamp(0.01, 100.0);
    }
    if let Some(v) = num_arg(args, "scale_y") {
        sess.params.scale_y = v.clamp(0.01, 100.0);
    }
    if let Some(v) = num_arg(args, "rotation_deg") {
        sess.params.rotation_deg = f64::from(normalize_deg(v as f32));
    } else if let Some(dv) = num_arg(args, "delta_rotation_deg") {
        sess.params.rotation_deg = f64::from(normalize_deg((sess.params.rotation_deg + dv) as f32));
    }
    if let Some(v) = num_arg(args, "skew_x_deg") {
        sess.params.skew_x_deg = v.clamp(-85.0, 85.0);
    }
    if let Some(v) = num_arg(args, "skew_y_deg") {
        sess.params.skew_y_deg = v.clamp(-85.0, 85.0);
    }
    if let Some(b) = args.get("flip_h").and_then(Value::as_bool) {
        sess.params.flip_h = b;
    }
    if let Some(b) = args.get("flip_v").and_then(Value::as_bool) {
        sess.params.flip_v = b;
    }
    if let Some(arr) = args.get("pivot").and_then(Value::as_array)
        && let (Some(px), Some(py)) = (arr.first().and_then(Value::as_f64), arr.get(1).and_then(Value::as_f64))
    {
        sess.params.pivot = [px, py];
    }
    if let Some(px) = num_arg(args, "pivot_x") {
        sess.params.pivot[0] = px;
    }
    if let Some(py) = num_arg(args, "pivot_y") {
        sess.params.pivot[1] = py;
    }
    if let Some(r) = args.get("resample").and_then(Value::as_str).and_then(TransformResample::from_id) {
        sess.params.resample = r;
    }
}

/// Flips the active Free Transform horizontally or vertically around its pivot.
pub fn handle_transform_flip(session: &mut Session, args: &Value) -> Result<Value> {
    let axis = args
        .get("axis")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.transform.flip", "missing `axis` (`horizontal` or `vertical`)"))?
        .trim()
        .to_ascii_lowercase();

    let mut sess = session
        .slot_mut::<PainterState>()?
        .active_transform
        .take()
        .ok_or_else(|| EngineError::Failed("no active transform session".to_string()))?;

    match axis.as_str() {
        "horizontal" | "h" | "x" => sess.params.flip_h = !sess.params.flip_h,
        "vertical" | "v" | "y" => sess.params.flip_v = !sess.params.flip_v,
        other => {
            session.slot_mut::<PainterState>()?.active_transform = Some(sess);
            return Err(invalid("painter.transform.flip", format!("unsupported flip axis `{other}`")));
        }
    }

    let summary = transform_summary(&sess);
    let apply_res = apply_transform_to_doc(session, &sess);
    session.slot_mut::<PainterState>()?.active_transform = Some(sess);
    apply_res?;
    Ok(summary)
}

/// Commits the active Free Transform session as 1 atomic Undo step.
pub fn handle_transform_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let mut sess = session
        .slot_mut::<PainterState>()?
        .active_transform
        .take()
        .ok_or_else(|| EngineError::Failed("no active transform session to commit".to_string()))?;

    if let Some(r) = args.get("resample").and_then(Value::as_str).and_then(TransformResample::from_id) {
        sess.params.resample = r;
    }
    apply_transform_to_doc(session, &sess)?;
    let mut summary = transform_summary(&sess);
    if let Some(obj) = summary.as_object_mut() {
        obj.insert("committed".to_string(), json!(true));
    }
    Ok(summary)
}

/// Cancels the active Free Transform session and restores the pristine pre-transform pixels/vector/text/selection.
pub fn handle_transform_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(sess) = session.slot_mut::<PainterState>()?.active_transform.take() else {
        return Ok(json!({ "cancelled": false }));
    };
    let restored = restore_transform_target(session, sess);
    Ok(json!({ "cancelled": restored }))
}
