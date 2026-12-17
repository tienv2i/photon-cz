//! Command handlers for live on-canvas inline text editing (`L2`, zero GUI).
//!
//! Commands:
//! - `painter.text.inline.begin`  (non-undoable): edit existing Text layer in-place or create a new one live.
//! - `painter.text.inline.update` (non-undoable): live-update body, font, size, leading, tracking, align, color.
//! - `painter.text.inline.commit` (undoable): commit as 1 atomic Undo step (or remove empty new layer).
//! - `painter.text.inline.cancel` (non-undoable): cleanly roll back to pre-session state.

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::inline_text::{ActiveInlineTextSession, hit_test_text_layer, layer_name_from_body};
use crate::surface::TiledSurface;
use crate::text::{TextAlign, TextLayerData};
use crate::tools::PainterState;

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

fn num_arg(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
}

fn parse_rgba(val: &Value) -> Option<Rgba8> {
    if let Some(arr) = val.as_array()
        && arr.len() >= 3
    {
        let r = arr.first()?.as_u64()?.min(255) as u8;
        let g = arr.get(1)?.as_u64()?.min(255) as u8;
        let b = arr.get(2)?.as_u64()?.min(255) as u8;
        let a = arr.get(3).and_then(Value::as_u64).unwrap_or(255).min(255) as u8;
        return Some(Rgba8::rgba(r, g, b, a));
    }
    let hex = val.as_str()?.trim().trim_start_matches('#');
    if hex.len() == 6 || hex.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        let a = if hex.len() == 8 { u8::from_str_radix(&hex[6..8], 16).ok()? } else { 255 };
        return Some(Rgba8::rgba(r, g, b, a));
    }
    None
}

fn inline_summary(sess: &ActiveInlineTextSession) -> Value {
    json!({
        "doc_id": sess.doc_id,
        "layer_id": sess.layer_id,
        "is_new_layer": sess.is_new_layer,
        "body": sess.draft.body,
        "family": sess.draft.family,
        "size_pt": sess.draft.size_pt,
        "line_height_mul": sess.draft.line_height_mul,
        "tracking": sess.draft.tracking,
        "align": sess.draft.align.id(),
        "color": [sess.draft.color.r, sess.draft.color.g, sess.draft.color.b, sess.draft.color.a],
        "origin": sess.draft.origin,
    })
}

fn sync_ws_style_from_draft(session: &mut Session, draft: &TextLayerData) -> Result<()> {
    {
        let ws = session.slot_mut::<PainterState>()?;
        ws.type_size_pt = draft.size_pt;
        ws.type_line_height = draft.line_height_mul;
        ws.type_tracking = draft.tracking;
        ws.type_align = draft.align;
    }
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    if !draft.family.trim().is_empty() {
        if !draft.family.eq_ignore_ascii_case("Noto Sans") {
            docs.fonts.ensure_system_fonts_loaded();
        }
        docs.fonts.active_family = draft.family.clone();
    }
    Ok(())
}

fn apply_draft_to_doc(session: &mut Session, sess: &mut ActiveInlineTextSession) -> Result<()> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let system_loaded = docs.fonts.system_loaded;
    let doc = docs
        .active_doc_mut()
        .filter(|d| d.id == sess.doc_id)
        .ok_or_else(|| EngineError::Failed("inline text document closed".to_string()))?;
    let bounds = PixelRect::from_size(doc.size);
    let dpi = doc.dpi;
    sess.draft.rebuild_cache(bounds, dpi, system_loaded);
    let name = sess.display_layer_name();
    let layer =
        doc.layer_mut(sess.layer_id).ok_or_else(|| EngineError::Failed("inline text layer missing".to_string()))?;
    layer.kind = LayerKind::Text(sess.draft.clone());
    if !sess.draft.body.trim().is_empty() {
        layer.name = name;
    }
    doc.active_layer_id = Some(sess.layer_id);
    doc.touch();
    Ok(())
}

