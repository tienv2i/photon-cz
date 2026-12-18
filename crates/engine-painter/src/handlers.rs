//! Command handlers mutating [`PainterDocumentSlot`] & [`PainterWorkspaceState`] (`L2`, zero GUI).

use std::path::Path;

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{
    ButtonVariant, DialogButton, DialogButtonSlot, DialogChoice, DialogFieldKind, DialogFieldSpec, Rgba8, UiState,
};
use serde_json::{Value, json};

use crate::color::BlendMode;
use crate::compose::flatten_document;
use crate::doc::{CanvasAnchor, CloseScope, ColorMode, PainterDocumentSlot, PendingUnsavedClose};
use crate::io::{open_document_from_path, resolve_startup_path, save_document_to_path};
use crate::new_doc::{DocBgMode, DocBgPreset, NewDocumentDraft};
use crate::retouch::{BlurBrushMode, RetouchState, ToneMode};
use crate::tools::{LassoMode, MarqueeMode, PainterState, PainterTool};

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

pub fn handle_doc_new(session: &mut Session, args: &Value) -> Result<Value> {
    let width = args.get("width").and_then(Value::as_u64).unwrap_or(1920).clamp(1, 32_768) as u32;
    let height = args.get("height").and_then(Value::as_u64).unwrap_or(1080).clamp(1, 32_768) as u32;
    let dpi = args.get("dpi").and_then(Value::as_u64).unwrap_or(72).clamp(1, 2400) as u16;
    let title =
        args.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or("Untitled-1").to_string();
    let transparent = args.get("transparent").and_then(Value::as_bool).unwrap_or(false);
    let bg_preset = args
        .get("bg_preset")
        .and_then(Value::as_str)
        .and_then(DocBgPreset::from_key)
        .unwrap_or(if transparent { DocBgPreset::Transparent } else { DocBgPreset::White });
    let bg_mode =
        args.get("bg_mode").and_then(Value::as_str).and_then(DocBgMode::from_key).unwrap_or(DocBgMode::AsFirstLayer);
    let color_mode =
        args.get("color_mode").and_then(Value::as_str).and_then(ColorMode::from_key).unwrap_or(ColorMode::Rgb8);
    let add_empty_layer = args.get("add_empty_layer").and_then(Value::as_bool).unwrap_or(false);

    let draft = NewDocumentDraft {
        name: title.clone(),
        width_px: width,
        height_px: height,
        ppi: dpi,
        color_mode,
        bg_preset,
        bg_mode,
        add_empty_layer,
        ..NewDocumentDraft::default()
    };

    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let id = slot.create_document_with_draft(&draft);
    Ok(json!({ "doc_id": id, "width": width, "height": height, "title": title }))
}

pub fn handle_doc_open(session: &mut Session, args: &Value) -> Result<Value> {
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid("painter.doc.open", "missing `path` string"))?;
    let focus = args.get("focus").and_then(Value::as_bool).unwrap_or(true);

    let normalized = resolve_startup_path(Path::new(path_str));
    let resolved_path = std::fs::canonicalize(&normalized).unwrap_or(normalized);
    let resolved_str = resolved_path.to_string_lossy().into_owned();

    // If the exact same file is already open in a tab, focus it (when requested) and bump open history.
    if let Some((doc_id, title, w, h, layer_count, prev_active)) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        slot.documents
            .iter()
            .find(|d| {
                d.file_path
                    .as_deref()
                    .is_some_and(|p| p == resolved_str || std::fs::canonicalize(p).is_ok_and(|cp| cp == resolved_path))
            })
            .map(|d| (d.id, d.title.clone(), d.size.width, d.size.height, d.layers.len(), slot.active_id))
    } {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        if focus {
            slot.select_document(doc_id);
        }
        slot.record_recent(&resolved_path);
        if focus && prev_active != Some(doc_id) {
            clear_tab_transient_state(session);
        }
        return Ok(json!({
            "doc_id": doc_id,
            "title": title,
            "width": w,
            "height": h,
            "format": "already_open",
            "layer_count": layer_count,
            "warnings": [],
        }));
    }

    let next_id = session.slot::<PainterDocumentSlot>()?.next_doc_id;
    let mut report = open_document_from_path(&resolved_path, next_id)?;
    report.document.file_path = Some(resolved_str);
    let (w, h, title) = (report.document.size.width, report.document.size.height, report.document.title.clone());
    let format = report.format.clone();
    let layer_count = report.layer_count;
    let warnings = report.warnings.clone();

    let doc_id = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        slot.push_document_with_focus(report.document, focus)
    };
    if focus {
        clear_tab_transient_state(session);
    }
    Ok(json!({
        "doc_id": doc_id,
        "title": title,
        "width": w,
        "height": h,
        "format": format,
        "layer_count": layer_count,
        "warnings": warnings,
    }))
}

pub fn handle_doc_export(session: &mut Session, args: &Value) -> Result<Value> {
    let path_str = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid("painter.doc.export", "missing `path` string"))?;
    let quality = args.get("quality").and_then(Value::as_u64).unwrap_or(92).clamp(1, 100) as u8;
    let mark_saved = args.get("mark_saved").and_then(Value::as_bool).unwrap_or(false);

    let report = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document to export".to_string()))?;
        save_document_to_path(doc, Path::new(path_str), quality)?
    };
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.record_recent(Path::new(&report.path));
    if let Some(doc) = slot.active_doc_mut()
        && (matches!(report.format.as_str(), "pcz" | "ora") || mark_saved)
    {
        if matches!(report.format.as_str(), "pcz" | "ora") || doc.file_path.is_none() {
            doc.file_path = Some(report.path.clone());
            if (doc.title.starts_with("Untitled") || report.format == "pcz")
                && let Some(stem) = Path::new(&report.path).file_name().and_then(|n| n.to_str())
            {
                doc.title = stem.to_string();
            }
        }
        if !(report.format == "ora" && crate::io::ora_export_is_lossy(doc)) {
            doc.dirty = false;
            crate::autosave::clear_autosave_for_doc(doc.id);
        }
    }
    Ok(json!({
        "path": report.path,
        "format": report.format,
        "width": report.width,
        "height": report.height,
        "bytes_written": report.bytes_written,
        "warnings": report.warnings,
    }))
}

pub fn handle_doc_composite(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let rgba = flatten_document(doc);
    Ok(json!({
        "doc_id": doc.id,
        "width": doc.size.width,
        "height": doc.size.height,
        "byte_len": rgba.len(),
        "layer_count": doc.layers.len(),
        "revision": doc.revision,
    }))
}

fn clear_path_selection_state(session: &mut Session) {
    if let Ok(ws) = session.slot_mut::<PainterState>() {
        ws.selected_path_node = None;
        ws.active_path_edit = None;
    }
}

fn clear_tab_transient_state(session: &mut Session) {
    if let Ok(ws) = session.slot_mut::<PainterState>() {
        ws.selected_path_node = None;
        ws.active_path_edit = None;
        ws.quick_mask = false;
    }
}

fn ui_tr(session: &Session, key: &str, fallback: &str) -> String {
    session.slot::<UiState>().map_or_else(|_| fallback.to_string(), |ui| ui.tr(key))
}

