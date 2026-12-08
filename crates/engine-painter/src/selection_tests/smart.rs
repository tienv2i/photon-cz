use photon_cz_engine_core::{CommandInvocation, Result, Session};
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
    let surface = doc.raster_surface_mut(layer_id).map_err(photon_cz_engine_core::EngineError::Failed)?;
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
    let surface = doc.raster_surface_mut(id).map_err(photon_cz_engine_core::EngineError::Failed)?;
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
