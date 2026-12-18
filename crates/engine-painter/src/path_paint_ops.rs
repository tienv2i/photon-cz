//! Vector Fill/Stroke live recolor, Fill Path to Raster & Brush Stroke along Path (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::paint::{ActiveStrokeSession, StrokePoint};
use crate::paint_handlers::{parse_rgba, resolve_brush_params};
use crate::path_edit_handlers::vector_data_dirty_rect;
use crate::shapes::{DEFAULT_FLATTEN_TOL, ShapeStroke, VectorPath};
use crate::surface::TiledSurface;
use crate::tools::{PainterState, PainterTool};
use crate::vector::overlay_surface;

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

/// Live-recolors Fill or Stroke on a Vector layer (used by Color Picker live preview & direct commands).
pub fn handle_shape_recolor(session: &mut Session, args: &Value) -> Result<Value> {
    let target = args.get("target").and_then(Value::as_str).unwrap_or("fill");
    if target != "fill" && target != "stroke" {
        return Err(invalid("painter.shape.recolor", format!("unknown target `{target}`")));
    }
    let color = args
        .get("color")
        .and_then(parse_rgba)
        .ok_or_else(|| invalid("painter.shape.recolor", "missing or invalid `color`"))?;
    let explicit_layer = args.get("layer").and_then(Value::as_u64);

    let ws_stroke_defaults = {
        let ws = session.slot_mut::<PainterState>()?;
        if target == "fill" {
            ws.fg_color = color;
            ws.shape_fill_enabled = color.a > 0;
        } else {
            ws.bg_color = color;
            ws.shape_stroke_enabled = color.a > 0;
        }
        ShapeStroke {
            enabled: true,
            width: ws.shape_stroke_width.max(1.0),
            color,
            cap: ws.shape_stroke_cap,
            join: ws.shape_stroke_join,
            align: ws.shape_stroke_align,
            dash: ws.shape_stroke_dash,
            arrowhead: ws.shape_arrowhead,
        }
    };

    let updated_layer = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = explicit_layer.or(doc.active_layer_id)
        {
            let doc_size = doc.size;
            let bounds = PixelRect::from_size(doc_size);
            if let Some(layer) = doc.layer_mut(lid) {
                if layer.locked && explicit_layer.is_some() {
                    return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
                }
                if !layer.locked
                    && let LayerKind::Vector(ref mut data) = layer.kind
                {
                    let old_dirty = vector_data_dirty_rect(data, doc_size);
                    if target == "fill" {
                        data.fill_gradient = None;
                        data.fill_color = if color.a > 0 { Some(color) } else { None };
                    } else {
                        data.stroke_gradient = None;
                        let mut st = data.stroke.unwrap_or(ws_stroke_defaults);
                        st.color = color;
                        st.enabled = color.a > 0;
                        if st.width <= 0.0 {
                            st.width = ws_stroke_defaults.width.max(2.0);
                        }
                        data.stroke = Some(st);
                    }
                    data.rebuild_cache(bounds);
                    let new_dirty = vector_data_dirty_rect(data, doc_size);
                    let dirty = match (old_dirty, new_dirty) {
                        (Some(a), Some(b)) => Some(a.union(&b)),
                        (a, b) => a.or(b),
                    };
                    let dirty = if doc.rebuild_ancestor_blends(lid) { Some(bounds) } else { dirty };
                    doc.touch();
                    Some((doc.id, doc.revision, dirty, lid))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };
    let layer_id = if let Some((doc_id, rev, dirty, lid)) = updated_layer {
        session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
        Some(lid)
    } else {
        None
    };
    Ok(json!({ "layer_id": layer_id, "target": target, "color": [color.r, color.g, color.b, color.a] }))
}

/// Applies or clears a linear/radial [`crate::vector_gradient::VectorGradient`] on a Vector layer's fill or stroke.
pub fn handle_shape_set_gradient(session: &mut Session, args: &Value) -> Result<Value> {
    let target = args.get("target").and_then(Value::as_str).unwrap_or("fill");
    if target != "fill" && target != "stroke" {
        return Err(invalid("painter.shape.setGradient", format!("unknown target `{target}`")));
    }
    let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let explicit_layer = args.get("layer").and_then(Value::as_u64);
    let (fg, bg, ws_stroke_defaults) = {
        let ws = session.slot::<PainterState>()?;
        (
            ws.fg_color,
            ws.bg_color,
            ShapeStroke {
                enabled: true,
                width: ws.shape_stroke_width.max(2.0),
                color: ws.bg_color,
                cap: ws.shape_stroke_cap,
                join: ws.shape_stroke_join,
                align: ws.shape_stroke_align,
                dash: ws.shape_stroke_dash,
                arrowhead: ws.shape_arrowhead,
            },
        )
    };
    let next_grad = enabled.then(|| Box::new(crate::vector_gradient::parse_vector_gradient_json(args, fg, bg)));

    let updated = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid =
            explicit_layer.or(doc.active_layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let doc_size = doc.size;
        let bounds = PixelRect::from_size(doc_size);
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name)));
        };
        let old_dirty = vector_data_dirty_rect(data, doc_size);
        if target == "fill" {
            data.fill_gradient = next_grad;
        } else {
            data.stroke_gradient = next_grad;
            if enabled {
                let mut st = data.stroke.unwrap_or(ws_stroke_defaults);
                st.enabled = true;
                if st.width <= 0.0 {
                    st.width = ws_stroke_defaults.width.max(2.0);
                }
                data.stroke = Some(st);
            }
        }
        data.rebuild_cache(bounds);
        let new_dirty = vector_data_dirty_rect(data, doc_size);
        let dirty = match (old_dirty, new_dirty) {
            (Some(a), Some(b)) => Some(a.union(&b)),
            (a, b) => a.or(b),
        };
        let dirty = if doc.rebuild_ancestor_blends(lid) { Some(bounds) } else { dirty };
        doc.touch();
        (doc.id, doc.revision, dirty, lid)
    };
    session.slot_mut::<PainterState>()?.record_dirty(updated.0, updated.1, updated.2);
    Ok(json!({ "layer_id": updated.3, "target": target, "enabled": enabled }))
}

