//! Headless coverage for the picker's temporary Eyedropper tool and canvas sampling (`L2`).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{Rgba8, UiState};
use serde_json::{Value, json};

use crate::inline_text::ActiveInlineTextSession;
use crate::text::{TextAlign, TextLayerData};
use crate::{PainterDocumentSlot, PainterState, PainterTool, register};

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
    out.data.get("dialog_id").and_then(Value::as_u64).ok_or_else(|| EngineError::Failed("missing dialog id".into()))
}

fn active_tool(session: &Session) -> Result<PainterTool> {
    Ok(session.slot::<PainterState>()?.active_tool)
}

fn close(session: &mut Session) -> Result<()> {
    session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
    Ok(())
}

fn select(session: &mut Session, tool: &str) -> Result<()> {
    session.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": tool })))?;
    Ok(())
}

#[test]
fn opening_swaps_in_the_eyedropper_and_ok_cancel_put_the_tool_back() -> Result<()> {
    let mut session = boot();
    select(&mut session, "brush")?;
    open(&mut session, "fg", json!({}))?;
    assert_eq!(active_tool(&session)?, PainterTool::Eyedropper);
    session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "confirm" })))?;
    assert_eq!(active_tool(&session)?, PainterTool::Brush);
    assert!(session.slot::<UiState>()?.dialogs.is_empty());

    select(&mut session, "eraser")?;
    open(&mut session, "bg", json!({}))?;
    assert_eq!(active_tool(&session)?, PainterTool::Eyedropper);
    close(&mut session)?;
    assert_eq!(active_tool(&session)?, PainterTool::Eraser);
    assert!(session.slot::<PainterState>()?.color_picker_tool_restore.is_none());
    Ok(())
}

#[test]
fn an_eyedropper_already_active_stays_and_explicit_choices_stand() -> Result<()> {
    let mut session = boot();
    select(&mut session, "eyedropper")?;
    open(&mut session, "fg", json!({}))?;
    assert_eq!(active_tool(&session)?, PainterTool::Eyedropper);
    close(&mut session)?;
    assert_eq!(active_tool(&session)?, PainterTool::Eyedropper);

    select(&mut session, "brush")?;
    open(&mut session, "fg", json!({}))?;
    select(&mut session, "move")?;
    assert_eq!(active_tool(&session)?, PainterTool::Move);
    close(&mut session)?;
    assert_eq!(active_tool(&session)?, PainterTool::Move, "a tool chosen while open stands");

    select(&mut session, "brush")?;
    open(&mut session, "fg", json!({}))?;
    select(&mut session, "move")?;
    select(&mut session, "eyedropper")?;
    close(&mut session)?;
    assert_eq!(active_tool(&session)?, PainterTool::Eyedropper, "the explicit Eyedropper stands");
    Ok(())
}

#[test]
fn a_deferred_switch_waits_for_the_release_and_a_type_edit_keeps_its_tool() -> Result<()> {
    let mut session = boot();
    select(&mut session, "brush")?;
    open(&mut session, "fg", json!({ "defer_tool_switch": true }))?;
    assert_eq!(active_tool(&session)?, PainterTool::Brush, "a running gesture keeps its tool");
    session.execute(CommandInvocation::new("painter.colorPicker.syncTool", json!({})))?;
    assert_eq!(active_tool(&session)?, PainterTool::Eyedropper);
    close(&mut session)?;
    assert_eq!(active_tool(&session)?, PainterTool::Brush);

    select(&mut session, "type")?;
    {
        let ws = session.slot_mut::<PainterState>()?;
        ws.active_inline_text = Some(ActiveInlineTextSession {
            doc_id: 1,
            layer_id: 1,
            is_new_layer: false,
            created_vector_layer_id: None,
            original_data: None,
            original_layer_name: None,
            original_active_layer_id: Some(1),
            draft: TextLayerData {
                body: "Hello".to_string(),
                family: "Noto Sans".to_string(),
                size_pt: 24.0,
                color: Rgba8::rgb(0, 0, 0),
                origin: [0.0, 0.0],
                align: TextAlign::Left,
                line_height_mul: 1.2,
                tracking: 0.0,
                cache: crate::surface::TiledSurface::empty(),
            },
        });
    }
    open(&mut session, "fg", json!({}))?;
    assert_eq!(active_tool(&session)?, PainterTool::Type, "another tool would commit the edit");
    close(&mut session)?;
    assert_eq!(active_tool(&session)?, PainterTool::Type);
    Ok(())
}

