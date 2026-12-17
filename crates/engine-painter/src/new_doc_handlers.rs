//! Command handlers for New Document modal dialog, Clipboard creation, and Recent Files (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::doc::{ColorMode, LayerKind, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelSize;
use crate::new_doc::{
    DocBgMode, DocBgPreset, DocUnit, NewDocumentDraft, NewDocumentModalState, PresetCategory, built_in_presets,
};
use crate::surface::TiledSurface;
use crate::tools::PainterState;

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

pub fn handle_new_dialog_open(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.open_new_doc_modal();
    Ok(json!({ "open": true }))
}

pub fn handle_new_dialog_close(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.close_new_doc_modal();
    Ok(json!({ "open": false }))
}

pub fn handle_new_dialog_reset(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    if slot.new_doc_modal.is_none() {
        return Err(EngineError::Failed("new document dialog is not open".to_string()));
    }
    slot.modal_sync_seq = slot.modal_sync_seq.saturating_add(1);
    let seq = slot.modal_sync_seq;
    if let Some(modal) = slot.new_doc_modal.as_mut() {
        let keep_name = modal.draft.name.clone();
        modal.draft = NewDocumentDraft { name: keep_name, ..NewDocumentDraft::default() };
        modal.selected_preset_id = "screen-1080p".to_string();
        modal.sync_nonce = seq;
    }
    Ok(json!({ "reset": true }))
}

pub fn handle_new_dialog_select_category(session: &mut Session, args: &Value) -> Result<Value> {
    let key = args
        .get("category")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.newDocDialog.selectCategory", "missing `category`"))?;
    let cat = PresetCategory::from_key(key)
        .ok_or_else(|| invalid("painter.newDocDialog.selectCategory", format!("unknown category `{key}`")))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let modal = slot
        .new_doc_modal
        .as_mut()
        .ok_or_else(|| EngineError::Failed("new document dialog is not open".to_string()))?;
    modal.search.clear();
    modal.category = cat;
    slot.last_preset_category = cat;
    Ok(json!({ "category": cat.key() }))
}

pub fn handle_new_dialog_select_preset(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.newDocDialog.selectPreset", "missing preset `id`"))?;
    let create_now = args.get("confirm").and_then(Value::as_bool).unwrap_or(false);
    let clipboard_dims = session
        .slot::<PainterState>()?
        .clipboard
        .as_ref()
        .filter(|c| c.width > 0 && c.height > 0)
        .map(|c| (c.width, c.height));
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let mut modal =
        slot.new_doc_modal.take().ok_or_else(|| EngineError::Failed("new document dialog is not open".to_string()))?;

    let mut matched = false;
    if id == "clipboard" {
        if let Some((cw, ch)) = clipboard_dims {
            modal.draft.width_px = cw;
            modal.draft.height_px = ch;
            modal.draft.ppi = 72;
            modal.draft.unit = DocUnit::Pixels;
            matched = true;
        }
    } else if let Some(idx_str) = id.strip_prefix("recent-")
        && let Ok(idx) = idx_str.parse::<usize>()
        && let Some(rec) = slot.recent_presets.get(idx)
    {
        rec.apply_to(&mut modal.draft);
        matched = true;
    } else if let Some(up) = slot.user_presets.iter().find(|p| p.id == id) {
        up.apply_to(&mut modal.draft);
        matched = true;
    } else if let Some(bp) = built_in_presets().iter().find(|p| p.id == id) {
        modal.draft.width_px = bp.size.width;
        modal.draft.height_px = bp.size.height;
        modal.draft.ppi = bp.dpi;
        modal.draft.unit = bp.unit;
        matched = true;
    }
    if !matched {
        slot.new_doc_modal = Some(modal);
        return Err(EngineError::Failed(format!("preset `{id}` not found")));
    }

    slot.modal_sync_seq = slot.modal_sync_seq.saturating_add(1);
    modal.selected_preset_id = id.to_string();
    modal.sync_nonce = slot.modal_sync_seq;

    if create_now {
        let doc_id = slot.create_document_with_draft(&modal.draft);
        return Ok(json!({ "doc_id": doc_id, "preset_id": id }));
    }
    slot.new_doc_modal = Some(modal);
    Ok(json!({ "preset_id": id }))
}

pub fn handle_new_dialog_update(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    if slot.new_doc_modal.is_none() {
        return Err(EngineError::Failed("new document dialog is not open".to_string()));
    }
    let next_seq = slot.modal_sync_seq.saturating_add(1);
    let mut bumped_sync = false;
    if let Some(modal) = slot.new_doc_modal.as_mut() {
        bumped_sync = apply_modal_updates(modal, args, next_seq)?;
    }
    if bumped_sync {
        slot.modal_sync_seq = next_seq;
    }
    let modal = slot
        .new_doc_modal
        .as_ref()
        .ok_or_else(|| EngineError::Failed("new document dialog is not open".to_string()))?;
    Ok(json!({
        "width_px": modal.draft.width_px,
        "height_px": modal.draft.height_px,
        "ppi": modal.draft.ppi,
        "unit": modal.draft.unit.key(),
    }))
}

