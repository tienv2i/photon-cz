//! Command handlers for interactive Free Transform (`Ctrl+T`) sessions (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot, normalize_deg};
use crate::geom::PixelRect;
use crate::surface::TiledSurface;
use crate::tools::PainterState;
use crate::transform::{
    ActiveTransformSession, TransformAnchor, TransformMode, TransformParams, TransformResample, TransformTarget,
    WarpMesh, WarpStyle, apply_affine, composite_over_surface, compute_surface_bounds, compute_text_bounds,
    compute_vector_bounds, is_valid_convex_quad, src_to_uv, transform_selection_mask_warped, transform_surface_warped,
    transform_text_data, transform_vector_data_warped,
};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn num_arg(args: &Value, key: &str) -> Option<f64> {
    args.get(key)
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
        .filter(|v| v.is_finite())
}

fn transform_summary(sess: &ActiveTransformSession) -> Value {
    json!({
        "doc_id": sess.doc_id,
        "target": sess.target.kind().as_str(),
        "layer_id": sess.target.layer_id(),
        "src_bounds": sess.src_bounds,
        "corners": sess.transformed_corners(),
        "handles": sess.transformed_handles(),
        "mode": sess.params.mode.id(),
        "anchor": sess.params.anchor.id(),
        "deferred": sess.deferred,
        "is_projective": sess.params.is_projective(sess.src_bounds),
        "has_warp": sess.params.has_warp(),
        "warp_world_points": sess.warp_world_points(),
        "params": sess.params,
    })
}

fn touch_transform_doc(session: &mut Session, doc_id: u64) -> Result<()> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs
        .active_doc_mut()
        .filter(|d| d.id == doc_id)
        .ok_or_else(|| EngineError::Failed("transform document closed".to_string()))?;
    doc.touch();
    Ok(())
}

const TRANSFORM_DIRTY_PAD: i32 = 4;

fn transform_dirty_pad(sess: &ActiveTransformSession) -> i32 {
    let vector_extra = match &sess.target {
        TransformTarget::VectorLayer { base, .. } => {
            base.stroke.as_ref().map_or(0, |s| (s.width * 0.6).ceil() as i32 + 2)
        }
        _ => 0,
    };
    TRANSFORM_DIRTY_PAD + vector_extra
}

