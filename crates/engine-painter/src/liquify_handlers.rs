//! Command handlers for interactive and headless `Filter › Liquify…` (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::{StudioViewMode, UiState};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::liquify::{LiquifyStroke, LiquifyTool, apply_liquify_surface};
use crate::liquify_session::LiquifySession;
use crate::tools::PainterState;

/// Opens an interactive [`LiquifySession`] for the active raster layer.
pub fn handle_liquify_open(session: &mut Session, _params: &Value) -> Result<Value> {
    let (doc_id, layer_id, doc_w, doc_h, source_rgba) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed("active layer is locked".to_string()));
        }
        let LayerKind::Raster(surf) = &layer.kind else {
            return Err(EngineError::Failed("Liquify requires a raster layer".to_string()));
        };
        (doc.id, layer_id, doc.size.width, doc.size.height, surf.to_rgba8(doc.size.width, doc.size.height))
    };
    let ps = session.slot_mut::<PainterState>()?;
    ps.active_liquify = Some(LiquifySession::new(doc_id, layer_id, doc_w, doc_h, source_rgba));
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "open": true, "doc_id": doc_id, "layer_id": layer_id }))
}

/// Applies a headless/CLI [`LiquifyStroke`] to the active [`LiquifySession`].
pub fn handle_liquify_stroke(session: &mut Session, params: &Value) -> Result<Value> {
    let stroke: LiquifyStroke = serde_json::from_value(params.clone()).map_err(|e| EngineError::InvalidParams {
        command: "painter.filter.liquify.stroke".into(),
        message: e.to_string(),
    })?;
    let ps = session.slot_mut::<PainterState>()?;
    let sess = ps.active_liquify.as_mut().ok_or_else(|| EngineError::Failed("Liquify is not open".to_string()))?;
    let dirty = sess.apply_stroke(&stroke);
    let rev = sess.revision;
    Ok(json!({
        "revision": rev,
        "dirty": [dirty.x0, dirty.y0, dirty.x1, dirty.y1],
        "max_displacement": sess.field.max_displacement(),
    }))
}

/// Updates tool, brush, mask, or view options on the active [`LiquifySession`].
pub fn handle_liquify_set_option(session: &mut Session, params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess = ps.active_liquify.as_mut().ok_or_else(|| EngineError::Failed("Liquify is not open".to_string()))?;
    if let Some(tool_id) = params.get("tool").and_then(Value::as_str)
        && let Some(tool) = LiquifyTool::from_id(tool_id)
    {
        sess.active_tool = tool;
    }
    if let Some(vm_id) = params.get("view_mode").and_then(Value::as_str)
        && let Some(vm) = StudioViewMode::from_id(vm_id)
    {
        sess.view_mode = vm;
    }
    if let Some(r) = params.get("split_ratio").and_then(Value::as_f64) {
        sess.split_ratio = photon_painter_engine_ui::StudioDialogState::clamp_split_ratio(r as f32);
    }
    if let Some(lp) = params.get("live_preview").and_then(Value::as_bool) {
        sess.live_preview = lp;
    }
    if let Some(obj) = params.as_object() {
        for (k, v) in obj {
            sess.apply_field_value(k, v);
        }
    }
    sess.revision = sess.revision.saturating_add(1);
    Ok(json!({ "tool": sess.active_tool.id(), "revision": sess.revision }))
}

