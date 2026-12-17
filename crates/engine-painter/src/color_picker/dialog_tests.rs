//! Headless coverage for Color Picker dialog commands (`L2`).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{Rgba8, UiState};
use serde_json::{Value, json};

use crate::{ModelValues, PainterState, register};

fn boot() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn open(session: &mut Session, target: &str, extra: Value) -> Result<u64> {
    let mut params = json!({ "target": target });
    if let (Some(map), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            map.insert(key.clone(), value.clone());
        }
    }
    let out = session.execute(CommandInvocation::new("painter.colorPicker.open", params))?;
    out.data
        .get("dialog_id")
        .and_then(Value::as_u64)
        .ok_or_else(|| EngineError::Failed("missing dialog id".to_string()))
}

fn dialog_color(session: &Session) -> Result<Value> {
    let ui = session.slot::<UiState>()?;
    let dialog = ui.dialogs.last().ok_or_else(|| EngineError::Failed("no dialog".to_string()))?;
    Ok(dialog.fields.get("color").cloned().unwrap_or(Value::Null))
}

fn confirm(session: &mut Session) -> Result<()> {
    session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "confirm" })))?;
    Ok(())
}

#[test]
fn opening_creates_dialog_and_raises_same_target() -> Result<()> {
    let mut session = boot();
    let fg = open(&mut session, "fg", json!({}))?;
    {
        let ui = session.slot::<UiState>()?;
        let dialog = ui.dialogs.last().ok_or_else(|| EngineError::Failed("no dialog".to_string()))?;
        assert_eq!(dialog.kind, "painter.colorPicker");
        assert_eq!(dialog.title_key.as_deref(), Some("painter.colorPicker.title_fg"));
        assert_eq!(dialog.buttons.len(), 4);
        assert_eq!(dialog.fields.get("color"), Some(&json!([24, 24, 28, 255])));
        assert_eq!(dialog.fields.get("opening_color"), dialog.fields.get("color"));
    }
    let again = open(&mut session, "fg", json!({}))?;
    assert_eq!(again, fg);
    assert_eq!(session.slot::<UiState>()?.dialogs.len(), 1);
    open(&mut session, "bg", json!({}))?;
    assert_eq!(session.slot::<UiState>()?.dialogs.len(), 2);
    Ok(())
}