fn apply_transform_to_doc(session: &mut Session, sess: &mut ActiveTransformSession, interactive: bool) -> Result<()> {
    let matrix =
        sess.effective_matrix().ok_or_else(|| invalid("painter.transform", "degenerate or concave transform quad"))?;
    let resample = if interactive && sess.params.resample == TransformResample::Bicubic {
        TransformResample::Bilinear
    } else {
        sess.params.resample
    };
    let (doc_id, rev, doc_bounds) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let fonts_loaded = docs.fonts.system_loaded;
        let doc = docs
            .active_doc_mut()
            .filter(|d| d.id == sess.doc_id)
            .ok_or_else(|| EngineError::Failed("transform document closed".to_string()))?;
        let doc_size = doc.size;
        let doc_bounds = PixelRect::from_size(doc_size);
        let dpi = doc.dpi;

        match &sess.target {
            TransformTarget::RasterLayer { layer_id, base } => {
                let next = if sess.params.is_identity() {
                    base.clone()
                } else {
                    transform_surface_warped(
                        base,
                        sess.src_bounds,
                        matrix,
                        sess.params.warp_mesh.as_ref(),
                        doc_bounds,
                        resample,
                    )
                };
                let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
                layer.kind = LayerKind::Raster(next);
            }
            TransformTarget::RasterSelection { layer_id, start_surface, cleared_base, floating, start_selection } => {
                let (next_surf, next_sel) = if sess.params.is_identity() {
                    (start_surface.clone(), start_selection.clone())
                } else {
                    let warp = sess.params.warp_mesh.as_ref();
                    let warped =
                        transform_surface_warped(floating, sess.src_bounds, matrix, warp, doc_bounds, resample);
                    let composed = composite_over_surface(cleared_base, &warped);
                    let sel = transform_selection_mask_warped(
                        start_selection,
                        sess.src_bounds,
                        matrix,
                        warp,
                        doc_size,
                        resample,
                    );
                    (composed, sel)
                };
                let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
                layer.kind = LayerKind::Raster(next_surf);
                doc.selection = (!next_sel.is_empty()).then_some(next_sel);
            }
            TransformTarget::VectorLayer { layer_id, base } => {
                let next = if sess.params.is_identity() {
                    base.clone()
                } else {
                    transform_vector_data_warped(
                        base,
                        sess.src_bounds,
                        matrix,
                        sess.params.warp_mesh.as_ref(),
                        doc_bounds,
                    )
                };
                let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
                layer.kind = LayerKind::Vector(next);
            }
            TransformTarget::TextLayer { layer_id, base } => {
                let next = if sess.params.is_identity() {
                    base.clone()
                } else {
                    let mut text_params = sess.params;
                    text_params.resample = resample;
                    transform_text_data(base, &text_params, sess.src_bounds, doc_bounds, dpi, fonts_loaded)
                };
                let layer = doc.layer_mut(*layer_id).ok_or_else(|| EngineError::Failed("layer missing".to_string()))?;
                layer.kind = LayerKind::Text(next);
            }
            TransformTarget::SelectionOnly { base } => {
                let next_sel = if sess.params.is_identity() {
                    base.clone()
                } else {
                    transform_selection_mask_warped(
                        base,
                        sess.src_bounds,
                        matrix,
                        sess.params.warp_mesh.as_ref(),
                        doc_size,
                        resample,
                    )
                };
                doc.selection = (!next_sel.is_empty()).then_some(next_sel);
            }
        }
        if matches!(sess.target, TransformTarget::SelectionOnly { .. }) {
            doc.touch_selection();
        } else {
            doc.touch();
        }
        (doc.id, doc.revision, doc_bounds)
    };

    let pad = transform_dirty_pad(sess);
    let src_rect = sess.src_bounds_rect().inflate(pad).intersect(&doc_bounds);
    let current_rect = sess.transformed_bounds_rect().inflate(pad).intersect(&doc_bounds);
    let prev_rect = sess.last_applied_bounds.unwrap_or(src_rect);
    let dirty = prev_rect.union(&current_rect).intersect(&doc_bounds);
    sess.last_applied_bounds = Some(current_rect);
    if let Ok(ws) = session.slot_mut::<PainterState>() {
        ws.record_dirty(doc_id, rev, Some(dirty));
    }
    Ok(())
}

fn restore_transform_target(session: &mut Session, sess: ActiveTransformSession) -> Option<(u64, PixelRect)> {
    let Ok(docs) = session.slot_mut::<PainterDocumentSlot>() else {
        return None;
    };
    let doc = docs.active_doc_mut().filter(|d| d.id == sess.doc_id)?;
    let doc_bounds = PixelRect::from_size(doc.size);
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
            doc.touch_selection();
            return Some((doc.revision, doc_bounds));
        }
    }
    doc.touch();
    Some((doc.revision, doc_bounds))
}

fn build_transform_session(session: &Session, args: &Value) -> Result<ActiveTransformSession> {
    let target_mode = args.get("target").and_then(Value::as_str).unwrap_or("layer").trim().to_ascii_lowercase();
    let resample = args
        .get("resample")
        .and_then(Value::as_str)
        .and_then(TransformResample::from_id)
        .unwrap_or(TransformResample::Bilinear);
    let mode = args
        .get("mode")
        .and_then(Value::as_str)
        .map(|s| {
            TransformMode::from_id(s).ok_or_else(|| invalid("painter.transform.begin", format!("unknown mode `{s}`")))
        })
        .transpose()?
        .unwrap_or(TransformMode::FreeTransform);
    let anchor = args
        .get("anchor")
        .and_then(Value::as_str)
        .map(|s| {
            TransformAnchor::from_id(s)
                .ok_or_else(|| invalid("painter.transform.begin", format!("unknown anchor `{s}`")))
        })
        .transpose()?
        .unwrap_or(TransformAnchor::Center);
    let link_scale = args.get("link_scale").and_then(Value::as_bool).unwrap_or(false);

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

    let pivot = anchor.point_in_bounds(src_bounds);
    let mut params = TransformParams::identity(pivot);
    params.resample = resample;
    params.mode = mode;
    params.anchor = anchor;
    params.link_scale = link_scale;
    if mode == TransformMode::Warp {
        params.warp_mesh = Some(WarpMesh::identity());
    }
    let mut sess = ActiveTransformSession {
        doc_id: doc.id,
        target,
        src_bounds,
        params,
        deferred: false,
        last_applied_bounds: None,
    };
    apply_warp_style_args(&mut sess, args, "painter.transform.begin")?;
    Ok(sess)
}

