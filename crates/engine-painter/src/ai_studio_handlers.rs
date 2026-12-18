//! Command handlers for interactive and headless `Filter › AI Studio…` (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::{StudioDialogState, StudioViewMode, UiState};
use serde_json::{Value, json};

use crate::ai_runtime_slot::AiRuntimeSlot;
use crate::ai_studio_session::{AiOutputMode, AiStudioMode, AiStudioSession, AiStudioTool};
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::gemini_dewatermark::{GeminiDewatermarkParams, GeminiWatermarkSize, apply_gemini_dewatermark_rgba8};
use crate::mask::LayerMask;
use crate::surface::TiledSurface;
use crate::tools::PainterState;

/// Opens a standalone interactive AI tool dialog locked to `mode` for the active raster layer.
pub fn open_ai_tool_with_mode(session: &mut Session, mode: AiStudioMode) -> Result<Value> {
    let (doc_id, layer_id, doc_w, doc_h, source_rgba) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed("active layer is locked".to_string()));
        }
        let LayerKind::Raster(surf) = &layer.kind else {
            return Err(EngineError::Failed("AI tool requires a raster layer".to_string()));
        };
        (doc.id, layer_id, doc.size.width, doc.size.height, surf.to_rgba8(doc.size.width, doc.size.height))
    };
    let mut ai_sess = AiStudioSession::new_for_mode(mode, doc_id, layer_id, doc_w, doc_h, source_rgba);
    let detected = ai_sess.last_gemini_report.is_some_and(|r| r.detected);
    let prewarm_model = ai_sess.active_model_id().map(str::to_string);
    if let Ok(rt_slot) = session.slot::<AiRuntimeSlot>() {
        ai_sess.warmup_policy = rt_slot.runtime.policy();
        if ai_sess.warmup_policy == photon_painter_ai_runtime::WarmupPolicy::OnStudioOpen
            && let Some(mid) = prewarm_model.as_deref()
        {
            let _ = rt_slot.runtime.warmup_async(mid);
        }
    }
    let ps = session.slot_mut::<PainterState>()?;
    ps.active_ai_studio = Some(ai_sess);
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "open": true, "mode": mode.id(), "doc_id": doc_id, "layer_id": layer_id, "gemini_detected": detected }))
}

/// Backward-compatible alias opening an AI tool dialog by optional `mode` parameter.
pub fn handle_ai_studio_open(session: &mut Session, params: &Value) -> Result<Value> {
    let mode = params.get("mode").and_then(Value::as_str).and_then(AiStudioMode::from_id).unwrap_or_default();
    open_ai_tool_with_mode(session, mode)
}

/// Opens the standalone `Gemini Dewatermark` dialog.
pub fn handle_gemini_dewatermark_open(session: &mut Session, _params: &Value) -> Result<Value> {
    open_ai_tool_with_mode(session, AiStudioMode::GeminiDewatermark)
}

/// Opens the standalone `Watermark Remover` dialog.
pub fn handle_watermark_remover_open(session: &mut Session, _params: &Value) -> Result<Value> {
    open_ai_tool_with_mode(session, AiStudioMode::WatermarkRemover)
}

/// Opens the standalone `AI Background Remover` dialog.
pub fn handle_ai_remove_background_open(session: &mut Session, _params: &Value) -> Result<Value> {
    open_ai_tool_with_mode(session, AiStudioMode::RemoveBackground)
}

