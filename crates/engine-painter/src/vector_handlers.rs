//! Shape, Pen, Vector Path, Type tool & Layer Rasterize command handlers (`L2`, zero GUI).

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{
    ButtonVariant, DialogButton, DialogButtonSlot, DialogChoice, DialogFieldKind, DialogFieldSpec, Rgba8,
};
use serde_json::{Value, json};

use crate::curve_math::{compute_curvature_knots, nearest_on_subpath, snap_angle_from};
use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::paint_handlers::parse_rgba;
use crate::path_edit_handlers::vector_data_dirty_rect;
use crate::selection::SelectionMask;
use crate::shapes::{
    DEFAULT_FLATTEN_TOL, LiveShapeSpec, ShapeBuildSpec, ShapeKind, ShapeStroke, VectorKnot, VectorLayerData,
    VectorPath, VectorSubpath, build_shape_subpath,
};
use crate::sidebar_ops::{DEFAULT_SNAP_THRESHOLD_PX, snap_point_to_guides};
use crate::stroke_style::{ArrowheadKind, StrokeAlign, StrokeCap, StrokeDash, StrokeJoin};
use crate::text::{TextAlign, TextLayerData};
use crate::tools::{ActivePenSession, PainterState, PenResumeTarget};
use crate::vector::{FillRule, PathOp};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn num_arg(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
}

pub fn handle_shape_set(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(raw) = args.get("kind").and_then(Value::as_str) {
        ws.shape_kind =
            ShapeKind::from_id(raw).ok_or_else(|| invalid("painter.shape.set", format!("unknown shape `{raw}`")))?;
    }
    if let Some(linked) = args.get("corners_linked").and_then(Value::as_bool) {
        ws.shape_corners_linked = linked;
        if linked {
            let r = ws.shape_corner_radius;
            ws.shape_corner_radii = [r; 4];
        }
    }
    if let Some(r) = args.get("corner_radius").and_then(Value::as_f64) {
        let clamped = (r as f32).clamp(0.0, 200.0);
        ws.shape_corner_radius = clamped;
        ws.shape_corner_radii = [clamped; 4];
    }
    if let Some(arr) = args.get("corner_radii").and_then(Value::as_array)
        && arr.len() == 4
    {
        for (i, v) in arr.iter().enumerate() {
            if let Some(x) = v.as_f64() {
                ws.shape_corner_radii[i] = (x as f32).clamp(0.0, 200.0);
            }
        }
        ws.shape_corner_radius = ws.shape_corner_radii[0];
        ws.shape_corners_linked = false;
    }
    for (i, key) in ["corner_tl", "corner_tr", "corner_br", "corner_bl"].into_iter().enumerate() {
        if let Some(v) = args.get(key).and_then(Value::as_f64) {
            ws.shape_corner_radii[i] = (v as f32).clamp(0.0, 200.0);
            ws.shape_corners_linked = false;
        }
    }
    if let Some(s) = args.get("sides").and_then(Value::as_u64) {
        ws.shape_sides = (s as u32).clamp(3, 64);
    }
    if let Some(sr) = args.get("star_inner_ratio").and_then(Value::as_f64) {
        ws.shape_star_inner_ratio = (sr as f32).clamp(0.1, 0.95);
    }
    if let Some(fe) = args.get("fill_enabled").and_then(Value::as_bool) {
        ws.shape_fill_enabled = fe;
    }
    if let Some(se) = args.get("stroke_enabled").and_then(Value::as_bool) {
        ws.shape_stroke_enabled = se;
    }
    if let Some(sw) = args.get("stroke_width").and_then(Value::as_f64) {
        ws.shape_stroke_width = (sw as f32).clamp(0.0, 100.0);
        if sw > 0.0 && args.get("stroke_enabled").is_none() {
            ws.shape_stroke_enabled = true;
        } else if sw <= 0.0 && args.get("stroke_enabled").is_none() {
            ws.shape_stroke_enabled = false;
        }
    }
    if let Some(raw_cap) = args.get("stroke_cap").and_then(Value::as_str) {
        ws.shape_stroke_cap = StrokeCap::from_id(raw_cap)
            .ok_or_else(|| invalid("painter.shape.set", format!("unknown stroke_cap `{raw_cap}`")))?;
    }
    if let Some(raw_join) = args.get("stroke_join").and_then(Value::as_str) {
        ws.shape_stroke_join = StrokeJoin::from_id(raw_join)
            .ok_or_else(|| invalid("painter.shape.set", format!("unknown stroke_join `{raw_join}`")))?;
    }
    if let Some(raw_align) = args.get("stroke_align").and_then(Value::as_str) {
        ws.shape_stroke_align = StrokeAlign::from_id(raw_align)
            .ok_or_else(|| invalid("painter.shape.set", format!("unknown stroke_align `{raw_align}`")))?;
    }
    if let Some(raw_dash) = args.get("stroke_dash").and_then(Value::as_str) {
        ws.shape_stroke_dash = StrokeDash::from_id(raw_dash)
            .ok_or_else(|| invalid("painter.shape.set", format!("unknown stroke_dash `{raw_dash}`")))?;
    }
    if let Some(raw_arrow) = args.get("arrowhead").and_then(Value::as_str) {
        ws.shape_arrowhead = ArrowheadKind::from_id(raw_arrow)
            .ok_or_else(|| invalid("painter.shape.set", format!("unknown arrowhead `{raw_arrow}`")))?;
    }
    if let Some(raw_op) = args.get("path_op").and_then(Value::as_str) {
        ws.shape_path_op =
            PathOp::from_key(raw_op).ok_or_else(|| invalid("painter.shape.set", format!("unknown op `{raw_op}`")))?;
    }
    if let Some(add) = args.get("add_to_active").and_then(Value::as_bool) {
        ws.shape_add_to_active = add;
    }
    Ok(json!({
        "kind": ws.shape_kind.id(),
        "corner_radius": ws.shape_corner_radius,
        "corner_radii": ws.shape_corner_radii,
        "corners_linked": ws.shape_corners_linked,
        "sides": ws.shape_sides,
        "star_inner_ratio": ws.shape_star_inner_ratio,
        "fill_enabled": ws.shape_fill_enabled,
        "stroke_enabled": ws.shape_stroke_enabled,
        "stroke_width": ws.shape_stroke_width,
        "stroke_cap": ws.shape_stroke_cap.id(),
        "stroke_join": ws.shape_stroke_join.id(),
        "stroke_align": ws.shape_stroke_align.id(),
        "stroke_dash": ws.shape_stroke_dash.id(),
        "arrowhead": ws.shape_arrowhead.id(),
        "path_op": ws.shape_path_op.key(),
        "add_to_active": ws.shape_add_to_active,
    }))
}

