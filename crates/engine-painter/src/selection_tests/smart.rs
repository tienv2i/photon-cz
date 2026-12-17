use photon_painter_engine_core::{CommandInvocation, Result, Session};
use serde_json::{Value, json};

use super::{boot, new_doc_with_blocks, unreachable_err};
use crate::PainterDocumentSlot;

fn invoke(session: &mut Session, id: &str, params: Value) -> Result<Value> {
    session.execute(CommandInvocation::new(id, params)).map(|out| out.data)
}

#[test]
fn magnetic_trace_snaps_to_sobel_edge_across_cached_blocks() -> Result<()> {
    let mut session = boot();
    invoke(&mut session, "painter.doc.new", json!({ "width": 64, "height": 200 }))?;
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(unreachable_err)?;
    let layer_id = doc.active_layer_id.ok_or_else(unreachable_err)?;
    let surface = doc.raster_surface_mut(layer_id).map_err(photon_painter_engine_core::EngineError::Failed)?;
    for y in 0..200 {
        for x in 0..32 {
            surface.write_pixel(x, y, [0, 0, 0, 255]);
        }
    }
    doc.touch();
    let from = [37.0, 16.0];
    let to = [37.0, 185.0];
    let traced = invoke(&mut session, "painter.select.magnetic.trace", json!({ "from": from, "to": to }))?;
    assert!(traced["points"].as_array().is_some_and(|points| {
        points.iter().any(|point| point[0].as_f64().is_some_and(|x| (x - 32.0).abs() < 0.6))
    }));
    let straight =
        invoke(&mut session, "painter.select.magnetic.trace", json!({ "from": from, "to": to, "straight": true }))?;
    assert_eq!(straight["points"], json!([from, to]));
    Ok(())
}

#[test]
fn color_range_samples_exclusions_localization_and_inversion() -> Result<()> {
    let mut session = boot();
    new_doc_with_blocks(&mut session)?;
    let mut params = json!({ "samples": [[220, 20, 20], [255, 255, 255]], "exclude_samples": [[255, 255, 255]],
        "fuzziness": 0, "op": "replace" });
    let selected = |session: &Session, x, y| -> Result<u8> {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert!(!doc.dirty);
        Ok(doc.selection.as_ref().map_or(0, |mask| mask.byte_at(x, y)))
    };
    invoke(&mut session, "painter.select.colorRange", params.clone())?;
    assert_eq!(selected(&session, 12, 12)?, 255);
    assert_eq!(selected(&session, 35, 12)?, 0);
    assert_eq!(selected(&session, 44, 12)?, 255);

    params["localized"] = json!(true);
    params["range_px"] = json!(10);
    params["sample_points"] = json!([[12.5, 12.5]]);
    invoke(&mut session, "painter.select.colorRange", params.clone())?;
    assert_eq!(selected(&session, 12, 12)?, 255);
    assert_eq!(selected(&session, 44, 12)?, 0);
    params["invert"] = json!(true);
    invoke(&mut session, "painter.select.colorRange", params)?;
    assert_eq!(selected(&session, 12, 12)?, 0);
    assert_eq!(selected(&session, 44, 12)?, 255);
    Ok(())
}

#[test]
fn tone_and_skin_presets_produce_grayscale_preview() -> Result<()> {
    let mut session = boot();
    invoke(&mut session, "painter.doc.new", json!({ "width": 3, "height": 1 }))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(unreachable_err)?;
    let id = doc.active_layer_id.ok_or_else(unreachable_err)?;
    let surface = doc.raster_surface_mut(id).map_err(photon_painter_engine_core::EngineError::Failed)?;
    surface.write_pixel(0, 0, [0, 0, 0, 255]);
    surface.write_pixel(2, 0, [200, 140, 100, 255]);
    for (preset, expected) in [("highlights", 1), ("shadows", 0), ("skin_tones", 2)] {
        let preview =
            invoke(&mut session, "painter.select.colorRange.preview", json!({ "preset": preset, "fuzziness": 0 }))?;
        let mask = preview["mask"].as_array().ok_or_else(unreachable_err)?;
        assert_eq!(mask[expected], 255, "{preset}");
        assert_eq!(mask[(expected + 1) % 3], 0, "{preset}");
    }
    Ok(())
}

#[test]
fn selection_brush_fills_closed_paths_and_subtracts_without_dirtying_pixels() -> Result<()> {
    let mut session = boot();
    invoke(&mut session, "painter.doc.new", json!({ "width": 120, "height": 100 }))?;
    let closed = invoke(
        &mut session,
        "painter.select.brush",
        json!({
            "points": [[15, 15], [85, 15], [85, 75], [15, 75], [15, 15]], "size": 5, "op": "add"
        }),
    )?;
    assert_eq!(closed["closed"], true);
    let at = |session: &Session, x, y| -> Result<u8> {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert!(!doc.dirty);
        Ok(doc.selection.as_ref().map_or(0, |mask| mask.byte_at(x, y)))
    };
    assert_eq!(at(&session, 48, 48)?, 255);
    assert_eq!(at(&session, 92, 48)?, 0);
    invoke(&mut session, "painter.select.brush", json!({ "points": [[48, 48]], "size": 16, "op": "subtract" }))?;
    assert_eq!(at(&session, 48, 48)?, 0);
    assert_eq!(at(&session, 32, 48)?, 255);
    session.undo()?;
    assert_eq!(at(&session, 48, 48)?, 255);
    Ok(())
}

#[test]
fn rectangle_point_and_subject_preserve_a_textured_foreground() -> Result<()> {
    let mut session = boot();
    invoke(&mut session, "painter.doc.new", json!({ "width": 96, "height": 80 }))?;
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(unreachable_err)?;
    let id = doc.active_layer_id.ok_or_else(unreachable_err)?;
    let surface = doc.raster_surface_mut(id).map_err(photon_painter_engine_core::EngineError::Failed)?;
    let foreground = |x: i32, y: i32| (x - 49).pow(2) + (y - 39).pow(2) <= 20 * 20;
    for y in 0..80 {
        for x in 0..96 {
            let noise = ((23 * x + 17 * y) % 27) as u8;
            let color =
                if foreground(x, y) { [212 + noise, 49 + noise, 27, 255] } else { [29, 63 + noise, 119 + noise, 255] };
            surface.write_pixel(x, y, color);
        }
    }
    for (id, args) in [
        ("painter.select.object", json!({ "mode": "rect", "x0": 22, "y0": 14, "x1": 77, "y1": 66, "hard_edge": true })),
        ("painter.select.object", json!({ "mode": "point", "x": 49, "y": 39 })),
        ("painter.select.subject", json!({})),
    ] {
        invoke(&mut session, id, args)?;
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let selection = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        let mut intersection = 0;
        let mut union = 0;
        for y in 0..80 {
            for x in 0..96 {
                let truth = foreground(x, y);
                let got = selection.byte_at(x, y) >= 128;
                intersection += u32::from(got && truth);
                union += u32::from(got || truth);
            }
        }
        assert!(f64::from(intersection) / f64::from(union) >= 0.91, "{id}: {intersection}/{union}");
    }
    Ok(())
}
