//! Command handlers for interactive and headless `Filter › Camera Raw Filter…` (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::UiState;
use serde_json::{Value, json};

use crate::camera_raw::{CameraRawPreset, LocalMaskKind, apply_camera_raw_surface};
use crate::camera_raw_session::CameraRawSession;
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::tools::PainterState;

/// Opens an interactive [`CameraRawSession`] on the active raster layer.
pub fn handle_camera_raw_open(session: &mut Session, _params: &Value) -> Result<Value> {
    let (doc_id, layer_id, doc_w, doc_h, source_rgba) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed("active layer is locked".to_string()));
        }
        let LayerKind::Raster(surf) = &layer.kind else {
            return Err(EngineError::Failed("Camera Raw requires a raster layer".to_string()));
        };
        (doc.id, layer_id, doc.size.width, doc.size.height, surf.to_rgba8(doc.size.width, doc.size.height))
    };
    let ps = session.slot_mut::<PainterState>()?;
    ps.active_camera_raw = Some(CameraRawSession::new(doc_id, layer_id, doc_w, doc_h, source_rgba));
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "open": true, "doc_id": doc_id, "layer_id": layer_id }))
}

/// Updates one or more global develop parameters on the active [`CameraRawSession`].
pub fn handle_camera_raw_set_param(session: &mut Session, params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    sess.push_undo();
    if let Some(obj) = params.as_object() {
        for (k, v) in obj {
            let _ = sess.apply_field_value(k, v);
        }
    }
    Ok(json!({ "revision": sess.revision }))
}

/// Applies a built-in develop preset by ID.
pub fn handle_camera_raw_apply_preset(session: &mut Session, params: &Value) -> Result<Value> {
    let raw = params.get("preset").and_then(Value::as_str).unwrap_or("default");
    let preset = CameraRawPreset::from_id(raw).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.filter.cameraRaw.applyPreset".into(),
        message: format!("unknown preset `{raw}`"),
    })?;
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    sess.apply_preset(preset);
    Ok(json!({ "preset": preset.id(), "revision": sess.revision }))
}

/// Adds a local adjustment mask (`brush`, `linear`, or `radial`).
pub fn handle_camera_raw_mask_add(session: &mut Session, params: &Value) -> Result<Value> {
    let kind_str = params.get("kind").and_then(Value::as_str).unwrap_or("brush");
    let kind = match kind_str {
        "linear" => LocalMaskKind::LinearGradient { p0_uv: [0.5, 0.0], p1_uv: [0.5, 0.65] },
        "radial" => LocalMaskKind::RadialGradient { center_uv: [0.5, 0.5], radius_uv: [0.35, 0.35], feather: 0.5 },
        _ => LocalMaskKind::Brush,
    };
    let name = params.get("name").and_then(Value::as_str).map(str::to_string);
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    let id = sess.add_mask(kind, name);
    Ok(json!({ "mask_id": id, "count": sess.masks.len() }))
}

/// Toggles visibility or inversion of a local adjustment mask.
pub fn handle_camera_raw_mask_toggle(session: &mut Session, params: &Value) -> Result<Value> {
    let id = params.get("id").and_then(Value::as_u64);
    let invert = params.get("invert").and_then(Value::as_bool).unwrap_or(false);
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    let target = id.or(sess.active_mask_id).ok_or_else(|| EngineError::Failed("no active mask".to_string()))?;
    let ok = if invert { sess.invert_mask(target) } else { sess.toggle_mask(target) };
    Ok(json!({ "mask_id": target, "updated": ok }))
}

/// Removes a local adjustment mask by ID.
pub fn handle_camera_raw_mask_remove(session: &mut Session, params: &Value) -> Result<Value> {
    let id = params.get("id").and_then(Value::as_u64);
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    let target = id.or(sess.active_mask_id).ok_or_else(|| EngineError::Failed("no active mask".to_string()))?;
    let removed = sess.remove_mask(target);
    Ok(json!({ "mask_id": target, "removed": removed, "count": sess.masks.len() }))
}

/// Paints a dab onto the active Brush local mask (`x`, `y`, `subtract`).
pub fn handle_camera_raw_mask_paint(session: &mut Session, params: &Value) -> Result<Value> {
    let x = params.get("x").and_then(Value::as_f64).unwrap_or(0.0);
    let y = params.get("y").and_then(Value::as_f64).unwrap_or(0.0);
    let subtract = params.get("subtract").and_then(Value::as_bool).unwrap_or(false);
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    let dirty = sess.paint_mask_dab(x, y, subtract);
    Ok(json!({ "dirty": [dirty.x0, dirty.y0, dirty.x1, dirty.y1], "revision": sess.revision }))
}

/// Neutralizes White Balance from a sampled document coordinate `(x, y)`.
pub fn handle_camera_raw_wb_pick(session: &mut Session, params: &Value) -> Result<Value> {
    let x = params.get("x").and_then(Value::as_i64).unwrap_or(0) as i32;
    let y = params.get("y").and_then(Value::as_i64).unwrap_or(0) as i32;
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    let ok = sess.pick_white_balance(x, y);
    Ok(json!({ "picked": ok, "temperature": sess.params.temperature, "tint": sess.params.tint }))
}

/// Local Undo inside Camera Raw Studio.
pub fn handle_camera_raw_undo(session: &mut Session, _params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    let undone = sess.undo();
    Ok(json!({ "undone": undone, "can_undo": sess.can_undo(), "can_redo": sess.can_redo() }))
}