fn open_unsaved_dialog(session: &mut Session, dirty: &[(u64, String)]) -> Result<()> {
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.dialogs.retain(|d| d.kind != "painter.unsaved");
    }
    let (field_specs, fields) = if dirty.len() == 1 {
        let doc_title = dirty[0].1.clone();
        let msg = ui_tr(session, "painter.unsaved.single_msg", "Save changes before closing?");
        let specs = vec![
            DialogFieldSpec {
                key: "doc".to_string(),
                label: "Document".to_string(),
                label_key: Some("painter.unsaved.doc_label".to_string()),
                kind: DialogFieldKind::Info,
                disabled: false,
            },
            DialogFieldSpec {
                key: "message".to_string(),
                label: String::new(),
                label_key: None,
                kind: DialogFieldKind::Info,
                disabled: false,
            },
        ];
        (specs, json!({ "doc": doc_title, "message": msg }))
    } else {
        let names = dirty.iter().take(4).map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(", ");
        let suffix = if dirty.len() > 4 { ", …" } else { "" };
        let summary = format!("{} ({names}{suffix})", dirty.len());
        let msg = ui_tr(session, "painter.unsaved.multi_msg", "Save changes to unsaved documents before closing?");
        let specs = vec![
            DialogFieldSpec {
                key: "docs".to_string(),
                label: "Unsaved Documents".to_string(),
                label_key: Some("painter.unsaved.count_label".to_string()),
                kind: DialogFieldKind::Info,
                disabled: false,
            },
            DialogFieldSpec {
                key: "message".to_string(),
                label: String::new(),
                label_key: None,
                kind: DialogFieldKind::Info,
                disabled: false,
            },
        ];
        (specs, json!({ "docs": summary, "message": msg }))
    };
    let buttons = vec![
        DialogButton {
            id: "discard".to_string(),
            label: "Don't Save".to_string(),
            label_key: Some("painter.unsaved.discard".to_string()),
            command_id: "painter.doc.unsavedResolve".to_string(),
            params: json!({ "action": "discard" }),
            use_dialog_fields: false,
            close_on_success: true,
            variant: ButtonVariant::Danger,
            slot: DialogButtonSlot::Left,
        },
        DialogButton {
            id: "cancel".to_string(),
            label: "Cancel".to_string(),
            label_key: Some("ui.button.cancel".to_string()),
            command_id: "painter.doc.unsavedCancel".to_string(),
            params: json!({}),
            use_dialog_fields: false,
            close_on_success: true,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "save".to_string(),
            label: "Save".to_string(),
            label_key: Some("painter.unsaved.save".to_string()),
            command_id: "painter.doc.unsavedResolve".to_string(),
            params: json!({ "action": "save" }),
            use_dialog_fields: false,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
    ];
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.unsaved",
            "title": "Unsaved Changes",
            "title_key": "painter.unsaved.title",
            "confirm_command": "painter.doc.unsavedResolve",
            "cancel_command": "painter.doc.unsavedCancel",
            "fields": fields,
            "field_specs": field_specs,
            "buttons": buttons,
        }),
    ))?;
    Ok(())
}

fn maybe_close_or_prompt(
    session: &mut Session,
    scope: CloseScope,
    args: &Value,
    bool_closed_result: bool,
) -> Result<Value> {
    let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
    let for_app_exit = args.get("for_app_exit").and_then(Value::as_bool).unwrap_or(false);
    let clear_paths = matches!(scope, CloseScope::Single(_) | CloseScope::All);
    let (dirty, splash_open, active_id) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        (slot.dirty_targets_for_scope(&scope), slot.splash_open, slot.active_id)
    };
    if !force && !dirty.is_empty() {
        let queue = dirty.iter().map(|(id, _)| *id).collect();
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        slot.pending_unsaved =
            Some(PendingUnsavedClose { scope, queue, closed_count: 0, needs_save_dialog: false, for_app_exit });
        open_unsaved_dialog(session, &dirty)?;
        return Ok(json!({
            "closed": if bool_closed_result { json!(false) } else { json!(0) },
            "prompted": true,
            "dirty_count": dirty.len(),
            "splash_open": splash_open,
            "active_id": active_id,
        }));
    }
    let res = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        slot.pending_unsaved = None;
        let closed = slot.close_by_scope(&scope);
        json!({
            "closed": if bool_closed_result { json!(closed > 0) } else { json!(closed) },
            "splash_open": slot.splash_open,
            "active_id": slot.active_id,
        })
    };
    if clear_paths {
        clear_path_selection_state(session);
    }
    Ok(res)
}

pub fn handle_doc_close(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64);
    maybe_close_or_prompt(session, CloseScope::Single(id), args, true)
}

pub fn handle_doc_close_others(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64);
    maybe_close_or_prompt(session, CloseScope::Others(id), args, false)
}

pub fn handle_doc_close_right(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64);
    maybe_close_or_prompt(session, CloseScope::Right(id), args, false)
}

pub fn handle_doc_close_saved(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let closed = slot.close_saved();
    Ok(json!({ "closed": closed, "splash_open": slot.splash_open, "active_id": slot.active_id }))
}

pub fn handle_doc_close_all(session: &mut Session, args: &Value) -> Result<Value> {
    maybe_close_or_prompt(session, CloseScope::All, args, false)
}

fn process_unsaved_save_item(slot: &mut PainterDocumentSlot, doc_id: u64) -> Result<Option<u64>> {
    let Some((is_dirty, existing_path)) =
        slot.documents.iter().find(|d| d.id == doc_id).map(|d| (d.dirty, d.file_path.clone()))
    else {
        return Ok(None);
    };
    if !is_dirty {
        if slot.close_by_id(Some(doc_id))
            && let Some(p) = slot.pending_unsaved.as_mut()
        {
            p.closed_count += 1;
        }
        return Ok(None);
    }
    if let Some(path_str) = existing_path {
        let doc = slot
            .documents
            .iter_mut()
            .find(|d| d.id == doc_id)
            .ok_or_else(|| EngineError::Failed("pending document disappeared".to_string()))?;
        let report = save_document_to_path(doc, Path::new(&path_str), 92)?;
        doc.dirty = false;
        slot.record_recent(Path::new(&report.path));
        if slot.close_by_id(Some(doc_id))
            && let Some(p) = slot.pending_unsaved.as_mut()
        {
            p.closed_count += 1;
        }
        return Ok(None);
    }
    slot.select_document(doc_id);
    if let Some(p) = slot.pending_unsaved.as_mut() {
        p.needs_save_dialog = true;
    }
    Ok(Some(doc_id))
}

fn resolve_unsaved_save_queue(session: &mut Session) -> Result<Value> {
    let (pending, splash_open, active_id) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let Some(p) = slot.pending_unsaved.as_mut() else {
            return Err(EngineError::Failed("no pending unsaved-changes close operation".to_string()));
        };
        p.needs_save_dialog = false;
        while let Some(doc_id) = slot.pending_unsaved.as_ref().and_then(|p| p.queue.first().copied()) {
            if let Some(needs_path_id) = process_unsaved_save_item(slot, doc_id)? {
                return Ok(json!({
                    "resolved": false,
                    "action": "save",
                    "needs_save_path": true,
                    "doc_id": needs_path_id,
                    "active_id": slot.active_id,
                }));
            }
            if let Some(p) = slot.pending_unsaved.as_mut() {
                p.queue.remove(0);
            }
        }
        let pending = slot
            .pending_unsaved
            .take()
            .ok_or_else(|| EngineError::Failed("pending unsaved state missing".to_string()))?;
        let extra = slot.close_by_scope(&pending.scope);
        let mut completed = pending;
        completed.closed_count += extra;
        (completed, slot.splash_open, slot.active_id)
    };
    if matches!(pending.scope, CloseScope::Single(_) | CloseScope::All) {
        clear_path_selection_state(session);
    }
    Ok(json!({
        "resolved": true,
        "action": "save",
        "closed": pending.closed_count,
        "splash_open": splash_open,
        "active_id": active_id,
    }))
}

pub fn handle_doc_unsaved_resolve(session: &mut Session, args: &Value) -> Result<Value> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.doc.unsavedResolve", "missing `action`"))?;
    match action {
        "discard" => {
            let (closed, splash_open, active_id, should_clear) = {
                let slot = session.slot_mut::<PainterDocumentSlot>()?;
                let pending = slot
                    .pending_unsaved
                    .take()
                    .ok_or_else(|| EngineError::Failed("no pending unsaved-changes close operation".to_string()))?;
                let clear = matches!(pending.scope, CloseScope::Single(_) | CloseScope::All);
                let closed = slot.close_by_scope(&pending.scope);
                (closed, slot.splash_open, slot.active_id, clear)
            };
            if should_clear {
                clear_path_selection_state(session);
            }
            Ok(json!({
                "resolved": true,
                "action": "discard",
                "closed": closed,
                "splash_open": splash_open,
                "active_id": active_id,
            }))
        }
        "save" => resolve_unsaved_save_queue(session),
        other => Err(invalid("painter.doc.unsavedResolve", format!("unsupported action `{other}`"))),
    }
}