/// Live-updates the active vector layer's parametric `LiveShapeSpec` and/or stroke & fill styling (undoable).
pub fn handle_shape_update_live(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_shape_set(session, args)?;
    let (fg_color, bg_color, ws_stroke, ws_radii, ws_linked) = {
        let ws = session.slot::<PainterState>()?;
        (
            ws.fg_color,
            ws.bg_color,
            ShapeStroke {
                enabled: ws.shape_stroke_enabled,
                width: ws.shape_stroke_width.max(1.0),
                color: ws.bg_color,
                cap: ws.shape_stroke_cap,
                join: ws.shape_stroke_join,
                align: ws.shape_stroke_align,
                dash: ws.shape_stroke_dash,
                arrowhead: ws.shape_arrowhead,
            },
            ws.shape_corner_radii.map(f64::from),
            ws.shape_corners_linked,
        )
    };
    let (doc_id, rev, dirty, layer_id, has_live) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_size = doc.size;
        let bounds = PixelRect::from_size(doc_size);
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("active layer is not a Vector layer".to_string()));
        };
        let old_dirty = vector_data_dirty_rect(data, doc_size);
        if let Some(ref mut live) = data.live_shape {
            if let Some(r) = args.get("corner_radius").and_then(Value::as_f64) {
                let c = r.clamp(0.0, 200.0);
                live.corner_radius = c;
                live.corner_radii = Some([c; 4]);
            }
            if args.get("corner_radii").is_some()
                || args.get("corner_tl").is_some()
                || args.get("corner_tr").is_some()
                || args.get("corner_br").is_some()
                || args.get("corner_bl").is_some()
                || args.get("corners_linked").is_some()
            {
                live.corner_radii = if ws_linked { Some([live.corner_radius; 4]) } else { Some(ws_radii) };
            }
            if let Some(s) = args.get("sides").and_then(Value::as_u64) {
                live.sides = (s as u32).clamp(3, 64);
            }
            if let Some(sr) = args.get("star_inner_ratio").and_then(Value::as_f64) {
                live.star_inner_ratio = sr.clamp(0.1, 0.95);
            }
            let regenerated = live.to_subpath();
            if data.path.subpaths.is_empty() {
                data.path.subpaths.push(regenerated);
            } else {
                data.path.subpaths[0] = regenerated;
            }
        }
        if let Some(fe) = args.get("fill_enabled").and_then(Value::as_bool) {
            data.fill_color = if fe { Some(data.fill_color.unwrap_or(fg_color)) } else { None };
        }
        if args.get("stroke_enabled").is_some()
            || args.get("stroke_width").is_some()
            || args.get("stroke_cap").is_some()
            || args.get("stroke_join").is_some()
            || args.get("stroke_align").is_some()
            || args.get("stroke_dash").is_some()
            || args.get("arrowhead").is_some()
        {
            let mut st = data.stroke.unwrap_or(ShapeStroke { color: bg_color, ..ws_stroke });
            if let Some(se) = args.get("stroke_enabled").and_then(Value::as_bool) {
                st.enabled = se;
            }
            if let Some(sw) = args.get("stroke_width").and_then(Value::as_f64) {
                st.width = (sw as f32).clamp(0.0, 100.0);
                if args.get("stroke_enabled").is_none() {
                    st.enabled = sw > 0.0;
                }
            }
            if let Some(raw) = args.get("stroke_cap").and_then(Value::as_str).and_then(StrokeCap::from_id) {
                st.cap = raw;
            }
            if let Some(raw) = args.get("stroke_join").and_then(Value::as_str).and_then(StrokeJoin::from_id) {
                st.join = raw;
            }
            if let Some(raw) = args.get("stroke_align").and_then(Value::as_str).and_then(StrokeAlign::from_id) {
                st.align = raw;
            }
            if let Some(raw) = args.get("stroke_dash").and_then(Value::as_str).and_then(StrokeDash::from_id) {
                st.dash = raw;
            }
            if let Some(raw) = args.get("arrowhead").and_then(Value::as_str).and_then(ArrowheadKind::from_id) {
                st.arrowhead = raw;
            }
            data.stroke = Some(st);
        }
        data.rebuild_cache(bounds);
        let new_dirty = vector_data_dirty_rect(data, doc_size);
        let dirty = match (old_dirty, new_dirty) {
            (Some(a), Some(b)) => Some(a.union(&b)),
            (a, b) => a.or(b),
        };
        let has_live = data.live_shape.is_some();
        let dirty = if doc.rebuild_ancestor_blends(lid) { Some(bounds) } else { dirty };
        doc.touch();
        (doc.id, doc.revision, dirty, lid, has_live)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "layer_id": layer_id, "live_shape": has_live }))
}

/// Converts a live parametric shape layer into a free editable Bézier path (undoable).
pub fn handle_shape_convert_to_path(session: &mut Session, _args: &Value) -> Result<Value> {
    let (layer_id, converted) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("active layer is not a Vector layer".to_string()));
        };
        let was_live = data.live_shape.take().is_some();
        if was_live {
            doc.touch();
        }
        (lid, was_live)
    };
    Ok(json!({ "layer_id": layer_id, "converted": converted }))
}

