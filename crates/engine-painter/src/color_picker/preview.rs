//! Live document preview for Color Pickers opened for a document-editing command (`L2`).
//!
//! The picker's pending color is applied by the very command OK will run, but on a clone inside a
//! throwaway session. The live document, its revision and its history are never touched: Cancel
//! stops showing the clone and OK commits the same edit in one normal step. A tagged cache key
//! keeps preview pixels distinct from committed document pixels, and the target layers' bounds
//! are kept so the canvas can refresh only the affected tiles when the color changes.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::UiState;
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::paint_handlers::parse_rgba;
use crate::{PainterState, register};

use super::fields::{FIELD_OPENING, field_color, find_dialog};

/// Commands that edit the active document and therefore have a meaningful canvas preview.
/// Preset editors and FG/BG pickers deliberately stay out of this list.
pub const PREVIEW_COMMANDS: &[&str] = &["painter.text.recolor", "painter.gradient.layer.setStopColor"];
/// Preview keys carry this bit so they can never equal a committed document's key (`0`).
const TAG: u64 = 1_u64 << 60;

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerPreview {
    pub doc_id: u64,
    pub revision: u64,
    pub key: u64,
    pub doc: PainterDocument,
    pub damage: PixelRect,
    pub params: String,
    pub refused: Option<u64>,
    original_area: PixelRect,
}