fn apply_draft_updates(sess: &mut ActiveInlineTextSession, args: &Value, cmd_id: &str) -> Result<bool> {
    let mut changed = false;
    if let Some(body) = args.get("body").or_else(|| args.get("text")).and_then(Value::as_str) {
        sess.draft.body = body.to_string();
        changed = true;
    }
    if let Some(family) = args.get("family").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        sess.draft.family = family.trim().to_string();
        changed = true;
    }
    if let Some(sz) = num_arg(args, "size_pt") {
        sess.draft.size_pt = (sz as f32).clamp(4.0, 600.0);
        changed = true;
    }
    if let Some(lh) =
        num_arg(args, "line_height_mul").or_else(|| num_arg(args, "line_height")).or_else(|| num_arg(args, "leading"))
    {
        sess.draft.line_height_mul = (lh as f32).clamp(0.5, 4.0);
        changed = true;
    }
    if let Some(tr) = num_arg(args, "tracking") {
        sess.draft.tracking = (tr as f32).clamp(-50.0, 200.0);
        changed = true;
    }
    if let Some(raw_align) = args.get("align").and_then(Value::as_str) {
        let align =
            TextAlign::from_id(raw_align).ok_or_else(|| invalid(cmd_id, format!("unknown align `{raw_align}`")))?;
        sess.draft.align = align;
        changed = true;
    }
    if let Some(val) = args.get("color") {
        let color = parse_rgba(val).ok_or_else(|| invalid(cmd_id, "invalid `color` value"))?;
        sess.draft.color = color;
        changed = true;
    }
    if let Some(x) = num_arg(args, "x") {
        sess.draft.origin[0] = x;
        changed = true;
    }
    if let Some(y) = num_arg(args, "y") {
        sess.draft.origin[1] = y;
        changed = true;
    }
    Ok(changed)
}

fn restore_inline_session(session: &mut Session, sess: ActiveInlineTextSession) -> bool {
    let Ok(docs) = session.slot_mut::<PainterDocumentSlot>() else {
        return false;
    };
    let Some(doc) = docs.active_doc_mut().filter(|d| d.id == sess.doc_id) else {
        return false;
    };
    if sess.is_new_layer {
        doc.remove_layer(sess.layer_id);
        if let Some(vid) = sess.created_vector_layer_id
            && doc
                .layer(vid)
                .is_some_and(|l| matches!(&l.kind, LayerKind::Group { children, .. } if children.is_empty()))
        {
            doc.remove_layer(vid);
        }
        doc.active_layer_id = sess.original_active_layer_id;
    } else if let Some(layer) = doc.layer_mut(sess.layer_id) {
        if let Some(orig) = sess.original_data {
            layer.kind = LayerKind::Text(orig);
        }
        if let Some(orig_name) = sess.original_layer_name {
            layer.name = orig_name;
        }
        doc.active_layer_id = sess.original_active_layer_id;
    }
    doc.touch();
    true
}

/// Begins a live on-canvas inline text editing session on an existing Text layer or a new Text layer.
pub fn handle_inline_text_begin(session: &mut Session, args: &Value) -> Result<Value> {
    let _ = handle_inline_text_cancel(session, &json!({}));

    let ws_snapshot = session.slot::<PainterState>()?.clone();
    let explicit_layer_id = args.get("layer_id").and_then(Value::as_u64);
    let click_x = num_arg(args, "x");
    let click_y = num_arg(args, "y");

    let mut sess = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        docs.fonts.ensure_system_fonts_loaded();
        let active_family = docs.fonts.active_family.clone();
        let system_loaded = docs.fonts.system_loaded;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let doc_id = doc.id;
        let orig_active = doc.active_layer_id;

        let target_layer_id = if let Some(lid) = explicit_layer_id {
            Some(lid)
        } else if let (Some(x), Some(y)) = (click_x, click_y) {
            hit_test_text_layer(doc, x, y)
        } else {
            doc.active_layer().filter(|l| !l.locked && matches!(l.kind, LayerKind::Text(_))).map(|l| l.id)
        };

        if let Some(lid) = target_layer_id {
            let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed("text layer not found".to_string()))?;
            if layer.locked {
                return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
            }
            let LayerKind::Text(orig_data) = &layer.kind else {
                return Err(EngineError::Failed(format!("layer `{}` is not a Text layer", layer.name)));
            };
            let orig_cloned = orig_data.clone();
            let draft = orig_cloned.clone();
            let orig_name = layer.name.clone();
            doc.active_layer_id = Some(lid);
            doc.touch();
            ActiveInlineTextSession {
                doc_id,
                layer_id: lid,
                is_new_layer: false,
                created_vector_layer_id: None,
                original_data: Some(orig_cloned),
                original_layer_name: Some(orig_name),
                original_active_layer_id: orig_active,
                draft,
            }
        } else {
            let x = click_x.unwrap_or_else(|| f64::from(doc.size.width) * 0.15);
            let y = click_y.unwrap_or_else(|| f64::from(doc.size.height) * 0.25);
            let body = args.get("body").or_else(|| args.get("text")).and_then(Value::as_str).unwrap_or("").to_string();
            let mut draft = TextLayerData {
                body,
                family: active_family,
                size_pt: ws_snapshot.type_size_pt,
                color: ws_snapshot.fg_color,
                origin: [x, y],
                align: ws_snapshot.type_align,
                line_height_mul: ws_snapshot.type_line_height,
                tracking: ws_snapshot.type_tracking,
                cache: TiledSurface::empty(),
            };
            let bounds = PixelRect::from_size(doc.size);
            draft.rebuild_cache(bounds, doc.dpi, system_loaded);
            let id = doc.alloc_layer_id();
            let name = layer_name_from_body(&draft.body);
            let (child_id, created_vid) = doc
                .insert_into_vector_layer(LayerNode::new(id, name, LayerKind::Text(draft.clone())))
                .map_err(EngineError::Failed)?;
            doc.touch();
            ActiveInlineTextSession {
                doc_id,
                layer_id: child_id,
                is_new_layer: true,
                created_vector_layer_id: created_vid,
                original_data: None,
                original_layer_name: None,
                original_active_layer_id: orig_active,
                draft,
            }
        }
    };

    if apply_draft_updates(&mut sess, args, "painter.text.inline.begin")? {
        apply_draft_to_doc(session, &mut sess)?;
    }
    sync_ws_style_from_draft(session, &sess.draft)?;
    let summary = inline_summary(&sess);
    session.slot_mut::<PainterState>()?.active_inline_text = Some(sess);
    Ok(summary)
}