/// Begins a live Free Transform (`Ctrl+T`) session on the active layer or selection.
pub fn handle_transform_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_transform_cancel(session, &json!({}));
    let sess = build_transform_session(session, args)?;
    let summary = transform_summary(&sess);
    session.slot_mut::<PainterState>()?.active_transform = Some(sess);
    Ok(summary)
}

/// Updates live Free Transform parameters (`tx`, `ty`, `scale_x`, `scale_y`, `rotation_deg`,
/// `skew_x_deg`, `skew_y_deg`, `pivot`, `anchor`, `mode`, `link_scale`, `corner_offsets`, `resample`, `preview`).
pub fn handle_transform_update(session: &mut Session, args: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_transform
        .take()
        .ok_or_else(|| EngineError::Failed("no active transform session".to_string()))?;

    let preview = args.get("preview").and_then(Value::as_bool).unwrap_or(false);
    let interactive = args.get("interactive").and_then(Value::as_bool).unwrap_or(false);
    let mut candidate = sess.clone();
    if let Err(err) = apply_param_updates(&mut candidate, args) {
        session.slot_mut::<PainterState>()?.active_transform = Some(sess);
        return Err(err);
    }

    let res = if preview {
        candidate.deferred = true;
        touch_transform_doc(session, candidate.doc_id)
    } else {
        let downgraded = interactive && candidate.params.resample == TransformResample::Bicubic;
        let r = apply_transform_to_doc(session, &mut candidate, interactive);
        if r.is_ok() {
            candidate.deferred = downgraded;
        }
        r
    };
    let summary = transform_summary(&candidate);
    session.slot_mut::<PainterState>()?.active_transform = Some(candidate);
    res?;
    Ok(summary)
}

fn parse_corner_offsets(val: &Value) -> Result<[[f64; 2]; 4]> {
    let arr = val.as_array().ok_or_else(|| invalid("painter.transform.update", "`corner_offsets` must be an array"))?;
    if arr.len() == 4 && arr[0].is_array() {
        let mut out = [[0.0; 2]; 4];
        for (i, item) in arr.iter().enumerate() {
            let pair = item
                .as_array()
                .filter(|p| p.len() == 2)
                .ok_or_else(|| invalid("painter.transform.update", "each corner offset must be `[dx, dy]`"))?;
            let dx = pair[0].as_f64().filter(|v| v.is_finite());
            let dy = pair[1].as_f64().filter(|v| v.is_finite());
            let (Some(x), Some(y)) = (dx, dy) else {
                return Err(invalid("painter.transform.update", "corner offset coordinates must be finite numbers"));
            };
            out[i] = [x, y];
        }
        return Ok(out);
    }
    if arr.len() == 8 {
        let mut out = [[0.0; 2]; 4];
        for i in 0..4 {
            let dx = arr[i * 2].as_f64().filter(|v| v.is_finite());
            let dy = arr[i * 2 + 1].as_f64().filter(|v| v.is_finite());
            let (Some(x), Some(y)) = (dx, dy) else {
                return Err(invalid("painter.transform.update", "corner offset coordinates must be finite numbers"));
            };
            out[i] = [x, y];
        }
        return Ok(out);
    }
    Err(invalid("painter.transform.update", "`corner_offsets` must have 4 `[dx, dy]` pairs or 8 numbers"))
}

fn apply_anchor_update(sess: &mut ActiveTransformSession, anchor: TransformAnchor) {
    let new_pivot = anchor.point_in_bounds(sess.src_bounds);
    let old_m = sess.params.to_affine();
    let world_pivot = apply_affine(old_m, new_pivot);
    sess.params.anchor = anchor;
    sess.params.pivot = new_pivot;
    sess.params.tx = world_pivot[0] - new_pivot[0];
    sess.params.ty = world_pivot[1] - new_pivot[1];
}