fn pixel_doc(session: &mut Session) -> Result<(u64, u64)> {
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 40, "height": 20, "transparent": true }),
    ))?;
    let below = session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Below" })))?;
    let above = session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Above" })))?;
    let below_id =
        below.data.get("layer_id").and_then(Value::as_u64).ok_or_else(|| EngineError::Failed("below".into()))?;
    let above_id =
        above.data.get("layer_id").and_then(Value::as_u64).ok_or_else(|| EngineError::Failed("above".into()))?;
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".into()))?;
        doc.raster_surface_mut(below_id).map_err(EngineError::Failed)?.write_pixel(10, 10, [255, 0, 0, 255]);
        doc.raster_surface_mut(above_id).map_err(EngineError::Failed)?.write_pixel(10, 10, [0, 255, 0, 255]);
    }
    session.execute(CommandInvocation::new("painter.layer.select", json!({ "id": below_id })))?;
    Ok((below_id, above_id))
}

fn sampled(session: &mut Session, value: Value) -> Result<Value> {
    let out = session.execute(CommandInvocation::new("painter.colorPicker.sample", value))?;
    Ok(out.data)
}

#[test]
fn sampling_reads_the_composite_or_the_current_layer_and_never_sets_fg() -> Result<()> {
    let mut session = boot();
    let (_, _) = pixel_doc(&mut session)?;
    let fg = session.slot::<PainterState>()?.fg_color;
    open(&mut session, "fg", json!({}))?;

    let current = sampled(&mut session, json!({ "x": 10.0, "y": 10.0, "source": "current" }))?;
    assert_eq!(current.get("color"), Some(&json!([255, 0, 0, 255])), "the selected layer's color");
    let all = sampled(&mut session, json!({ "x": 10.0, "y": 10.0, "source": "all" }))?;
    assert_eq!(all.get("color"), Some(&json!([0, 255, 0, 255])), "the composite color");
    assert_eq!(session.slot::<PainterState>()?.fg_color, fg, "only OK sets the foreground");

    let hue = session
        .slot::<UiState>()?
        .dialogs
        .last()
        .and_then(|d| d.fields.get("hue_deg"))
        .and_then(Value::as_f64)
        .unwrap_or(-1.0);
    assert!((hue - 120.0).abs() < 0.5, "the sampled hue drives the picker: {hue}");

    for (x, y) in [(20.0, 10.0), (-1.0, 10.0), (40.0, 10.0), (1e12, -1e12)] {
        let out = sampled(&mut session, json!({ "x": x, "y": y }))?;
        assert_eq!(out.get("sampled"), Some(&json!(false)), "({x}, {y}) stays unsampled");
    }
    assert_eq!(
        session.slot::<UiState>()?.dialogs.last().and_then(|d| d.fields.get("color")),
        Some(&json!([0, 255, 0, 255])),
        "ignored samples leave the pending color alone"
    );
    Ok(())
}

#[test]
fn selector_validates_both_options_before_changing_either() -> Result<()> {
    let mut session = boot();
    let select = |args| CommandInvocation::new("painter.color.setSelector", args);
    session.execute(select(json!({"mode":"box","gamut_mask":"warm_cool"})))?;
    for args in [
        json!({"mode":"wheel","gamut_mask":"bad"}),
        json!({"mode":true,"gamut_mask":"none"}),
        json!({"mode":"wheel","gamut_mask":null}),
    ] {
        assert!(matches!(session.execute(select(args)), Err(EngineError::InvalidParams { .. })));
        let state = session.slot::<PainterState>()?;
        assert_eq!(state.color_selector_mode, "box");
        assert_eq!(state.gamut_mask, "warm_cool");
    }
    let result = session.execute(select(json!({"mode":"wheel"})))?;
    assert_eq!(result.data, json!({"mode":"wheel","gamut_mask":"warm_cool"}));
    Ok(())
}
