//! Non-destructive `Filter Mask` and `Transform Mask` commands (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::adjustment_layer::AdjustmentData;
use crate::doc::{FilterMask, PainterDocumentSlot, TransformMask};

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".into())
}

fn bad(command: &str, msg: &str) -> EngineError {
    EngineError::InvalidParams { command: command.into(), message: msg.into() }
}

fn resolve_id(doc: &crate::doc::PainterDocument, args: &Value, cmd: &str) -> Result<u64> {
    match args.get("id") {
        Some(v) => v.as_u64().ok_or_else(|| bad(cmd, "invalid `id`")),
        None => doc.active_layer_id.ok_or_else(|| bad(cmd, "no active layer")),
    }
}

/// Command `painter.mask.filter.set`: attaches or updates a non-destructive `FilterMask`.
pub fn handle_filter_mask_set(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.mask.filter.set";
    let parsed_filter = if let Some(fval) = args.get("filter") {
        Some(serde_json::from_value::<AdjustmentData>(fval.clone()).map_err(|_| bad(cmd, "invalid `filter` object"))?)
    } else if let Some(kval) = args.get("kind") {
        let kind = kval.as_str().ok_or_else(|| bad(cmd, "invalid `kind`"))?;
        Some(AdjustmentData::default_for_kind(kind).ok_or_else(|| bad(cmd, "unknown filter `kind`"))?)
    } else {
        None
    };
    let enabled = match args.get("enabled") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| bad(cmd, "invalid `enabled`"))?),
    };
    let opacity = match args.get("opacity") {
        None => None,
        Some(v) => {
            let o = v.as_f64().ok_or_else(|| bad(cmd, "invalid `opacity`"))? as f32;
            if !o.is_finite() || !(0.0..=1.0).contains(&o) {
                return Err(bad(cmd, "`opacity` must be in 0..=1"));
            }
            Some(o)
        }
    };
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let id = resolve_id(doc, args, cmd)?;
    let layer = doc.layer_mut(id).ok_or_else(|| bad(cmd, "layer not found"))?;
    let fm = match (layer.filter_mask.as_mut(), parsed_filter) {
        (_, Some(filter)) => {
            let mask = layer.filter_mask.as_ref().and_then(|m| m.mask.clone());
            layer.filter_mask.insert(FilterMask {
                enabled: enabled.unwrap_or(true),
                opacity: opacity.unwrap_or(1.0),
                filter,
                mask,
            })
        }
        (Some(existing), None) => {
            if let Some(e) = enabled {
                existing.enabled = e;
            }
            if let Some(o) = opacity {
                existing.opacity = o;
            }
            existing
        }
        (None, None) => return Err(bad(cmd, "provide `kind` or `filter` to create a filter mask")),
    };
    let out = json!({ "id": id, "enabled": fm.enabled, "opacity": fm.opacity, "filter": fm.filter });
    doc.touch();
    Ok(out)
}

/// Command `painter.mask.filter.remove`: removes a layer's `FilterMask`.
pub fn handle_filter_mask_remove(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.mask.filter.remove";
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let id = resolve_id(doc, args, cmd)?;
    let layer = doc.layer_mut(id).ok_or_else(|| bad(cmd, "layer not found"))?;
    let removed = layer.filter_mask.take().is_some();
    if removed {
        doc.touch();
    }
    Ok(json!({ "id": id, "removed": removed }))
}