fn apply_scale_updates(sess: &mut ActiveTransformSession, args: &Value) {
    match (num_arg(args, "scale_x"), num_arg(args, "scale_y")) {
        (Some(sx), Some(sy)) => {
            sess.params.scale_x = sx.clamp(0.01, 100.0);
            sess.params.scale_y = sy.clamp(0.01, 100.0);
        }
        (Some(sx), None) => {
            let old_sx = sess.params.scale_x.max(0.01);
            let next_sx = sx.clamp(0.01, 100.0);
            sess.params.scale_x = next_sx;
            if sess.params.link_scale {
                sess.params.scale_y = (sess.params.scale_y * (next_sx / old_sx)).clamp(0.01, 100.0);
            }
        }
        (None, Some(sy)) => {
            let old_sy = sess.params.scale_y.max(0.01);
            let next_sy = sy.clamp(0.01, 100.0);
            sess.params.scale_y = next_sy;
            if sess.params.link_scale {
                sess.params.scale_x = (sess.params.scale_x * (next_sy / old_sy)).clamp(0.01, 100.0);
            }
        }
        (None, None) => {}
    }
}

fn parse_point_pair(val: &Value, command: &str, label: &str) -> Result<[f64; 2]> {
    let pair =
        val.as_array().filter(|p| p.len() == 2).ok_or_else(|| invalid(command, format!("{label} must be `[x, y]`")))?;
    let x = pair[0].as_f64().filter(|v| v.is_finite());
    let y = pair[1].as_f64().filter(|v| v.is_finite());
    match (x, y) {
        (Some(px), Some(py)) => Ok([px, py]),
        _ => Err(invalid(command, format!("{label} coordinates must be finite numbers"))),
    }
}

fn parse_warp_points(val: &Value, command: &str) -> Result<[[f64; 2]; 16]> {
    let arr = val.as_array().ok_or_else(|| invalid(command, "`warp_points` must be an array"))?;
    let mut out = [[0.0; 2]; 16];
    if arr.len() == 16 && arr[0].is_array() {
        for (i, item) in arr.iter().enumerate() {
            out[i] = parse_point_pair(item, command, "each warp point")?;
        }
        return Ok(out);
    }
    if arr.len() == 32 {
        for i in 0..16 {
            let x = arr[i * 2].as_f64().filter(|v| v.is_finite());
            let y = arr[i * 2 + 1].as_f64().filter(|v| v.is_finite());
            let (Some(px), Some(py)) = (x, y) else {
                return Err(invalid(command, "warp point coordinates must be finite numbers"));
            };
            out[i] = [px, py];
        }
        return Ok(out);
    }
    Err(invalid(command, "`warp_points` must have 16 `[u, v]` pairs or 32 numbers"))
}

fn doc_to_warp_uv(sess: &ActiveTransformSession, doc_pt: [f64; 2], command: &str) -> Result<[f64; 2]> {
    let inv = sess
        .effective_matrix()
        .and_then(|m| m.invert())
        .ok_or_else(|| invalid(command, "degenerate transform matrix for warp point mapping"))?;
    let src_pt =
        inv.apply_point(doc_pt).ok_or_else(|| invalid(command, "warp point mapped behind projective horizon"))?;
    src_to_uv(sess.src_bounds, src_pt).ok_or_else(|| invalid(command, "degenerate source bounds for warp UV mapping"))
}