pub fn handle_doc_unsaved_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let had_pending = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        slot.pending_unsaved.take().is_some()
    };
    if let Ok(ui) = session.slot_mut::<UiState>() {
        let before = ui.dialogs.len();
        ui.dialogs.retain(|d| d.kind != "painter.unsaved");
        if ui.dialogs.len() != before {
            ui.bump_revision();
        }
    }
    Ok(json!({ "cancelled": true, "had_pending": had_pending }))
}

pub fn handle_doc_select(session: &mut Session, args: &Value) -> Result<Value> {
    let id =
        args.get("id").and_then(Value::as_u64).ok_or_else(|| invalid("painter.doc.select", "missing document `id`"))?;
    let (splash_open, changed) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let prev = slot.active_id;
        if !slot.select_document(id) {
            return Err(EngineError::Failed(format!("document {id} not found")));
        }
        (slot.splash_open, prev != Some(id))
    };
    if changed {
        clear_tab_transient_state(session);
    } else {
        clear_path_selection_state(session);
    }
    Ok(json!({ "active_id": id, "splash_open": splash_open }))
}

pub fn handle_doc_open_splash(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.open_splash();
    Ok(json!({ "splash_open": true }))
}

pub fn handle_layer_add(session: &mut Session, args: &Value) -> Result<Value> {
    let name = args.get("name").and_then(Value::as_str).map(str::to_string);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let Some(doc) = slot.active_doc_mut() else {
        return Err(EngineError::Failed("no active document".to_string()));
    };
    let layer_id = doc.add_raster_layer(name);
    Ok(json!({ "layer_id": layer_id, "layer_count": doc.layers.len() }))
}

pub fn handle_layer_add_vector(session: &mut Session, args: &Value) -> Result<Value> {
    let name = args.get("name").and_then(Value::as_str).map(str::to_string);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let Some(doc) = slot.active_doc_mut() else {
        return Err(EngineError::Failed("no active document".to_string()));
    };
    let layer_id = doc.add_vector_layer(name);
    Ok(json!({ "layer_id": layer_id, "layer_count": doc.layers.len() }))
}

fn collect_visible_layer_order(layers: &[crate::doc::LayerNode], out: &mut Vec<u64>) {
    for layer in layers.iter().rev() {
        out.push(layer.id);
        if let crate::doc::LayerKind::Group { children, .. } = &layer.kind
            && layer.expanded
        {
            collect_visible_layer_order(children, out);
        }
    }
}

pub fn handle_layer_select(session: &mut Session, args: &Value) -> Result<Value> {
    let id =
        args.get("id").and_then(Value::as_u64).ok_or_else(|| invalid("painter.layer.select", "missing layer `id`"))?;
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("replace");
    if session.slot::<PainterDocumentSlot>()?.active_doc().and_then(|doc| doc.active_layer_id) != Some(id) {
        crate::float_selection::commit_active_float(session)?;
    }
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let Some(layer) = doc.layer(id) else {
        return Err(EngineError::Failed(format!("layer {id} not found")));
    };
    let has_mask = layer.mask.is_some();
    match mode {
        "toggle" => {
            let mut sel = doc.move_layer_ids().to_vec();
            if let Some(pos) = sel.iter().position(|&x| x == id) {
                if sel.len() > 1 {
                    sel.remove(pos);
                }
            } else {
                sel.insert(0, id);
            }
            doc.active_layer_id = sel.first().copied();
            doc.move_layer_selection = if sel.len() > 1 { sel } else { Vec::new() };
        }
        "range" => {
            let mut order = Vec::new();
            collect_visible_layer_order(&doc.layers, &mut order);
            let anchor = doc.active_layer_id.unwrap_or(id);
            if let (Some(a), Some(b)) = (order.iter().position(|&x| x == anchor), order.iter().position(|&x| x == id)) {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                let mut sel: Vec<u64> = order[lo..=hi].to_vec();
                if let Some(pos) = sel.iter().position(|&x| x == id) {
                    sel.remove(pos);
                    sel.insert(0, id);
                }
                doc.active_layer_id = Some(id);
                doc.move_layer_selection = if sel.len() > 1 { sel } else { Vec::new() };
            } else {
                doc.move_layer_selection.clear();
                doc.active_layer_id = Some(id);
            }
        }
        _ => {
            doc.move_layer_selection.clear();
            doc.active_layer_id = Some(id);
        }
    }
    if let Some(t) = args.get("target").and_then(Value::as_str).and_then(crate::mask::LayerEditTarget::parse) {
        let next = if t == crate::mask::LayerEditTarget::Mask && has_mask {
            crate::mask::LayerEditTarget::Mask
        } else {
            crate::mask::LayerEditTarget::Content
        };
        doc.set_edit_target(next);
    } else if !has_mask {
        doc.set_edit_target(crate::mask::LayerEditTarget::Content);
    }
    let selected_ids = doc.move_layer_ids().to_vec();
    Ok(json!({
        "active_layer_id": doc.active_layer_id,
        "selected_ids": selected_ids,
        "edit_target": doc.edit_target.key(),
    }))
}

pub fn handle_layer_set_visibility(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let explicit_id = args.get("id").and_then(Value::as_u64);
    let ids: Vec<u64> = if let Some(id) = explicit_id {
        vec![id]
    } else {
        let sel = doc.move_layer_ids().to_vec();
        if sel.is_empty() {
            return Err(EngineError::Failed("no layer selected".to_string()));
        }
        sel
    };
    let primary_id = ids[0];
    let primary_vis =
        doc.layer(primary_id).ok_or_else(|| EngineError::Failed(format!("layer {primary_id} not found")))?.visible;
    let visible = args.get("visible").and_then(Value::as_bool).unwrap_or(!primary_vis);
    for &id in &ids {
        if let Some(layer) = doc.layer_mut(id) {
            layer.visible = visible;
        }
    }
    doc.touch();
    Ok(json!({ "layer_id": primary_id, "layer_ids": ids, "visible": visible }))
}

pub fn handle_layer_set_opacity(session: &mut Session, args: &Value) -> Result<Value> {
    let opacity = args
        .get("opacity")
        .and_then(Value::as_f64)
        .map(|v| (v as f32).clamp(0.0, 1.0))
        .ok_or_else(|| invalid("painter.layer.setOpacity", "missing numeric `opacity` (0..=1)"))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let explicit_id = args.get("id").and_then(Value::as_u64);
    let ids: Vec<u64> = if let Some(id) = explicit_id {
        vec![id]
    } else {
        let sel = doc.move_layer_ids().to_vec();
        if sel.is_empty() {
            return Err(EngineError::Failed("no layer selected".to_string()));
        }
        sel
    };
    let primary_id = ids[0];
    if doc.layer(primary_id).is_none() {
        return Err(EngineError::Failed(format!("layer {primary_id} not found")));
    }
    for &id in &ids {
        if let Some(layer) = doc.layer_mut(id) {
            layer.opacity = opacity;
        }
    }
    doc.touch();
    Ok(json!({ "layer_id": primary_id, "layer_ids": ids, "opacity": opacity }))
}

pub fn handle_layer_set_blend(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("blend")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.layer.setBlend", "missing `blend` string"))?;
    let mode = BlendMode::parse(raw)
        .ok_or_else(|| invalid("painter.layer.setBlend", format!("unknown blend mode `{raw}`")))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let explicit_id = args.get("id").and_then(Value::as_u64);
    let ids: Vec<u64> = if let Some(id) = explicit_id {
        vec![id]
    } else {
        let sel = doc.move_layer_ids().to_vec();
        if sel.is_empty() {
            return Err(EngineError::Failed("no layer selected".to_string()));
        }
        sel
    };
    let primary_id = ids[0];
    if doc.layer(primary_id).is_none() {
        return Err(EngineError::Failed(format!("layer {primary_id} not found")));
    }
    for &id in &ids {
        if let Some(layer) = doc.layer_mut(id) {
            layer.blend = mode;
            if let crate::doc::LayerKind::Group { pass_through, .. } = &mut layer.kind {
                *pass_through = mode == BlendMode::PassThrough;
            }
        }
    }
    doc.touch();
    Ok(json!({ "layer_id": primary_id, "layer_ids": ids, "blend": mode.key(), "label": mode.label() }))
}

