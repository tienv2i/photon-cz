use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::UiState;
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::selection_magnetic::sample_pixel;
use crate::tools::PainterState;

use super::output::apply_output;
use super::preview::{PreviewWorker, Request, SourceKey, poll_refine_preview};
use super::refine::{RefineParams, edit_base, refine};

pub(super) const KIND: &str = "painter.select.refineEdge";

pub(crate) fn handle_apply(session: &mut Session, args: &Value) -> Result<Value> {
    let params = parse(args)?;
    let title = session.slot::<UiState>()?.tr("painter.refine.layer_name");
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    check_doc(doc.id, args)?;
    let read = |x, y| sample_pixel(doc, x, y, false);
    let (base, edge) = edit_base(doc.selection.clone().unwrap_or_default(), doc.size, &read, &params.edits, &|| false)
        .ok_or_else(no_doc)?;
    let mask = refine(&base, &edge, doc.size, &read, &params, &|| false).ok_or_else(no_doc)?;
    let out = apply_output(doc, mask, &params, title)?;
    handle_cancel(session, &Value::Null)?;
    Ok(out)
}

pub(crate) fn handle_preview(session: &mut Session, args: &Value) -> Result<Value> {
    let params = parse(args)?;
    let display = serde_json::from_value(args.clone()).map_err(|err| invalid(err.to_string()))?;
    let source_key = {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
        check_doc(doc.id, args)?;
        SourceKey { doc_id: doc.id, revision: doc.revision, layer_id: doc.active_layer_id }
    };
    let doc_opt = if session.slot::<PreviewWorker>()?.needs_doc_clone(source_key) {
        Some(session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?.clone())
    } else {
        None
    };
    let req = Request { source_key, doc: doc_opt, params, display };
    let generation = session.slot_mut::<PreviewWorker>()?.submit(req);
    Ok(json!({ "generation": generation }))
}

pub(crate) fn handle_preview_result(session: &mut Session, args: &Value) -> Result<Value> {
    let doc_id = session.slot::<PainterDocumentSlot>()?.active_id;
    let completed = poll_refine_preview(session);
    let state = session.slot::<PainterState>()?;
    let Some(preview) = completed.as_ref().or(state.refine_preview.as_ref()).filter(|p| Some(p.doc_id) == doc_id)
    else {
        return Ok(json!({ "ready": false }));
    };
    let mut out = json!({ "ready": true, "width": preview.size.width, "height": preview.size.height });
    if args.get("include_pixels").and_then(Value::as_bool).unwrap_or(false) {
        out["thumbnail_rgba"] = json!(preview.thumbnail);
        out["overlay_rgba"] = json!(preview.rgba);
        out["edges_uv"] = json!(preview.edges);
    }
    Ok(out)
}

pub(crate) fn handle_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    session.slot_mut::<PreviewWorker>()?.cancel();
    session.slot_mut::<PainterState>()?.refine_preview = None;
    Ok(json!({}))
}

pub(crate) fn handle_edit(session: &mut Session, edit: &Value) -> Result<Value> {
    let id = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?.id;
    let ui = session.slot_mut::<UiState>()?;
    let dialog = ui.dialogs.last_mut().filter(|d| d.kind == KIND).ok_or_else(|| invalid("Select & Mask is closed"))?;
    let mut fields = dialog.fields.clone();
    check_doc(id, &json!(fields))?;
    let mut edits = fields.remove("edits").and_then(|value| value.as_array().cloned()).unwrap_or_default();
    if edits.len() >= 128 {
        return Err(invalid("too many selection edits"));
    }
    edits.push(edit.clone());
    fields.insert("edits".to_string(), json!(edits));
    parse(&json!(fields))?;
    let transient = edit.get("transient").and_then(Value::as_bool).unwrap_or(false);
    if !transient {
        dialog.fields = fields.clone();
        ui.bump_revision();
    }
    session.execute(CommandInvocation::new("painter.select.refineEdge.preview", json!(fields)))?;
    Ok(json!({ "edited": true }))
}

fn parse(args: &Value) -> Result<RefineParams> {
    serde_json::from_value(args.clone()).map_err(|err| invalid(err.to_string()))
}

fn check_doc(id: u64, args: &Value) -> Result<()> {
    if args.get("doc_id").and_then(Value::as_u64).is_some_and(|expected| expected != id) {
        return Err(invalid("Select & Mask document changed"));
    }
    Ok(())
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: KIND.to_string(), message: message.into() }
}
