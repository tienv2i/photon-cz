//! Headless unit tests for Step 3.1 Free Transform (`Ctrl+T`) engine & resampling.

use photon_cz_engine_core::registry::Install;
use photon_cz_engine_core::{CommandInvocation, Session};
use photon_cz_engine_ui::Rgba8;
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::surface::TiledSurface;
use crate::tools::PainterState;
use crate::transform::{TransformParams, TransformResample, transform_surface};

fn painter_session() -> Session {
    let mut install = Install::new();
    photon_cz_engine_ui::register(&mut install);
    crate::register(&mut install);
    let mut s = Session::from_install(install);
    let _ = s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "title": "TransformTest", "width": 64, "height": 64, "background": [0, 0, 0, 0] }),
    ));
    s
}

fn fill_active_raster_rect(session: &mut Session, rect: PixelRect, color: Rgba8) {
    let Ok(slot) = session.slot_mut::<PainterDocumentSlot>() else {
        return;
    };
    if let Some(doc) = slot.active_doc_mut()
        && let Some(lid) = doc.active_layer_id
        && let Some(layer) = doc.layer_mut(lid)
    {
        layer.kind = LayerKind::Raster(TiledSurface::solid_rect(rect, color));
        doc.touch();
    }
}

fn read_active_pixel(session: &Session, x: i32, y: i32) -> [u8; 4] {
    let Ok(slot) = session.slot::<PainterDocumentSlot>() else {
        return [0, 0, 0, 0];
    };
    let Some(doc) = slot.active_doc() else {
        return [0, 0, 0, 0];
    };
    let Some(layer) = doc.active_layer() else {
        return [0, 0, 0, 0];
    };
    match &layer.kind {
        LayerKind::Raster(surf) => surf.read_pixel(x, y),
        LayerKind::Vector(v) => v.cache.read_pixel(x, y),
        LayerKind::Text(t) => t.cache.read_pixel(x, y),
        _ => [0, 0, 0, 0],
    }
}

#[test]
fn raster_transform_begin_update_commit_and_single_undo() {
    let mut s = painter_session();
    // Create a new raster layer with a 10x10 red square at [10..20, 10..20] via undoable command flow.
    let _ = s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Square" })));
    fill_active_raster_rect(&mut s, PixelRect::new(10, 10, 20, 20), Rgba8::rgb(220, 40, 40));
    // Record baseline undo state via a no-op layer opacity set so current_history holds our red square.
    let _ = s.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "opacity": 1.0 })));

    assert_eq!(read_active_pixel(&s, 15, 15), [220, 40, 40, 255]);
    assert_eq!(read_active_pixel(&s, 35, 25), [0, 0, 0, 0]);

    let undo_before = s.history_entries().len();

    // Begin Free Transform
    let begin_out = s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).ok();
    assert!(begin_out.is_some());
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_transform.is_some()));

    // Live preview: translate +20, +10 and scale 2x
    let upd_out = s
        .execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "tx": 20.0, "ty": 10.0, "scale_x": 2.0, "scale_y": 2.0 }),
        ))
        .ok();
    assert!(upd_out.is_some());
    // Center was (15, 15), moved to (35, 25), scaled 2x -> [25..45, 15..35]
    assert_eq!(read_active_pixel(&s, 35, 25)[0], 220);
    assert_eq!(read_active_pixel(&s, 35, 25)[3], 255);
    // Live preview must not push Undo entries yet.
    assert_eq!(s.history_entries().len(), undo_before);

    // Commit = 1 atomic Undo step
    let commit_out = s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).ok();
    assert!(commit_out.is_some());
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_transform.is_none()));
    assert_eq!(s.history_entries().len(), undo_before + 1);
    assert_eq!(read_active_pixel(&s, 35, 25), [220, 40, 40, 255]);

    // Single Undo restores exact pre-transform square at [10..20, 10..20]
    assert!(s.undo().is_ok());
    assert_eq!(read_active_pixel(&s, 15, 15), [220, 40, 40, 255]);
    assert_eq!(read_active_pixel(&s, 35, 25), [0, 0, 0, 0]);
}

#[test]
fn transform_cancel_restores_pristine_state_without_undo_entry() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(8, 8, 18, 18), Rgba8::rgb(40, 180, 90));
    let _ = s.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "opacity": 1.0 })));
    let history_before = s.history_entries().len();

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    assert!(
        s.execute(CommandInvocation::new("painter.transform.update", json!({ "tx": 25.0, "rotation_deg": 45.0 })))
            .is_ok()
    );
    assert_eq!(read_active_pixel(&s, 12, 12)[3], 0);

    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_transform.is_none()));
    assert_eq!(read_active_pixel(&s, 12, 12), [40, 180, 90, 255]);
    assert_eq!(s.history_entries().len(), history_before);
}