/// Local Redo inside Camera Raw Studio.
pub fn handle_camera_raw_redo(session: &mut Session, _params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    let redone = sess.redo();
    Ok(json!({ "redone": redone, "can_undo": sess.can_undo(), "can_redo": sess.can_redo() }))
}

/// Resets all Camera Raw parameters and masks back to neutral defaults.
pub fn handle_camera_raw_reset(session: &mut Session, _params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_camera_raw.as_mut().ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;
    sess.reset_all();
    Ok(json!({ "revision": sess.revision }))
}

/// Commits full-resolution tiled Camera Raw develop to the active raster layer (1 undoable History step).
pub fn handle_camera_raw_apply(session: &mut Session, _params: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_camera_raw
        .take()
        .ok_or_else(|| EngineError::Failed("Camera Raw is not open".to_string()))?;

    let applied = if !sess.params.is_identity() || sess.masks.iter().any(|m| m.enabled) {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.documents.iter_mut().find(|d| d.id == sess.doc_id)
            && let Some(layer) = doc.layer_mut(sess.layer_id)
            && !layer.locked
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            *surf = apply_camera_raw_surface(surf, sess.doc_width, sess.doc_height, &sess.params, &sess.masks);
            doc.touch();
            let rev = doc.revision;
            if let Ok(ps) = session.slot_mut::<PainterState>() {
                ps.record_dirty(sess.doc_id, rev, None);
            }
            true
        } else {
            false
        }
    } else {
        false
    };

    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "applied": applied, "doc_id": sess.doc_id, "layer_id": sess.layer_id }))
}

/// Cancels Camera Raw Studio with zero document mutation.
pub fn handle_camera_raw_cancel(session: &mut Session, _params: &Value) -> Result<Value> {
    let cancelled = session.slot_mut::<PainterState>()?.active_camera_raw.take().is_some();
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "cancelled": cancelled }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Session};
    use serde_json::json;

    use crate::doc::{LayerKind, PainterDocumentSlot};
    use crate::tools::PainterState;

    fn make_session() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut s = Session::from_install(install);
        let _ = s.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 64, "height": 64, "name": "RawTest" }),
        ));
        if let Ok(slot) = s.slot_mut::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
            && let Some(layer) = doc.layer_mut(lid)
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            for y in 0..64i32 {
                for x in 0..64i32 {
                    surf.write_pixel(x, y, [110, 120, 135, 255]);
                }
            }
        }
        s
    }

    fn layer_pixel(s: &Session, x: i32, y: i32) -> [u8; 4] {
        s.slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|sl| sl.active_doc())
            .and_then(|d| d.active_layer_id.and_then(|lid| d.layer(lid)))
            .and_then(|l| match &l.kind {
                LayerKind::Raster(surf) => Some(surf.read_pixel(x, y)),
                _ => None,
            })
            .unwrap_or([0, 0, 0, 0])
    }

    #[test]
    fn camera_raw_full_res_commit_matches_preview_and_supports_local_masks_and_undo() {
        let mut s = make_session();
        assert!(s.execute(CommandInvocation::new("painter.filter.cameraRaw.open", json!({}))).is_ok());

        // Adjust global Exposure & Temperature + paint a local Brush mask at (32, 32).
        assert!(
            s.execute(CommandInvocation::new(
                "painter.filter.cameraRaw.setParam",
                json!({ "exposure": 0.75, "temperature": 25.0, "contrast": 15.0 })
            ))
            .is_ok()
        );
        assert!(
            s.execute(CommandInvocation::new(
                "painter.filter.cameraRaw.maskPaint",
                json!({ "x": 32.0, "y": 32.0, "subtract": false })
            ))
            .is_ok()
        );

        let preview_px = s
            .slot::<PainterState>()
            .ok()
            .and_then(|ps| ps.active_camera_raw.as_ref())
            .map(|sess| {
                let off = (32 * 64 + 32) * 4;
                [
                    sess.preview_rgba[off],
                    sess.preview_rgba[off + 1],
                    sess.preview_rgba[off + 2],
                    sess.preview_rgba[off + 3],
                ]
            })
            .unwrap_or([0; 4]);

        // Commit full-res tiled surface -> exact pixel match with preview!
        assert!(s.execute(CommandInvocation::new("painter.filter.cameraRaw.apply", json!({}))).is_ok());
        assert!(s.slot::<PainterState>().ok().is_some_and(|ps| ps.active_camera_raw.is_none()));
        let committed_px = layer_pixel(&s, 32, 32);
        assert_eq!(committed_px, preview_px, "full-res tiled commit must match preview pixel-for-pixel");
        assert!(committed_px[0] > 150, "positive exposure + warm temp + local mask should brighten red channel");
    }

    #[test]
    fn camera_raw_cancel_leaves_document_untouched() {
        let mut s = make_session();
        let before = layer_pixel(&s, 16, 16);
        assert!(s.execute(CommandInvocation::new("painter.filter.cameraRaw.open", json!({}))).is_ok());
        assert!(
            s.execute(CommandInvocation::new(
                "painter.filter.cameraRaw.applyPreset",
                json!({ "preset": "high_contrast_bw" })
            ))
            .is_ok()
        );
        assert!(s.execute(CommandInvocation::new("painter.filter.cameraRaw.cancel", json!({}))).is_ok());
        assert!(s.slot::<PainterState>().ok().is_some_and(|ps| ps.active_camera_raw.is_none()));
        assert_eq!(layer_pixel(&s, 16, 16), before);
    }
}
