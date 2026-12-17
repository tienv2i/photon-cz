//! UI coverage for the Type tool's live-preview Color Picker target (`L6`).

use std::sync::{Arc, Mutex};

use photon_painter_engine::{
    CommandInvocation, EngineError, LayerKind, Locale, PainterDocumentSlot, PainterState, Result, Rgba8, Session,
};
use photon_painter_ui_kit::OptionControlSpec;
use serde_json::{Value, json};

use crate::PainterApp;

fn lock_error() -> EngineError {
    EngineError::Failed("test session lock poisoned".into())
}

fn boot_app() -> PainterApp {
    let session = Arc::new(Mutex::new(Session::painter()));
    let (app, _) = PainterApp::boot(session, 0, [1200.0, 800.0]);
    app
}

fn open_text_document(app: &mut PainterApp) -> Result<u64> {
    app.exec(
        "test",
        CommandInvocation::new("painter.doc.new", json!({ "width": 800, "height": 600, "transparent": true })),
    );
    app.exec(
        "test",
        CommandInvocation::new(
            "painter.text.create",
            json!({ "body": "Live preview", "x": 30.0, "y": 90.0, "size_pt": 64.0 }),
        ),
    );
    app.exec("test", CommandInvocation::new("painter.tool.select", json!({ "tool": "type" })));
    let guard = app.session.lock().map_err(|_| lock_error())?;
    let slot = guard.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".into()))?;
    doc.layers
        .iter()
        .find(|layer| matches!(layer.kind, LayerKind::Text(_)))
        .map(|layer| layer.id)
        .ok_or_else(|| EngineError::Failed("no text layer".into()))
}

fn type_color_control(app: &PainterApp) -> Result<(String, Value, String)> {
    let control = app
        .snapshot
        .options_bar
        .controls
        .iter()
        .find(|c| matches!(c, OptionControlSpec::ColorSwatch { id, .. } if id.as_str() == "type.color"))
        .ok_or_else(|| EngineError::Failed("no Type color control".into()))?;
    match control {
        OptionControlSpec::ColorSwatch { command_id, params, tooltip, .. } => {
            Ok((command_id.clone(), params.clone(), tooltip.clone()))
        }
        _ => Err(EngineError::Failed("Type color must be an icon action".into())),
    }
}

#[test]
fn type_options_open_a_previewing_picker_with_translated_labels() -> Result<()> {
    let mut app = boot_app();
    let layer_id = open_text_document(&mut app)?;
    let (command_id, params, tooltip) = type_color_control(&app)?;
    assert_eq!(command_id, "painter.colorPicker.open");
    assert_eq!(params.get("preview_command"), Some(&json!("painter.text.recolor")));
    assert_eq!(params.get("preview_params"), Some(&json!({ "layer": layer_id })));
    assert!(!tooltip.contains("painter."), "untranslated tooltip: {tooltip}");

    app.exec("test", CommandInvocation::new(command_id, params));
    let picker = app.snapshot.color_picker.as_ref().ok_or_else(|| EngineError::Failed("picker did not open".into()))?;
    assert_eq!(picker.title, "Color Picker (Text)");
    assert!(app.snapshot.color_picker_preview.is_none(), "no preview at the opening color");

    app.exec("test", CommandInvocation::new("ui.locale.set", json!({ "locale": Locale::Vi })));
    app.exec("test", CommandInvocation::new("painter.tool.select", json!({ "tool": "type" })));
    let (_, params, tooltip) = type_color_control(&app)?;
    assert!(!tooltip.contains("painter."));
    assert_eq!(params.get("title"), Some(&json!("Bảng chọn màu (Văn bản)")));
    assert!(params.get("title_key").and_then(Value::as_str).is_some_and(|key| !key.is_empty()));
    let picker = app.snapshot.color_picker.as_ref().ok_or_else(|| EngineError::Failed("no picker".into()))?;
    assert_eq!(picker.title, "Bảng chọn màu (Văn bản)");
    Ok(())
}

#[test]
fn committing_the_type_picker_recolors_only_the_text_layer() -> Result<()> {
    let mut app = boot_app();
    let layer_id = open_text_document(&mut app)?;
    app.exec(
        "test",
        CommandInvocation::new(
            "painter.colorPicker.open",
            json!({
                "target": "fg",
                "preview_command": "painter.text.recolor",
                "preview_params": { "layer": layer_id },
            }),
        ),
    );
    let fg_before = {
        let guard = app.session.lock().map_err(|_| lock_error())?;
        guard.slot::<PainterState>()?.fg_color
    };
    app.exec("test", CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#12A4D9" })));
    assert!(app.snapshot.color_picker_preview.is_some());
    app.exec("test", CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "confirm" })));
    assert!(app.snapshot.color_picker_preview.is_none());
    {
        let guard = app.session.lock().map_err(|_| lock_error())?;
        let slot = guard.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let color = doc
            .layers
            .iter()
            .find_map(|layer| match &layer.kind {
                LayerKind::Text(data) if layer.id == layer_id => Some(data.color),
                _ => None,
            })
            .ok_or_else(|| EngineError::Failed("no text layer".into()))?;
        assert_eq!(color, Rgba8::rgb(18, 164, 217));
    }
    let guard = app.session.lock().map_err(|_| lock_error())?;
    assert_eq!(guard.slot::<PainterState>()?.fg_color, fg_before);
    Ok(())
}