fn apply_warp_style_args(sess: &mut ActiveTransformSession, args: &Value, command: &str) -> Result<()> {
    if let Some(style_raw) = args.get("warp_style").and_then(Value::as_str) {
        let style = WarpStyle::from_id(style_raw)
            .ok_or_else(|| invalid(command, format!("unknown warp style `{style_raw}`")))?;
        let bend = num_arg(args, "warp_bend").unwrap_or_else(|| sess.params.warp_mesh.map_or(0.0, |m| m.bend));
        if style == WarpStyle::Custom {
            let mut m = sess.params.warp_mesh.unwrap_or_else(WarpMesh::identity);
            m.style = WarpStyle::Custom;
            m.bend = bend.clamp(-100.0, 100.0);
            sess.params.warp_mesh = Some(m);
        } else {
            sess.params.warp_mesh = Some(WarpMesh::preset(style, bend));
        }
    } else if let Some(bend_raw) = num_arg(args, "warp_bend") {
        let bend = bend_raw.clamp(-100.0, 100.0);
        let mut m = sess.params.warp_mesh.unwrap_or_else(WarpMesh::identity);
        if m.style != WarpStyle::Custom {
            m = WarpMesh::preset(m.style, bend);
        } else {
            m.bend = bend;
        }
        sess.params.warp_mesh = Some(m);
    }
    Ok(())
}

fn apply_warp_updates(sess: &mut ActiveTransformSession, args: &Value) -> Result<()> {
    const CMD: &str = "painter.transform.update";
    apply_warp_style_args(sess, args, CMD)?;

    if let Some(pts_val) = args.get("warp_points") {
        let pts = parse_warp_points(pts_val, CMD)?;
        let mut m = sess.params.warp_mesh.unwrap_or_else(WarpMesh::identity);
        m.points_uv = pts;
        m.style = WarpStyle::Custom;
        sess.params.warp_mesh = Some(m);
    }
    if let Some(pts_doc_val) = args.get("warp_points_doc") {
        let doc_pts = parse_warp_points(pts_doc_val, CMD)?;
        let mut uv_pts = [[0.0; 2]; 16];
        for (dst, &doc_pt) in uv_pts.iter_mut().zip(doc_pts.iter()) {
            *dst = doc_to_warp_uv(sess, doc_pt, CMD)?;
        }
        let mut m = sess.params.warp_mesh.unwrap_or_else(WarpMesh::identity);
        m.points_uv = uv_pts;
        m.style = WarpStyle::Custom;
        sess.params.warp_mesh = Some(m);
    }
    if let Some(idx_val) = args.get("warp_point_idx") {
        let idx = idx_val
            .as_u64()
            .and_then(|v| usize::try_from(v).ok())
            .filter(|&i| i < 16)
            .ok_or_else(|| invalid(CMD, "`warp_point_idx` must be an integer in 0..16"))?;
        let uv = if let Some(doc_val) = args.get("warp_point_doc") {
            let doc_pt = parse_point_pair(doc_val, CMD, "`warp_point_doc`")?;
            doc_to_warp_uv(sess, doc_pt, CMD)?
        } else if let Some(uv_val) = args.get("warp_point_uv") {
            parse_point_pair(uv_val, CMD, "`warp_point_uv`")?
        } else {
            return Err(invalid(CMD, "`warp_point_idx` requires `warp_point_doc` or `warp_point_uv`"));
        };
        let mut m = sess.params.warp_mesh.unwrap_or_else(WarpMesh::identity);
        m.points_uv[idx] = uv;
        m.style = WarpStyle::Custom;
        sess.params.warp_mesh = Some(m);
    }
    Ok(())
}

