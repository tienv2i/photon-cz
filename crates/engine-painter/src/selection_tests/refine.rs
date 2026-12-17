use photon_painter_engine_core::{CommandInvocation, Result, Session};
use serde_json::{Value, json};

use super::{boot, unreachable_err};
use crate::{LayerKind, PainterDocumentSlot};

fn run(session: &mut Session, name: &str, params: Value) -> Result<Value> {
    session.execute(CommandInvocation::new(name, params)).map(|out| out.data)
}

fn edge_document(session: &mut Session) -> Result<()> {
    run(session, "painter.doc.new", json!({ "width": 48, "height": 40 }))?;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(unreachable_err)?;
    let layer_id = doc.active_layer_id.ok_or_else(unreachable_err)?;
    let surface = doc.raster_surface_mut(layer_id).map_err(photon_painter_engine_core::EngineError::Failed)?;
    for y in 0..40 {
        for x in 0..48 {
            let pixel = if x < 22 {
                [235, 165, 60, 255]
            } else if x < 25 {
                [190, 95, 80, 255]
            } else {
                [45, 45, 130, 255]
            };
            surface.write_pixel(x, y, pixel);
        }
    }
    run(session, "painter.select.rect", json!({ "x0": 0, "y0": 0, "x1": 24, "y1": 40, "feather": 3 }))?;
    Ok(())
}

#[test]
fn refine_shift_edge_adjusts_only_soft_coverage() -> Result<()> {
    let mut session = boot();
    edge_document(&mut session)?;
    let sample = |session: &Session| -> Result<u8> {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert!(!doc.dirty);
        Ok(mask.byte_at(23, 20))
    };
    let before = sample(&session)?;
    assert!((1..255).contains(&before));
    run(&mut session, "painter.select.refineEdge", json!({ "shift_edge": 50 }))?;
    assert!(sample(&session)? > before);
    session.undo()?;
    run(&mut session, "painter.select.refineEdge", json!({ "shift_edge": -50 }))?;
    assert!(sample(&session)? < before);
    session.undo()?;
    run(&mut session, "painter.select.refineEdge", json!({ "radius": 5, "smart_radius": true }))?;
    assert!((1..255).contains(&sample(&session)?));
    Ok(())
}

#[test]
fn refine_outputs_are_atomic_and_decontamination_keeps_the_original() -> Result<()> {
    let mut session = boot();
    edge_document(&mut session)?;
    for (output, count, needs_mask) in
        [("layer_mask", 1, true), ("new_layer", 2, false), ("new_layer_with_mask", 2, true)]
    {
        run(&mut session, "painter.select.refineEdge", json!({ "output": output, "radius": 3 }))?;
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert_eq!(doc.layers.len(), count);
        assert_eq!(doc.active_layer().is_some_and(|layer| layer.mask.is_some()), needs_mask);
        session.undo()?;
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert_eq!(doc.layers.len(), 1);
        assert!(doc.active_layer().is_some_and(|layer| layer.mask.is_none()));
        session.redo()?;
        assert_eq!(
            session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?.layers.len(),
            count
        );
        session.undo()?;
    }
    let result = run(
        &mut session,
        "painter.select.refineEdge",
        json!({
            "output": "selection", "decontaminate": true, "radius": 4, "decontaminate_amount": 100,
        }),
    )?;
    assert_eq!(result["output"], "new_layer_with_mask");
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    let (LayerKind::Raster(original), LayerKind::Raster(refined)) = (&doc.layers[0].kind, &doc.layers[1].kind) else {
        return Err(unreachable_err());
    };
    assert_eq!(original.read_pixel(23, 20), [190, 95, 80, 255]);
    assert!(refined.read_pixel(23, 20)[0] > original.read_pixel(23, 20)[0]);
    Ok(())
}

#[test]
fn selection_saved_to_alpha_survives_ora_and_psd_round_trips() -> Result<()> {
    let mut session = boot();
    edge_document(&mut session)?;
    let sample = |session: &Session| -> Result<u8> {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        Ok(doc.selection.as_ref().ok_or_else(unreachable_err)?.byte_at(23, 20))
    };
    let before = sample(&session)?;
    run(&mut session, "painter.select.save_to_channel", json!({ "name": "Soft edge" }))?;
    for ext in ["ora", "psd"] {
        let path = std::env::temp_dir().join(format!("photoncz_refine_channel_{}.{ext}", std::process::id()));
        run(&mut session, "painter.doc.export", json!({ "path": path }))?;
        let opened = run(&mut session, "painter.doc.open", json!({ "path": path }));
        let _ = std::fs::remove_file(path);
        opened?;
        run(&mut session, "painter.select.load_from_channel", json!({ "index": 0 }))?;
        assert_eq!(sample(&session)?, before, "{ext}");
    }
    Ok(())
}

#[test]
fn refine_edge_brush_recovers_strands_beyond_initial_selection() -> Result<()> {
    let mut session = boot();
    run(&mut session, "painter.doc.new", json!({ "width": 92, "height": 48 }))?;
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(unreachable_err)?;
    let id = doc.active_layer_id.ok_or_else(unreachable_err)?;
    let surface = doc.raster_surface_mut(id).map_err(photon_painter_engine_core::EngineError::Failed)?;
    for y in 0..48 {
        for x in 0..92 {
            let strand = x < 29 || ((39..54).contains(&x) && x % 4 == 0);
            surface.write_pixel(x, y, if strand { [235, 182, 77, 255] } else { [35, 74, 164, 255] });
        }
    }
    run(&mut session, "painter.select.rect", json!({ "x0": 0, "y0": 0, "x1": 29, "y1": 48 }))?;
    run(
        &mut session,
        "painter.select.refineEdge",
        json!({
            "radius": 4,
            "edits": [{ "tool": "edge_brush", "points": [[44, 12], [44, 35]], "size": 20 }]
        }),
    )?;
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
    assert!(mask.byte_at(44, 23) > 180);
    assert!(mask.byte_at(45, 23) < 64);
    assert_eq!(mask.byte_at(78, 23), 0);
    Ok(())
}