/// Swaps Fill and Stroke colors/enabled state on tool defaults and on the active Vector layer if unlocked.
pub fn handle_shape_swap_fill_stroke(session: &mut Session, _args: &Value) -> Result<Value> {
    let (fill_enabled, stroke_enabled, ws_stroke) = {
        let ws = session.slot_mut::<PainterState>()?;
        std::mem::swap(&mut ws.fg_color, &mut ws.bg_color);
        std::mem::swap(&mut ws.shape_fill_enabled, &mut ws.shape_stroke_enabled);
        let st = ShapeStroke {
            enabled: ws.shape_stroke_enabled,
            width: ws.shape_stroke_width.max(1.0),
            color: ws.bg_color,
            cap: ws.shape_stroke_cap,
            join: ws.shape_stroke_join,
            align: ws.shape_stroke_align,
            dash: ws.shape_stroke_dash,
            arrowhead: ws.shape_arrowhead,
        };
        (ws.shape_fill_enabled, ws.shape_stroke_enabled, st)
    };
    let updated = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
        {
            let doc_size = doc.size;
            let bounds = PixelRect::from_size(doc_size);
            if let Some(layer) = doc.layer_mut(lid)
                && !layer.locked
                && let LayerKind::Vector(ref mut data) = layer.kind
            {
                let old_dirty = vector_data_dirty_rect(data, doc_size);
                let old_fill = data.fill_color;
                let old_stroke = data.stroke;
                let new_fill = old_stroke.filter(|s| s.enabled).map(|s| s.color);
                let mut new_stroke = old_stroke.unwrap_or(ws_stroke);
                if let Some(fc) = old_fill {
                    new_stroke.enabled = true;
                    new_stroke.color = fc;
                    if new_stroke.width <= 0.0 {
                        new_stroke.width = ws_stroke.width.max(2.0);
                    }
                } else {
                    new_stroke.enabled = false;
                }
                data.fill_color = new_fill;
                data.stroke = Some(new_stroke);
                data.rebuild_cache(bounds);
                let new_dirty = vector_data_dirty_rect(data, doc_size);
                let dirty = match (old_dirty, new_dirty) {
                    (Some(a), Some(b)) => Some(a.union(&b)),
                    (a, b) => a.or(b),
                };
                doc.touch();
                Some((doc.id, doc.revision, dirty))
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some((doc_id, rev, dirty)) = updated {
        session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    }
    Ok(json!({
        "fill_enabled": fill_enabled,
        "stroke_enabled": stroke_enabled,
        "updated_layer": updated.is_some(),
    }))
}

pub fn handle_shape_create(session: &mut Session, args: &Value) -> Result<Value> {
    let mut x0 =
        args.get("x0").and_then(Value::as_f64).ok_or_else(|| invalid("painter.shape.create", "missing `x0`"))?;
    let mut y0 =
        args.get("y0").and_then(Value::as_f64).ok_or_else(|| invalid("painter.shape.create", "missing `y0`"))?;
    let mut x1 =
        args.get("x1").and_then(Value::as_f64).ok_or_else(|| invalid("painter.shape.create", "missing `x1`"))?;
    let mut y1 =
        args.get("y1").and_then(Value::as_f64).ok_or_else(|| invalid("painter.shape.create", "missing `y1`"))?;

    let (kind, corner_radius, corner_radii, sides, op, fill_color, stroke, add_to_active) = {
        let ws = session.slot::<PainterState>()?;
        if ws.snap_enabled
            && ws.show_guides
            && let Ok(slot) = session.slot::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc()
            && !doc.guides.is_empty()
        {
            (x0, y0) = snap_point_to_guides(x0, y0, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
            (x1, y1) = snap_point_to_guides(x1, y1, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
        }
        let kind = args.get("kind").and_then(Value::as_str).and_then(ShapeKind::from_id).unwrap_or(ws.shape_kind);
        let corner_radius =
            args.get("corner_radius").and_then(Value::as_f64).unwrap_or(f64::from(ws.shape_corner_radius));
        let corner_radii = if let Some(arr) = args.get("corner_radii").and_then(Value::as_array)
            && arr.len() == 4
        {
            Some([
                arr[0].as_f64().unwrap_or(corner_radius).clamp(0.0, 200.0),
                arr[1].as_f64().unwrap_or(corner_radius).clamp(0.0, 200.0),
                arr[2].as_f64().unwrap_or(corner_radius).clamp(0.0, 200.0),
                arr[3].as_f64().unwrap_or(corner_radius).clamp(0.0, 200.0),
            ])
        } else if !ws.shape_corners_linked && matches!(kind, ShapeKind::Rectangle | ShapeKind::RoundedRect) {
            Some(ws.shape_corner_radii.map(f64::from))
        } else if kind == ShapeKind::RoundedRect {
            Some([corner_radius; 4])
        } else {
            None
        };
        let sides = args.get("sides").and_then(Value::as_u64).map_or(ws.shape_sides, |s| s as u32);
        let op = args.get("path_op").and_then(Value::as_str).and_then(PathOp::from_key).unwrap_or(ws.shape_path_op);
        let fill_color = if args.get("fill_enabled").and_then(Value::as_bool).unwrap_or(ws.shape_fill_enabled)
            && kind != ShapeKind::Line
        {
            Some(args.get("fill_color").and_then(parse_rgba).unwrap_or(ws.fg_color))
        } else {
            None
        };
        let stroke_width = args.get("stroke_width").and_then(Value::as_f64).unwrap_or(f64::from(ws.shape_stroke_width));
        let stroke_enabled = kind == ShapeKind::Line
            || args.get("stroke_enabled").and_then(Value::as_bool).unwrap_or(ws.shape_stroke_enabled);
        let stroke = stroke_enabled.then(|| ShapeStroke {
            enabled: true,
            width: stroke_width.max(1.0) as f32,
            color: args.get("stroke_color").and_then(parse_rgba).unwrap_or(ws.bg_color),
            cap: args
                .get("stroke_cap")
                .and_then(Value::as_str)
                .and_then(StrokeCap::from_id)
                .unwrap_or(ws.shape_stroke_cap),
            join: args
                .get("stroke_join")
                .and_then(Value::as_str)
                .and_then(StrokeJoin::from_id)
                .unwrap_or(ws.shape_stroke_join),
            align: args
                .get("stroke_align")
                .and_then(Value::as_str)
                .and_then(StrokeAlign::from_id)
                .unwrap_or(ws.shape_stroke_align),
            dash: args
                .get("stroke_dash")
                .and_then(Value::as_str)
                .and_then(StrokeDash::from_id)
                .unwrap_or(ws.shape_stroke_dash),
            arrowhead: if kind == ShapeKind::Line {
                args.get("arrowhead")
                    .and_then(Value::as_str)
                    .and_then(ArrowheadKind::from_id)
                    .unwrap_or(ws.shape_arrowhead)
            } else {
                ArrowheadKind::None
            },
        });
        let add_to_active = args.get("add_to_active").and_then(Value::as_bool).unwrap_or(ws.shape_add_to_active);
        (kind, corner_radius, corner_radii, sides, op, fill_color, stroke, add_to_active)
    };
    let star_ratio = args
        .get("star_ratio")
        .or_else(|| args.get("star_inner_ratio"))
        .and_then(Value::as_f64)
        .unwrap_or_else(|| session.slot::<PainterState>().map_or(0.45, |ws| f64::from(ws.shape_star_inner_ratio)));

    let live_spec = LiveShapeSpec {
        kind,
        bounds: [x0, y0, x1, y1],
        corner_radius,
        corner_radii,
        sides,
        star_inner_ratio: star_ratio,
        op,
    };
    let sub = build_shape_subpath(ShapeBuildSpec {
        kind,
        x0,
        y0,
        x1,
        y1,
        corner_radius,
        corner_radii,
        sides,
        star_ratio,
        op,
    });
    let label = format!("{} Shape", kind.label());
    let (layer_id, subpath_count) =
        upsert_vector_subpath(session, sub, fill_color, stroke, Some(live_spec), &label, add_to_active)?;
    Ok(
        json!({ "layer_id": layer_id, "kind": kind.id(), "op": op.key(), "subpaths": subpath_count, "live_shape": !add_to_active }),
    )
}

fn subpath_dirty_rect(sub: &VectorSubpath, stroke: Option<ShapeStroke>, bounds: PixelRect) -> Option<PixelRect> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for knot in &sub.knots {
        for pt in [knot.anchor, knot.in_ctrl, knot.out_ctrl] {
            min_x = min_x.min(pt[0]);
            min_y = min_y.min(pt[1]);
            max_x = max_x.max(pt[0]);
            max_y = max_y.max(pt[1]);
        }
    }
    if !min_x.is_finite() {
        return None;
    }
    let pad = match stroke {
        Some(s) if s.enabled => s.width.max(0.0).ceil() as i32 + 4,
        _ => 4,
    };
    let rect = PixelRect::new(
        (min_x.floor() as i32).saturating_sub(pad),
        (min_y.floor() as i32).saturating_sub(pad),
        (max_x.ceil() as i32).saturating_add(pad),
        (max_y.ceil() as i32).saturating_add(pad),
    )
    .intersect(&bounds);
    (!rect.is_empty()).then_some(rect)
}

fn upsert_vector_subpath(
    session: &mut Session,
    sub: VectorSubpath,
    fill_color: Option<photon_painter_engine_ui::Rgba8>,
    stroke: Option<ShapeStroke>,
    live_shape: Option<LiveShapeSpec>,
    layer_name: &str,
    add_to_active: bool,
) -> Result<(u64, usize)> {
    let (doc_id, rev, dirty, layer_id, count) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let bounds = PixelRect::from_size(doc.size);
        if add_to_active
            && let Some(active_id) = doc.active_layer_id
            && let Some(layer) = doc.layer_mut(active_id)
            && !layer.locked
            && let LayerKind::Vector(ref mut vec_data) = layer.kind
        {
            vec_data.live_shape = None;
            let dirty = subpath_dirty_rect(&sub, vec_data.stroke, bounds);
            vec_data.path.subpaths.push(sub);
            vec_data.rebuild_cache(bounds);
            let count = vec_data.path.subpaths.len();
            doc.touch();
            (doc.id, doc.revision, dirty, active_id, count)
        } else {
            let dirty = subpath_dirty_rect(&sub, stroke, bounds);
            let id = doc.alloc_layer_id();
            let path = VectorPath { subpaths: vec![sub], fill_rule: FillRule::NonZero, inverted: false };
            let data = VectorLayerData::new_live(path, fill_color, stroke, live_shape, bounds);
            let node = LayerNode::new(id, format!("{layer_name} {id}"), LayerKind::Vector(data));
            let (child_id, _) = doc.insert_into_vector_layer(node).map_err(EngineError::Failed)?;
            doc.touch();
            (doc.id, doc.revision, dirty, child_id, 1)
        }
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok((layer_id, count))
}

fn parse_point2(val: &Value) -> Option<[f64; 2]> {
    let arr = val.as_array()?;
    Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
}

fn knot_from_args(x: f64, y: f64, args: &Value) -> VectorKnot {
    let in_ctrl = args.get("in_ctrl").and_then(parse_point2).unwrap_or([x, y]);
    let out_ctrl = args.get("out_ctrl").and_then(parse_point2).unwrap_or([x, y]);
    let smooth = args.get("smooth").and_then(Value::as_bool).unwrap_or(false);
    VectorKnot { anchor: [x, y], in_ctrl, out_ctrl, smooth, symmetric: false, width_scale: 1.0 }
}

pub fn handle_pen_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let doc_id = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?.id
    };
    let mut knots = Vec::new();
    if let (Some(x), Some(y)) = (args.get("x").and_then(Value::as_f64), args.get("y").and_then(Value::as_f64)) {
        knots.push(knot_from_args(x, y, args));
    }
    let count = knots.len();
    session.slot_mut::<PainterState>()?.active_pen = Some(ActivePenSession { doc_id, knots, resume: None });
    Ok(json!({ "points": count }))
}

pub fn handle_pen_add_point(session: &mut Session, args: &Value) -> Result<Value> {
    let mut x = args.get("x").and_then(Value::as_f64).ok_or_else(|| invalid("painter.pen.addPoint", "missing `x`"))?;
    let mut y = args.get("y").and_then(Value::as_f64).ok_or_else(|| invalid("painter.pen.addPoint", "missing `y`"))?;
    let snap_deg = args.get("snap_deg").and_then(Value::as_f64).filter(|v| *v > 0.0);
    let (doc_id, guides) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.id, doc.guides.clone())
    };
    let ws = session.slot_mut::<PainterState>()?;
    if ws.snap_enabled && ws.show_guides && !guides.is_empty() {
        (x, y) = snap_point_to_guides(x, y, &guides, DEFAULT_SNAP_THRESHOLD_PX);
    }
    let pen = ws.active_pen.get_or_insert_with(|| ActivePenSession { doc_id, knots: Vec::new(), resume: None });
    if pen.doc_id != doc_id {
        *pen = ActivePenSession { doc_id, knots: Vec::new(), resume: None };
    }
    if let (Some(step), Some(prev)) = (snap_deg, pen.knots.last()) {
        [x, y] = snap_angle_from(prev.anchor, [x, y], step);
    }
    let knot = knot_from_args(x, y, args);
    pen.knots.push(knot);
    Ok(json!({ "points": pen.knots.len() }))
}

