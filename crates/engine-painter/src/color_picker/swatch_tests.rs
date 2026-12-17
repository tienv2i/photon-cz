//! Headless coverage for picker swatches, recent colors and warning snaps (`L2`).

use std::collections::BTreeMap;

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{Rgba8, UiState};
use serde_json::{Value, json};

use crate::{PainterState, register};

fn boot() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn open(session: &mut Session, extra: Value) -> Result<u64> {
    let mut params = json!({ "target": "fg" });
    if let (Some(map), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            map.insert(key.clone(), value.clone());
        }
    }
    let out = session.execute(CommandInvocation::new("painter.colorPicker.open", params))?;
    out.data.get("dialog_id").and_then(Value::as_u64).ok_or_else(|| EngineError::Failed("missing id".into()))
}

fn press(session: &mut Session, dialog_id: u64, button_id: &str) -> Result<Value> {
    let out = session.execute(CommandInvocation::new(
        "ui.dialog.pressButton",
        json!({ "dialog_id": dialog_id, "button_id": button_id }),
    ))?;
    Ok(out.data)
}

fn last_fields(session: &Session) -> Result<(u64, String, BTreeMap<String, Value>)> {
    let ui = session.slot::<UiState>()?;
    let dialog = ui.dialogs.last().ok_or_else(|| EngineError::Failed("no dialog".into()))?;
    Ok((dialog.id, dialog.kind.clone(), dialog.fields.clone()))
}

#[test]
fn add_to_swatches_opens_a_child_dialog_and_keeps_the_picker_open() -> Result<()> {
    let mut session = boot();
    let picker_id = open(&mut session, json!({ "color": "#336699" }))?;
    let expected_name = format!("Swatch {}", session.slot::<PainterState>()?.swatches.len() + 1);
    press(&mut session, picker_id, "add_swatch")?;

    let (child_id, kind, fields) = last_fields(&session)?;
    assert_eq!(kind, "painter.colorPicker.swatchName");
    assert_eq!(fields.get("name"), Some(&json!(expected_name)));
    assert_eq!(fields.get("color"), Some(&json!([51, 102, 153, 255])));
    assert_eq!(session.slot::<UiState>()?.dialogs.len(), 2, "the picker stays open under the child");

    let out = press(&mut session, child_id, "confirm")?;
    assert_eq!(out.get("button_id"), Some(&json!("confirm")));
    {
        let ui = session.slot::<UiState>()?;
        assert_eq!(ui.dialogs.len(), 1, "the child closes after OK");
        assert_eq!(ui.dialogs[0].id, picker_id);
    }
    let ws = session.slot::<PainterState>()?;
    assert_eq!(
        ws.swatches.last().map(|s| (s.name.as_str(), s.color)),
        Some((expected_name.as_str(), Rgba8::rgb(51, 102, 153)))
    );
    assert_eq!(ws.fg_color, Rgba8::rgb(24, 24, 28), "adding a swatch does not commit the picker");
    Ok(())
}

#[test]
fn blank_swatch_names_are_refused_and_duplicates_are_not_added_twice() -> Result<()> {
    let mut session = boot();
    let initial_count = session.slot::<PainterState>()?.swatches.len();
    let picker_id = open(&mut session, json!({ "color": "#112233" }))?;
    press(&mut session, picker_id, "add_swatch")?;
    let (child_id, _, _) = last_fields(&session)?;
    session.execute(CommandInvocation::new(
        "ui.dialog.setField",
        json!({ "dialog_id": child_id, "field": "name", "value": "   " }),
    ))?;
    let refused = press(&mut session, child_id, "confirm");
    assert!(refused.is_err(), "a blank name must fail");
    assert_eq!(session.slot::<UiState>()?.dialogs.len(), 2, "the child stays open for correction");
    assert_eq!(session.slot::<PainterState>()?.swatches.len(), initial_count, "a blank name adds nothing");

    session.execute(CommandInvocation::new(
        "ui.dialog.setField",
        json!({ "dialog_id": child_id, "field": "name", "value": "Midnight" }),
    ))?;
    press(&mut session, child_id, "confirm")?;
    assert_eq!(session.slot::<PainterState>()?.swatches.len(), initial_count + 1);

    press(&mut session, picker_id, "add_swatch")?;
    let (again_id, _, _) = last_fields(&session)?;
    session.execute(CommandInvocation::new(
        "ui.dialog.setField",
        json!({ "dialog_id": again_id, "field": "name", "value": "Midnight copy" }),
    ))?;
    press(&mut session, again_id, "confirm")?;
    assert_eq!(session.slot::<PainterState>()?.swatches.len(), initial_count + 1, "the same color is not duplicated");
    Ok(())
}

#[test]
fn only_web_colors_snaps_on_open_and_warning_clicks_snap_web_and_gamut() -> Result<()> {
    let mut session = boot();
    let picker_id = open(&mut session, json!({ "color": "#0AF782", "only_web_colors": true }))?;
    let (_, _, fields) = last_fields(&session)?;
    assert_eq!(fields.get("color"), Some(&json!([0, 255, 153, 255])), "opening snaps to web-safe");
    press(&mut session, picker_id, "confirm")?;
    assert_eq!(session.slot::<PainterState>()?.fg_color, Rgba8::rgb(0, 255, 153));

    let picker_id = open(&mut session, json!({ "color": "#123456", "only_web_colors": false }))?;
    session.execute(CommandInvocation::new(
        "painter.colorPicker.set",
        json!({ "model_values": { "model": "lab", "l": 50.0, "a": 120.0, "b": -120.0 } }),
    ))?;
    let out = session.execute(CommandInvocation::new(
        "painter.colorPicker.snapWarning",
        json!({ "dialog_id": picker_id, "which": "gamut" }),
    ))?;
    assert_eq!(out.data.get("out_of_gamut"), Some(&json!(false)), "the gamut snap lands on a representable color");
    let (_, _, fields) = last_fields(&session)?;
    assert_eq!(fields.get("color").cloned(), out.data.get("color").cloned());

    session.execute(CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#0AF782" })))?;
    let out = session.execute(CommandInvocation::new(
        "painter.colorPicker.snapWarning",
        json!({ "dialog_id": picker_id, "which": "web" }),
    ))?;
    assert_eq!(out.data.get("color"), Some(&json!([0, 255, 153, 255])));
    assert_eq!(out.data.get("not_web_safe"), Some(&json!(false)));
    Ok(())
}

#[test]
fn commits_remember_recent_colors_newest_first_without_duplicates() -> Result<()> {
    let mut session = boot();
    for hex in ["#112233", "#445566", "#112233"] {
        let picker_id = open(&mut session, json!({}))?;
        session.execute(CommandInvocation::new("painter.colorPicker.set", json!({ "hex": hex })))?;
        press(&mut session, picker_id, "confirm")?;
    }
    let recent = session.slot::<PainterState>()?.recent_colors.clone();
    assert_eq!(recent, vec![Rgba8::rgb(17, 34, 51), Rgba8::rgb(68, 85, 102)], "newest first, deduplicated");
    Ok(())
}