fn resolve_source_path(doc: &PainterDocument, args: &Value) -> Result<VectorPath> {
    if let Some(pid) = args.get("path_id").and_then(Value::as_u64) {
        return doc
            .saved_paths
            .iter()
            .find(|p| p.id == pid)
            .map(|p| p.path.clone())
            .ok_or_else(|| EngineError::Failed(format!("saved path `{pid}` not found")));
    }
    if let Some(lid) = doc.active_layer_id
        && let Some(layer) = doc.layer(lid)
        && let LayerKind::Vector(ref data) = layer.kind
    {
        return Ok(data.path.clone());
    }
    if let Some(pid) = doc.active_path_id
        && let Some(saved) = doc.saved_paths.iter().find(|p| p.id == pid)
    {
        return Ok(saved.path.clone());
    }
    Err(EngineError::Failed("no active Vector layer or saved Work Path".to_string()))
}

fn resolve_or_create_raster_layer(doc: &mut PainterDocument, force_new: bool, base_name: &str) -> u64 {
    if !force_new
        && let Some(lid) = doc.active_layer_id
        && let Some(layer) = doc.layer(lid)
        && !layer.locked
        && matches!(layer.kind, LayerKind::Raster(_))
    {
        return lid;
    }
    let id = doc.alloc_layer_id();
    let name = format!("{base_name} {id}");
    let insert_idx = doc
        .active_layer_id
        .and_then(|aid| doc.layers.iter().position(|l| l.id == aid))
        .map_or(doc.layers.len(), |idx| idx + 1);
    doc.layers.insert(insert_idx, LayerNode::new(id, name, LayerKind::Raster(TiledSurface::empty())));
    doc.active_layer_id = Some(id);
    id
}

fn sample_subpath_points(pts: &[(f64, f64)], closed: bool, step_px: f64, simulate_pressure: bool) -> Vec<StrokePoint> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };
    let mut dense: Vec<(f64, f64)> = Vec::with_capacity(pts.len() * 2);
    dense.push(pts[0]);
    let mut total_len = 0.0f64;
    let mut cum_len = vec![0.0f64];
    for i in 0..seg_count {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let seg_len = (b.0 - a.0).hypot(b.1 - a.1);
        if seg_len < 1e-6 {
            continue;
        }
        let steps = (seg_len / step_px.max(1.0)).ceil().max(1.0) as usize;
        for s in 1..=steps {
            let t = (s as f64) / (steps as f64);
            let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            total_len += seg_len / (steps as f64);
            dense.push(p);
            cum_len.push(total_len);
        }
    }
    let denom = total_len.max(1.0);
    dense
        .into_iter()
        .zip(cum_len)
        .map(|((x, y), dist)| {
            let pressure = if simulate_pressure {
                let u = (dist / denom).clamp(0.0, 1.0);
                let bell = (std::f64::consts::PI * u).sin().max(0.0).powf(0.65);
                (bell as f32).clamp(0.08, 1.0)
            } else {
                1.0
            };
            StrokePoint { x, y, pressure, pressure_present: simulate_pressure, tilt_x: 0.0, tilt_y: 0.0 }
        })
        .collect()
}