pub fn handle_pen_drag_handle(session: &mut Session, args: &Value) -> Result<Value> {
    let mut x =
        args.get("x").and_then(Value::as_f64).ok_or_else(|| invalid("painter.pen.dragHandle", "missing `x`"))?;
    let mut y =
        args.get("y").and_then(Value::as_f64).ok_or_else(|| invalid("painter.pen.dragHandle", "missing `y`"))?;
    let break_smooth = args.get("break_smooth").and_then(Value::as_bool).unwrap_or(false);
    let collapse = args.get("collapse").and_then(Value::as_bool).unwrap_or(false);
    let move_anchor = args.get("move_anchor").and_then(Value::as_bool).unwrap_or(false);
    let snap_deg = args.get("snap_deg").and_then(Value::as_f64).filter(|v| *v > 0.0);
    let doc_id = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?.id
    };
    let ws = session.slot_mut::<PainterState>()?;
    let pen = ws
        .active_pen
        .as_mut()
        .filter(|p| p.doc_id == doc_id && !p.knots.is_empty())
        .ok_or_else(|| EngineError::Failed("no active pen path".to_string()))?;
    let last = pen.knots.last_mut().ok_or_else(|| EngineError::Failed("no active pen path".to_string()))?;
    if collapse {
        last.in_ctrl = last.anchor;
        last.out_ctrl = last.anchor;
        last.smooth = false;
    } else if move_anchor {
        let dx = x - last.anchor[0];
        let dy = y - last.anchor[1];
        last.translate(dx, dy);
    } else {
        if let Some(step) = snap_deg {
            [x, y] = snap_angle_from(last.anchor, [x, y], step);
        }
        last.out_ctrl = [x, y];
        if break_smooth {
            last.smooth = false;
        } else {
            last.in_ctrl = [2.0 * last.anchor[0] - x, 2.0 * last.anchor[1] - y];
            last.smooth = true;
        }
    }
    let anchor = last.anchor;
    let in_ctrl = last.in_ctrl;
    let out_ctrl = last.out_ctrl;
    let smooth = last.smooth;
    let count = pen.knots.len();
    Ok(json!({
        "points": count,
        "anchor": anchor,
        "in_ctrl": in_ctrl,
        "out_ctrl": out_ctrl,
        "smooth": smooth,
    }))
}