/// Updates tool, mode, view, or field options on the active [`AiStudioSession`].
pub fn handle_ai_studio_set_option(session: &mut Session, params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_ai_studio.as_mut().ok_or_else(|| EngineError::Failed("AI tool dialog is not open".to_string()))?;
    if let Some(tool_id) = params.get("tool").and_then(Value::as_str)
        && let Some(tool) = AiStudioTool::from_id(tool_id)
    {
        let _ = sess.select_tool(tool);
    }
    if let Some(vm_id) = params.get("view_mode").and_then(Value::as_str)
        && let Some(vm) = StudioViewMode::from_id(vm_id)
    {
        sess.view_mode = vm;
    }
    if let Some(r) = params.get("split_ratio").and_then(Value::as_f64) {
        sess.split_ratio = StudioDialogState::clamp_split_ratio(r as f32);
    }
    if let Some(lp) = params.get("live_preview").and_then(Value::as_bool) {
        sess.live_preview = lp;
    }
    let new_policy = if let Some(obj) = params.as_object() {
        for (k, v) in obj {
            let _ = sess.apply_field_value(k, v);
        }
        obj.get("warmup_policy").and_then(Value::as_str).and_then(photon_painter_ai_runtime::WarmupPolicy::from_id)
    } else {
        None
    };
    let (tool_id, mode_id, rev) = (sess.active_tool.id(), sess.active_mode.id(), sess.revision);
    if let Some(p) = new_policy
        && let Ok(rt) = session.slot::<AiRuntimeSlot>()
    {
        rt.runtime.set_policy(p);
    }
    Ok(json!({
        "tool": tool_id,
        "mode": mode_id,
        "revision": rev,
    }))
}

/// Runs an AI Studio action (`run`, `reset`, `clear_mask`).
pub fn handle_ai_studio_action(session: &mut Session, params: &Value) -> Result<Value> {
    let action = params.get("action").and_then(Value::as_str).unwrap_or("run");
    let runtime = session.slot::<AiRuntimeSlot>().ok().map(|s| std::sync::Arc::clone(&s.runtime));
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_ai_studio.as_mut().ok_or_else(|| EngineError::Failed("AI tool dialog is not open".to_string()))?;
    match action {
        "run" => {
            let run_res = if let Some(rt) = runtime {
                sess.run_active_mode_with_runtime(&rt, true)
            } else {
                Ok(sess.run_active_mode(true))
            };
            if let Err(err) = run_res {
                return Err(EngineError::Failed(err));
            }
        }
        "gemini_run" => {
            let _ = sess.run_gemini_preview(true);
        }
        "watermark_run" => {
            let _ = sess.run_watermark_remove(true);
        }
        "find_repeating" => {
            let _ = sess.find_repeating_watermarks();
        }
        "reset" | "restore_all" => {
            let _ = sess.reset_all();
        }
        "clear_mask" => {
            let _ = sess.clear_mask();
        }
        other => {
            return Err(EngineError::InvalidParams {
                command: "painter.filter.aiStudio.action".into(),
                message: format!("unknown AI tool action `{other}`"),
            });
        }
    }
    Ok(json!({
        "action": action,
        "revision": sess.revision,
        "gemini_report": sess.last_gemini_report,
        "repeat_matches": sess.last_repeat_matches,
        "error": sess.last_error,
    }))
}

/// Local Undo inside the active [`AiStudioSession`].
pub fn handle_ai_studio_undo(session: &mut Session, _params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_ai_studio.as_mut().ok_or_else(|| EngineError::Failed("AI tool dialog is not open".to_string()))?;
    let changed = sess.undo().is_some();
    Ok(json!({ "undone": changed, "can_undo": sess.can_undo(), "can_redo": sess.can_redo() }))
}

/// Local Redo inside the active [`AiStudioSession`].
pub fn handle_ai_studio_redo(session: &mut Session, _params: &Value) -> Result<Value> {
    let ps = session.slot_mut::<PainterState>()?;
    let sess =
        ps.active_ai_studio.as_mut().ok_or_else(|| EngineError::Failed("AI tool dialog is not open".to_string()))?;
    let changed = sess.redo().is_some();
    Ok(json!({ "redone": changed, "can_undo": sess.can_undo(), "can_redo": sess.can_redo() }))
}

