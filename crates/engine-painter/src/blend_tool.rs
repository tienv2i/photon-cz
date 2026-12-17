//! Blend Tool (`PainterTool::Blend`) click-to-blend & on-canvas Easing/Color-Shift widget (`L2`, zero GUI).
//!
//! Inspired by `vectorcraft/crates/tools/src/{meshblend,blendwidget}.rs`.

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::blend_spec::{BlendLayerData, BlendSpacing, BlendSpec};
use crate::doc::{LayerKind, LayerNode, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::shapes::VectorPath;
use crate::tools::PainterState;
use crate::vector_ops::remove_layers_by_ids_rec;

/// Half-length of each on-canvas widget track in screen pixels.
const TRACK_HALF_SCREEN_PX: f64 = 44.0;
/// Perpendicular offset of the Ramp (above) and Color Shift (below) tracks from the spine midpoint.
const TRACK_OFFSET_SCREEN_PX: f64 = 18.0;

/// Stored first pick for click-to-blend chaining (`BlendTool`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlendFirstPick {
    pub doc_id: u64,
    pub layer_id: u64,
    pub anchor_idx: Option<usize>,
}

/// On-canvas geometry for the two Blend spine widgets (Easing Ramp & Color Shift) in document coords.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlendWidgetGeometry {
    pub layer_id: u64,
    pub midpoint: [f64; 2],
    pub dir: [f64; 2],
    pub perp: [f64; 2],
    pub ramp_handle: Option<[f64; 2]>,
    pub ramp_track: Option<([f64; 2], [f64; 2])>,
    pub color_handle: [f64; 2],
    pub color_track: ([f64; 2], [f64; 2]),
}

fn spine_midpoint_and_dir(path: &VectorPath) -> ([f64; 2], [f64; 2]) {
    let Some(sub) = path.subpaths.first() else {
        return ([0.0, 0.0], [1.0, 0.0]);
    };
    let (poly, _) = sub.to_polyline(1.0);
    if poly.len() < 2 {
        return poly.first().map_or(([0.0, 0.0], [1.0, 0.0]), |&(x, y)| ([x, y], [1.0, 0.0]));
    }
    let mut cum = Vec::with_capacity(poly.len());
    cum.push(0.0_f64);
    for w in poly.windows(2) {
        let prev = cum.last().copied().unwrap_or(0.0);
        cum.push(prev + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1));
    }
    let total = cum.last().copied().unwrap_or(0.0);
    if total <= 1e-6 {
        return ([poly[0].0, poly[0].1], [1.0, 0.0]);
    }
    let half = total * 0.5;
    let mut idx = 0usize;
    while idx + 2 < cum.len() && cum[idx + 1] < half {
        idx += 1;
    }
    let s0 = cum[idx];
    let s1 = cum[idx + 1];
    let frac = if (s1 - s0) > 1e-9 { ((half - s0) / (s1 - s0)).clamp(0.0, 1.0) } else { 0.0 };
    let p0 = poly[idx];
    let p1 = poly[idx + 1];
    let mid = [p0.0 + (p1.0 - p0.0) * frac, p0.1 + (p1.1 - p0.1) * frac];
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let len = dx.hypot(dy).max(1e-6);
    (mid, [dx / len, dy / len])
}

