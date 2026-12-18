//! Layer translation and interactive Move transactions.

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::mask::{LayerEditTarget, LayerMask};
use crate::sidebar_ops::{DEFAULT_SNAP_THRESHOLD_PX, snap_bbox_delta_to_guides, snap_coord_to_guides};
use crate::tools::{ActiveMoveSession, MoveLayerBase, PainterState};

pub(crate) fn any_descendant_locked(layer: &LayerNode) -> bool {
    if layer.locked {
        return true;
    }
    match &layer.kind {
        LayerKind::Group { children, .. } => children.iter().any(any_descendant_locked),
        _ => false,
    }
}

pub fn layer_content_bounds(layer: &LayerNode, mask_only: bool) -> Option<PixelRect> {
    if mask_only {
        return layer.mask.as_ref().and_then(LayerMask::content_bounds);
    }
    let body = match &layer.kind {
        LayerKind::Raster(surf) => surf.content_bounds(),
        LayerKind::File(f) => f.surface.content_bounds(),
        LayerKind::Vector(vec_data) => vec_data.cache.content_bounds(),
        LayerKind::Blend(blend_data) => blend_data.cache.content_bounds(),
        LayerKind::Text(text_data) => text_data.cache.content_bounds(),
        LayerKind::GradientFill(grad) => grad.cache.content_bounds(),
        LayerKind::Group { children, .. } => {
            let mut acc = PixelRect::EMPTY;
            for child in children {
                if let Some(cb) = layer_content_bounds(child, false) {
                    acc = acc.union(&cb);
                }
            }
            (!acc.is_empty()).then_some(acc)
        }
        LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {
            layer.mask.as_ref().and_then(LayerMask::content_bounds)
        }
    };
    if let (Some(b), Some(m)) = (body, layer.mask.as_ref().filter(|m| m.linked).and_then(LayerMask::content_bounds)) {
        Some(b.union(&m))
    } else {
        body
    }
}

