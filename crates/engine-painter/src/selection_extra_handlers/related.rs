use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::Value;

use super::{no_doc, selection_result};
use crate::doc::PainterDocumentSlot;
use crate::selection::SelectionMask;
use crate::selection_wand::{SampleBuffer, grow_selection_mask, similar_selection_mask};
use crate::tools::PainterState;

pub fn can_reselect(session: &Session) -> std::result::Result<(), String> {
    let available = session
        .slot::<PainterDocumentSlot>()
        .is_ok_and(|slot| slot.active_doc().is_some_and(|doc| doc.selection.is_none() && doc.last_selection.is_some()));
    if available { Ok(()) } else { Err("there is no deselected selection to restore".to_string()) }
}

pub fn handle_reselect(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    doc.set_selection(doc.last_selection.clone(), false);
    Ok(selection_result(doc.selection.as_ref()))
}

pub fn handle_grow(session: &mut Session, args: &Value) -> Result<Value> {
    apply(session, args, grow_selection_mask)
}

pub fn handle_similar(session: &mut Session, args: &Value) -> Result<Value> {
    apply(session, args, similar_selection_mask)
}

fn apply(
    session: &mut Session,
    args: &Value,
    build: fn(&SampleBuffer, &SelectionMask, u8, bool) -> SelectionMask,
) -> Result<Value> {
    let ws = session.slot::<PainterState>()?;
    let tolerance =
        args.get("tolerance").and_then(Value::as_u64).map_or(ws.quick_select_tolerance, |i| i.min(255) as u8);
    let anti_alias = args.get("anti_alias").and_then(Value::as_bool).unwrap_or(ws.selection_anti_alias);
    let sample_all = args.get("sample_all_layers").and_then(Value::as_bool).unwrap_or(ws.quick_select_sample_all);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let current = doc.selection.as_ref().ok_or_else(|| EngineError::Failed("no active selection".to_string()))?;
    let buf = SampleBuffer::from_document(doc, sample_all);
    let next = build(&buf, current, tolerance, anti_alias);
    doc.set_selection((!next.is_empty()).then_some(next), true);
    Ok(selection_result(doc.selection.as_ref()))
}