pub fn handle_layer_delete(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let explicit_id = args.get("id").and_then(Value::as_u64);
    let ids: Vec<u64> = if let Some(id) = explicit_id {
        vec![id]
    } else {
        let sel = doc.move_layer_ids().to_vec();
        if sel.is_empty() {
            return Err(EngineError::Failed("no layer selected".to_string()));
        }
        sel
    };
    if ids.len() == 1 {
        let id = ids[0];
        if let Some(layer) = doc.layer(id)
            && layer.locked
        {
            return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
        }
        let deleted = doc.remove_layer(id);
        doc.move_layer_selection.clear();
        return Ok(
            json!({ "deleted": deleted, "layer_count": doc.layers.len(), "active_layer_id": doc.active_layer_id }),
        );
    }
    let mut deleted_count = 0usize;
    for &id in &ids {
        if doc.layer(id).is_some_and(|l| !l.locked) && doc.remove_layer(id) {
            deleted_count += 1;
        }
    }
    doc.move_layer_selection.clear();
    if deleted_count == 0 {
        return Err(EngineError::Failed("selected layers are locked".to_string()));
    }
    Ok(json!({
        "deleted": true,
        "deleted_count": deleted_count,
        "layer_count": doc.layers.len(),
        "active_layer_id": doc.active_layer_id,
    }))
}

fn apply_tool_sub_mode(session: &mut Session, tool: PainterTool, raw_sub: &str) -> Result<()> {
    match tool {
        PainterTool::MarqueeRect => {
            let mode = MarqueeMode::from_id(raw_sub)
                .ok_or_else(|| invalid("painter.tool.select", format!("unknown marquee sub_mode `{raw_sub}`")))?;
            session.slot_mut::<PainterState>()?.marquee_mode = mode;
        }
        PainterTool::Lasso => {
            let mode = LassoMode::from_id(raw_sub)
                .ok_or_else(|| invalid("painter.tool.select", format!("unknown lasso sub_mode `{raw_sub}`")))?;
            session.slot_mut::<PainterState>()?.lasso_mode = mode;
        }
        PainterTool::QuickSelect => {
            session.slot_mut::<PainterState>()?.wand_mode = serde_json::from_value(json!(raw_sub))
                .map_err(|err| invalid("painter.tool.select", err.to_string()))?;
        }
        PainterTool::Blur => {
            let mode = BlurBrushMode::from_id(raw_sub)
                .ok_or_else(|| invalid("painter.tool.select", format!("unknown blur sub_mode `{raw_sub}`")))?;
            session.slot_mut::<RetouchState>()?.blur_mode = mode;
        }
        PainterTool::Dodge => {
            let mode = ToneMode::from_id(raw_sub)
                .ok_or_else(|| invalid("painter.tool.select", format!("unknown dodge sub_mode `{raw_sub}`")))?;
            session.slot_mut::<RetouchState>()?.dodge_mode = mode;
        }
        PainterTool::Shape => {
            let kind = crate::shapes::ShapeKind::from_id(raw_sub)
                .ok_or_else(|| invalid("painter.tool.select", format!("unknown shape sub_mode `{raw_sub}`")))?;
            session.slot_mut::<PainterState>()?.shape_kind = kind;
        }
        _ => {}
    }
    Ok(())
}

fn cycle_tool_sub_mode(session: &mut Session, tool: PainterTool) -> Result<()> {
    use crate::tools::WandToolMode;

    match tool {
        PainterTool::MarqueeRect => {
            let ws = session.slot_mut::<PainterState>()?;
            ws.marquee_mode = match ws.marquee_mode {
                MarqueeMode::Rect => MarqueeMode::Ellipse,
                MarqueeMode::Ellipse => MarqueeMode::Rect,
            };
        }
        PainterTool::Lasso => {
            let ws = session.slot_mut::<PainterState>()?;
            ws.lasso_mode = match ws.lasso_mode {
                LassoMode::Freehand => LassoMode::Polygonal,
                LassoMode::Polygonal => LassoMode::Magnetic,
                LassoMode::Magnetic => LassoMode::Freehand,
            };
        }
        PainterTool::QuickSelect => {
            let ws = session.slot_mut::<PainterState>()?;
            ws.wand_mode = match ws.wand_mode {
                WandToolMode::QuickSelect => WandToolMode::MagicWand,
                WandToolMode::MagicWand => WandToolMode::ObjectSelection,
                WandToolMode::ObjectSelection => WandToolMode::QuickSelect,
            };
        }
        PainterTool::Blur => {
            let retouch = session.slot_mut::<RetouchState>()?;
            retouch.blur_mode = match retouch.blur_mode {
                BlurBrushMode::Blur => BlurBrushMode::Sharpen,
                BlurBrushMode::Sharpen => BlurBrushMode::Smudge,
                BlurBrushMode::Smudge => BlurBrushMode::Blur,
            };
        }
        PainterTool::Dodge => {
            let retouch = session.slot_mut::<RetouchState>()?;
            retouch.dodge_mode = match retouch.dodge_mode {
                ToneMode::Dodge => ToneMode::Burn,
                ToneMode::Burn => ToneMode::Sponge,
                ToneMode::Sponge => ToneMode::Dodge,
            };
        }
        PainterTool::Shape => {
            let ws = session.slot_mut::<PainterState>()?;
            let all = crate::shapes::ShapeKind::ALL;
            let idx = all.iter().position(|&k| k == ws.shape_kind).unwrap_or(0);
            ws.shape_kind = all[(idx + 1) % all.len()];
        }
        _ => {}
    }
    Ok(())
}

pub fn handle_tool_select(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("tool")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.tool.select", "missing `tool` string"))?;
    let tool =
        PainterTool::from_id(raw).ok_or_else(|| invalid("painter.tool.select", format!("unknown tool `{raw}`")))?;

    if session.slot::<PainterState>()?.active_tool != tool {
        crate::float_selection::commit_active_float(session)?;
    }

    // A tool the user picks while a Color Picker is open stands; it is not restored on close.
    crate::color_picker::tool::on_explicit_select(session)?;

    let cycle = args.get("cycle").and_then(Value::as_bool) == Some(true);
    let mut skip_sub_cycle = false;
    let tool = {
        let ws = session.slot_mut::<PainterState>()?;
        let eff_tool = if cycle && tool == PainterTool::Brush {
            match ws.active_tool {
                PainterTool::Brush => PainterTool::VectorBrush,
                _ => PainterTool::Brush,
            }
        } else if cycle && tool == PainterTool::Pen {
            match ws.active_tool {
                PainterTool::Pen => PainterTool::CurvaturePen,
                PainterTool::CurvaturePen => PainterTool::Width,
                PainterTool::Width => PainterTool::AddAnchor,
                PainterTool::AddAnchor => PainterTool::DeleteAnchor,
                PainterTool::DeleteAnchor => PainterTool::ConvertPoint,
                _ => PainterTool::Pen,
            }
        } else if cycle && tool == PainterTool::PathSelect {
            match ws.active_tool {
                PainterTool::PathSelect => PainterTool::DirectSelect,
                PainterTool::DirectSelect => PainterTool::Blend,
                _ => PainterTool::PathSelect,
            }
        } else if cycle && tool == PainterTool::QuickSelect {
            if ws.active_tool == PainterTool::SelectionBrush {
                ws.wand_mode = crate::tools::WandToolMode::QuickSelect;
                skip_sub_cycle = true;
                PainterTool::QuickSelect
            } else if ws.active_tool == PainterTool::QuickSelect
                && ws.wand_mode == crate::tools::WandToolMode::ObjectSelection
            {
                skip_sub_cycle = true;
                PainterTool::SelectionBrush
            } else {
                PainterTool::QuickSelect
            }
        } else {
            tool
        };
        ws.active_tool = eff_tool;
        ws.geometry = Default::default();
        ws.path_edit_mode = crate::tools::PathEditSubMode::Select;
        if matches!(eff_tool, PainterTool::Brush | PainterTool::VectorBrush) {
            ws.last_brush_slot_tool = eff_tool;
        } else if matches!(
            eff_tool,
            PainterTool::Pen
                | PainterTool::CurvaturePen
                | PainterTool::Width
                | PainterTool::AddAnchor
                | PainterTool::DeleteAnchor
                | PainterTool::ConvertPoint
        ) {
            ws.last_pen_slot_tool = eff_tool;
        } else if matches!(eff_tool, PainterTool::PathSelect | PainterTool::DirectSelect | PainterTool::Blend) {
            ws.last_path_slot_tool = eff_tool;
        }
        eff_tool
    };
    if let Some(sub) = args.get("sub_mode").and_then(Value::as_str) {
        apply_tool_sub_mode(session, tool, sub)?;
    } else if cycle && !skip_sub_cycle {
        cycle_tool_sub_mode(session, tool)?;
    }

    let fonts_loaded = if tool == PainterTool::Type {
        session.slot_mut::<PainterDocumentSlot>()?.fonts.ensure_system_fonts_loaded()
    } else {
        session.slot::<PainterDocumentSlot>()?.fonts.families.len()
    };

    Ok(json!({
        "tool": tool.id(),
        "lazy_loaded_fonts": fonts_loaded,
    }))
}