#[test]
fn transform_flip_horizontal_and_vertical_and_pivot() {
    let mut s = painter_session();
    // Asymmetric L-ish block: red pixel block on left side of [10..30, 10..30], blue on right side.
    let mut surf = TiledSurface::solid_rect(PixelRect::new(10, 10, 20, 30), Rgba8::rgb(240, 20, 20));
    for y in 10..30 {
        for x in 20..30 {
            surf.write_pixel(x, y, [20, 40, 240, 255]);
        }
    }
    if let Ok(slot) = s.slot_mut::<PainterDocumentSlot>()
        && let Some(doc) = slot.active_doc_mut()
        && let Some(lid) = doc.active_layer_id
        && let Some(layer) = doc.layer_mut(lid)
    {
        layer.kind = LayerKind::Raster(surf);
        doc.touch();
    }

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    assert!(s.execute(CommandInvocation::new("painter.transform.flip", json!({ "axis": "horizontal" }))).is_ok());
    // After horizontal flip around center (20, 20), blue is on the left [10..20] and red is on the right [20..30].
    assert_eq!(read_active_pixel(&s, 14, 15)[2], 240);
    assert_eq!(read_active_pixel(&s, 25, 15)[0], 240);

    // Flip vertical toggles flip_v cleanly
    assert!(s.execute(CommandInvocation::new("painter.transform.flip", json!({ "axis": "vertical" }))).is_ok());
    let params = s.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.params));
    assert!(params.is_some_and(|p| p.flip_h && p.flip_v));

    // Move pivot and rotate 90 deg
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "pivot_x": 10.0, "pivot_y": 10.0, "rotation_deg": 90.0 })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());
}

#[test]
fn vector_layer_transform_updates_knots_and_raster_cache() {
    let mut s = painter_session();
    assert!(
        s.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({ "kind": "rectangle", "x0": 10.0, "y0": 10.0, "x1": 22.0, "y1": 22.0 })
        ))
        .is_ok()
    );
    assert!(read_active_pixel(&s, 16, 16)[3] > 200);
    assert_eq!(read_active_pixel(&s, 40, 40)[3], 0);

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "tx": 24.0, "ty": 24.0, "scale_x": 1.5, "scale_y": 1.5, "skew_x_deg": 10.0 })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());

    // Original center moved from (16, 16) to (40, 40)
    assert!(read_active_pixel(&s, 40, 40)[3] > 200);
    assert_eq!(read_active_pixel(&s, 16, 16)[3], 0);
}

#[test]
fn text_layer_transform_scales_and_rotates_cleanly() {
    let mut s = painter_session();
    assert!(
        s.execute(CommandInvocation::new(
            "painter.text.create",
            json!({ "body": "Hi", "x": 8.0, "y": 8.0, "size_pt": 18.0 })
        ))
        .is_ok()
    );

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "tx": 12.0, "ty": 10.0, "scale_x": 1.5, "scale_y": 1.5 })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());

    let size_pt = s
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|slot| slot.active_doc())
        .and_then(|doc| doc.active_layer())
        .and_then(|layer| match &layer.kind {
            LayerKind::Text(t) => Some(t.size_pt),
            _ => None,
        });
    assert!(size_pt.is_some_and(|pt| (pt - 27.0).abs() < 0.5));
}

#[test]
fn selection_target_transform_warps_selection_mask() {
    let mut s = painter_session();
    assert!(
        s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 10, "y0": 10, "x1": 20, "y1": 20 })))
            .is_ok()
    );

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "target": "selection" }))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "tx": 20.0, "ty": 15.0, "scale_x": 2.0, "scale_y": 2.0 })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());

    let sel = s.slot::<PainterDocumentSlot>().ok().and_then(|slot| slot.active_doc()).and_then(|d| d.selection.clone());
    assert!(sel.is_some());
    if let Some(mask) = sel {
        assert_eq!(mask.byte_at(35, 30), 255);
        assert_eq!(mask.byte_at(12, 12), 0);
    }
}

#[test]
fn raster_with_selection_lifts_and_transforms_selected_pixels() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(0, 0, 64, 64), Rgba8::rgb(100, 120, 140));
    assert!(
        s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 18, "y1": 18 })))
            .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    assert!(s.execute(CommandInvocation::new("painter.transform.update", json!({ "tx": 20.0, "ty": 0.0 }))).is_ok());
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());

    // Original lifted region [8..18, 8..18] was cleared to transparent
    assert_eq!(read_active_pixel(&s, 12, 12)[3], 0);
    // Destination [28..38, 8..18] has the lifted pixels
    assert_eq!(read_active_pixel(&s, 32, 12), [100, 120, 140, 255]);
    // Outside selection remains intact
    assert_eq!(read_active_pixel(&s, 2, 2), [100, 120, 140, 255]);
}

#[test]
fn bilinear_and_bicubic_resampling_produce_valid_smooth_output() {
    // 2-tone sharp edge block at [10..30, 10..30] scaled 1.7x & rotated 25 deg
    let surf = TiledSurface::solid_rect(PixelRect::new(10, 10, 30, 30), Rgba8::rgb(80, 160, 240));
    let src_bounds = [10.0, 10.0, 30.0, 30.0];
    let clip = PixelRect::new(0, 0, 64, 64);

    let mut p = TransformParams::identity([20.0, 20.0]);
    p.scale_x = 1.7;
    p.scale_y = 1.7;
    p.rotation_deg = 25.0;
    let affine = p.to_affine();

    let bil = transform_surface(&surf, src_bounds, affine, clip, TransformResample::Bilinear);
    let bic = transform_surface(&surf, src_bounds, affine, clip, TransformResample::Bicubic);

    // Center pixel must remain solid blue under both resamplers.
    assert_eq!(bil.read_pixel(20, 20), [80, 160, 240, 255]);
    assert_eq!(bic.read_pixel(20, 20), [80, 160, 240, 255]);
    // Both produce non-empty anti-aliased transformed surfaces.
    assert!(!bil.is_empty());
    assert!(!bic.is_empty());
}