pub fn handle_pen_pop_point(session: &mut Session, _args: &Value) -> Result<Value> {
    let doc_id = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?.id
    };
    let ws = session.slot_mut::<PainterState>()?;
    let Some(pen) = ws.active_pen.as_mut().filter(|p| p.doc_id == doc_id) else {
        return Ok(json!({ "points": 0, "removed": false }));
    };
    let removed = pen.knots.pop().is_some();
    let remaining = pen.knots.len();
    if remaining == 0 {
        ws.active_pen = None;
    }
    Ok(json!({ "points": remaining, "removed": removed }))
}

pub fn handle_pen_set_options(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    if let Some(rubber) = args.get("rubber_band").and_then(Value::as_bool) {
        ws.pen_rubber_band = rubber;
    }
    Ok(json!({ "rubber_band": ws.pen_rubber_band }))
}

/// Toggles the live Pen anchor between smooth and corner (Curvature tool double-click).
pub fn handle_pen_toggle_smooth(session: &mut Session, args: &Value) -> Result<Value> {
    let doc_id = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?.id
    };
    let ws = session.slot_mut::<PainterState>()?;
    let pen = ws
        .active_pen
        .as_mut()
        .filter(|p| p.doc_id == doc_id && !p.knots.is_empty())
        .ok_or_else(|| EngineError::Failed("no active pen path".to_string()))?;
    let idx = args.get("knot_idx").and_then(Value::as_u64).map(|v| v as usize).unwrap_or(pen.knots.len() - 1);
    if idx >= pen.knots.len() {
        return Err(invalid("painter.pen.toggleSmooth", "knot index out of range"));
    }
    let make_smooth = !pen.knots[idx].smooth;
    if make_smooth {
        let anchors: Vec<[f64; 2]> = pen.knots.iter().map(|k| k.anchor).collect();
        if let Some(smooth) = compute_curvature_knots(&anchors, false).get(idx) {
            pen.knots[idx].in_ctrl = smooth.in_ctrl;
            pen.knots[idx].out_ctrl = smooth.out_ctrl;
        }
    } else {
        pen.knots[idx].in_ctrl = pen.knots[idx].anchor;
        pen.knots[idx].out_ctrl = pen.knots[idx].anchor;
    }
    pen.knots[idx].smooth = make_smooth;
    Ok(json!({ "knot_idx": idx, "smooth": make_smooth }))
}

/// Continues an existing open vector subpath from its nearest endpoint.
pub fn handle_pen_resume_endpoint(session: &mut Session, args: &Value) -> Result<Value> {
    let x = num_arg(args, "x").ok_or_else(|| invalid("painter.pen.resumeEndpoint", "missing `x`"))?;
    let y = num_arg(args, "y").ok_or_else(|| invalid("painter.pen.resumeEndpoint", "missing `y`"))?;
    let tol = num_arg(args, "tolerance").unwrap_or(10.0).max(1.0);
    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let doc_id = doc.id;
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(data) = &layer.kind else {
        return Ok(json!({ "resumed": false }));
    };
    let mut best: Option<(f64, usize, bool)> = None;
    for (si, sub) in data.path.subpaths.iter().enumerate() {
        if sub.closed || sub.knots.is_empty() {
            continue;
        }
        for (ki, end) in [sub.knots.first(), sub.knots.last()].into_iter().flatten().enumerate() {
            let reverse = ki == 1;
            let d = (x - end.anchor[0]).hypot(y - end.anchor[1]);
            if d <= tol && best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, si, reverse));
            }
        }
    }
    let Some((_, si, reverse)) = best else {
        return Ok(json!({ "resumed": false }));
    };
    let mut knots = data.path.subpaths[si].knots.clone();
    if reverse {
        knots.reverse();
        for knot in &mut knots {
            std::mem::swap(&mut knot.in_ctrl, &mut knot.out_ctrl);
        }
    }
    let count = knots.len();
    session.slot_mut::<PainterState>()?.active_pen =
        Some(ActivePenSession { doc_id, knots, resume: Some(PenResumeTarget { layer_id, subpath_idx: si }) });
    Ok(json!({ "resumed": true, "points": count, "layer_id": layer_id, "subpath_idx": si }))
}