fn translate_kind_from_base(
    base: &LayerKind,
    dx: f64,
    dy: f64,
    bounds: PixelRect,
    dpi: u16,
    fonts_loaded: bool,
) -> LayerKind {
    let ix = dx.round() as i32;
    let iy = dy.round() as i32;
    match base {
        LayerKind::Raster(surf) => LayerKind::Raster(surf.translated(ix, iy, None)),
        LayerKind::File(f) => LayerKind::File(crate::doc::FileLayerData {
            path: f.path.clone(),
            surface: f.surface.translated(ix, iy, None),
        }),
        LayerKind::Clone { source_id } => LayerKind::Clone { source_id: *source_id },
        LayerKind::Vector(vec_data) => {
            let mut next = vec_data.clone();
            next.translate(dx, dy, Some(bounds));
            LayerKind::Vector(next)
        }
        LayerKind::Blend(blend_data) => {
            let mut next = blend_data.as_ref().clone();
            for key in &mut next.keys {
                key.kind = translate_kind_from_base(&key.kind, dx, dy, bounds, dpi, fonts_loaded);
            }
            if let Some(spine) = &mut next.spec.spine {
                for sub in &mut spine.subpaths {
                    for k in &mut sub.knots {
                        k.anchor[0] += dx;
                        k.anchor[1] += dy;
                        k.in_ctrl[0] += dx;
                        k.in_ctrl[1] += dy;
                        k.out_ctrl[0] += dx;
                        k.out_ctrl[1] += dy;
                    }
                }
            }
            next.rebuild_cache(bounds);
            LayerKind::Blend(Box::new(next))
        }
        LayerKind::Text(text_data) => {
            let mut next = text_data.clone();
            next.translate(dx, dy, Some(bounds), dpi, fonts_loaded);
            LayerKind::Text(next)
        }
        LayerKind::GradientFill(grad) => {
            let mut next = grad.clone();
            next.translate(dx, dy, crate::geom::PixelSize { width: bounds.width(), height: bounds.height() });
            LayerKind::GradientFill(next)
        }
        LayerKind::Group { children, pass_through, vector_layer } => {
            let next_children = children
                .iter()
                .map(|c| {
                    let mut cloned = c.clone();
                    translate_layer_from_base(
                        &mut cloned,
                        &c.kind,
                        c.mask.as_ref(),
                        false,
                        dx,
                        dy,
                        bounds,
                        dpi,
                        fonts_loaded,
                    );
                    cloned
                })
                .collect();
            LayerKind::Group { children: next_children, pass_through: *pass_through, vector_layer: *vector_layer }
        }
        LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) => base.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn translate_layer_from_base(
    layer: &mut LayerNode,
    start_kind: &LayerKind,
    start_mask: Option<&LayerMask>,
    mask_only: bool,
    dx: f64,
    dy: f64,
    bounds: PixelRect,
    dpi: u16,
    fonts_loaded: bool,
) {
    let ix = dx.round() as i32;
    let iy = dy.round() as i32;
    if mask_only {
        if let Some(m) = start_mask {
            layer.mask = Some(m.translated(ix, iy));
        }
        return;
    }
    layer.kind = translate_kind_from_base(start_kind, dx, dy, bounds, dpi, fonts_loaded);
    if let Some(m) = start_mask {
        layer.mask = Some(if m.linked { m.translated(ix, iy) } else { m.clone() });
    }
}

fn effects_inflate_px(layer: &LayerNode) -> i32 {
    let e = &layer.effects;
    let mut pad = 2i32;
    if e.drop_shadow.enabled {
        pad = pad.max(e.drop_shadow.blur_radius.ceil() as i32 + e.drop_shadow.distance.ceil() as i32 + 4);
    }
    if e.outer_glow.enabled {
        pad = pad.max(e.outer_glow.blur_radius.ceil() as i32 + e.outer_glow.spread.ceil() as i32 + 4);
    }
    if e.stroke.enabled {
        pad = pad.max(e.stroke.size.ceil() as i32 + 4);
    }
    pad
}

pub fn handle_layer_move(session: &mut Session, args: &Value) -> Result<Value> {
    let mut dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0);
    let mut dy = args.get("dy").and_then(Value::as_f64).unwrap_or(0.0);
    let snap_active = session.slot::<PainterState>().is_ok_and(|ws| ws.snap_enabled && ws.show_guides);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let fonts_loaded = slot.fonts.system_loaded;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let guides = doc.guides.clone();
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
    let layers = collect_move_bases(doc)?;
    let bounds = PixelRect::from_size(doc.size);
    let dpi = doc.dpi;
    if snap_active && !guides.is_empty() {
        if let Some(bbox) = move_bounds(doc, &layers) {
            (dx, dy) = snap_bbox_delta_to_guides(bbox, dx, dy, &guides, DEFAULT_SNAP_THRESHOLD_PX);
        } else {
            dx = snap_coord_to_guides(dx, false, &guides, DEFAULT_SNAP_THRESHOLD_PX);
            dy = snap_coord_to_guides(dy, true, &guides, DEFAULT_SNAP_THRESHOLD_PX);
        }
    }
    for base in &layers {
        if let Some(layer) = doc.layer_mut(base.id) {
            translate_layer_from_base(
                layer,
                &base.kind,
                base.mask.as_ref(),
                base.mask_only,
                dx,
                dy,
                bounds,
                dpi,
                fonts_loaded,
            );
        }
    }
    doc.touch();
    Ok(json!({ "layer_id": layer_id, "dx": dx.round() as i32, "dy": dy.round() as i32 }))
}

fn collect_move_bases(doc: &crate::PainterDocument) -> Result<Vec<MoveLayerBase>> {
    let mut bases = Vec::new();
    for &id in doc.move_layer_ids() {
        let Some(layer) = doc.layer(id) else {
            continue;
        };
        if any_descendant_locked(layer) || !layer.visible {
            return Err(EngineError::Failed(format!("layer `{}` cannot be moved", layer.name)));
        }
        bases.push(MoveLayerBase {
            id,
            duplicated_from: None,
            kind: layer.kind.clone(),
            mask: layer.mask.clone(),
            mask_only: doc.edit_target == LayerEditTarget::Mask && layer.mask.is_some(),
        });
    }
    if bases.is_empty() {
        return Err(EngineError::Failed("no movable layer".into()));
    }
    Ok(bases)
}

fn move_bounds(doc: &crate::PainterDocument, bases: &[MoveLayerBase]) -> Option<PixelRect> {
    bases.iter().filter_map(|base| layer_content_bounds(doc.layer(base.id)?, base.mask_only)).reduce(|a, b| a.union(&b))
}