/// Computes the on-canvas Ramp and Color Shift widget handle positions for the active Live Blend.
pub fn blend_widget_geometry(doc: &PainterDocument, zoom: f64) -> Option<BlendWidgetGeometry> {
    let lid = doc.active_layer_id?;
    let LayerKind::Blend(blend) = &doc.layer(lid)?.kind else {
        return None;
    };
    let spine = blend.effective_spine();
    let (mid, dir) = spine_midpoint_and_dir(&spine);
    let perp = [-dir[1], dir[0]];
    let inv_zoom = 1.0 / zoom.max(0.1);
    let half = TRACK_HALF_SCREEN_PX * inv_zoom;
    let off = TRACK_OFFSET_SCREEN_PX * inv_zoom;

    let (ramp_handle, ramp_track) = if !blend.spec.no_spine {
        let center = [mid[0] - perp[0] * off, mid[1] - perp[1] * off];
        let a = [center[0] - dir[0] * half, center[1] - dir[1] * half];
        let b = [center[0] + dir[0] * half, center[1] + dir[1] * half];
        let u = blend.spec.ease.ramp.clamp(0.0, 1.0);
        let h = [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
        (Some(h), Some((a, b)))
    } else {
        (None, None)
    };

    let c_center = [mid[0] + perp[0] * off, mid[1] + perp[1] * off];
    let ca = [c_center[0] - dir[0] * half, c_center[1] - dir[1] * half];
    let cb = [c_center[0] + dir[0] * half, c_center[1] + dir[1] * half];
    let cu = ((blend.spec.color_shift.clamp(-100.0, 100.0) + 100.0) / 200.0).clamp(0.0, 1.0);
    let ch = [ca[0] + (cb[0] - ca[0]) * cu, ca[1] + (cb[1] - ca[1]) * cu];

    Some(BlendWidgetGeometry {
        layer_id: lid,
        midpoint: mid,
        dir,
        perp,
        ramp_handle,
        ramp_track,
        color_handle: ch,
        color_track: (ca, cb),
    })
}

/// Projects a pointer position onto the `"ramp"` (`0..=100`) or `"color_shift"` (`-100..=100`) track.
pub fn project_widget_value(geom: &BlendWidgetGeometry, control: &str, doc_pos: [f64; 2]) -> f64 {
    let (a, b) = match control {
        "ramp" => geom.ramp_track.unwrap_or(geom.color_track),
        _ => geom.color_track,
    };
    let vx = b[0] - a[0];
    let vy = b[1] - a[1];
    let len2 = (vx * vx + vy * vy).max(1e-9);
    let t = (((doc_pos[0] - a[0]) * vx + (doc_pos[1] - a[1]) * vy) / len2).clamp(0.0, 1.0);
    if control == "ramp" { (t * 100.0).round() } else { (t * 200.0 - 100.0).round() }
}

fn nearest_anchor_in_path(path: &VectorPath, x: f64, y: f64, tol: f64) -> Option<usize> {
    let sub = path.subpaths.first()?;
    let tol2 = tol * tol;
    let mut best: Option<(f64, usize)> = None;
    for (i, k) in sub.knots.iter().enumerate() {
        let d2 = (k.anchor[0] - x).powi(2) + (k.anchor[1] - y).powi(2);
        if d2 <= tol2 && best.is_none_or(|(bd, _)| d2 < bd) {
            best = Some((d2, i));
        }
    }
    best.map(|(_, i)| i)
}

fn hit_blend_or_vector_at(doc: &PainterDocument, x: f64, y: f64, tol: f64) -> Option<(u64, Option<usize>)> {
    let ix = x.round() as i32;
    let iy = y.round() as i32;
    let mut stack: Vec<&LayerNode> = Vec::new();
    fn push_rec<'a>(layers: &'a [LayerNode], out: &mut Vec<&'a LayerNode>) {
        for l in layers.iter().rev() {
            if !l.visible || l.locked {
                continue;
            }
            match &l.kind {
                LayerKind::Group { children, .. } => push_rec(children, out),
                LayerKind::Vector(_) | LayerKind::Blend(_) => out.push(l),
                _ => {}
            }
        }
    }
    push_rec(&doc.layers, &mut stack);
    for l in stack {
        match &l.kind {
            LayerKind::Vector(v) => {
                if let Some(a) = nearest_anchor_in_path(&v.path, x, y, tol) {
                    return Some((l.id, Some(a)));
                }
                if v.cache.read_pixel(ix, iy)[3] > 0 {
                    return Some((l.id, None));
                }
            }
            LayerKind::Blend(b) if b.cache.read_pixel(ix, iy)[3] > 0 => {
                return Some((l.id, None));
            }
            _ => {}
        }
    }
    None
}

fn replace_layer_rec(layers: &mut [LayerNode], target_id: u64, node: LayerNode) -> bool {
    if let Some(pos) = layers.iter().position(|l| l.id == target_id) {
        layers[pos] = node;
        return true;
    }
    for l in layers.iter_mut() {
        if let LayerKind::Group { children, .. } = &mut l.kind
            && replace_layer_rec(children, target_id, node.clone())
        {
            return true;
        }
    }
    false
}