pub fn handle_tool_toggle_two_col(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.tool_rail_two_columns = !ws.tool_rail_two_columns;
    Ok(json!({ "two_column_rail": ws.tool_rail_two_columns }))
}

pub fn handle_colors_swap(session: &mut Session, _args: &Value) -> Result<Value> {
    let fg = {
        let ws = session.slot_mut::<PainterState>()?;
        std::mem::swap(&mut ws.fg_color, &mut ws.bg_color);
        let active_c = if ws.picker_target_bg { ws.bg_color } else { ws.fg_color };
        sync_chromatic_hue(active_c, &mut ws.picker_hue_deg);
        ws.fg_color
    };
    crate::inline_text_handlers::sync_active_inline_text_from_ws(session)?;
    Ok(json!({ "fg_color": [fg.r, fg.g, fg.b, fg.a] }))
}

pub fn handle_colors_reset(session: &mut Session, _args: &Value) -> Result<Value> {
    {
        let ws = session.slot_mut::<PainterState>()?;
        ws.fg_color = Rgba8::rgb(0, 0, 0);
        ws.bg_color = Rgba8::rgb(255, 255, 255);
    }
    crate::inline_text_handlers::sync_active_inline_text_from_ws(session)?;
    Ok(json!({}))
}

pub fn handle_colors_set(session: &mut Session, args: &Value) -> Result<Value> {
    let color = args
        .get("color")
        .and_then(crate::paint_handlers::parse_rgba)
        .ok_or_else(|| invalid("painter.colors.set", "missing `color` ([r,g,b,a?] or \"#RRGGBB\")"))?;
    let target_bg = args.get("target").and_then(Value::as_str) == Some("bg");
    let explicit_hue = args.get("hue_deg").and_then(Value::as_f64).map(|h| (h as f32).rem_euclid(360.0));

    let hue_deg = {
        let ws = session.slot_mut::<PainterState>()?;
        if target_bg {
            ws.bg_color = color;
        } else {
            ws.fg_color = color;
        }
        if ws.picker_target_bg == target_bg {
            if let Some(h) = explicit_hue {
                ws.picker_hue_deg = h;
            } else {
                sync_chromatic_hue(color, &mut ws.picker_hue_deg);
            }
        }
        ws.picker_hue_deg
    };
    if !target_bg {
        crate::inline_text_handlers::sync_active_inline_text_from_ws(session)?;
    }
    Ok(json!({
        "target": if target_bg { "bg" } else { "fg" },
        "color": [color.r, color.g, color.b, color.a],
        "hue_deg": hue_deg,
    }))
}

pub fn handle_swatches_add(session: &mut Session, args: &Value) -> Result<Value> {
    let custom_color = args.get("color").and_then(crate::paint_handlers::parse_rgba);
    let custom_name = args.get("name").and_then(Value::as_str).map(str::to_string);
    let ws = session.slot_mut::<PainterState>()?;
    let color = custom_color.unwrap_or(ws.fg_color);
    let already_exists = ws.swatches.iter().any(|s| s.color == color);
    if !already_exists {
        let name = custom_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b));
        ws.swatches.push(crate::tools::SwatchColor { name, color });
    }
    Ok(json!({ "added": !already_exists, "count": ws.swatches.len() }))
}

pub(crate) fn sync_chromatic_hue(c: Rgba8, hue_out: &mut f32) {
    let r = f32::from(c.r);
    let g = f32::from(c.g);
    let b = f32::from(c.b);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta <= 0.5 {
        return;
    }
    let hue = if (max - r).abs() <= 0.5 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 0.5 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    *hue_out = hue.rem_euclid(360.0);
}

pub fn handle_toggle_quick_mask(session: &mut Session, _args: &Value) -> Result<Value> {
    let quick_mask = {
        let ws = session.slot_mut::<PainterState>()?;
        ws.quick_mask = !ws.quick_mask;
        ws.quick_mask
    };
    if let Ok(docs) = session.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc_mut()
    {
        if quick_mask {
            doc.channel_target = crate::channels::ChannelTarget::QuickMask;
        } else if doc.channel_target == crate::channels::ChannelTarget::QuickMask {
            doc.channel_target = crate::channels::ChannelTarget::Composite;
        }
    }
    Ok(json!({ "quick_mask": quick_mask }))
}

pub fn handle_cycle_screen_mode(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.screen_mode = ws.screen_mode.next();
    Ok(json!({ "screen_mode": format!("{:?}", ws.screen_mode) }))
}

pub fn handle_view_canvas_only(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.canvas_only = match args.get("enabled").and_then(Value::as_bool) {
        Some(v) => v,
        None => !ws.canvas_only,
    };
    Ok(json!({ "canvas_only": ws.canvas_only }))
}

pub fn handle_view_popup_palette(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.popup_palette_open = match args.get("open").and_then(Value::as_bool) {
        Some(v) => v,
        None => !ws.popup_palette_open,
    };
    Ok(json!({ "open": ws.popup_palette_open }))
}

pub fn handle_palette_toggle_favorite(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
        EngineError::InvalidParams {
            command: "painter.palette.toggleFavorite".to_string(),
            message: "missing `id`".to_string(),
        }
    })?;
    let ws = session.slot_mut::<PainterState>()?;
    if !ws.brush_presets.iter().any(|p| p.id == id) {
        return Err(EngineError::Failed(format!("unknown brush preset `{id}`")));
    }
    if ws.favorite_brush_ids.is_empty() {
        ws.favorite_brush_ids = ws.brush_presets.iter().take(8).map(|p| p.id.clone()).collect();
    }
    let added = if let Some(pos) = ws.favorite_brush_ids.iter().position(|x| x == id) {
        ws.favorite_brush_ids.remove(pos);
        false
    } else {
        if ws.favorite_brush_ids.len() >= 10 {
            ws.favorite_brush_ids.pop();
        }
        ws.favorite_brush_ids.push(id.to_string());
        true
    };
    Ok(json!({
        "id": id,
        "favorite": added,
        "favorites": ws.favorite_brush_ids,
    }))
}