pub fn handle_layer_move_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_layer_move_cancel(session, &json!({}));
    let duplicate = args.get("duplicate").and_then(Value::as_bool).unwrap_or(false);
    let mv = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let orig_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let orig_rev = doc.revision;
        let orig_dirty = doc.dirty;
        let original_edit_target = doc.edit_target;
        let mut layers = collect_move_bases(doc)?;
        let original_selection = doc.move_layer_selection.clone();
        let start_bbox = move_bounds(doc, &layers);
        if duplicate {
            for base in &mut layers {
                let new_id = crate::layer_ops::duplicate_layer(doc, base.id).map_err(EngineError::Failed)?;
                base.duplicated_from = Some(base.id);
                let duplicated = doc.layer(new_id).ok_or_else(|| EngineError::Failed("duplicate missing".into()))?;
                base.id = new_id;
                base.kind = duplicated.kind.clone();
                base.mask = duplicated.mask.clone();
            }
            doc.move_layer_selection = layers.iter().map(|base| base.id).collect();
            doc.set_edit_target(original_edit_target);
        }
        let layer_id = layers.first().map_or(orig_id, |base| base.id);
        doc.active_layer_id = Some(layer_id);
        ActiveMoveSession {
            doc_id: doc.id,
            layer_id,
            layers,
            original_selection,
            original_edit_target,
            start_bbox,
            start_revision: orig_rev,
            start_dirty: orig_dirty,
            last_bounds: start_bbox,
            total_dx: 0.0,
            total_dy: 0.0,
            last_ix: 0,
            last_iy: 0,
            last_eff_dx: 0.0,
            last_eff_dy: 0.0,
            deferred: false,
        }
    };
    let layer_id = mv.layer_id;
    session.slot_mut::<PainterState>()?.active_move = Some(mv);
    Ok(json!({ "layer_id": layer_id }))
}

fn apply_move_translation(
    doc: &mut crate::PainterDocument,
    mv: &ActiveMoveSession,
    eff_dx: f64,
    eff_dy: f64,
    bounds: PixelRect,
    dpi: u16,
    fonts_loaded: bool,
) -> Result<i32> {
    if mv.layers.iter().any(|base| doc.layer(base.id).is_none_or(any_descendant_locked)) {
        return Err(EngineError::Failed("move layer is missing or locked".into()));
    }
    let mut pad = 0;
    for base in &mv.layers {
        if let Some(layer) = doc.layer_mut(base.id) {
            translate_layer_from_base(
                layer,
                &base.kind,
                base.mask.as_ref(),
                base.mask_only,
                eff_dx,
                eff_dy,
                bounds,
                dpi,
                fonts_loaded,
            );
            pad = pad.max(effects_inflate_px(layer));
        }
        doc.rebuild_ancestor_blends(base.id);
    }
    Ok(pad)
}