/// Click-to-blend handler for `PainterTool::Blend`: picks 1st object/anchor, then blends or appends on 2nd click.
pub fn handle_path_blend_click(session: &mut Session, args: &Value) -> Result<Value> {
    let x = args.get("x").and_then(Value::as_f64).unwrap_or(0.0);
    let y = args.get("y").and_then(Value::as_f64).unwrap_or(0.0);
    let tol = args.get("tolerance").and_then(Value::as_f64).unwrap_or(10.0).max(2.0);

    let (doc_id, hit) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.id, hit_blend_or_vector_at(doc, x, y, tol))
    };

    let Some((hit_id, hit_anchor)) = hit else {
        session.slot_mut::<PainterState>()?.blend_first_pick = None;
        return Ok(json!({ "stage": "cleared" }));
    };

    let prev_pick = session.slot::<PainterState>()?.blend_first_pick.filter(|p| p.doc_id == doc_id);
    let Some(first) = prev_pick else {
        session.slot_mut::<PainterState>()?.blend_first_pick =
            Some(BlendFirstPick { doc_id, layer_id: hit_id, anchor_idx: hit_anchor });
        if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc_mut().filter(|d| d.id == doc_id)
        {
            doc.active_layer_id = Some(hit_id);
        }
        return Ok(json!({ "stage": "first", "layer_id": hit_id, "anchor_idx": hit_anchor }));
    };

    if first.layer_id == hit_id {
        session.slot_mut::<PainterState>()?.blend_first_pick =
            Some(BlendFirstPick { doc_id, layer_id: hit_id, anchor_idx: hit_anchor });
        return Ok(json!({ "stage": "first", "layer_id": hit_id, "anchor_idx": hit_anchor }));
    }

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let Some(first_layer) = doc.layer(first.layer_id).cloned() else {
        return Ok(json!({ "stage": "cleared" }));
    };
    let Some(second_layer) = doc.layer(hit_id).cloned() else {
        return Ok(json!({ "stage": "cleared" }));
    };

    let result_blend_id = match (&first_layer.kind, &second_layer.kind) {
        (LayerKind::Blend(_), LayerKind::Vector(_)) => {
            remove_layers_by_ids_rec(&mut doc.layers, &[hit_id]);
            if let Some(layer) = doc.layer_mut(first.layer_id)
                && let LayerKind::Blend(b) = &mut layer.kind
            {
                b.keys.push(second_layer);
                while b.spec.starts.len() + 1 < b.keys.len() {
                    b.spec.starts.push(None);
                }
                b.spec.starts.push(hit_anchor.map(|a| a as u32));
                b.rebuild_cache(bounds);
            }
            first.layer_id
        }
        (LayerKind::Vector(_), LayerKind::Vector(_)) => {
            let mut spec = BlendSpec { spacing: BlendSpacing::Steps(5), ..BlendSpec::default() };
            if first.anchor_idx.is_some() || hit_anchor.is_some() {
                spec.starts = vec![first.anchor_idx.map(|a| a as u32), hit_anchor.map(|a| a as u32)];
            }
            let blend_data = BlendLayerData::new(vec![first_layer, second_layer], spec, bounds);
            let bid = doc.alloc_layer_id();
            let node = LayerNode::new(bid, "Blend (5)".to_string(), LayerKind::Blend(Box::new(blend_data)));
            remove_layers_by_ids_rec(&mut doc.layers, &[hit_id]);
            let _ = replace_layer_rec(&mut doc.layers, first.layer_id, node);
            bid
        }
        _ => {
            session.slot_mut::<PainterState>()?.blend_first_pick =
                Some(BlendFirstPick { doc_id, layer_id: hit_id, anchor_idx: hit_anchor });
            return Ok(json!({ "stage": "first", "layer_id": hit_id, "anchor_idx": hit_anchor }));
        }
    };

    doc.active_layer_id = Some(result_blend_id);
    doc.move_layer_selection.clear();
    doc.touch();
    // Chain onto the created/updated blend so a 3rd click immediately appends another key.
    session.slot_mut::<PainterState>()?.blend_first_pick =
        Some(BlendFirstPick { doc_id, layer_id: result_blend_id, anchor_idx: None });
    Ok(json!({ "stage": "blended", "blend_id": result_blend_id }))
}

/// Non-undoable live drag preview for on-canvas Ramp or Color Shift widget handles.
pub fn handle_path_blend_widget_preview(session: &mut Session, args: &Value) -> Result<Value> {
    let control = args.get("control").and_then(Value::as_str).unwrap_or("ramp");
    let value = args.get("value").and_then(Value::as_f64).unwrap_or(0.0);

    // Lazily snapshot pre-drag spec on first preview event.
    let need_snap = session.slot::<PainterState>()?.active_blend_preview.is_none();
    if need_snap {
        let snap = {
            let slot = session.slot::<PainterDocumentSlot>()?;
            slot.active_doc().and_then(|d| {
                let l = d.active_layer()?;
                let LayerKind::Blend(b) = &l.kind else { return None };
                Some((d.id, l.id, l.name.clone(), b.spec.clone()))
            })
        };
        session.slot_mut::<PainterState>()?.active_blend_preview = snap;
    }

    let key = if control == "ramp" { "ramp" } else { "color_shift" };
    crate::vector_blend::handle_path_blend_preview(session, &json!({ key: value }))
}

/// Undoable commit for on-canvas Ramp or Color Shift widget drag.
pub fn handle_path_blend_widget_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let control = args.get("control").and_then(Value::as_str).unwrap_or("ramp");
    let value = args.get("value").and_then(Value::as_f64).unwrap_or(0.0);
    let key = if control == "ramp" { "ramp" } else { "color_shift" };
    crate::vector_blend::handle_path_blend_options(session, &json!({ key: value }))
}