/// Inserts a shape-preserving anchor on a segment of the active vector layer's path.
pub fn handle_path_insert_anchor(session: &mut Session, args: &Value) -> Result<Value> {
    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let doc_id = doc.id;
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(data) = &layer.kind else {
        return Err(EngineError::Failed("active layer is not a vector layer".to_string()));
    };
    let si = args.get("subpath_idx").and_then(Value::as_u64).map(|v| v as usize).unwrap_or(0);
    let Some(sub) = data.path.subpaths.get(si) else {
        return Err(invalid("painter.path.insertAnchorOnSegment", "subpath index out of range"));
    };
    let hit = if let Some(t) = num_arg(args, "t") {
        let segment = args.get("segment_idx").and_then(Value::as_u64).map(|v| v as usize).unwrap_or(0);
        Some((segment, t))
    } else {
        let x = num_arg(args, "x").ok_or_else(|| invalid("painter.path.insertAnchorOnSegment", "missing `x`"))?;
        let y = num_arg(args, "y").ok_or_else(|| invalid("painter.path.insertAnchorOnSegment", "missing `y`"))?;
        let tol = num_arg(args, "tolerance").unwrap_or(10.0).max(1.0);
        nearest_on_subpath(sub, [x, y]).filter(|h| h.distance <= tol).map(|h| (h.segment, h.t))
    };
    let Some((segment, t)) = hit else {
        return Err(invalid("painter.path.insertAnchorOnSegment", "no segment available"));
    };

    let (rev, dirty, inserted) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let size = doc.size;
        let layer = doc.layer_mut(layer_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
        let LayerKind::Vector(ref mut data) = layer.kind else {
            return Err(EngineError::Failed("active layer is not a vector layer".to_string()));
        };
        let inserted = crate::curve_math::insert_anchor(&mut data.path.subpaths[si], segment, t)
            .ok_or_else(|| invalid("painter.path.insertAnchorOnSegment", "segment index out of range"))?;
        let dirty = vector_data_dirty_rect(data, size);
        data.rebuild_cache(PixelRect::from_size(size));
        doc.touch();
        (doc.revision, dirty, inserted)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({ "subpath_idx": si, "segment_idx": segment, "knot_idx": inserted, "t": t }))
}

pub fn handle_pen_close(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit_pts: Option<Vec<[f64; 2]>> =
        args.get("points").and_then(Value::as_array).map(|arr| arr.iter().filter_map(parse_point2).collect());
    // Open paths are the default; only an explicit close gesture passes `closed: true`.
    let closed = args.get("closed").and_then(Value::as_bool).unwrap_or(false);
    let curve = args.get("curve").and_then(Value::as_bool).unwrap_or(false);
    let (mut knots, resume) = if let Some(pts) = explicit_pts {
        if pts.len() < 2 {
            return Err(invalid("painter.pen.close", "pen path needs at least 2 anchor points"));
        }
        session.slot_mut::<PainterState>()?.active_pen = None;
        (pts.into_iter().map(|[x, y]| VectorKnot::corner(x, y)).collect(), None)
    } else {
        let ws = session.slot_mut::<PainterState>()?;
        let Some(pen) = ws.active_pen.as_ref() else {
            return Err(EngineError::Failed("no active pen path".to_string()));
        };
        if pen.knots.len() < 2 {
            return Err(invalid("painter.pen.close", "pen path needs at least 2 anchor points"));
        }
        let taken = ws.active_pen.take().ok_or_else(|| EngineError::Failed("no active pen path".to_string()))?;
        (taken.knots, taken.resume)
    };
    if curve && knots.len() >= 2 {
        let anchors: Vec<[f64; 2]> = knots.iter().map(|k| k.anchor).collect();
        let smoothed = compute_curvature_knots(&anchors, closed);
        for (knot, smooth) in knots.iter_mut().zip(smoothed) {
            if knot.smooth {
                knot.in_ctrl = smooth.in_ctrl;
                knot.out_ctrl = smooth.out_ctrl;
            } else {
                // Double-clicked corners stay sharp; only auto-smooth anchors get Catmull-Rom handles.
                knot.in_ctrl = knot.anchor;
                knot.out_ctrl = knot.anchor;
            }
        }
    }
    let (path_op, fill, stroke, add_to_active) = {
        let ws = session.slot::<PainterState>()?;
        let fill = if closed && ws.shape_fill_enabled { Some(ws.fg_color) } else { None };
        let stroke = (!closed || ws.shape_stroke_enabled).then(|| ShapeStroke {
            enabled: true,
            width: ws.shape_stroke_width.max(1.5),
            color: if closed { ws.bg_color } else { ws.fg_color },
            cap: ws.shape_stroke_cap,
            join: ws.shape_stroke_join,
            align: ws.shape_stroke_align,
            dash: ws.shape_stroke_dash,
            arrowhead: if closed { ArrowheadKind::None } else { ws.shape_arrowhead },
        });
        (ws.shape_path_op, fill, stroke, ws.shape_add_to_active)
    };
    let sub = VectorSubpath { knots, closed, op: path_op };

    if let Some(target) = resume {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.active_doc_mut() {
            let size = doc.size;
            let bounds = PixelRect::from_size(size);
            let applied: Option<Option<PixelRect>> = 'resume: {
                let Some(layer) = doc.layer_mut(target.layer_id) else {
                    break 'resume None;
                };
                if layer.locked {
                    break 'resume None;
                }
                let LayerKind::Vector(ref mut data) = layer.kind else {
                    break 'resume None;
                };
                let Some(old) = data.path.subpaths.get_mut(target.subpath_idx) else {
                    break 'resume None;
                };
                old.knots = sub.knots.clone();
                old.closed = sub.closed;
                old.op = sub.op;
                data.rebuild_cache(bounds);
                Some(vector_data_dirty_rect(data, size))
            };
            if let Some(dirty) = applied {
                doc.touch();
                let (doc_id, rev) = (doc.id, doc.revision);
                session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
                return Ok(json!({ "layer_id": target.layer_id, "closed": closed, "resumed": true }));
            }
        }
    }
    let (layer_id, _) = upsert_vector_subpath(session, sub, fill, stroke, None, "Pen Path", add_to_active)?;
    Ok(json!({ "layer_id": layer_id, "closed": closed, "resumed": false }))
}

pub fn handle_pen_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let had = session.slot_mut::<PainterState>()?.active_pen.take().is_some();
    Ok(json!({ "cancelled": had }))
}

/// Commits the live Pen path as an open contour (`Enter` / Options Bar `Finish Open Path`).
pub fn handle_pen_finish_open(session: &mut Session, args: &Value) -> Result<Value> {
    let mut merged = args.clone();
    if let Value::Object(map) = &mut merged {
        map.insert("closed".to_string(), Value::Bool(false));
    }
    handle_pen_close(session, &merged)
}