fn target_layers(params: &Value) -> Vec<u64> {
    let one = params.get("layer").and_then(Value::as_u64);
    let many = params.get("layers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64);
    one.into_iter().chain(many).collect()
}

fn layer_area(doc: &PainterDocument, layers: &[u64]) -> PixelRect {
    layers
        .iter()
        .filter_map(|id| doc.layer(*id))
        .filter_map(|layer| match &layer.kind {
            LayerKind::Raster(surface) => Some(surface.content_bounds()),
            LayerKind::Vector(data) => Some(data.cache.content_bounds()),
            LayerKind::Text(data) => Some(data.cache.content_bounds()),
            _ => None,
        })
        .flatten()
        .fold(PixelRect::EMPTY, |acc, rect| acc.union(&rect))
}

fn hash(value: &str) -> u64 {
    value.bytes().fold(0xcbf29ce484222325_u64, |acc, byte| (acc ^ u64::from(byte)).wrapping_mul(0x100000001b3))
}

fn throwaway_session(doc: &PainterDocument, fonts: &crate::doc::LazyFontCatalog) -> Result<Session> {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    let mut session = Session::from_install(install);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    slot.fonts = fonts.clone();
    let mut clone = doc.clone();
    clone.dirty = false;
    slot.next_doc_id = clone.id.saturating_add(1);
    slot.active_id = Some(clone.id);
    slot.splash_open = false;
    slot.documents.push(clone);
    Ok(session)
}

fn preview_document(
    doc: &PainterDocument,
    fonts: &crate::doc::LazyFontCatalog,
    command: &str,
    params: Value,
) -> Result<PainterDocument> {
    if !PREVIEW_COMMANDS.contains(&command) {
        return Err(EngineError::Failed(format!("{command} has no picker preview")));
    }
    let mut session = throwaway_session(doc, fonts)?;
    session.execute(CommandInvocation::new(command, params))?;
    let slot = session.slot::<PainterDocumentSlot>()?;
    slot.active_doc().cloned().ok_or_else(|| EngineError::Failed("the picker preview has no document".into()))
}

fn clear(session: &mut Session) -> Result<()> {
    session.slot_mut::<PainterState>()?.color_picker_preview = None;
    Ok(())
}

/// Drops the previewed copy once the picker closes or reaches its opening color.
pub fn forget(session: &mut Session) -> Result<()> {
    clear(session)
}

/// Rebuilds the preview for the top picker, caching by document revision, dialog and command params.
pub fn handle_preview(session: &mut Session, args: &Value) -> Result<Value> {
    let dialog_id = args.get("dialog_id").and_then(Value::as_u64);
    let (fields, target_command, target_params) = {
        let ui = session.slot::<UiState>()?;
        let idx =
            find_dialog(ui, dialog_id).ok_or_else(|| EngineError::Failed("painter.colorPicker: no picker".into()))?;
        let dialog = &ui.dialogs[idx];
        (
            dialog.fields.clone(),
            dialog.fields.get("preview_command").and_then(Value::as_str).map(str::to_string),
            dialog.fields.get("preview_params").cloned(),
        )
    };
    let Some(command) = target_command else {
        forget(session)?;
        return Ok(json!({ "previewed": false }));
    };
    let color = field_color(&fields).ok_or_else(|| EngineError::Failed("painter.colorPicker: no color".into()))?;
    if fields.get(FIELD_OPENING).and_then(parse_rgba) == Some(color) {
        forget(session)?;
        return Ok(json!({ "previewed": false }));
    }
    let Some(mut params) = target_params.and_then(|v| v.as_object().cloned()) else {
        forget(session)?;
        return Ok(json!({ "previewed": false }));
    };
    let layers = target_layers(&Value::Object(params.clone()));
    if layers.is_empty() {
        forget(session)?;
        return Ok(json!({ "previewed": false, "reason": "no named target layers" }));
    }
    params.remove("coalesce");
    params.insert("color".to_string(), json!([color.r, color.g, color.b, color.a]));
    let params_text = Value::Object(params.clone()).to_string();

    let (doc_id, revision, current_area) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".into()))?;
        (doc.id, doc.revision, layer_area(doc, &layers))
    };
    let key = TAG
        | (hash(&format!(
            "{doc_id}:{revision}:{}:{params_text}",
            fields.get("dialog_id").and_then(Value::as_u64).unwrap_or(0)
        )) & (TAG - 1));
    let cached = session.slot::<PainterState>()?.color_picker_preview.as_ref().and_then(|p| {
        (p.doc_id == doc_id && p.revision == revision).then_some((
            p.key,
            p.params.clone(),
            p.refused,
            p.original_area,
            p.damage,
        ))
    });
    let original_area = cached.as_ref().map_or(current_area, |(_, _, _, area, _)| *area);
    if let Some((previous_key, previous_params, refused, _, previous_damage)) = cached {
        if refused == Some(key) {
            if let Some(preview) = session.slot_mut::<PainterState>()?.color_picker_preview.as_mut() {
                preview.key = 0;
            }
            return Ok(json!({ "previewed": false, "refused": true }));
        }
        if previous_key == key && previous_params == params_text {
            return Ok(json!({
                "previewed": true,
                "key": key,
                "damage": json!([previous_damage.x0, previous_damage.y0, previous_damage.x1, previous_damage.y1]),
                "color": [color.r, color.g, color.b, color.a],
                "cached": true,
            }));
        }
    } else {
        session.slot_mut::<PainterState>()?.color_picker_preview = None;
    }
    // The clone and its fonts are only needed on a cache miss: this runs on every picker drag.
    let (doc, fonts) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".into()))?;
        (doc.clone(), slot.fonts.clone())
    };
    let shown = match preview_document(&doc, &fonts, &command, Value::Object(params.clone())) {
        Ok(shown) => shown,
        Err(_) => {
            let ws = session.slot_mut::<PainterState>()?;
            let preview = ws.color_picker_preview.get_or_insert_with(|| ColorPickerPreview {
                doc_id,
                revision,
                key: 0,
                doc: doc.clone(),
                damage: original_area,
                params: String::new(),
                refused: None,
                original_area,
            });
            preview.refused = Some(key);
            preview.key = 0;
            return Ok(json!({ "previewed": false, "refused": true }));
        }
    };
    let area = layer_area(&shown, &layers).union(&original_area);
    let ws = session.slot_mut::<PainterState>()?;
    let preview = ws.color_picker_preview.get_or_insert_with(|| ColorPickerPreview {
        doc_id,
        revision,
        key: 0,
        doc: doc.clone(),
        damage: original_area,
        params: String::new(),
        refused: None,
        original_area,
    });
    preview.key = key;
    preview.damage = area;
    preview.params = params_text;
    preview.doc = shown;
    preview.refused = None;
    Ok(json!({
        "previewed": true,
        "key": key,
        "damage": json!([area.x0, area.y0, area.x1, area.y1]),
        "color": [color.r, color.g, color.b, color.a],
    }))
}

/// Clears the clone when the dialog is committed or canceled.
pub fn handle_clear(session: &mut Session, _args: &Value) -> Result<Value> {
    clear(session)?;
    Ok(json!({ "cleared": true }))
}

/// The key and damage rect currently shown on `doc` at `revision`, used to align an OK commit
/// with the preview the user saw.
pub fn shown_for(session: &Session, doc_id: u64, revision: u64) -> Option<(u64, PixelRect)> {
    let ws = session.slot::<PainterState>().ok()?;
    let preview = ws.color_picker_preview.as_ref()?;
    (preview.doc_id == doc_id && preview.revision == revision && preview.key != 0)
        .then_some((preview.key, preview.damage))
}