/// Runs a whole-field Liquify operation (`reconstruct_all`, `restore_all`, `freeze_all`, `thaw_all`, `invert_mask`).
pub fn handle_liquify_global(session: &mut Session, params: &Value) -> Result<Value> {
    let action = params.get("action").and_then(Value::as_str).unwrap_or("restore_all");
    let amount = params.get("amount").and_then(Value::as_f64);
    let ps = session.slot_mut::<PainterState>()?;
    let sess = ps.active_liquify.as_mut().ok_or_else(|| EngineError::Failed("Liquify is not open".to_string()))?;
    match action {
        "restore_all" | "reset" => {
            let _ = sess.reset_all();
        }
        "reconstruct_all" => {
            let _ = sess.apply_global(LiquifyTool::ReconstructAll, amount);
        }
        "freeze_all" | "mask_all" => {
            let _ = sess.apply_global(LiquifyTool::FreezeAll, None);
        }
        "thaw_all" | "mask_none" => {
            let _ = sess.apply_global(LiquifyTool::ThawAll, None);
        }
        "invert_mask" | "invert_freeze" => {
            let _ = sess.apply_global(LiquifyTool::InvertFreeze, None);
        }
        other => {
            return Err(EngineError::InvalidParams {
                command: "painter.filter.liquify.global".into(),
                message: format!("unknown liquify global action `{other}`"),
            });
        }
    }
    Ok(json!({ "action": action, "revision": sess.revision }))
}

/// Local Undo inside the active [`LiquifySession`].
pub fn handle_liquify_undo(session: &mut Session, _params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess = ps.active_liquify.as_mut().ok_or_else(|| EngineError::Failed("Liquify is not open".to_string()))?;
    let changed = sess.undo().is_some();
    Ok(json!({ "undone": changed, "can_undo": sess.can_undo(), "can_redo": sess.can_redo() }))
}

/// Local Redo inside the active [`LiquifySession`].
pub fn handle_liquify_redo(session: &mut Session, _params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess = ps.active_liquify.as_mut().ok_or_else(|| EngineError::Failed("Liquify is not open".to_string()))?;
    let changed = sess.redo().is_some();
    Ok(json!({ "redone": changed, "can_undo": sess.can_undo(), "can_redo": sess.can_redo() }))
}