pub fn handle_path_to_selection(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let active_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let size = doc.size;
    let layer = doc.layer(active_id).ok_or_else(|| EngineError::Failed("active layer not found".to_string()))?;
    let LayerKind::Vector(vec_data) = &layer.kind else {
        return Err(EngineError::Failed(format!("layer `{}` is not a Vector layer", layer.name)));
    };
    let bounds = PixelRect::from_size(size);
    let rast = vec_data.path.compile_fill_rasterizer(DEFAULT_FLATTEN_TOL);
    let cov = rast.render(bounds);
    let mask = SelectionMask::from_coverage(&cov, size);
    doc.selection = (!mask.is_empty()).then_some(mask);
    doc.touch_selection();
    Ok(json!({ "layer_id": active_id, "selected": true }))
}

fn recolor_text_layers(session: &mut Session, layer_ids: &[u64], color: Rgba8) -> Result<usize> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let system_loaded = slot.fonts.system_loaded;
    let Some(doc) = slot.active_doc_mut() else {
        return Err(EngineError::Failed("no active document".to_string()));
    };
    let bounds = PixelRect::from_size(doc.size);
    let dpi = doc.dpi;
    let mut touched = 0_usize;
    for id in layer_ids {
        if let Some(layer) = doc.layer_mut(*id)
            && let LayerKind::Text(data) = &mut layer.kind
        {
            data.color = color;
            data.rebuild_cache(bounds, dpi, system_loaded);
            touched += 1;
        }
    }
    if touched > 0 {
        doc.touch();
    }
    Ok(touched)
}

/// Recolours named Text layers and rasterizes them again, as one undoable step.
pub fn handle_text_recolor(session: &mut Session, args: &Value) -> Result<Value> {
    let color =
        args.get("color").and_then(parse_rgba).ok_or_else(|| invalid("painter.text.recolor", "missing `color`"))?;
    let layer_ids: Vec<u64> = args
        .get("layer")
        .and_then(Value::as_u64)
        .into_iter()
        .chain(args.get("layers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64))
        .collect();
    if layer_ids.is_empty() {
        return Err(invalid("painter.text.recolor", "missing `layer` or `layers`"));
    }
    let recolored = recolor_text_layers(session, &layer_ids, color)?;
    Ok(json!({ "recolored": recolored, "color": [color.r, color.g, color.b, color.a] }))
}

pub fn handle_text_set_style(session: &mut Session, args: &Value) -> Result<Value> {
    let family = args.get("family").and_then(Value::as_str).map(|s| s.trim().to_string());
    let size_pt = num_arg(args, "size_pt").map(|v| (v as f32).clamp(6.0, 400.0));
    let line_height = num_arg(args, "line_height")
        .or_else(|| num_arg(args, "line_height_mul"))
        .or_else(|| num_arg(args, "leading"))
        .map(|v| (v as f32).clamp(0.5, 4.0));
    let tracking = num_arg(args, "tracking").map(|v| (v as f32).clamp(-50.0, 200.0));
    let align = args
        .get("align")
        .and_then(Value::as_str)
        .map(|s| TextAlign::from_id(s).ok_or_else(|| invalid("painter.text.setStyle", format!("unknown align `{s}`"))))
        .transpose()?;
    let color = args.get("color").and_then(parse_rgba);
    let layer_ids: Vec<u64> = args
        .get("layer")
        .and_then(Value::as_u64)
        .into_iter()
        .chain(args.get("layers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64))
        .collect();

    if let Some(sz) = size_pt {
        session.slot_mut::<PainterState>()?.type_size_pt = sz;
    }
    if let Some(lh) = line_height {
        session.slot_mut::<PainterState>()?.type_line_height = lh;
    }
    if let Some(tr) = tracking {
        session.slot_mut::<PainterState>()?.type_tracking = tr;
    }
    if let Some(al) = align {
        session.slot_mut::<PainterState>()?.type_align = al;
    }
    if let Some(fam) = family {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        if !fam.eq_ignore_ascii_case("Noto Sans") {
            docs.fonts.ensure_system_fonts_loaded();
        }
        docs.fonts.active_family = fam;
    }
    if let Some(recolor) = color
        && !layer_ids.is_empty()
    {
        recolor_text_layers(session, &layer_ids, recolor)?;
    }
    crate::inline_text_handlers::sync_active_inline_text_from_ws(session)?;
    let ws = session.slot::<PainterState>()?;
    let active_family = session.slot::<PainterDocumentSlot>()?.fonts.active_family.clone();
    Ok(json!({
        "family": active_family,
        "size_pt": ws.type_size_pt,
        "line_height": ws.type_line_height,
        "tracking": ws.type_tracking,
        "align": ws.type_align.id(),
    }))
}

pub fn handle_text_create(session: &mut Session, args: &Value) -> Result<Value> {
    let body = args
        .get("body")
        .or_else(|| args.get("text"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("painter.text.create", "missing non-empty `body` string"))?
        .to_string();

    let ws = session.slot::<PainterState>()?.clone();
    let default_family = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        docs.fonts.ensure_system_fonts_loaded();
        docs.fonts.active_family.clone()
    };
    let family = args
        .get("family")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map_or(default_family, str::to_string);
    let size_pt = num_arg(args, "size_pt").map_or(ws.type_size_pt, |v| (v as f32).clamp(6.0, 400.0));
    let align = args.get("align").and_then(Value::as_str).and_then(TextAlign::from_id).unwrap_or(ws.type_align);
    let color = args.get("color").and_then(parse_rgba).unwrap_or(ws.fg_color);
    let line_height_mul = num_arg(args, "line_height")
        .or_else(|| num_arg(args, "line_height_mul"))
        .or_else(|| num_arg(args, "leading"))
        .map_or(ws.type_line_height, |v| (v as f32).clamp(0.5, 4.0));
    let tracking = num_arg(args, "tracking").map_or(ws.type_tracking, |v| (v as f32).clamp(-50.0, 200.0));

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let system_loaded = slot.fonts.system_loaded;
    slot.fonts.active_family = family.clone();
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let x = num_arg(args, "x").unwrap_or_else(|| f64::from(doc.size.width) * 0.15);
    let y = num_arg(args, "y").unwrap_or_else(|| f64::from(doc.size.height) * 0.25);

    let mut data = TextLayerData {
        body: body.clone(),
        family: family.clone(),
        size_pt,
        color,
        origin: [x, y],
        align,
        line_height_mul,
        tracking,
        cache: crate::surface::TiledSurface::empty(),
    };
    let bounds = PixelRect::from_size(doc.size);
    data.rebuild_cache(bounds, doc.dpi, system_loaded);

    let id = doc.alloc_layer_id();
    let snippet: String = body.lines().next().unwrap_or("Text").chars().take(18).collect();
    let (child_id, _) = doc
        .insert_into_vector_layer(LayerNode::new(id, snippet, LayerKind::Text(data)))
        .map_err(EngineError::Failed)?;
    doc.touch();
    Ok(json!({ "layer_id": child_id, "family": family, "size_pt": size_pt, "x": x, "y": y }))
}

pub fn handle_dialog_type(session: &mut Session, args: &Value) -> Result<Value> {
    let (cx, cy, families, active_family) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        slot.fonts.ensure_system_fonts_loaded();
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let mut fams = vec!["Noto Sans".to_string()];
        for f in &slot.fonts.families {
            if !f.eq_ignore_ascii_case("Noto Sans") && fams.len() < 40 {
                fams.push(f.clone());
            }
        }
        (f64::from(doc.size.width) * 0.2, f64::from(doc.size.height) * 0.3, fams, slot.fonts.active_family.clone())
    };
    let x = args.get("x").and_then(Value::as_f64).unwrap_or(cx).round();
    let y = args.get("y").and_then(Value::as_f64).unwrap_or(cy).round();
    let ws = session.slot::<PainterState>()?.clone();
    let selected_fam = if families.contains(&active_family) { active_family } else { "Noto Sans".to_string() };

    let fields = vec![
        DialogFieldSpec {
            key: "body".to_string(),
            label: "Text Content".to_string(),
            label_key: Some("painter.type.body".to_string()),
            kind: DialogFieldKind::Text,
            disabled: false,
        },
        DialogFieldSpec {
            key: "family".to_string(),
            label: "Font Family".to_string(),
            label_key: Some("painter.type.family".to_string()),
            kind: DialogFieldKind::Select { options: families },
            disabled: false,
        },
        DialogFieldSpec {
            key: "size_pt".to_string(),
            label: "Size (pt)".to_string(),
            label_key: Some("painter.type.size".to_string()),
            kind: DialogFieldKind::Number { min: 6.0, max: 200.0, step: 1.0 },
            disabled: false,
        },
        DialogFieldSpec {
            key: "align".to_string(),
            label: "Alignment".to_string(),
            label_key: Some("painter.type.align".to_string()),
            kind: DialogFieldKind::LocalizedSelect {
                options: vec![
                    DialogChoice { value: "Left".to_string(), label: "painter.type.align.left".to_string() },
                    DialogChoice { value: "Center".to_string(), label: "painter.type.align.center".to_string() },
                    DialogChoice { value: "Right".to_string(), label: "painter.type.align.right".to_string() },
                ],
            },
            disabled: false,
        },
        DialogFieldSpec {
            key: "x".to_string(),
            label: "Origin X".to_string(),
            label_key: Some("painter.type.x".to_string()),
            kind: DialogFieldKind::Number { min: 0.0, max: 32_768.0, step: 1.0 },
            disabled: false,
        },
        DialogFieldSpec {
            key: "y".to_string(),
            label: "Origin Y".to_string(),
            label_key: Some("painter.type.y".to_string()),
            kind: DialogFieldKind::Number { min: 0.0, max: 32_768.0, step: 1.0 },
            disabled: false,
        },
    ];
    let buttons = vec![
        DialogButton {
            id: "cancel".to_string(),
            label: "Cancel".to_string(),
            label_key: Some("ui.button.cancel".to_string()),
            command_id: "ui.dialog.cancel".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: true,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "confirm".to_string(),
            label: "OK".to_string(),
            label_key: Some("ui.button.ok".to_string()),
            command_id: "painter.text.create".to_string(),
            params: json!({}),
            use_dialog_fields: true,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
    ];
    let res = session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.type",
            "title": "Add Text Layer",
            "title_key": "painter.type.dialog_title",
            "confirm_command": "painter.text.create",
            "fields": {
                "body": "PhotonCZ",
                "family": selected_fam,
                "size_pt": ws.type_size_pt,
                "align": ws.type_align.label(),
                "x": x,
                "y": y,
            },
            "field_specs": fields,
            "buttons": buttons,
        }),
    ))?;
    Ok(res.data)
}