fn apply_modal_updates(modal: &mut NewDocumentModalState, args: &Value, next_seq: u64) -> Result<bool> {
    let mut bumped = false;
    if let Some(search) = args.get("search").and_then(Value::as_str) {
        modal.search = search.to_string();
    }
    if let Some(name) = args.get("name").and_then(Value::as_str) {
        modal.draft.name = name.to_string();
    }
    if args.get("swap_orientation").and_then(Value::as_bool).unwrap_or(false) {
        std::mem::swap(&mut modal.draft.width_px, &mut modal.draft.height_px);
        modal.selected_preset_id.clear();
        modal.sync_nonce = next_seq;
        bumped = true;
    }
    if let Some(u_str) = args.get("unit").and_then(Value::as_str) {
        let unit = DocUnit::from_key(u_str)
            .ok_or_else(|| invalid("painter.newDocDialog.update", format!("unknown unit `{u_str}`")))?;
        modal.draft.unit = unit;
        modal.sync_nonce = next_seq;
        bumped = true;
    }
    if let Some(w) = args.get("width_px").and_then(Value::as_u64) {
        modal.draft.width_px = w.clamp(16, 30_000) as u32;
        modal.selected_preset_id.clear();
    }
    if let Some(h) = args.get("height_px").and_then(Value::as_u64) {
        modal.draft.height_px = h.clamp(16, 30_000) as u32;
        modal.selected_preset_id.clear();
    }
    if let Some(ppi) = args.get("ppi").and_then(Value::as_u64) {
        modal.draft.ppi = ppi.clamp(36, 1200) as u16;
        modal.selected_preset_id.clear();
    }
    if let Some(cm) = args.get("color_mode").and_then(Value::as_str) {
        modal.draft.color_mode = ColorMode::from_key(cm)
            .ok_or_else(|| invalid("painter.newDocDialog.update", format!("unknown color_mode `{cm}`")))?;
    }
    if let Some(bg) = args.get("bg_preset").and_then(Value::as_str) {
        modal.draft.bg_preset = DocBgPreset::from_key(bg)
            .ok_or_else(|| invalid("painter.newDocDialog.update", format!("unknown bg_preset `{bg}`")))?;
    }
    if let Some(mode) = args.get("bg_mode").and_then(Value::as_str) {
        modal.draft.bg_mode = DocBgMode::from_key(mode)
            .ok_or_else(|| invalid("painter.newDocDialog.update", format!("unknown bg_mode `{mode}`")))?;
    }
    if let Some(empty_layer) = args.get("add_empty_layer").and_then(Value::as_bool) {
        modal.draft.add_empty_layer = empty_layer;
    }
    Ok(bumped)
}

pub fn handle_new_dialog_save_preset(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let Some(modal) = slot.new_doc_modal.as_ref() else {
        return Err(EngineError::Failed("new document dialog is not open".to_string()));
    };
    let draft = modal.draft.clone();
    let id = slot.save_user_preset(&draft);
    if let Some(modal_mut) = slot.new_doc_modal.as_mut() {
        modal_mut.category = PresetCategory::Saved;
        modal_mut.selected_preset_id = id.clone();
    }
    Ok(json!({ "preset_id": id }))
}

pub fn handle_new_dialog_delete_preset(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let target = args
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| slot.new_doc_modal.as_ref().map(|m| m.selected_preset_id.clone()))
        .ok_or_else(|| invalid("painter.newDocDialog.deletePreset", "missing preset `id`"))?;
    let removed = slot.delete_user_preset(&target);
    if removed && let Some(modal) = slot.new_doc_modal.as_mut() {
        if modal.selected_preset_id == target {
            modal.selected_preset_id.clear();
        }
        if slot.user_presets.is_empty() && modal.category == PresetCategory::Saved {
            modal.category = PresetCategory::Screen;
        }
    }
    Ok(json!({ "removed": removed, "id": target }))
}

pub fn handle_new_dialog_confirm(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let draft = slot
        .new_doc_modal
        .as_ref()
        .map(|m| m.draft.clone())
        .ok_or_else(|| EngineError::Failed("new document dialog is not open".to_string()))?;
    let doc_id = slot.create_document_with_draft(&draft);
    Ok(json!({
        "doc_id": doc_id,
        "title": draft.name,
        "width": draft.width_px,
        "height": draft.height_px,
        "dpi": draft.ppi,
    }))
}

pub fn handle_doc_new_from_clipboard(session: &mut Session, _args: &Value) -> Result<Value> {
    let clip = session
        .slot::<PainterState>()?
        .clipboard
        .clone()
        .ok_or_else(|| EngineError::Failed("clipboard image is empty".to_string()))?;
    if clip.width == 0 || clip.height == 0 || clip.rgba.len() != (clip.width as usize) * (clip.height as usize) * 4 {
        return Err(EngineError::Failed("clipboard image is empty".to_string()));
    }
    let next_id = session.slot::<PainterDocumentSlot>()?.next_doc_id;
    let mut doc = PainterDocument::new(
        next_id,
        format!("Clipboard-{next_id}"),
        PixelSize { width: clip.width, height: clip.height },
        72,
        Rgba8::rgba(0, 0, 0, 0),
    );
    if let Some(layer) = doc.layers.first_mut() {
        layer.name = "Clipboard".to_string();
        if let LayerKind::Raster(ref mut surf) = layer.kind {
            *surf = TiledSurface::from_rgba8_offset(0, 0, clip.width, clip.height, &clip.rgba);
        }
    }
    doc.touch();
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.close_new_doc_modal();
    let doc_id = slot.push_document(doc);
    Ok(json!({ "doc_id": doc_id, "width": clip.width, "height": clip.height }))
}

pub fn handle_doc_remove_recent(session: &mut Session, args: &Value) -> Result<Value> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.doc.removeRecent", "missing `path`"))?;
    let removed = session.slot_mut::<PainterDocumentSlot>()?.remove_recent(path);
    Ok(json!({ "removed": removed }))
}

pub fn handle_doc_clear_recent(session: &mut Session, _args: &Value) -> Result<Value> {
    session.slot_mut::<PainterDocumentSlot>()?.clear_recent();
    Ok(json!({ "cleared": true }))
}
