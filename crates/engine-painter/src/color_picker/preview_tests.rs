//! Headless coverage for the command-target live picker preview (`L2`).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{Rgba8, UiState};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::{PainterState, register};

fn boot() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn setup(session: &mut Session) -> Result<u64> {
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 400, "height": 200, "transparent": true }),
    ))?;
    let out = session
        .execute(CommandInvocation::new("painter.text.create", json!({ "body": "Preview", "x": 20.0, "y": 40.0 })))?;
    out.data.get("layer_id").and_then(Value::as_u64).ok_or_else(|| EngineError::Failed("no text layer".into()))
}

fn text_color(session: &Session, layer_id: u64) -> Result<Rgba8> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no document".into()))?;
    let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no layer".into()))?;
    match &layer.kind {
        LayerKind::Text(data) => Ok(data.color),
        other => Err(EngineError::Failed(format!("expected text layer, got {}", other.kind_name()))),
    }
}

fn find_text_color(layers: &[crate::doc::LayerNode]) -> Option<Rgba8> {
    for layer in layers {
        match &layer.kind {
            LayerKind::Text(data) => return Some(data.color),
            LayerKind::Group { children, .. } => {
                if let Some(c) = find_text_color(children) {
                    return Some(c);
                }
            }
            _ => {}
        }
    }
    None
}

fn preview_color(session: &Session) -> Result<Rgba8> {
    let ws = session.slot::<PainterState>()?;
    let preview = ws.color_picker_preview.as_ref().ok_or_else(|| EngineError::Failed("no preview".into()))?;
    find_text_color(&preview.doc.layers).ok_or_else(|| EngineError::Failed("preview has no text layer".into()))
}

fn open_picker(session: &mut Session, layer_id: u64) -> Result<u64> {
    let out = session.execute(CommandInvocation::new(
        "painter.colorPicker.open",
        json!({
            "target": "fg",
            "preview_command": "painter.text.recolor",
            "preview_params": { "layer": layer_id, "coalesce": true },
        }),
    ))?;
    out.data.get("dialog_id").and_then(Value::as_u64).ok_or_else(|| EngineError::Failed("no dialog".into()))
}

#[test]
fn preview_runs_the_target_command_on_a_clone_without_touching_the_document() -> Result<()> {
    let mut session = boot();
    let layer_id = setup(&mut session)?;
    let original = text_color(&session, layer_id)?;
    let (revision_before, dirty_before) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        (doc.revision, doc.dirty)
    };
    let dialog_id = open_picker(&mut session, layer_id)?;
    let out =
        session.execute(CommandInvocation::new("painter.colorPicker.preview", json!({ "dialog_id": dialog_id })))?;
    assert_eq!(out.data.get("previewed"), Some(&json!(false)), "no preview at the opening color");

    session.execute(CommandInvocation::new(
        "painter.colorPicker.set",
        json!({ "dialog_id": dialog_id, "hex": "#E7883C" }),
    ))?;
    let out =
        session.execute(CommandInvocation::new("painter.colorPicker.preview", json!({ "dialog_id": dialog_id })))?;
    assert_eq!(out.data.get("previewed"), Some(&json!(true)));
    let key = out.data.get("key").and_then(Value::as_u64).ok_or_else(|| EngineError::Failed("no key".into()))?;
    assert_ne!(key & (1_u64 << 60), 0, "preview keys are tagged");
    assert_ne!(out.data.get("damage"), Some(&json!([0, 0, 0, 0])), "the preview has a damage rect");
    assert_eq!(preview_color(&session)?, Rgba8::rgb(231, 136, 60));
    assert_eq!(text_color(&session, layer_id)?, original, "the live document is untouched");

    {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        assert_eq!(doc.revision, revision_before, "the preview never bumps the document revision");
        assert_eq!(doc.dirty, dirty_before, "the preview never marks the document dirty");
    }

    let again =
        session.execute(CommandInvocation::new("painter.colorPicker.preview", json!({ "dialog_id": dialog_id })))?;
    assert_eq!(again.data.get("cached"), Some(&json!(true)), "the same color is cached");
    assert_eq!(again.data.get("key"), Some(&json!(key)));

    session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
    assert!(session.slot::<PainterState>()?.color_picker_preview.is_none(), "Cancel drops the clone");
    assert_eq!(text_color(&session, layer_id)?, original);
    Ok(())
}

#[test]
fn refused_or_untargeted_previews_leave_the_canvas_alone() -> Result<()> {
    let mut session = boot();
    let layer_id = setup(&mut session)?;
    let original = text_color(&session, layer_id)?;
    let dialog_id = open_picker(&mut session, layer_id)?;
    session.execute(CommandInvocation::new(
        "painter.colorPicker.set",
        json!({ "dialog_id": dialog_id, "hex": "#123456" }),
    ))?;

    {
        let ui = session.slot_mut::<UiState>()?;
        let dialog = ui.dialogs.last_mut().ok_or_else(|| EngineError::Failed("no dialog".into()))?;
        dialog.fields.insert("preview_command".into(), json!("painter.tool.noSuchCommand"));
    }
    let out =
        session.execute(CommandInvocation::new("painter.colorPicker.preview", json!({ "dialog_id": dialog_id })))?;
    assert_eq!(out.data.get("previewed"), Some(&json!(false)));
    assert_eq!(out.data.get("refused"), Some(&json!(true)));
    assert!(session.slot::<PainterState>()?.color_picker_preview.as_ref().is_some_and(|p| p.key == 0));

    {
        let ui = session.slot_mut::<UiState>()?;
        let dialog = ui.dialogs.last_mut().ok_or_else(|| EngineError::Failed("no dialog".into()))?;
        dialog.fields.insert("preview_command".into(), json!("painter.text.recolor"));
        dialog.fields.insert("preview_params".into(), json!({}));
    }
    let out =
        session.execute(CommandInvocation::new("painter.colorPicker.preview", json!({ "dialog_id": dialog_id })))?;
    assert_eq!(out.data.get("previewed"), Some(&json!(false)), "no named layer means no preview");
    assert_eq!(text_color(&session, layer_id)?, original);
    Ok(())
}

#[test]
fn previewed_command_targets_are_registered_and_ok_commits_one_step() -> Result<()> {
    let mut session = boot();
    for id in ["painter.colorPicker.preview", "painter.colorPicker.clearPreview"] {
        let spec = session.registry().find(id).ok_or_else(|| EngineError::Failed(format!("missing {id}")))?;
        assert!(!spec.journal && !spec.undoable, "{id} must not appear in history");
    }
    let layer_id = setup(&mut session)?;
    let dialog_id = open_picker(&mut session, layer_id)?;
    session.execute(CommandInvocation::new(
        "painter.colorPicker.set",
        json!({ "dialog_id": dialog_id, "hex": "#FF0000" }),
    ))?;
    session.execute(CommandInvocation::new("painter.colorPicker.preview", json!({ "dialog_id": dialog_id })))?;
    let shown = crate::color_picker::preview::shown_for(
        &session,
        1,
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.revision).unwrap_or(0),
    );
    assert!(shown.is_some_and(|(key, _)| key != 0), "the preview is what OK will commit");

    session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "confirm" })))?;
    assert_eq!(text_color(&session, layer_id)?, Rgba8::rgb(255, 0, 0));
    assert!(session.slot::<PainterState>()?.color_picker_preview.is_none());
    session.execute(CommandInvocation::new("engine.history.undo", json!({})))?;
    Ok(())
}