/// Commits the active [`AiStudioSession`] as 1 undoable History step.
pub fn handle_ai_studio_apply(session: &mut Session, _params: &Value) -> Result<Value> {
    let sess = session
        .slot_mut::<PainterState>()?
        .active_ai_studio
        .take()
        .ok_or_else(|| EngineError::Failed("AI tool dialog is not open".to_string()))?;

    let applied = if sess.has_changes() {
        let new_surf = TiledSurface::from_rgba8(sess.doc_width, sess.doc_height, &sess.preview_rgba);
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.documents.iter_mut().find(|d| d.id == sess.doc_id) {
            match sess.output_mode {
                AiOutputMode::ReplaceLayer => {
                    if let Some(layer) = doc.layer_mut(sess.layer_id)
                        && !layer.locked
                        && let LayerKind::Raster(surf) = &mut layer.kind
                    {
                        *surf = new_surf;
                    }
                }
                AiOutputMode::NewLayer => {
                    let base_name = doc.layer(sess.layer_id).map(|l| l.name.clone()).unwrap_or_else(|| "Layer".into());
                    let new_id = doc.add_raster_layer(Some(format!("{base_name} (AI)")));
                    if let Some(layer) = doc.layer_mut(new_id)
                        && let LayerKind::Raster(surf) = &mut layer.kind
                    {
                        *surf = new_surf;
                    }
                }
                AiOutputMode::LayerMask => {
                    let matte = sess
                        .last_rembg_matte
                        .clone()
                        .unwrap_or_else(|| sess.preview_rgba.as_chunks::<4>().0.iter().map(|px| px[3]).collect());
                    if let Some(layer) = doc.layer_mut(sess.layer_id) {
                        layer.mask =
                            Some(LayerMask::from_gray_offset(0, 0, sess.doc_width, sess.doc_height, &matte, 0));
                    }
                }
            }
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

/// Cancels the active [`AiStudioSession`] without mutating the document.
pub fn handle_ai_studio_cancel(session: &mut Session, _params: &Value) -> Result<Value> {
    let had_session = session.slot_mut::<PainterState>()?.active_ai_studio.take().is_some();
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.bump_revision();
    }
    Ok(json!({ "cancelled": had_session }))
}

/// Direct one-shot Gemini Dewatermark command (`painter.ai.geminiDewatermark`) for CLI/MCP/batch parity.
pub fn handle_gemini_dewatermark_direct(session: &mut Session, params: &Value) -> Result<Value> {
    let mut cfg = GeminiDewatermarkParams::default();
    if let Some(sz) = params.get("size").and_then(Value::as_str).and_then(GeminiWatermarkSize::from_id) {
        cfg.size = sz;
    }
    if let Some(b) = params.get("auto_detect").and_then(Value::as_bool) {
        cfg.auto_detect = b;
    }
    if let Some(b) = params.get("force").and_then(Value::as_bool) {
        cfg.force = b;
    }
    if let Some(v) = params.get("logo_value").and_then(Value::as_f64) {
        cfg.logo_value = (v as f32).clamp(128.0, 255.0);
    }
    if let Some(v) = params.get("alpha_scale").and_then(Value::as_f64) {
        cfg.alpha_scale = (v as f32).clamp(0.5, 1.5);
    }
    if let Some(v) = params.get("offset_x").and_then(Value::as_i64) {
        cfg.offset_x = (v as i32).clamp(-64, 64);
    }
    if let Some(v) = params.get("offset_y").and_then(Value::as_i64) {
        cfg.offset_y = (v as i32).clamp(-64, 64);
    }
    if let Some(v) = params.get("passes").and_then(Value::as_u64) {
        cfg.passes = (v as u8).clamp(1, 3);
    }

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let (doc_id, w, h) = (doc.id, doc.size.width, doc.size.height);
    let mut rgba = {
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        if layer.locked {
            return Err(EngineError::Failed("active layer is locked".to_string()));
        }
        let LayerKind::Raster(surf) = &layer.kind else {
            return Err(EngineError::Failed("Gemini Dewatermark requires a raster layer".to_string()));
        };
        surf.to_rgba8(w, h)
    };

    let (report, dirty) = apply_gemini_dewatermark_rgba8(&mut rgba, w, h, cfg);
    if report.applied && !dirty.is_empty() {
        let updated = TiledSurface::from_rgba8(w, h, &rgba);
        if let Some(layer) = doc.layer_mut(layer_id)
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            *surf = updated;
        }
        doc.touch();
        let rev = doc.revision;
        if let Ok(ps) = session.slot_mut::<PainterState>() {
            ps.record_dirty(doc_id, rev, Some(dirty));
        }
    }
    Ok(json!({
        "detected": report.detected,
        "applied": report.applied,
        "score": report.score,
        "size": report.resolved_size.id(),
        "rect": [report.rect.x0, report.rect.y0, report.rect.x1, report.rect.y1],
    }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Session};
    use serde_json::json;

    use crate::doc::{LayerKind, PainterDocumentSlot};
    use crate::gemini_dewatermark::{GeminiWatermarkSize, add_synthetic_gemini_watermark_rgba8};
    use crate::surface::TiledSurface;
    use crate::tools::PainterState;

    fn make_watermarked_session() -> (Session, Vec<u8>) {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut s = Session::from_install(install);
        let _ = s.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 256, "height": 256, "name": "GeminiTest" }),
        ));
        let mut clean = vec![0u8; 256 * 256 * 4];
        for y in 0..256u32 {
            for x in 0..256u32 {
                let idx = ((y * 256 + x) as usize) * 4;
                let v = ((x * 80 / 256) + (y * 80 / 256) + 25) as u8;
                clean[idx] = v;
                clean[idx + 1] = v + 4;
                clean[idx + 2] = v + 8;
                clean[idx + 3] = 255;
            }
        }
        let mut wm = clean.clone();
        let _ = add_synthetic_gemini_watermark_rgba8(&mut wm, 256, 256, GeminiWatermarkSize::Auto, 255.0);
        if let Ok(slot) = s.slot_mut::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
            && let Some(layer) = doc.layer_mut(lid)
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            *surf = TiledSurface::from_rgba8(256, 256, &wm);
            doc.touch();
        }
        (s, clean)
    }

    #[test]
    fn ai_studio_gemini_dewatermark_preview_apply_and_undo() {
        let (mut s, clean) = make_watermarked_session();
        let res = s.execute(CommandInvocation::new("painter.filter.aiStudio.open", json!({})));
        assert!(res.is_ok());
        assert_eq!(res.ok().and_then(|v| v.data.get("gemini_detected").and_then(|b| b.as_bool())), Some(true));
        assert!(s.slot::<PainterState>().ok().and_then(|p| p.active_ai_studio.as_ref()).is_some());

        assert!(s.execute(CommandInvocation::new("painter.filter.aiStudio.apply", json!({}))).is_ok());
        assert!(s.slot::<PainterState>().ok().and_then(|p| p.active_ai_studio.as_ref()).is_none());

        let after = s
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|sl| sl.active_doc())
            .and_then(|d| d.active_layer_id.and_then(|lid| d.layer(lid)))
            .and_then(|l| match &l.kind {
                LayerKind::Raster(surf) => Some(surf.to_rgba8(256, 256)),
                _ => None,
            })
            .unwrap_or_default();
        let max_err = clean.iter().zip(after.iter()).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(255);
        assert!(max_err <= 2, "AI Studio apply must cleanly restore watermarked pixels, max_err={max_err}");
    }

    #[test]
    fn direct_gemini_dewatermark_command_works_headlessly() {
        let (mut s, clean) = make_watermarked_session();
        let out = s.execute(CommandInvocation::new("painter.ai.geminiDewatermark", json!({})));
        assert!(out.is_ok());
        assert_eq!(out.ok().and_then(|v| v.data.get("applied").and_then(|b| b.as_bool())), Some(true));

        let after = s
            .slot::<PainterDocumentSlot>()
            .ok()
            .and_then(|sl| sl.active_doc())
            .and_then(|d| d.active_layer_id.and_then(|lid| d.layer(lid)))
            .and_then(|l| match &l.kind {
                LayerKind::Raster(surf) => Some(surf.to_rgba8(256, 256)),
                _ => None,
            })
            .unwrap_or_default();
        let max_err = clean.iter().zip(after.iter()).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(255);
        assert!(max_err <= 2, "direct command max_err={max_err}");
    }

    #[test]
    fn ai_remove_background_dialog_is_isolated_and_lazy() {
        use crate::ai_studio_session::{AiOutputMode, AiStudioMode, AiStudioTool};

        let (mut s, _clean) = make_watermarked_session();
        assert!(s.execute(CommandInvocation::new("painter.filter.aiRemoveBackground.open", json!({}))).is_ok());
        let ps = s.slot_mut::<PainterState>().ok();
        assert!(ps.is_some());
        if let Some(sess) = ps.and_then(|p| p.active_ai_studio.as_mut()) {
            assert_eq!(sess.active_mode, AiStudioMode::RemoveBackground);
            assert!(sess.mask_alpha.is_empty());
            assert!(sess.last_gemini_report.is_none());
            assert!(!sess.has_changes());
            assert_eq!(sess.output_mode, AiOutputMode::LayerMask);
            assert!(sess.left_collapsed);
            assert!(!sess.select_tool(AiStudioTool::WatermarkBrush));
            let st = sess.to_studio_dialog_state();
            assert_eq!(st.kind, "ai_remove_background");
            assert_eq!(st.tools.len(), 2);
            assert_eq!(st.sections.len(), 2);
            assert_eq!(st.sections[0].id, "rembg");
        }
    }

    #[test]
    fn watermark_remover_dialog_is_isolated_and_lazy() {
        use crate::ai_studio_session::{AiOutputMode, AiStudioMode, AiStudioTool};

        let (mut s, _clean) = make_watermarked_session();
        assert!(s.execute(CommandInvocation::new("painter.filter.watermarkRemover.open", json!({}))).is_ok());
        let sess = s.slot_mut::<PainterState>().ok().and_then(|p| p.active_ai_studio.as_mut());
        assert!(sess.is_some());
        if let Some(sess) = sess {
            assert_eq!(sess.active_mode, AiStudioMode::WatermarkRemover);
            assert_eq!(sess.mask_alpha.len(), 256 * 256);
            assert_eq!(sess.active_tool, AiStudioTool::WatermarkBrush);
            assert!(!sess.left_collapsed);
            assert!(sess.active_model_id().is_none());
            assert_eq!(sess.output_mode, AiOutputMode::ReplaceLayer);
            let _ = sess.apply_field_value("output_mode", &json!("layer_mask"));
            assert_eq!(sess.output_mode, AiOutputMode::ReplaceLayer);
            let _ = sess.apply_field_value("wm_algorithm", &json!("ai_onnx_inpaint"));
            assert_eq!(sess.active_model_id(), Some("migan-512"));
        }
    }

    #[test]
    fn gemini_dewatermark_dialog_is_isolated_and_lazy() {
        use crate::ai_studio_session::{AiStudioMode, AiStudioTool};

        let (mut s, _clean) = make_watermarked_session();
        assert!(s.execute(CommandInvocation::new("painter.filter.geminiDewatermark.open", json!({}))).is_ok());
        let sess = s.slot_mut::<PainterState>().ok().and_then(|p| p.active_ai_studio.as_mut());
        assert!(sess.is_some());
        if let Some(sess) = sess {
            assert_eq!(sess.active_mode, AiStudioMode::GeminiDewatermark);
            assert!(sess.mask_alpha.is_empty());
            assert!(sess.last_gemini_report.is_some_and(|r| r.detected));
            assert!(!sess.select_tool(AiStudioTool::WatermarkBrush));
            assert_eq!(sess.to_studio_dialog_state().tools.len(), 2);
        }
    }
}