fn apply_param_updates(sess: &mut ActiveTransformSession, args: &Value) -> Result<()> {
    if args.get("reset").and_then(Value::as_bool).unwrap_or(false) {
        let center = TransformAnchor::Center.point_in_bounds(sess.src_bounds);
        let resample = sess.params.resample;
        let mode = sess.params.mode;
        let link_scale = sess.params.link_scale;
        sess.params = TransformParams::identity(center);
        sess.params.resample = resample;
        sess.params.mode = mode;
        sess.params.link_scale = link_scale;
        if mode == TransformMode::Warp {
            sess.params.warp_mesh = Some(WarpMesh::identity());
        }
        return Ok(());
    }
    if let Some(m) = args.get("mode").and_then(Value::as_str) {
        let mode = TransformMode::from_id(m)
            .ok_or_else(|| invalid("painter.transform.update", format!("unknown transform mode `{m}`")))?;
        sess.params.mode = mode;
        if mode == TransformMode::Warp && sess.params.warp_mesh.is_none() {
            sess.params.warp_mesh = Some(WarpMesh::identity());
        }
    }
    if let Some(b) = args.get("link_scale").and_then(Value::as_bool) {
        sess.params.link_scale = b;
    }
    if let Some(a) = args.get("anchor").and_then(Value::as_str) {
        let anchor = TransformAnchor::from_id(a)
            .ok_or_else(|| invalid("painter.transform.update", format!("unknown transform anchor `{a}`")))?;
        apply_anchor_update(sess, anchor);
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
    apply_scale_updates(sess, args);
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
        && let (Some(px), Some(py)) = (
            arr.first().and_then(Value::as_f64).filter(|v| v.is_finite()),
            arr.get(1).and_then(Value::as_f64).filter(|v| v.is_finite()),
        )
    {
        sess.params.pivot = [px, py];
    }
    if let Some(px) = num_arg(args, "pivot_x") {
        sess.params.pivot[0] = px;
    }
    if let Some(py) = num_arg(args, "pivot_y") {
        sess.params.pivot[1] = py;
    }
    if let Some(offsets) = args.get("corner_offsets") {
        sess.params.corner_offsets = parse_corner_offsets(offsets)?;
    }
    if let Some(r) = args.get("resample").and_then(Value::as_str).and_then(TransformResample::from_id) {
        sess.params.resample = r;
    }

    if !is_valid_convex_quad(sess.transformed_corners()) || sess.effective_matrix().is_none() {
        return Err(invalid("painter.transform.update", "degenerate or concave transform quad"));
    }
    apply_warp_updates(sess, args)?;
    Ok(())
}

/// Flips the active Free Transform horizontally or vertically around its pivot.
pub fn handle_transform_flip(session: &mut Session, args: &Value) -> Result<Value> {
    let axis = args
        .get("axis")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.transform.flip", "missing `axis` (`horizontal` or `vertical`)"))?
        .trim()
        .to_ascii_lowercase();
    let preview = args.get("preview").and_then(Value::as_bool).unwrap_or(false);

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

    let apply_res = if preview {
        sess.deferred = true;
        touch_transform_doc(session, sess.doc_id)
    } else {
        let r = apply_transform_to_doc(session, &mut sess, false);
        if r.is_ok() {
            sess.deferred = false;
        }
        r
    };
    let summary = transform_summary(&sess);
    session.slot_mut::<PainterState>()?.active_transform = Some(sess);
    apply_res?;
    Ok(summary)
}

/// Commits the active Free Transform session as 1 atomic Undo step (flushing any deferred preview).
pub fn handle_transform_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let mut sess = session
        .slot_mut::<PainterState>()?
        .active_transform
        .take()
        .ok_or_else(|| EngineError::Failed("no active transform session to commit".to_string()))?;

    let mut resample_changed = false;
    if let Some(r) = args.get("resample").and_then(Value::as_str).and_then(TransformResample::from_id) {
        resample_changed = r != sess.params.resample;
        sess.params.resample = r;
    }
    if sess.deferred || resample_changed {
        apply_transform_to_doc(session, &mut sess, false)?;
        sess.deferred = false;
    }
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
    let doc_id = sess.doc_id;
    let src_rect = sess.src_bounds_rect();
    let pad = transform_dirty_pad(&sess);
    let last_applied = sess.last_applied_bounds;
    let restored = restore_transform_target(session, sess);
    if let Some((rev, doc_bounds)) = restored
        && let Some(applied) = last_applied
    {
        let dirty = applied.union(&src_rect.inflate(pad)).intersect(&doc_bounds);
        if let Ok(ws) = session.slot_mut::<PainterState>() {
            ws.record_dirty(doc_id, rev, Some(dirty));
        }
    }
    Ok(json!({ "cancelled": restored.is_some() }))
}

/// Enables, disables, or toggles Live Transform canvas preview (`painter.transform.setLive`).
pub fn handle_transform_set_live(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit = args.get("enabled").and_then(Value::as_bool);
    let ws = session.slot_mut::<PainterState>()?;
    ws.transform_live_preview = explicit.unwrap_or(!ws.transform_live_preview);
    Ok(json!({
        "enabled": ws.transform_live_preview,
        "transform_live_preview": ws.transform_live_preview,
    }))
}