pub fn handle_assistant_add(session: &mut Session, args: &Value) -> Result<Value> {
    let kind_str = args.get("kind").and_then(Value::as_str).unwrap_or("ruler");
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let w = f64::from(doc.size.width.max(1));
    let h = f64::from(doc.size.height.max(1));
    let num = |k: &str, default: f64| args.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(default);
    let kind = match kind_str {
        "ruler" => crate::assistants::AssistantKind::Ruler {
            x0: num("x0", w * 0.2),
            y0: num("y0", h * 0.5),
            x1: num("x1", w * 0.8),
            y1: num("y1", h * 0.5),
        },
        "parallel" => crate::assistants::AssistantKind::Parallel {
            x0: num("x0", w * 0.2),
            y0: num("y0", h * 0.35),
            x1: num("x1", w * 0.8),
            y1: num("y1", h * 0.65),
        },
        "ellipse" => crate::assistants::AssistantKind::Ellipse {
            cx: num("cx", w * 0.5),
            cy: num("cy", h * 0.5),
            rx: num("rx", w * 0.28).max(4.0),
            ry: num("ry", h * 0.22).max(4.0),
            rotation_deg: num("rotation_deg", 0.0),
        },
        "concentric_ellipse" => crate::assistants::AssistantKind::ConcentricEllipse {
            cx: num("cx", w * 0.5),
            cy: num("cy", h * 0.5),
            rx: num("rx", w * 0.3).max(4.0),
            ry: num("ry", h * 0.22).max(4.0),
            rotation_deg: num("rotation_deg", 0.0),
        },
        "fisheye" => crate::assistants::AssistantKind::Fisheye {
            cx: num("cx", w * 0.5),
            cy: num("cy", h * 0.5),
            rx: num("rx", w * 0.4).max(4.0),
            ry: num("ry", h * 0.32).max(4.0),
            rotation_deg: num("rotation_deg", 0.0),
        },
        "vanishing_point" => {
            crate::assistants::AssistantKind::VanishingPoint { x: num("x", w * 0.5), y: num("y", h * 0.42) }
        }
        "two_point" => crate::assistants::AssistantKind::TwoPoint {
            x0: num("x0", w * 0.12),
            y0: num("y0", h * 0.45),
            x1: num("x1", w * 0.88),
            y1: num("y1", h * 0.45),
        },
        "perspective" => crate::assistants::AssistantKind::Perspective {
            x0: num("x0", w * 0.25),
            y0: num("y0", h * 0.28),
            x1: num("x1", w * 0.75),
            y1: num("y1", h * 0.28),
            x2: num("x2", w * 0.88),
            y2: num("y2", h * 0.78),
            x3: num("x3", w * 0.12),
            y3: num("y3", h * 0.78),
            subdivisions: args.get("subdivisions").and_then(Value::as_u64).unwrap_or(4).clamp(1, 16) as u8,
        },
        "spline" => crate::assistants::AssistantKind::Spline {
            x0: num("x0", w * 0.18),
            y0: num("y0", h * 0.65),
            x1: num("x1", w * 0.38),
            y1: num("y1", h * 0.2),
            x2: num("x2", w * 0.62),
            y2: num("y2", h * 0.8),
            x3: num("x3", w * 0.82),
            y3: num("y3", h * 0.35),
        },
        other => {
            return Err(EngineError::InvalidParams {
                command: "painter.assistant.add".to_string(),
                message: format!("unknown assistant kind `{other}`"),
            });
        }
    };
    let added = doc.add_assistant(kind);
    Ok(json!({
        "id": added.id,
        "kind": added.kind.kind_id(),
        "count": doc.assistants.len(),
        "visible": doc.assistants_visible,
        "snap": doc.assistants_snap,
    }))
}

pub fn handle_assistant_remove(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.assistant.remove".to_string(),
        message: "missing integer `id`".to_string(),
    })?;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let removed = doc.remove_assistant(id);
    Ok(json!({ "id": id, "removed": removed, "count": doc.assistants.len() }))
}

pub fn handle_assistant_clear(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let removed = doc.clear_assistants();
    Ok(json!({ "removed": removed }))
}

pub fn handle_assistant_set_options(session: &mut Session, args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if let Some(v) = args.get("visible").and_then(Value::as_bool) {
        doc.assistants_visible = v;
    } else if args.get("toggle_visible").and_then(Value::as_bool) == Some(true) {
        doc.assistants_visible = !doc.assistants_visible;
    }
    if let Some(s) = args.get("snap").and_then(Value::as_bool) {
        doc.assistants_snap = s;
    } else if args.get("toggle_snap").and_then(Value::as_bool) == Some(true) {
        doc.assistants_snap = !doc.assistants_snap;
    }
    doc.revision = doc.revision.wrapping_add(1);
    Ok(json!({
        "visible": doc.assistants_visible,
        "snap": doc.assistants_snap,
        "count": doc.assistants.len(),
    }))
}

pub fn handle_view_toggle_wrap_around(session: &mut Session, args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.wrap_around = match args.get("enabled").and_then(Value::as_bool) {
        Some(v) => v,
        None => !doc.wrap_around,
    };
    doc.revision = doc.revision.wrapping_add(1);
    Ok(json!({ "wrap_around": doc.wrap_around }))
}

pub fn handle_reference_add(session: &mut Session, args: &Value) -> Result<Value> {
    let (width, height, rgba, default_label, source_path) = if let Some(path_str) =
        args.get("path").and_then(Value::as_str)
    {
        let p = std::path::Path::new(path_str);
        let (w, h, buf, lbl) = crate::reference::load_reference_from_path(p)?;
        (w, h, buf, lbl, Some(path_str.to_string()))
    } else {
        let w = args.get("width").and_then(Value::as_u64).unwrap_or(160).clamp(1, 1024) as u32;
        let h = args.get("height").and_then(Value::as_u64).unwrap_or(120).clamp(1, 1024) as u32;
        let color = args.get("color").and_then(crate::paint_handlers::parse_rgba).unwrap_or(Rgba8::rgb(235, 195, 120));
        (w, h, crate::reference::solid_reference_rgba(w, h, color), "Reference".to_string(), None)
    };
    let label = args
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(default_label, ToString::to_string);
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let default_x = (f64::from(doc.size.width) - f64::from(width) - 24.0).max(16.0);
    let default_y = 16.0 + (doc.reference_images.len() as f64) * 28.0;
    let x = args.get("x").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(default_x);
    let y = args.get("y").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(default_y);
    let scale = args.get("scale").and_then(Value::as_f64).map_or(1.0, |v| (v as f32).clamp(0.05, 16.0));
    let opacity = args.get("opacity").and_then(Value::as_f64).map_or(0.88, |v| (v as f32).clamp(0.05, 1.0));
    let added = doc.add_reference_image(crate::reference::ReferenceImage {
        id: 0,
        label,
        source_path,
        x,
        y,
        width,
        height,
        scale,
        opacity,
        visible: true,
        rgba,
    });
    Ok(json!({
        "id": added.id,
        "label": added.label,
        "width": added.width,
        "height": added.height,
        "count": doc.reference_images.len(),
    }))
}

pub fn handle_reference_update(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.reference.update".to_string(),
        message: "missing integer `id`".to_string(),
    })?;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let Some(item) = doc.reference_images.iter_mut().find(|r| r.id == id) else {
        return Err(EngineError::Failed(format!("reference image {id} not found")));
    };
    if let Some(x) = args.get("x").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        item.x = x;
    }
    if let Some(y) = args.get("y").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        item.y = y;
    }
    if let Some(s) = args.get("scale").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        item.scale = (s as f32).clamp(0.05, 16.0);
    }
    if let Some(o) = args.get("opacity").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        item.opacity = (o as f32).clamp(0.05, 1.0);
    }
    if let Some(v) = args.get("visible").and_then(Value::as_bool) {
        item.visible = v;
    }
    let out = json!({
        "id": item.id,
        "x": item.x,
        "y": item.y,
        "scale": item.scale,
        "opacity": item.opacity,
        "visible": item.visible,
    });
    doc.revision = doc.revision.wrapping_add(1);
    Ok(out)
}

pub fn handle_reference_remove(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_u64).ok_or_else(|| EngineError::InvalidParams {
        command: "painter.reference.remove".to_string(),
        message: "missing integer `id`".to_string(),
    })?;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let removed = doc.remove_reference_image(id);
    Ok(json!({ "id": id, "removed": removed, "count": doc.reference_images.len() }))
}

pub fn handle_reference_clear(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let removed = doc.clear_reference_images();
    Ok(json!({ "removed": removed }))
}