/// Strokes the active Vector layer (or saved Work Path) using the live Brush Engine (`ActiveStrokeSession`).
pub fn handle_path_stroke_with_brush(session: &mut Session, args: &Value) -> Result<Value> {
    let simulate_pressure = args.get("simulate_pressure").and_then(Value::as_bool).unwrap_or(true);
    let force_new = args.get("new_layer").and_then(Value::as_bool).unwrap_or(false);
    let material = session.slot::<PainterState>()?.material.clone();
    let (params, tool) = {
        let ws = session.slot_mut::<PainterState>()?;
        let p = resolve_brush_params(ws, args);
        let t = if p.erase { PainterTool::Eraser } else { PainterTool::Brush };
        (p, t)
    };
    let step_px = (f64::from(params.size) * 0.15).clamp(1.0, 4.0);

    let (doc_id, layer_id, dirty, total_dabs, subpath_count, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let source_path = resolve_source_path(doc, args)?;
        let doc_id = doc.id;
        let doc_size = doc.size;
        let sel = doc.selection.clone();
        let sym_mode = doc.symmetry_mode;
        let sym_center = doc.symmetry_center_px();
        let ch_mask = doc.channel_write_mask();
        let layer_id = resolve_or_create_raster_layer(doc, force_new, "Brush Stroke");
        let lock_alpha = doc.layer(layer_id).is_some_and(|l| l.lock_alpha);
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;

        let mut total_dirty = PixelRect::new(0, 0, 0, 0);
        let mut total_dabs = 0u64;
        for sub in &source_path.subpaths {
            let (poly, closed) = sub.to_polyline(0.5);
            let pts = sample_subpath_points(&poly, closed, step_px, simulate_pressure);
            if pts.len() < 2 {
                continue;
            }
            let mut stroke = ActiveStrokeSession::begin(doc_id, layer_id, tool, params, doc_size, sel.clone())
                .with_symmetry(sym_mode, sym_center)
                .with_channel_mask(ch_mask);
            stroke.material = material.clone();
            stroke.lock_alpha = lock_alpha;
            let d = stroke.push_points(&pts, surf).union(&stroke.finish(surf));
            total_dirty = if total_dirty.is_empty() { d } else { total_dirty.union(&d) };
            total_dabs += stroke.dab_count;
        }
        doc.touch();
        (doc_id, layer_id, total_dirty, total_dabs, source_path.subpaths.len(), doc.revision)
    };

    session.slot_mut::<PainterState>()?.record_dirty(doc_id, revision, (!dirty.is_empty()).then_some(dirty));
    Ok(json!({
        "layer_id": layer_id,
        "dabs": total_dabs,
        "subpaths": subpath_count,
        "simulate_pressure": simulate_pressure,
    }))
}

/// Fills the active Vector layer (or saved Work Path) onto a Raster layer without destroying the Vector layer.
pub fn handle_path_fill_to_raster(session: &mut Session, args: &Value) -> Result<Value> {
    let force_new = args.get("new_layer").and_then(Value::as_bool).unwrap_or(false);
    let color: Rgba8 = {
        let ws = session.slot::<PainterState>()?;
        args.get("color").and_then(parse_rgba).unwrap_or(ws.fg_color)
    };

    let (doc_id, layer_id, bounds, revision) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let source_path = resolve_source_path(doc, args)?;
        let doc_id = doc.id;
        let bounds = PixelRect::from_size(doc.size);
        let fill_surf = source_path.compile_fill_rasterizer(DEFAULT_FLATTEN_TOL).render_to_surface(bounds, color);
        let layer_id = resolve_or_create_raster_layer(doc, force_new, "Path Fill");
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
        overlay_surface(surf, &fill_surf, bounds);
        doc.touch();
        (doc_id, layer_id, bounds, doc.revision)
    };

    session.slot_mut::<PainterState>()?.record_dirty(doc_id, revision, Some(bounds));
    Ok(json!({ "layer_id": layer_id, "color": [color.r, color.g, color.b, color.a] }))
}
