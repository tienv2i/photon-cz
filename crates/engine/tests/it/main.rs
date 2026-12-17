use photon_painter_engine::{AppConfig, CommandInvocation, CommandSource, EngineError, Session, UiState, UiThemeMode};
use serde_json::json;

#[test]
fn cli_and_dialog_driven_flow_goes_through_engine_core() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();

    // Triggering a button by control_id executes its command and records CommandSource::Gui.
    let _ = session
        .execute(CommandInvocation::new("ui.control.trigger", json!({ "control_id": "dialog.open_setting" })))?;
    assert_eq!(session.slot::<UiState>()?.dialogs.len(), 1);

    // Invalid empty key keeps the dialog open and records an error in UiState.
    let _ = session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "key", "value": "" })))?;
    let _ =
        session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "value", "value": "dark" })))?;
    let err = session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "confirm" })));
    assert!(matches!(err, Err(EngineError::InvalidParams { .. })));
    assert_eq!(session.slot::<UiState>()?.dialogs.len(), 1);
    assert!(session.slot::<UiState>()?.dialogs[0].error.is_some());

    // Fix field, press `apply` (keeps dialog open!), then press `confirm` (closes dialog).
    let _ =
        session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "key", "value": "theme" })))?;
    let _ = session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "apply" })))?;
    assert_eq!(session.slot::<UiState>()?.dialogs.len(), 1);
    assert_eq!(session.slot::<AppConfig>()?.values.get("theme"), Some(&json!("dark")));

    let _ = session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "confirm" })))?;
    assert!(session.slot::<UiState>()?.dialogs.is_empty());

    // CLI triggers theme button by control_id without mouse/keyboard.
    let _ = session.execute_from(
        CommandSource::Cli,
        CommandInvocation::new("ui.control.trigger", json!({ "control_id": "theme.light" })),
    )?;
    assert_eq!(session.slot::<UiState>()?.theme, UiThemeMode::Light);

    // Undo button via `ui.control.trigger` restores previous AppConfig.
    let _ = session.execute(CommandInvocation::new("ui.control.trigger", json!({ "control_id": "history.undo" })))?;
    assert_eq!(session.slot::<AppConfig>()?.values.get("theme"), Some(&json!("dark")));

    // Debug logs recorded every action with CLI equivalent.
    assert!(!session.debug_logs().is_empty());
    Ok(())
}