pub fn handle_view_toggle_sidebar(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    docs.right_sidebar_open = !docs.right_sidebar_open;
    Ok(json!({ "right_sidebar_open": docs.right_sidebar_open }))
}

pub fn handle_view_select_sidebar_tab(session: &mut Session, args: &Value) -> Result<Value> {
    let group_id = args.get("group_id").and_then(Value::as_str).unwrap_or("");
    let tab_index = args.get("tab_index").and_then(Value::as_u64).unwrap_or(0) as usize;
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        match group_id {
            "top" => {
                docs.right_active_group_tab[0] = tab_index;
                docs.right_sidebar_open = true;
                docs.right_flyout = None;
            }
            "bottom" => {
                docs.right_active_group_tab[1] = tab_index;
                docs.right_sidebar_open = true;
                docs.right_flyout = None;
            }
            _ => {}
        }
    }
    if let Some(target) = args.get("color_target").and_then(Value::as_str) {
        let ws = session.slot_mut::<PainterState>()?;
        ws.picker_target_bg = target == "bg";
        let active_c = if ws.picker_target_bg { ws.bg_color } else { ws.fg_color };
        sync_chromatic_hue(active_c, &mut ws.picker_hue_deg);
    }
    Ok(json!({}))
}

pub fn handle_view_toggle_sidebar_flyout(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args.get("id").and_then(Value::as_str);
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    docs.right_flyout = match id {
        Some(target) if docs.right_flyout.as_deref() != Some(target) => {
            docs.right_sidebar_open = true;
            Some(target.to_string())
        }
        _ => None,
    };
    Ok(json!({}))
}

fn apply_cursor_anchored_zoom(doc: &mut crate::doc::PainterDocument, cur: f32, next: f32, args: &Value) {
    if cur <= 1e-4 {
        return;
    }
    let anchor = args
        .get("anchor_stage")
        .and_then(Value::as_array)
        .and_then(|a| if a.len() >= 2 { Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32]) } else { None });
    let stage = args
        .get("stage_size")
        .and_then(Value::as_array)
        .and_then(|a| if a.len() >= 2 { Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32]) } else { None });
    if let (Some([ax, ay]), Some([sw, sh])) = (anchor, stage) {
        let ratio = next / cur;
        let rx = ax - sw * 0.5;
        let ry = ay - sh * 0.5;
        doc.pan[0] = doc.pan[0] * ratio + rx * (1.0 - ratio);
        doc.pan[1] = doc.pan[1] * ratio + ry * (1.0 - ratio);
    }
}

pub fn handle_view_zoom_step(session: &mut Session, args: &Value) -> Result<Value> {
    let delta = args.get("delta").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let base_fit = args.get("fit_zoom").and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let cur = doc.zoom_override.unwrap_or(base_fit).max(0.05);
    let factor = 2.0f32.powf((delta / 240.0).clamp(-2.0, 2.0));
    let next = (cur * factor).clamp(0.05, 32.0);
    apply_cursor_anchored_zoom(doc, cur, next, args);
    doc.zoom_override = Some(next);
    Ok(json!({ "zoom": next, "pan": doc.pan }))
}

pub fn handle_view_zoom_set(session: &mut Session, args: &Value) -> Result<Value> {
    let zoom = args
        .get("zoom")
        .and_then(Value::as_f64)
        .map(|v| (v as f32).clamp(0.05, 32.0))
        .ok_or_else(|| invalid("painter.view.zoomSet", "missing numeric `zoom`"))?;
    let base_fit = args.get("fit_zoom").and_then(Value::as_f64).unwrap_or(1.0) as f32;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let cur = doc.zoom_override.unwrap_or(base_fit).max(0.05);
    apply_cursor_anchored_zoom(doc, cur, zoom, args);
    doc.zoom_override = Some(zoom);
    Ok(json!({ "zoom": zoom, "pan": doc.pan }))
}

pub fn handle_view_zoom_reset(session: &mut Session, args: &Value) -> Result<Value> {
    let fit = args.get("fit").and_then(Value::as_bool).unwrap_or(true);
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.zoom_override = if fit { None } else { Some(1.0) };
    doc.pan = [0.0, 0.0];
    Ok(json!({ "fit": fit, "zoom": doc.zoom_override }))
}

pub fn handle_view_pan(session: &mut Session, args: &Value) -> Result<Value> {
    let abs_x = args.get("x").and_then(Value::as_f64);
    let abs_y = args.get("y").and_then(Value::as_f64);
    let dx = args.get("dx").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let dy = args.get("dy").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    if let (Some(x), Some(y)) = (abs_x, abs_y) {
        doc.pan = [x as f32, y as f32];
    } else {
        doc.pan[0] += dx;
        doc.pan[1] += dy;
    }
    Ok(json!({ "pan": doc.pan }))
}

pub fn handle_view_rotate(session: &mut Session, args: &Value) -> Result<Value> {
    let angle = args.get("angle_deg").and_then(Value::as_f64);
    let delta = args.get("delta_deg").and_then(Value::as_f64);
    let respect_mirror = args.get("respect_mirror").and_then(Value::as_bool).unwrap_or(false);
    if angle.is_none() && delta.is_none() {
        return Err(invalid("painter.view.rotate", "expected numeric `angle_deg` or `delta_deg`"));
    }
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let next = if let Some(a) = angle {
        a as f32
    } else {
        let mut d = delta.unwrap_or(0.0) as f32;
        if respect_mirror && doc.view_mirror_h {
            d = -d;
        }
        doc.view_rotation_deg + d
    };
    doc.set_view_rotation_deg(next);
    Ok(json!({
        "angle_deg": doc.view_rotation_deg,
        "angle_rad": doc.view_rotation_rad(),
    }))
}

pub fn handle_view_rotate_reset(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.set_view_rotation_deg(0.0);
    Ok(json!({ "angle_deg": 0.0, "angle_rad": 0.0 }))
}

pub fn handle_view_toggle_mirror(session: &mut Session, args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let next = args.get("enabled").and_then(Value::as_bool).unwrap_or(!doc.view_mirror_h);
    doc.view_mirror_h = next;
    Ok(json!({ "mirror_h": next }))
}

pub fn handle_view_reset_all(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.zoom_override = None;
    doc.pan = [0.0, 0.0];
    doc.set_view_rotation_deg(0.0);
    doc.view_mirror_h = false;
    Ok(json!({ "fit": true, "pan": [0.0, 0.0], "angle_deg": 0.0, "mirror_h": false }))
}

pub fn handle_fonts_load_system(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let total = docs.fonts.ensure_system_fonts_loaded();
    Ok(json!({ "system_loaded": docs.fonts.system_loaded, "font_count": total }))
}

pub fn handle_doc_save(session: &mut Session, _args: &Value) -> Result<Value> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let Some(doc) = docs.active_doc_mut() else {
        return Err(EngineError::Failed("no active document to save".to_string()));
    };
    let Some(existing_path) = doc.file_path.clone() else {
        return Err(EngineError::Failed(
            "document has no file path yet; use File > Save As (.pcz) or `painter.doc.export`".to_string(),
        ));
    };
    let report = save_document_to_path(doc, Path::new(&existing_path), 92)?;
    if !(report.format == "ora" && crate::io::ora_export_is_lossy(doc)) {
        doc.dirty = false;
        doc.capture_last_saved_snapshot();
        crate::autosave::clear_autosave_for_doc(doc.id);
    }
    docs.record_recent(Path::new(&report.path));
    Ok(json!({ "path": report.path, "bytes_written": report.bytes_written }))
}

pub fn handle_doc_set_color_mode(session: &mut Session, args: &Value) -> Result<Value> {
    let key = args
        .get("mode")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.doc.setColorMode", "missing `mode` string"))?;
    let mode = ColorMode::from_key(key)
        .ok_or_else(|| invalid("painter.doc.setColorMode", format!("unsupported color mode `{key}`")))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    crate::color_mode_ops::convert_document_to_color_mode(doc, mode);
    Ok(json!({ "color_mode": mode.key(), "label": mode.label() }))
}