/// Command `painter.mask.transform.set`: attaches or updates a non-destructive `TransformMask`.
pub fn handle_transform_mask_set(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.mask.transform.set";
    let read_f = |key: &str| -> Result<Option<f32>> {
        match args.get(key) {
            None => Ok(None),
            Some(v) => {
                let n = v.as_f64().ok_or_else(|| bad(cmd, "expected finite number"))? as f32;
                if !n.is_finite() {
                    return Err(bad(cmd, "expected finite number"));
                }
                Ok(Some(n))
            }
        }
    };
    let dx = read_f("dx")?;
    let dy = read_f("dy")?;
    let sx = read_f("scale_x")?;
    let sy = read_f("scale_y")?;
    if sx.is_some_and(|s| !(0.01..=100.0).contains(&s)) || sy.is_some_and(|s| !(0.01..=100.0).contains(&s)) {
        return Err(bad(cmd, "scale must be in 0.01..=100.0"));
    }
    let rot = read_f("rotation_deg")?;
    let enabled = match args.get("enabled") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| bad(cmd, "invalid `enabled`"))?),
    };
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let id = resolve_id(doc, args, cmd)?;
    let layer = doc.layer_mut(id).ok_or_else(|| bad(cmd, "layer not found"))?;
    let tm = layer.transform_mask.get_or_insert_with(TransformMask::default);
    if let Some(v) = dx {
        tm.dx = v;
    }
    if let Some(v) = dy {
        tm.dy = v;
    }
    if let Some(v) = sx {
        tm.scale_x = v;
    }
    if let Some(v) = sy {
        tm.scale_y = v;
    }
    if let Some(v) = rot {
        tm.rotation_deg = v;
    }
    if let Some(v) = enabled {
        tm.enabled = v;
    }
    let out = json!({
        "id": id,
        "enabled": tm.enabled,
        "dx": tm.dx,
        "dy": tm.dy,
        "scale_x": tm.scale_x,
        "scale_y": tm.scale_y,
        "rotation_deg": tm.rotation_deg,
    });
    doc.touch();
    Ok(out)
}

/// Command `painter.mask.transform.remove`: removes a layer's `TransformMask`.
pub fn handle_transform_mask_remove(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.mask.transform.remove";
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    let id = resolve_id(doc, args, cmd)?;
    let layer = doc.layer_mut(id).ok_or_else(|| bad(cmd, "layer not found"))?;
    let removed = layer.transform_mask.take().is_some();
    if removed {
        doc.touch();
    }
    Ok(json!({ "id": id, "removed": removed }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Session, registry::Install};
    use serde_json::json;

    use crate::compose::flatten_document;
    use crate::doc::{LayerKind, PainterDocumentSlot};
    use crate::surface::TiledSurface;

    fn setup() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut s = Session::from_install(install);
        let _ = s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 8, "height": 8 })));
        s
    }

    #[test]
    fn transform_and_filter_masks_are_non_destructive() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = setup();
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L" })))?;
        let id = s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer_id).ok_or("id")?;
        {
            let doc = s.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or("doc")?;
            if let LayerKind::Raster(surf) = &mut doc.layer_mut(id).ok_or("l")?.kind {
                *surf = TiledSurface::empty();
                surf.write_pixel(1, 1, [200, 100, 50, 255]);
            }
        }
        // Transform mask shifts pixel (1,1) -> (4,1) without mutating underlying surface
        s.execute(CommandInvocation::new("painter.mask.transform.set", json!({ "id": id, "dx": 3.0, "dy": 0.0 })))?;
        {
            let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?;
            let flat = flatten_document(doc);
            let at = |x: usize, y: usize| [flat[(y * 8 + x) * 4], flat[(y * 8 + x) * 4 + 1], flat[(y * 8 + x) * 4 + 2]];
            assert_eq!(at(4, 1), [200, 100, 50]);
            if let LayerKind::Raster(surf) = &doc.layer(id).ok_or("l")?.kind {
                assert_eq!(surf.read_pixel(1, 1), [200, 100, 50, 255]);
                assert_eq!(surf.read_pixel(4, 1), [0, 0, 0, 0]);
            }
        }
        // Filter mask (threshold) alters rendered pixel non-destructively
        s.execute(CommandInvocation::new("painter.mask.filter.set", json!({ "id": id, "kind": "threshold" })))?;
        {
            let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?;
            let flat = flatten_document(doc);
            let p = [flat[(8 + 4) * 4], flat[(8 + 4) * 4 + 1], flat[(8 + 4) * 4 + 2]];
            assert!(p == [0, 0, 0] || p == [255, 255, 255]);
        }
        s.execute(CommandInvocation::new("painter.mask.filter.remove", json!({ "id": id })))?;
        s.execute(CommandInvocation::new("painter.mask.transform.remove", json!({ "id": id })))?;
        let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?;
        let flat = flatten_document(doc);
        assert_eq!([flat[(8 + 1) * 4], flat[(8 + 1) * 4 + 1], flat[(8 + 1) * 4 + 2]], [200, 100, 50]);
        Ok(())
    }
}