/// Commits the active [`LiquifySession`] at full resolution (`256×256` tiles) as 1 undoable History step.
pub fn handle_liquify_apply(session: &mut Session, _params: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_liquify
        .take()
        .ok_or_else(|| EngineError::Failed("Liquify is not open".to_string()))?;

    let applied = if !sess.field.is_identity() {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.documents.iter_mut().find(|d| d.id == sess.doc_id)
            && let Some(layer) = doc.layer_mut(sess.layer_id)
            && !layer.locked
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            *surf = apply_liquify_surface(surf, sess.doc_width, sess.doc_height, &sess.field);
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

/// Cancels the active [`LiquifySession`] with zero mutation to the document.
pub fn handle_liquify_cancel(session: &mut Session, _params: &Value) -> Result<Value> {
    let had_session = session.slot_mut::<PainterState>()?.active_liquify.take().is_some();
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "cancelled": had_session }))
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
            json!({ "width": 128, "height": 128, "name": "LiquifyTest" }),
        ));
        // Paint a distinct vertical red stripe at x = 60..68 so displacement is clearly measurable.
        if let Ok(slot) = s.slot_mut::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
            && let Some(layer) = doc.layer_mut(lid)
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            for y in 0..128i32 {
                for x in 0..128i32 {
                    let px = if (60..68).contains(&x) { [240, 30, 30, 255] } else { [20, 20, 20, 255] };
                    surf.write_pixel(x, y, px);
                }
            }
        }
        s
    }

    fn layer_pixel(s: &Session, x: i32, y: i32) -> [u8; 4] {
        let slot = s.slot::<PainterDocumentSlot>().ok();
        slot.and_then(|sl| sl.active_doc())
            .and_then(|d| d.active_layer_id.and_then(|lid| d.layer(lid)))
            .and_then(|l| match &l.kind {
                LayerKind::Raster(surf) => Some(surf.read_pixel(x, y)),
                _ => None,
            })
            .unwrap_or([0, 0, 0, 0])
    }

    #[test]
    fn liquify_warp_reconstruct_freeze_mask_undo_and_commit() {
        let mut s = make_session();
        assert!(s.execute(CommandInvocation::new("painter.filter.liquify.open", json!({}))).is_ok());

        // 1. Freeze upper half around (64, 32) so warp cannot move it.
        assert!(
            s.execute(CommandInvocation::new(
                "painter.filter.liquify.stroke",
                json!({
                    "tool": "freeze",
                    "size": 40.0,
                    "density": 100.0,
                    "pressure": 100.0,
                    "points": [[64.0, 32.0, 1.0]]
                })
            ))
            .is_ok()
        );

        // 2. Forward Warp rightward across both frozen (y=32) and unfrozen (y=96) zones.
        assert!(
            s.execute(CommandInvocation::new(
                "painter.filter.liquify.stroke",
                json!({
                    "tool": "forward_warp",
                    "size": 36.0,
                    "density": 70.0,
                    "pressure": 100.0,
                    "points": [[64.0, 32.0, 1.0], [84.0, 32.0, 1.0]]
                })
            ))
            .is_ok()
        );
        assert!(
            s.execute(CommandInvocation::new(
                "painter.filter.liquify.stroke",
                json!({
                    "tool": "forward_warp",
                    "size": 36.0,
                    "density": 70.0,
                    "pressure": 100.0,
                    "points": [[64.0, 96.0, 1.0], [84.0, 96.0, 1.0]]
                })
            ))
            .is_ok()
        );

        {
            let ps = s.slot::<PainterState>().ok();
            let sess = ps.and_then(|p| p.active_liquify.as_ref());
            assert!(sess.is_some());
            if let Some(sess) = sess {
                let d_frozen = sess.field.sample(64.0, 32.0);
                let d_free = sess.field.sample(76.0, 96.0);
                assert!(d_frozen[0].hypot(d_frozen[1]) < 0.5, "frozen center must stay protected");
                assert!(d_free[0].hypot(d_free[1]) > 3.0, "unfrozen zone must warp significantly");
            }
        }

        // 3. Local Undo / Redo works cleanly inside Liquify session.
        assert!(s.execute(CommandInvocation::new("painter.filter.liquify.undo", json!({}))).is_ok());
        assert!(s.execute(CommandInvocation::new("painter.filter.liquify.redo", json!({}))).is_ok());

        // 4. Commit applies full-res warp to layer pixels and closes session.
        let shifted_red = |sess: &Session| {
            (70..92i32).any(|x| {
                let px = layer_pixel(sess, x, 96);
                px[0] > 150 && px[1] < 80
            })
        };
        assert!(!shifted_red(&s), "no red pixels should exist in x=70..92 before warp");
        assert!(s.execute(CommandInvocation::new("painter.filter.liquify.apply", json!({}))).is_ok());
        assert!(s.slot::<PainterState>().ok().is_some_and(|p| p.active_liquify.is_none()));
        assert!(shifted_red(&s), "red stripe should be warped rightward into x=70..92");

        // 5. Engine Undo restores the exact original pixels in 1 step.
        assert!(s.execute(CommandInvocation::new("engine.history.undo", json!({}))).is_ok());
        assert!(!shifted_red(&s), "undo must restore original pixels");
    }

    #[test]
    fn liquify_cancel_leaves_document_untouched() {
        let mut s = make_session();
        let before = layer_pixel(&s, 74, 96);
        assert!(s.execute(CommandInvocation::new("painter.filter.liquify.open", json!({}))).is_ok());
        assert!(
            s.execute(CommandInvocation::new(
                "painter.filter.liquify.stroke",
                json!({
                    "tool": "bloat",
                    "size": 60.0,
                    "pressure": 100.0,
                    "rate": 100.0,
                    "points": [[64.0, 96.0, 1.0]]
                })
            ))
            .is_ok()
        );
        assert!(s.execute(CommandInvocation::new("painter.filter.liquify.cancel", json!({}))).is_ok());
        assert!(s.slot::<PainterState>().ok().is_some_and(|p| p.active_liquify.is_none()));
        assert_eq!(layer_pixel(&s, 74, 96), before);
    }
}