pub fn handle_doc_set_background(session: &mut Session, args: &Value) -> Result<Value> {
    let arr = args
        .get("rgba")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 4)
        .ok_or_else(|| invalid("painter.doc.setBackground", "missing `rgba: [r, g, b, a]`"))?;
    let mut rgba = [0u8; 4];
    for (i, v) in arr.iter().enumerate() {
        rgba[i] = v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or_else(|| invalid("painter.doc.setBackground", "`rgba` elements must be 0..=255"))?;
    }
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let c = crate::color_mode_ops::constrain_rgba_for_mode(
        photon_painter_engine_ui::Rgba8::rgba(rgba[0], rgba[1], rgba[2], rgba[3]),
        doc.color_mode,
    );
    doc.background_rgba = [c.r, c.g, c.b, c.a];
    doc.background = c;
    doc.touch();
    Ok(json!({ "rgba": doc.background_rgba }))
}

pub fn handle_doc_clone_background_to_layer(session: &mut Session, _args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = crate::layer_ops::clone_background_to_layer(doc);
    let name = doc.layer(id).map_or_else(String::new, |l| l.name.clone());
    Ok(json!({ "layer_id": id, "name": name, "layer_count": doc.layers.len() }))
}

pub fn handle_view_set_sidebar_mode(session: &mut Session, args: &Value) -> Result<Value> {
    let raw = args
        .get("mode")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.view.setSidebarMode", "missing `mode`"))?;
    let mode = crate::tools::RightSidebarMode::from_id(raw)
        .ok_or_else(|| invalid("painter.view.setSidebarMode", format!("unknown sidebar mode `{raw}`")))?;
    let ws = session.slot_mut::<PainterState>()?;
    ws.right_sidebar_mode = mode;
    if mode == crate::tools::RightSidebarMode::Docked {
        session.slot_mut::<PainterDocumentSlot>()?.right_flyout = None;
    }
    Ok(json!({ "mode": mode.id() }))
}

pub fn handle_view_toggle_sidebar_floating(session: &mut Session, _args: &Value) -> Result<Value> {
    let mode = {
        let ws = session.slot_mut::<PainterState>()?;
        ws.right_sidebar_mode = match ws.right_sidebar_mode {
            crate::tools::RightSidebarMode::Docked => crate::tools::RightSidebarMode::Floating,
            crate::tools::RightSidebarMode::Floating => crate::tools::RightSidebarMode::Docked,
        };
        ws.right_sidebar_mode
    };
    if mode == crate::tools::RightSidebarMode::Docked {
        session.slot_mut::<PainterDocumentSlot>()?.right_flyout = None;
    }
    Ok(json!({ "mode": mode.id() }))
}

pub fn handle_view_toggle_sidebar_pinned(session: &mut Session, _args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    ws.floating_sidebar_pinned = !ws.floating_sidebar_pinned;
    Ok(json!({ "pinned": ws.floating_sidebar_pinned }))
}

fn parse_dim_field(args: &Value, key: &str, fallback: u32) -> u32 {
    args.get(key)
        .and_then(|v| {
            v.as_f64()
                .map(|n| n.round() as u32)
                .or_else(|| v.as_u64().map(|n| n as u32))
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
        })
        .unwrap_or(fallback)
        .clamp(1, 32_768)
}

pub fn handle_doc_resize(session: &mut Session, args: &Value) -> Result<Value> {
    let (cur_w, cur_h, cur_dpi) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.dpi)
    };
    let width = parse_dim_field(args, "width", cur_w);
    let height = parse_dim_field(args, "height", cur_h);
    let dpi = parse_dim_field(args, "dpi", u32::from(cur_dpi)).clamp(1, 2400) as u16;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.resize_image(width, height, dpi);
    Ok(json!({ "width": doc.size.width, "height": doc.size.height, "dpi": doc.dpi }))
}

pub fn handle_doc_canvas_size(session: &mut Session, args: &Value) -> Result<Value> {
    let (cur_w, cur_h) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height)
    };
    let width = parse_dim_field(args, "width", cur_w);
    let height = parse_dim_field(args, "height", cur_h);
    let anchor = CanvasAnchor::from_key(args.get("anchor").and_then(Value::as_str).unwrap_or("center"));
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    doc.resize_canvas(width, height, anchor);
    Ok(json!({ "width": doc.size.width, "height": doc.size.height }))
}

fn num_field(key: &str, label: &str, label_key: &str, max: f64) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Number { min: 1.0, max, step: 1.0 },
        disabled: false,
    }
}

pub fn handle_dialog_image_size(session: &mut Session, _args: &Value) -> Result<Value> {
    let (w, h, dpi) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height, doc.dpi)
    };
    let field_specs = vec![
        num_field("width", "Width (px)", "painter.dialog.width_px", 16384.0),
        num_field("height", "Height (px)", "painter.dialog.height_px", 16384.0),
        num_field("dpi", "Resolution (PPI)", "painter.new_doc.resolution", 2400.0),
    ];
    session.execute(photon_painter_engine_core::CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.image_size",
            "title": "Image Size",
            "title_key": "painter.menu.image.size",
            "confirm_command": "painter.doc.resize",
            "fields": { "width": w, "height": h, "dpi": dpi },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "image_size" }))
}

pub fn handle_dialog_canvas_size(session: &mut Session, _args: &Value) -> Result<Value> {
    let (w, h) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        (doc.size.width, doc.size.height)
    };
    let field_specs = vec![
        num_field("width", "Width (px)", "painter.dialog.width_px", 16384.0),
        num_field("height", "Height (px)", "painter.dialog.height_px", 16384.0),
        DialogFieldSpec {
            key: "anchor".to_string(),
            label: "Anchor".to_string(),
            label_key: Some("painter.dialog.anchor".to_string()),
            kind: DialogFieldKind::LocalizedSelect {
                options: vec![
                    DialogChoice { value: "Center".to_string(), label: "painter.transform.anchor.center".to_string() },
                    DialogChoice {
                        value: "Top-Left".to_string(),
                        label: "painter.transform.anchor.top_left".to_string(),
                    },
                    DialogChoice {
                        value: "Bottom-Right".to_string(),
                        label: "painter.transform.anchor.bottom_right".to_string(),
                    },
                ],
            },
            disabled: false,
        },
    ];
    session.execute(photon_painter_engine_core::CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.canvas_size",
            "title": "Canvas Size",
            "title_key": "painter.menu.image.canvas_size",
            "confirm_command": "painter.doc.canvasSize",
            "fields": { "width": w, "height": h, "anchor": "Center" },
            "field_specs": field_specs,
        }),
    ))?;
    Ok(json!({ "opened": "canvas_size" }))
}

pub fn handle_dialog_about(session: &mut Session, _args: &Value) -> Result<Value> {
    let info_spec = |key: &str, label: &str, label_key: &str| DialogFieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Info,
        disabled: false,
    };
    let field_specs = vec![
        info_spec("app", "Application", "painter.about.app"),
        info_spec("version", "Version", "painter.about.version"),
        info_spec("backend", "Renderer", "painter.about.backend"),
        info_spec("reference", "Parity", "painter.about.parity"),
    ];
    let buttons = vec![DialogButton {
        id: "confirm".to_string(),
        label: "OK".to_string(),
        label_key: Some("ui.button.ok".to_string()),
        command_id: "ui.dialog.cancel".to_string(),
        params: json!({}),
        use_dialog_fields: false,
        close_on_success: true,
        variant: ButtonVariant::Primary,
        slot: DialogButtonSlot::Right,
    }];
    session.execute(photon_painter_engine_core::CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.about",
            "title": "About Photon Painter",
            "title_key": "painter.cmd.about",
            "confirm_command": "ui.dialog.cancel",
            "fields": {
                "app": "Photon Painter",
                "version": env!("CARGO_PKG_VERSION"),
                "backend": "iced + wgpu (shared L0-L5 studio core)",
                "reference": "Based on photocraft v0.24.6"
            },
            "field_specs": field_specs,
            "buttons": buttons,
        }),
    ))?;
    Ok(json!({ "opened": "about" }))
}
