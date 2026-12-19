use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogFieldKind, Locale, UiState};
use serde_json::json;

use super::boot_painter_session;
use crate::{PainterDocumentSlot, compose::flatten_document};

const ANCHORS: [&str; 9] =
    ["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"];

fn sample() -> Result<Session> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({"width":12,"height":10,"bg_preset":"black"})))?;
    Ok(session)
}

fn pixels(session: &Session) -> Result<Vec<u8>> {
    let doc =
        session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no document".into()))?;
    Ok(flatten_document(doc))
}

#[test]
fn canvas_anchor_places_pixels_and_round_trips_odd_offsets() -> Result<()> {
    let mut session = sample()?;
    let orig = pixels(&session)?;
    for (i, anchor) in ANCHORS.iter().enumerate() {
        let left = [0, 10, 21][i % 3];
        let top = [0, 7, 15][i / 3];
        session.execute(CommandInvocation::new(
            "painter.doc.canvasSize",
            json!({"width":33,"height":25,"anchor":anchor}),
        ))?;
        let expanded = pixels(&session)?;
        assert_eq!(expanded.len(), 33 * 25 * 4);
        for (index, px) in expanded.as_chunks::<4>().0.iter().enumerate() {
            let inside = (left..left + 12).contains(&(index % 33)) && (top..top + 10).contains(&(index / 33));
            assert_eq!(px[3], if inside { 255 } else { 0 }, "{anchor} at {index}");
        }
        session.execute(CommandInvocation::new(
            "painter.doc.canvasSize",
            json!({"width":12,"height":10,"anchor":anchor}),
        ))?;
        assert_eq!(pixels(&session)?, orig);
        session.undo()?;
        assert_eq!(pixels(&session)?, expanded);
        session.undo()?;
        assert_eq!(pixels(&session)?, orig);
    }
    Ok(())
}

#[test]
fn canvas_anchor_invalid_input_is_atomic() -> Result<()> {
    let mut session = sample()?;
    let orig = pixels(&session)?;
    for invalid in [json!("northwestish"), json!(1), json!(null)] {
        let result =
            session.execute(CommandInvocation::new("painter.doc.canvasSize", json!({"width":9,"anchor":invalid})));
        assert!(matches!(result, Err(EngineError::InvalidParams { .. })));
        assert_eq!(pixels(&session)?, orig);
    }
    Ok(())
}

#[test]
fn size_dialog_schema_and_grid_match_in_both_locales() -> Result<()> {
    for (dialog, cmd) in
        [("painter.dialog.imageSize", "painter.doc.resize"), ("painter.dialog.canvasSize", "painter.doc.canvasSize")]
    {
        let mut session = sample()?;
        session.execute(CommandInvocation::new(dialog, json!({})))?;
        let spec = session.registry().find(cmd).ok_or_else(|| EngineError::Failed(cmd.into()))?;
        let props = &spec.params_schema["properties"];
        let ui = session.slot::<UiState>()?;
        let form = ui.dialogs.last().ok_or_else(|| EngineError::Failed(dialog.into()))?;
        for locale in [Locale::En, Locale::Vi] {
            let fields = form.resolved_fields(&ui.i18n, locale);
            for field in &fields[..2] {
                assert_eq!(props[&field.key]["maximum"], 32768);
                assert!(matches!(field.kind, DialogFieldKind::Number { max: 32768.0, .. }));
            }
            if cmd == "painter.doc.canvasSize" {
                assert_eq!(props["anchor"]["enum"], json!(ANCHORS));
                assert_eq!(form.fields["anchor"], "center");
                let DialogFieldKind::AnchorGrid { options } = &fields[2].kind else {
                    return Err(EngineError::Failed("missing 3x3 grid".into()));
                };
                for (choice, id) in options.iter().zip(ANCHORS) {
                    assert_eq!(choice.value, id);
                    assert!(!choice.label.is_empty() && !choice.label.starts_with("painter."));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_dialog_invalid_anchor_shows_local_error_and_reset_restores_center() -> Result<()> {
    for (locale, expected) in [("en", "Choose an anchor point."), ("vi", "Hãy chọn một điểm neo.")] {
        let mut session = sample()?;
        session.execute(CommandInvocation::new("ui.locale.set", json!({"locale":locale})))?;
        session.execute(CommandInvocation::new("painter.dialog.canvasSize", json!({})))?;
        session.execute(CommandInvocation::new("ui.dialog.setField", json!({"field":"anchor","value":"invalid"})))?;
        let result = session.execute(CommandInvocation::new("ui.dialog.confirm", json!({})));
        assert!(matches!(result, Err(EngineError::InvalidParams { .. })));
        let dialog =
            session.slot::<UiState>()?.dialogs.last().ok_or_else(|| EngineError::Failed("missing dialog".into()))?;
        assert_eq!(dialog.error.as_deref(), Some(expected));
        session.execute(CommandInvocation::new("ui.dialog.reset", json!({})))?;
        let dialog =
            session.slot::<UiState>()?.dialogs.last().ok_or_else(|| EngineError::Failed("missing dialog".into()))?;
        assert_eq!(dialog.fields["anchor"], "center");
        assert!(dialog.error.is_none());
    }
    Ok(())
}
