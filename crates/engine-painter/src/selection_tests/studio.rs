use photon_painter_engine_core::{CommandInvocation, Result, Session};
use serde_json::{Value, json};

use super::{boot, new_doc_with_blocks, unreachable_err};
use crate::{LayerKind, PainterDocumentSlot};
use photon_painter_engine_ui::Rgba8;

fn run(session: &mut Session, command: &str, args: Value) -> Result<()> {
    session.execute(CommandInvocation::new(command, args))?;
    Ok(())
}

fn pixel(session: &Session, x: i32, y: i32) -> Result<[u8; 4]> {
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    match doc.active_layer().map(|layer| &layer.kind) {
        Some(LayerKind::Raster(surface)) => Ok(surface.read_pixel(x, y)),
        _ => Err(unreachable_err()),
    }
}

#[test]
fn reselect_grow_and_similar_have_independent_history() -> Result<()> {
    let mut session = boot();
    new_doc_with_blocks(&mut session)?;
    run(&mut session, "painter.select.rect", json!({ "x0": 9, "y0": 9, "x1": 13, "y1": 13 }))?;
    run(&mut session, "painter.select.deselect", json!({}))?;
    run(&mut session, "painter.select.reselect", json!({}))?;
    let coverage = |session: &Session, x, y| -> Result<u8> {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        Ok(doc.selection.as_ref().map_or(0, |mask| mask.byte_at(x, y)))
    };
    assert_eq!(coverage(&session, 10, 10)?, 255);
    session.undo()?;
    assert_eq!(coverage(&session, 10, 10)?, 0);
    session.redo()?;
    let params = json!({ "tolerance": 0, "anti_alias": false });
    run(&mut session, "painter.select.grow", params.clone())?;
    assert_eq!(coverage(&session, 14, 14)?, 255);
    assert_eq!(coverage(&session, 44, 14)?, 0);
    run(&mut session, "painter.select.similar", params)?;
    assert_eq!(coverage(&session, 44, 14)?, 255);
    assert_eq!(coverage(&session, 39, 14)?, 0);
    Ok(())
}

#[test]
fn fill_clips_to_selection_and_preserves_existing_alpha() -> Result<()> {
    let mut session = boot();
    run(&mut session, "painter.doc.new", json!({ "width": 32, "height": 32, "transparent": true }))?;
    run(&mut session, "painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 20, "y1": 20 }))?;

    run(&mut session, "painter.edit.fill", json!({ "contents": "color", "color": [10, 20, 30, 128] }))?;
    assert_eq!(pixel(&session, 8, 8)?, [10, 20, 30, 128]);
    assert_eq!(pixel(&session, 7, 8)?, [0; 4]);

    let ws = session.slot_mut::<crate::PainterState>()?;
    ws.fg_color = Rgba8::rgb(1, 2, 3);
    ws.bg_color = Rgba8::rgb(90, 80, 70);
    run(&mut session, "painter.edit.fill", json!({ "contents": "foreground", "preserve_transparency": true }))?;
    assert_eq!(pixel(&session, 8, 8)?, [1, 2, 3, 128]);
    run(&mut session, "painter.edit.fill", json!({ "contents": "background" }))?;
    assert_eq!(pixel(&session, 8, 8)?, [90, 80, 70, 255]);
    session.undo()?;
    assert_eq!(pixel(&session, 8, 8)?, [1, 2, 3, 128]);
    Ok(())
}

#[test]
fn line_stroke_placement_and_brush_follow_the_outline() -> Result<()> {
    let mut session = boot();
    run(&mut session, "painter.doc.new", json!({ "width": 32, "height": 32, "transparent": true }))?;
    run(&mut session, "painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 24, "y1": 24 }))?;
    for (location, inside, outside) in [("inside", 255, 0), ("center", 255, 255), ("outside", 0, 255)] {
        run(&mut session, "painter.edit.stroke", json!({ "mode": "line", "width": 2, "location": location }))?;
        assert_eq!(pixel(&session, 8, 16)?[3], inside);
        assert_eq!(pixel(&session, 7, 16)?[3], outside);
        assert_eq!(pixel(&session, 16, 16)?[3], 0);
        session.undo()?;
        assert_eq!(pixel(&session, 8, 16)?[3], 0);
    }
    run(&mut session, "painter.brush.set", json!({ "size": 4, "hardness": 100 }))?;
    run(&mut session, "painter.edit.stroke", json!({ "mode": "brush", "location": "center" }))?;
    assert!(pixel(&session, 8, 16)?[3] > 0);
    assert!(pixel(&session, 23, 16)?[3] > 0);
    assert_eq!(pixel(&session, 16, 16)?[3], 0);
    Ok(())
}

#[test]
fn fill_targets_an_active_layer_mask() -> Result<()> {
    let mut session = boot();
    run(&mut session, "painter.doc.new", json!({ "width": 32, "height": 32 }))?;
    let source = pixel(&session, 9, 9)?;
    run(&mut session, "painter.mask.add", json!({ "mode": "reveal_all" }))?;
    run(&mut session, "painter.mask.setTarget", json!({ "target": "mask" }))?;
    run(&mut session, "painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 12, "y1": 12 }))?;
    run(&mut session, "painter.edit.fill", json!({ "contents": "color", "color": "#000000" }))?;
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    let mask = doc.active_layer().and_then(|layer| layer.mask.as_ref()).ok_or_else(unreachable_err)?;
    assert_eq!(mask.raw_byte_at(9, 9), 0);
    assert_eq!(mask.raw_byte_at(7, 9), 255);
    assert_eq!(pixel(&session, 9, 9)?, source);
    Ok(())
}