pub fn handle_layer_move_step(session: &mut Session, args: &Value) -> Result<Value> {
    let dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0);
    let dy = args.get("dy").and_then(Value::as_f64).unwrap_or(0.0);
    let absolute = args.get("absolute").and_then(Value::as_bool).unwrap_or(false);
    let preview = args.get("preview").and_then(Value::as_bool).unwrap_or(false);
    let (snap_active, mut mv) = {
        let ws = session.slot_mut::<PainterState>()?;
        let snap_active = ws.snap_enabled && ws.show_guides;
        let mv = ws.active_move.take().ok_or_else(|| EngineError::Failed("no active layer move".to_string()))?;
        (snap_active, mv)
    };
    if absolute {
        mv.total_dx = dx;
        mv.total_dy = dy;
    } else {
        mv.total_dx += dx;
        mv.total_dy += dy;
    }
    let mut eff_dx = mv.total_dx;
    let mut eff_dy = mv.total_dy;
    let mut dirty_info: Option<(u64, u64, Option<PixelRect>)> = None;

    let res = (|| {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let fonts_loaded = slot.fonts.system_loaded;
        let doc = slot
            .active_doc_mut()
            .filter(|d| d.id == mv.doc_id)
            .ok_or_else(|| EngineError::Failed("move document is not active".to_string()))?;
        if snap_active && !doc.guides.is_empty() {
            if let Some(bbox) = mv.start_bbox {
                (eff_dx, eff_dy) =
                    snap_bbox_delta_to_guides(bbox, eff_dx, eff_dy, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
            } else {
                eff_dx = snap_coord_to_guides(eff_dx, false, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
                eff_dy = snap_coord_to_guides(eff_dy, true, &doc.guides, DEFAULT_SNAP_THRESHOLD_PX);
            }
        }
        let bounds = PixelRect::from_size(doc.size);
        let dpi = doc.dpi;
        let ix = eff_dx.round() as i32;
        let iy = eff_dy.round() as i32;
        if ix != mv.last_ix || iy != mv.last_iy || (!preview && mv.deferred) {
            let dirty = if preview {
                if mv.layers.iter().any(|base| doc.layer(base.id).is_none_or(any_descendant_locked)) {
                    return Err(EngineError::Failed("move layer is missing or locked".into()));
                }
                mv.deferred = true;
                None
            } else {
                let pad = apply_move_translation(doc, &mv, eff_dx, eff_dy, bounds, dpi, fonts_loaded)?;
                mv.deferred = false;
                let next_bounds = mv.start_bbox.map(|b| b.translate(ix, iy));
                match (mv.last_bounds, next_bounds) {
                    (Some(prev), Some(next)) => Some(prev.union(&next).inflate(pad).intersect(&bounds)),
                    _ => None,
                }
            };
            mv.last_bounds = mv.start_bbox.map(|b| b.translate(ix, iy));
            mv.last_ix = ix;
            mv.last_iy = iy;
            mv.last_eff_dx = eff_dx;
            mv.last_eff_dy = eff_dy;
            doc.touch();
            dirty_info = Some((doc.id, doc.revision, dirty));
        }
        Ok(())
    })();
    let ix = mv.last_ix;
    let iy = mv.last_iy;
    {
        let ws = session.slot_mut::<PainterState>()?;
        ws.active_move = Some(mv);
        if let Some((doc_id, rev, rect)) = dirty_info {
            ws.last_dirty_doc_id = doc_id;
            ws.last_dirty_revision = rev;
            ws.last_dirty_rect = rect;
        }
    }
    res?;
    Ok(json!({ "dx": ix, "dy": iy }))
}

pub fn handle_layer_move_end(session: &mut Session, _args: &Value) -> Result<Value> {
    let mv = session
        .slot::<PainterState>()?
        .active_move
        .as_ref()
        .ok_or_else(|| EngineError::Failed("no active layer move to commit".to_string()))?;
    if session.slot::<PainterDocumentSlot>()?.active_id != Some(mv.doc_id) {
        return Err(EngineError::Failed("move document is not active".to_string()));
    }
    if mv.last_ix == 0 && mv.last_iy == 0 {
        handle_layer_move_cancel(session, &json!({}))?;
        return Err(EngineError::Failed("no layer displacement to commit".to_string()));
    }
    let Some(mv) = session.slot_mut::<PainterState>()?.active_move.take() else {
        return Err(EngineError::Failed("no active layer move to commit".to_string()));
    };
    if mv.deferred {
        let (doc_id, rev, dirty) = {
            let slot = session.slot_mut::<PainterDocumentSlot>()?;
            let fonts_loaded = slot.fonts.system_loaded;
            let doc = slot
                .active_doc_mut()
                .filter(|d| d.id == mv.doc_id)
                .ok_or_else(|| EngineError::Failed("move document is not active".to_string()))?;
            let bounds = PixelRect::from_size(doc.size);
            let dpi = doc.dpi;
            let pad = apply_move_translation(doc, &mv, mv.last_eff_dx, mv.last_eff_dy, bounds, dpi, fonts_loaded)?;
            let dirty = match (mv.start_bbox, mv.last_bounds) {
                (Some(prev), Some(next)) => Some(prev.union(&next).inflate(pad).intersect(&bounds)),
                _ => None,
            };
            doc.touch();
            (doc.id, doc.revision, dirty)
        };
        let ws = session.slot_mut::<PainterState>()?;
        ws.last_dirty_doc_id = doc_id;
        ws.last_dirty_revision = rev;
        ws.last_dirty_rect = dirty;
    }
    Ok(json!({ "layer_id": mv.layer_id, "dx": mv.last_ix, "dy": mv.last_iy }))
}

pub fn handle_layer_move_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(mv) = session.slot_mut::<PainterState>()?.active_move.take() else {
        return Ok(json!({ "cancelled": false }));
    };
    if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = slot.documents.iter_mut().find(|d| d.id == mv.doc_id)
    {
        let primary = mv.layers.first().and_then(|base| base.duplicated_from).unwrap_or(mv.layer_id);
        for base in mv.layers {
            if base.duplicated_from.is_some() {
                doc.remove_layer(base.id);
            } else if let Some(layer) = doc.layer_mut(base.id) {
                layer.kind = base.kind;
                layer.mask = base.mask;
            }
        }
        if doc.layer(primary).is_some() {
            doc.active_layer_id = Some(primary);
        }
        doc.move_layer_selection = mv.original_selection;
        doc.set_edit_target(mv.original_edit_target);
        doc.revision = mv.start_revision;
        doc.dirty = mv.start_dirty;
        return Ok(json!({ "cancelled": true }));
    }
    Ok(json!({ "cancelled": false }))
}