#[test]
fn pending_color_does_not_touch_fg_until_ok() -> Result<()> {
    let mut session = boot();
    open(&mut session, "fg", json!({}))?;
    session.execute(CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#1188EE" })))?;
    assert_eq!(dialog_color(&session)?, json!([17, 136, 238, 255]));
    assert_eq!(session.slot::<PainterState>()?.fg_color, Rgba8::rgb(24, 24, 28));
    confirm(&mut session)?;
    assert_eq!(session.slot::<PainterState>()?.fg_color, Rgba8::rgb(17, 136, 238));
    assert!(session.slot::<UiState>()?.dialogs.is_empty());
    assert_eq!(session.slot::<PainterState>()?.recent_colors.first(), Some(&Rgba8::rgb(17, 136, 238)));
    Ok(())
}

#[test]
fn cancel_and_reset_keep_the_opening_color() -> Result<()> {
    let mut session = boot();
    open(&mut session, "bg", json!({ "color": "#010203" }))?;
    session.execute(CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#AABBCC" })))?;
    assert_eq!(dialog_color(&session)?, json!([170, 187, 204, 255]));
    session.execute(CommandInvocation::new("ui.dialog.reset", json!({})))?;
    assert_eq!(dialog_color(&session)?, json!([1, 2, 3, 255]));
    session.execute(CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#DDEEFF" })))?;
    session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
    assert_eq!(session.slot::<PainterState>()?.bg_color, Rgba8::rgb(255, 255, 255));
    assert!(session.slot::<UiState>()?.dialogs.is_empty());
    Ok(())
}

#[test]
fn web_safe_alpha_and_native_model_values_are_preserved() -> Result<()> {
    let mut session = boot();
    open(&mut session, "fg", json!({}))?;
    session.execute(CommandInvocation::new(
        "painter.colorPicker.set",
        json!({ "rgba": [10, 247, 130, 96], "only_web_colors": true }),
    ))?;
    assert_eq!(dialog_color(&session)?, json!([0, 255, 153, 96]));
    confirm(&mut session)?;
    assert_eq!(session.slot::<PainterState>()?.fg_color, Rgba8::rgba(0, 255, 153, 96));

    open(&mut session, "fg", json!({}))?;
    session.execute(CommandInvocation::new(
        "painter.colorPicker.set",
        json!({ "model_values": { "model": "cmyk", "c": 10.0, "m": 20.0, "y": 30.0, "k": 5.0 } }),
    ))?;
    confirm(&mut session)?;
    assert_eq!(
        session.slot::<PainterState>()?.picker_model,
        Some(ModelValues::Cmyk { c: 10.0, m: 20.0, y: 30.0, k: 5.0 })
    );
    Ok(())
}

#[test]
fn hsva_sets_hue_and_alpha_and_rejects_bad_hex() -> Result<()> {
    let mut session = boot();
    open(&mut session, "fg", json!({}))?;
    session.execute(CommandInvocation::new(
        "painter.colorPicker.set",
        json!({ "hsva": { "h": 120.0, "s": 100.0, "v": 100.0, "a": 128 } }),
    ))?;
    assert_eq!(dialog_color(&session)?, json!([0, 255, 0, 128]));
    confirm(&mut session)?;
    let ws = session.slot::<PainterState>()?;
    assert_eq!(ws.fg_color, Rgba8::rgba(0, 255, 0, 128));
    assert!((ws.picker_hue_deg - 120.0).abs() < 0.5);

    open(&mut session, "fg", json!({}))?;
    for bad in ["#GGGGGG", "＋112233", "#11223344", "11223"] {
        let result = session.execute(CommandInvocation::new("painter.colorPicker.set", json!({ "hex": bad })));
        assert!(result.is_err(), "accepted invalid hex {bad}");
    }
    Ok(())
}

#[test]
fn picker_commands_are_registered_for_cli_and_leave_no_history_step() -> Result<()> {
    let mut session = boot();
    for id in [
        "painter.colorPicker.open",
        "painter.colorPicker.set",
        "painter.colorPicker.commit",
        "painter.colorPicker.sample",
        "painter.colorPicker.close",
        "painter.colorPicker.syncTool",
        "painter.colorPicker.openSwatchName",
        "painter.colorPicker.addSwatch",
        "painter.colorPicker.snapWarning",
    ] {
        let spec = session.registry().find(id).ok_or_else(|| EngineError::Failed(format!("missing {id}")))?;
        assert_eq!(spec.params_schema.get("type").and_then(Value::as_str), Some("object"));
        assert!(!spec.journal, "{id} must not flood the journal");
        assert!(!spec.undoable, "{id} must not record history");
    }
    open(&mut session, "fg", json!({}))?;
    confirm(&mut session)?;
    assert!(session.execute(CommandInvocation::new("engine.history.undo", json!({}))).is_err());
    Ok(())
}

#[test]
fn switching_color_model_without_color_change_updates_model_and_channels() -> Result<()> {
    let mut session = boot();
    open(&mut session, "fg", json!({}))?;
    for target in ["rgb", "cmyk", "lab", "oklch", "hsb"] {
        let out = session.execute(CommandInvocation::new("painter.colorPicker.set", json!({ "model": target })))?;
        assert_eq!(out.data.get("model").and_then(Value::as_str), Some(target));
        let ui = session.slot::<UiState>()?;
        let dialog = ui.dialogs.last().ok_or_else(|| EngineError::Failed("no dialog".into()))?;
        assert_eq!(dialog.fields.get("model").and_then(Value::as_str), Some(target));
        assert_eq!(
            dialog.fields.get("model_values").and_then(|v| v.get("model")).and_then(Value::as_str),
            Some(target)
        );
    }
    Ok(())
}