pub fn handle_layer_rasterize(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer_mut(id).ok_or_else(|| EngineError::Failed("layer not found".to_string()))?;
    if layer.locked {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    let rasterized = match &layer.kind {
        LayerKind::Vector(v) => v.cache.clone(),
        LayerKind::Blend(b) => b.cache.clone(),
        LayerKind::Text(t) => t.cache.clone(),
        LayerKind::GradientFill(g) => g.cache.clone(),
        other => {
            return Err(EngineError::Failed(format!(
                "layer `{}` ({}) is already raster or group",
                layer.name,
                other.kind_name()
            )));
        }
    };
    layer.kind = LayerKind::Raster(rasterized);
    doc.touch();
    Ok(json!({ "layer_id": id, "kind": "Raster" }))
}

/// Converts the active (or specified) `Text` layer into an editable cubic Bézier `Vector` layer (undoable).
pub fn handle_text_to_path(session: &mut Session, args: &Value) -> Result<Value> {
    let explicit_id = args.get("layer").or_else(|| args.get("layer_id")).and_then(Value::as_u64);
    let (doc_id, rev, dirty, lid, subpath_count, knot_count) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let system_loaded = slot.fonts.system_loaded;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let lid =
            explicit_id.or(doc.active_layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let bounds = PixelRect::from_size(doc.size);
        let dpi = doc.dpi;
        let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        if layer.locked {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let LayerKind::Text(ref text_data) = layer.kind else {
            return Err(EngineError::Failed(format!("layer `{}` is not a text layer", layer.name)));
        };
        let path = crate::text::text_to_vector_path(text_data, dpi, system_loaded);
        if path.subpaths.is_empty() {
            return Err(EngineError::Failed("text layer has no convertible glyph outlines".to_string()));
        }
        let subpath_count = path.subpaths.len();
        let knot_count: usize = path.subpaths.iter().map(|s| s.knots.len()).sum();
        let vec_data = VectorLayerData::new(path, Some(text_data.color), None, bounds);
        let dirty = vec_data.tight_bounds(bounds);
        layer.kind = LayerKind::Vector(vec_data);
        doc.touch();
        (doc.id, doc.revision, dirty, lid, subpath_count, knot_count)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, rev, dirty);
    Ok(json!({
        "layer_id": lid,
        "kind": "Vector",
        "subpath_count": subpath_count,
        "knot_count": knot_count,
    }))
}