/// Live-updates the active inline text editing session without pushing an Undo entry.
pub fn handle_inline_text_update(session: &mut Session, args: &Value) -> Result<Value> {
    let mut sess = session
        .slot_mut::<PainterState>()?
        .active_inline_text
        .take()
        .ok_or_else(|| EngineError::Failed("no active inline text session".to_string()))?;

    let update_res = apply_draft_updates(&mut sess, args, "painter.text.inline.update");
    if let Err(err) = update_res {
        session.slot_mut::<PainterState>()?.active_inline_text = Some(sess);
        return Err(err);
    }

    let apply_res = apply_draft_to_doc(session, &mut sess);
    let sync_res = sync_ws_style_from_draft(session, &sess.draft);
    let summary = inline_summary(&sess);
    session.slot_mut::<PainterState>()?.active_inline_text = Some(sess);
    apply_res?;
    sync_res?;
    Ok(summary)
}

/// Commits the active inline text editing session as 1 atomic Undo step.
pub fn handle_inline_text_commit(session: &mut Session, args: &Value) -> Result<Value> {
    let mut sess = session
        .slot_mut::<PainterState>()?
        .active_inline_text
        .take()
        .ok_or_else(|| EngineError::Failed("no active inline text session to commit".to_string()))?;

    apply_draft_updates(&mut sess, args, "painter.text.inline.commit")?;

    if sess.is_new_layer && sess.draft.body.trim().is_empty() {
        restore_inline_session(session, sess);
        return Ok(json!({ "committed": false, "removed_empty": true }));
    }

    apply_draft_to_doc(session, &mut sess)?;
    sync_ws_style_from_draft(session, &sess.draft)?;
    let mut summary = inline_summary(&sess);
    if let Some(obj) = summary.as_object_mut() {
        obj.insert("committed".to_string(), json!(true));
    }
    Ok(summary)
}

/// Cancels the active inline text editing session and restores the document cleanly.
pub fn handle_inline_text_cancel(session: &mut Session, _args: &Value) -> Result<Value> {
    let Some(sess) = session.slot_mut::<PainterState>()?.active_inline_text.take() else {
        return Ok(json!({ "cancelled": false }));
    };
    let restored = restore_inline_session(session, sess);
    Ok(json!({ "cancelled": restored }))
}

/// Syncs active inline text session when `painter.text.setStyle` or `painter.colors.set` runs live.
pub fn sync_active_inline_text_from_ws(session: &mut Session) -> Result<()> {
    let Some(mut sess) = session.slot_mut::<PainterState>()?.active_inline_text.take() else {
        return Ok(());
    };
    let (size_pt, line_height, tracking, align, color) = {
        let ws = session.slot::<PainterState>()?;
        (ws.type_size_pt, ws.type_line_height, ws.type_tracking, ws.type_align, ws.fg_color)
    };
    let family = session.slot::<PainterDocumentSlot>()?.fonts.active_family.clone();
    sess.draft.family = family;
    sess.draft.size_pt = size_pt;
    sess.draft.line_height_mul = line_height;
    sess.draft.tracking = tracking;
    sess.draft.align = align;
    sess.draft.color = color;
    let apply_res = apply_draft_to_doc(session, &mut sess);
    session.slot_mut::<PainterState>()?.active_inline_text = Some(sess);
    apply_res
}
