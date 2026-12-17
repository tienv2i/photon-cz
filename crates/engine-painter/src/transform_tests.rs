//! Headless unit tests for Step 3.1 Free Transform (`Ctrl+T`) engine & resampling.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::surface::TiledSurface;
use crate::tools::PainterState;
use crate::transform::{
    Homography, TransformAnchor, TransformMatrix, TransformMode, TransformParams, TransformResample, WarpMesh,
    WarpStyle, is_valid_convex_quad, transform_surface, transform_surface_matrix, transform_surface_warped,
};

fn painter_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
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

#[test]
fn nearest_resample_and_integer_translation_fast_path_stay_crisp() {
    let surf = TiledSurface::solid_rect(PixelRect::new(10, 10, 20, 20), Rgba8::rgb(200, 50, 90));
    let src_bounds = [10.0, 10.0, 20.0, 20.0];
    let clip = PixelRect::new(0, 0, 64, 64);

    // Pure integer translation uses O(tiles) translated fast-path
    let mut t = TransformParams::identity([15.0, 15.0]);
    t.tx = 12.0;
    t.ty = 8.0;
    let shifted = transform_surface(&surf, src_bounds, t.to_affine(), clip, TransformResample::Bilinear);
    assert_eq!(shifted.read_pixel(22, 18), [200, 50, 90, 255]);
    assert_eq!(shifted.read_pixel(21, 18), [0, 0, 0, 0]);

    // Nearest neighbor scaling keeps crisp unblended colors on boundaries
    let mut s = TransformParams::identity([15.0, 15.0]);
    s.scale_x = 2.0;
    s.scale_y = 2.0;
    let nearest = transform_surface(&surf, src_bounds, s.to_affine(), clip, TransformResample::Nearest);
    assert_eq!(nearest.read_pixel(5, 5), [200, 50, 90, 255]);
    assert_eq!(nearest.read_pixel(24, 24), [200, 50, 90, 255]);
    assert_eq!(nearest.read_pixel(4, 5), [0, 0, 0, 0]);
}

#[test]
fn homography_perspective_distort_and_affine_skew_fast_path() {
    let src_bounds = [10.0, 10.0, 30.0, 30.0];
    let surf = TiledSurface::solid_rect(PixelRect::new(10, 10, 30, 30), Rgba8::rgb(40, 200, 120));
    let clip = PixelRect::new(0, 0, 64, 64);

    // Symmetric parallelogram (Skew) resolves to Affine fast-path
    let mut skew = TransformParams::identity([20.0, 20.0]);
    skew.mode = TransformMode::Skew;
    skew.corner_offsets = [[4.0, 0.0], [4.0, 0.0], [0.0, 0.0], [0.0, 0.0]];
    assert!(matches!(skew.effective_matrix(src_bounds), Some(TransformMatrix::Affine(_))));

    // Asymmetric trapezoid (Perspective) uses Projective 3x3 Homography
    let mut persp = TransformParams::identity([20.0, 20.0]);
    persp.mode = TransformMode::Perspective;
    persp.corner_offsets = [[4.0, 0.0], [-4.0, 0.0], [4.0, 0.0], [-4.0, 0.0]];
    let mat = persp.effective_matrix(src_bounds);
    assert!(matches!(mat, Some(TransformMatrix::Projective(_))));
    if let Some(m) = mat {
        let warped = transform_surface_matrix(&surf, src_bounds, m, clip, TransformResample::Bilinear);
        // Center stays filled while top corners pinched inward
        assert_eq!(warped.read_pixel(20, 20), [40, 200, 120, 255]);
        assert_eq!(warped.read_pixel(11, 11), [0, 0, 0, 0]);
        assert_eq!(warped.read_pixel(8, 28), [40, 200, 120, 255]);
    }
}

#[test]
fn folded_concave_quad_rejected_safely_in_math_and_command() {
    // Bowtie / concave quads rejected
    let bowtie = [[0.0, 0.0], [20.0, 20.0], [20.0, 0.0], [0.0, 20.0]];
    let concave = [[0.0, 0.0], [20.0, 0.0], [5.0, 5.0], [0.0, 20.0]];
    assert!(!is_valid_convex_quad(bowtie));
    assert!(!is_valid_convex_quad(concave));
    assert!(Homography::from_rect_to_quad([0.0, 0.0, 20.0, 20.0], bowtie).is_none());
    assert!(Homography::from_rect_to_quad([0.0, 0.0, 20.0, 20.0], concave).is_none());

    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(10, 10, 30, 30), Rgba8::rgb(255, 80, 20));
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "mode": "distort" }))).is_ok());

    // Valid distort succeeds
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "corner_offsets": [[2.0, 2.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]] })
        ))
        .is_ok()
    );

    // Folded quad update is rejected without corrupting session state
    let bad = s.execute(CommandInvocation::new(
        "painter.transform.update",
        json!({ "corner_offsets": [[25.0, 25.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]] }),
    ));
    assert!(bad.is_err());
    let offsets =
        s.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.params.corner_offsets));
    assert_eq!(offsets, Some([[2.0, 2.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]));
}

#[test]
fn anchor_presets_link_scale_and_corner_handles_stay_consistent() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(10, 10, 30, 30), Rgba8::rgb(60, 120, 200));
    assert!(
        s.execute(CommandInvocation::new("painter.transform.begin", json!({ "link_scale": true, "mode": "distort" })))
            .is_ok()
    );

    // link_scale=true scales scale_y proportionally when only scale_x is sent
    assert!(s.execute(CommandInvocation::new("painter.transform.update", json!({ "scale_x": 1.5 }))).is_ok());
    let corners_before = s
        .slot::<PainterState>()
        .ok()
        .and_then(|ws| ws.active_transform.as_ref().map(|t| (t.params.scale_y, t.transformed_corners())));
    assert!(corners_before.is_some());
    let before_corners = if let Some((sy, c)) = corners_before {
        assert!((sy - 1.5).abs() < 1e-6);
        c
    } else {
        [[0.0; 2]; 4]
    };

    // Switching anchor to top_left preserves transformed corners (zero jump) and rotates around top_left
    assert!(s.execute(CommandInvocation::new("painter.transform.update", json!({ "anchor": "top_left" }))).is_ok());
    let after_anchor = s.slot::<PainterState>().ok().and_then(|ws| {
        ws.active_transform.as_ref().map(|t| (t.params.anchor, t.params.pivot, t.transformed_corners()))
    });
    assert!(after_anchor.is_some());
    if let Some((anchor, pivot, after_corners)) = after_anchor {
        assert_eq!(anchor, TransformAnchor::TopLeft);
        assert_eq!(pivot, [10.0, 10.0]);
        for (a, b) in before_corners.iter().zip(after_corners.iter()) {
            assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
        }
    }

    // Adding corner_offsets updates corners, handles, and rotation handle consistently
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "corner_offsets": [[0.0, 0.0], [6.0, 0.0], [0.0, 0.0], [0.0, 0.0]] })
        ))
        .is_ok()
    );
    let geom = s.slot::<PainterState>().ok().and_then(|ws| {
        ws.active_transform
            .as_ref()
            .map(|t| (t.transformed_corners(), t.transformed_handles(), t.rotation_handle_pos(10.0)))
    });
    if let Some((corners, handles, rot)) = geom {
        assert_eq!(handles[0], corners[0]);
        assert_eq!(handles[2], corners[1]);
        assert!((handles[1][0] - (corners[0][0] + corners[1][0]) * 0.5).abs() < 1e-6);
        assert!(rot[1] < handles[1][1]);
    }
}

#[test]
fn deferred_preview_skips_cpu_resample_until_flush_or_commit() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(10, 10, 20, 20), Rgba8::rgb(220, 40, 40));
    let _ = s.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "opacity": 1.0 })));

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    let rev0 = s.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.revision)).unwrap_or(0);

    // Preview update bumps revision and updates corners, but leaves pixels at original [10..20, 10..20]
    let preview_out = s.execute(CommandInvocation::new(
        "painter.transform.update",
        json!({ "tx": 25.0, "ty": 10.0, "preview": true }),
    ));
    assert!(preview_out.is_ok());
    let rev1 = s.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.revision)).unwrap_or(0);
    assert!(rev1 > rev0);
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_transform.as_ref().is_some_and(|t| t.deferred)));
    assert_eq!(read_active_pixel(&s, 15, 15), [220, 40, 40, 255]);
    assert_eq!(read_active_pixel(&s, 40, 25), [0, 0, 0, 0]);

    // Preview flip also stays deferred
    assert!(
        s.execute(CommandInvocation::new("painter.transform.flip", json!({ "axis": "horizontal", "preview": true })))
            .is_ok()
    );
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_transform.as_ref().is_some_and(|t| t.deferred)));

    // Commit flushes deferred transform to the document cleanly
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());
    assert_eq!(read_active_pixel(&s, 40, 25), [220, 40, 40, 255]);
    assert_eq!(read_active_pixel(&s, 15, 15), [0, 0, 0, 0]);

    // Begin + preview + cancel restores instantly
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    assert!(
        s.execute(CommandInvocation::new("painter.transform.update", json!({ "tx": -20.0, "preview": true }))).is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());
    assert_eq!(read_active_pixel(&s, 40, 25), [220, 40, 40, 255]);
}

#[test]
fn large_surface_bicubic_resample_perf_completes_quickly() {
    let surf = TiledSurface::solid_rect(PixelRect::new(64, 64, 832, 832), Rgba8::rgb(90, 150, 210));
    let src_bounds = [64.0, 64.0, 832.0, 832.0];
    let clip = PixelRect::new(0, 0, 1024, 1024);
    let mut p = TransformParams::identity([448.0, 448.0]);
    p.rotation_deg = 17.5;
    p.scale_x = 1.15;
    p.scale_y = 0.95;

    let start = std::time::Instant::now();
    let out = transform_surface(&surf, src_bounds, p.to_affine(), clip, TransformResample::Bicubic);
    let elapsed = start.elapsed();

    assert_eq!(out.read_pixel(448, 448), [90, 150, 210, 255]);
    assert!(elapsed.as_secs_f64() < 2.0, "bicubic resample took too long: {elapsed:?}");
}

#[test]
fn warp_mesh_identity_eval_and_presets() {
    let id = WarpMesh::identity();
    assert!(id.is_identity());
    for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let p = id.eval_uv(u, v);
            assert!((p[0] - u).abs() < 1e-12);
            assert!((p[1] - v).abs() < 1e-12);
        }
    }

    assert!(WarpMesh::preset(WarpStyle::Arc, 0.0).is_identity());

    let arc = WarpMesh::preset(WarpStyle::Arc, 50.0);
    assert!(!arc.is_identity());
    assert!(arc.eval_uv(0.5, 0.0)[1] < 0.0);
    assert!(arc.eval_uv(0.5, 1.0)[1] < 1.0);

    let bulge = WarpMesh::preset(WarpStyle::Bulge, 60.0);
    assert!(!bulge.is_identity());
    assert!(bulge.eval_uv(0.5, 0.0)[1] < 0.0);
    assert!(bulge.eval_uv(0.5, 1.0)[1] > 1.0);
    assert!((bulge.eval_uv(0.0, 0.0)[0]).abs() < 1e-12);
    assert!((bulge.eval_uv(1.0, 1.0)[1] - 1.0).abs() < 1e-12);

    let wave = WarpMesh::preset(WarpStyle::Wave, 40.0);
    assert!(!wave.is_identity());
    assert!((wave.eval_uv(0.5, 0.0)[1]).abs() < 1e-12);
    assert!(wave.eval_uv(0.25, 0.5)[1] > 0.5);
    assert!(wave.eval_uv(0.75, 0.5)[1] < 0.5);

    for style in [WarpStyle::Flag, WarpStyle::Inflate, WarpStyle::Twist, WarpStyle::Cylinder] {
        let m = WarpMesh::preset(style, 45.0);
        assert!(!m.is_identity());
        for [u, v] in m.points_uv {
            assert!(u.is_finite() && v.is_finite());
        }
    }
}

#[test]
fn warp_control_point_drag_composes_with_affine_and_resets() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(10, 10, 30, 30), Rgba8::rgb(80, 140, 220));
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "mode": "warp" }))).is_ok());

    let (is_id, grid_len) = s
        .slot::<PainterState>()
        .ok()
        .and_then(|ws| {
            ws.active_transform.as_ref().map(|t| (t.params.is_identity(), t.warp_display_mesh_grid(8).len()))
        })
        .unwrap_or((false, 0));
    assert!(is_id);
    assert_eq!(grid_len, 8);

    // Combine affine translate+scale with dragging interior control point #5 in document space
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({
                "tx": 10.0,
                "ty": 5.0,
                "scale_x": 1.5,
                "scale_y": 1.5,
                "warp_point_idx": 5,
                "warp_point_doc": [45.0, 32.0],
                "preview": true
            })
        ))
        .is_ok()
    );
    let pt5 =
        s.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.warp_world_points()[5]));
    assert!(pt5.is_some_and(|p| (p[0] - 45.0).abs() < 1e-6 && (p[1] - 32.0).abs() < 1e-6));
    assert!(
        s.slot::<PainterState>()
            .ok()
            .and_then(|ws| ws.active_transform.as_ref().map(|t| t.params.has_warp()))
            .unwrap_or(false)
    );

    // Reset clears affine + warp mesh back to identity
    assert!(s.execute(CommandInvocation::new("painter.transform.update", json!({ "reset": true }))).is_ok());
    let reset_ok = s
        .slot::<PainterState>()
        .ok()
        .and_then(|ws| ws.active_transform.as_ref().map(|t| t.params.is_identity() && !t.params.has_warp()))
        .unwrap_or(false);
    assert!(reset_ok);
}

#[test]
fn warp_preview_commit_cancel_and_raster_pixels() {
    let mut s = painter_session();
    let _ = s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "WarpRect" })));
    fill_active_raster_rect(&mut s, PixelRect::new(16, 16, 48, 48), Rgba8::rgb(210, 70, 50));
    let _ = s.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "opacity": 1.0 })));

    assert_eq!(read_active_pixel(&s, 32, 12)[3], 0);
    assert_eq!(read_active_pixel(&s, 32, 32), [210, 70, 50, 255]);

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "mode": "warp" }))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "warp_style": "bulge", "warp_bend": 60.0, "preview": true })
        ))
        .is_ok()
    );
    // Deferred preview does not touch raster pixels until commit
    assert_eq!(read_active_pixel(&s, 32, 12)[3], 0);

    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());
    // Positive Bulge inflates top edge upward past y=12 while keeping center solid
    assert!(read_active_pixel(&s, 32, 12)[3] > 200);
    assert_eq!(read_active_pixel(&s, 32, 32), [210, 70, 50, 255]);

    // Single Undo restores original flat rectangle
    assert!(s.undo().is_ok());
    assert_eq!(read_active_pixel(&s, 32, 12)[3], 0);

    // Preview + cancel leaves pixels untouched
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.begin",
            json!({ "mode": "warp", "warp_style": "arc", "warp_bend": 50.0 })
        ))
        .is_ok()
    );
    assert!(
        s.execute(CommandInvocation::new("painter.transform.update", json!({ "warp_bend": 75.0, "preview": true })))
            .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());
    assert_eq!(read_active_pixel(&s, 32, 12)[3], 0);
    assert_eq!(read_active_pixel(&s, 32, 32), [210, 70, 50, 255]);
}

#[test]
fn warp_vector_selection_and_resamplers_produce_clean_output() {
    // 1. Vector rectangle warped with Bulge curves its top edge upward
    let mut s = painter_session();
    assert!(
        s.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({ "kind": "rectangle", "x0": 16.0, "y0": 16.0, "x1": 48.0, "y1": 48.0 })
        ))
        .is_ok()
    );
    assert_eq!(read_active_pixel(&s, 32, 11)[3], 0);
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "mode": "warp" }))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "warp_style": "bulge", "warp_bend": 60.0 })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());
    assert!(read_active_pixel(&s, 32, 11)[3] > 200);
    assert!(read_active_pixel(&s, 32, 32)[3] > 200);

    // 2. Selection mask warped with Bulge expands into top region
    assert!(
        s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 16, "y0": 16, "x1": 48, "y1": 48 })))
            .is_ok()
    );
    assert!(
        s.execute(CommandInvocation::new("painter.transform.begin", json!({ "target": "selection", "mode": "warp" })))
            .is_ok()
    );
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "warp_style": "bulge", "warp_bend": 60.0 })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());
    let sel = s.slot::<PainterDocumentSlot>().ok().and_then(|slot| slot.active_doc()).and_then(|d| d.selection.clone());
    assert!(sel.is_some_and(|m| m.byte_at(32, 12) > 200 && m.byte_at(32, 32) == 255));

    // 3. Direct raster warp resamplers (Nearest, Bilinear, Bicubic) are crack-free and fast
    let surf = TiledSurface::solid_rect(PixelRect::new(32, 32, 288, 288), Rgba8::rgb(40, 190, 130));
    let src_bounds = [32.0, 32.0, 288.0, 288.0];
    let clip = PixelRect::new(0, 0, 320, 320);
    let warp = WarpMesh::preset(WarpStyle::Wave, 35.0);
    let mat = TransformMatrix::Affine(TransformParams::identity([160.0, 160.0]).to_affine());
    for resample in [TransformResample::Nearest, TransformResample::Bilinear, TransformResample::Bicubic] {
        let out = transform_surface_warped(&surf, src_bounds, mat, Some(&warp), clip, resample);
        assert_eq!(out.read_pixel(160, 160), [40, 190, 130, 255]);
    }
}

#[test]
fn transform_set_live_toggles_and_sets_explicit_state() {
    let mut s = painter_session();
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.transform_live_preview));

    // Toggle without explicit arg flips true -> false
    let toggled = s.execute(CommandInvocation::new("painter.transform.setLive", json!({}))).ok();
    assert_eq!(toggled.as_ref().and_then(|o| o.data["enabled"].as_bool()), Some(false));
    assert_eq!(s.slot::<PainterState>().ok().map(|ws| ws.transform_live_preview), Some(false));

    // Explicit true sets true
    let enabled = s.execute(CommandInvocation::new("painter.transform.setLive", json!({ "enabled": true }))).ok();
    assert_eq!(enabled.as_ref().and_then(|o| o.data["enabled"].as_bool()), Some(true));
    assert_eq!(s.slot::<PainterState>().ok().map(|ws| ws.transform_live_preview), Some(true));

    // Explicit false sets false
    let disabled = s.execute(CommandInvocation::new("painter.transform.setLive", json!({ "enabled": false }))).ok();
    assert_eq!(disabled.as_ref().and_then(|o| o.data["transform_live_preview"].as_bool()), Some(false));
    assert_eq!(s.slot::<PainterState>().ok().map(|ws| ws.transform_live_preview), Some(false));
}

#[test]
fn transform_last_applied_bounds_and_dirty_rect_on_flush_and_cancel() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(10, 10, 20, 20), Rgba8::rgb(220, 40, 40));

    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "resample": "bicubic" }))).is_ok());
    assert!(
        s.slot::<PainterState>()
            .ok()
            .and_then(|ws| ws.active_transform.as_ref().map(|t| t.last_applied_bounds))
            .flatten()
            .is_none()
    );

    // Deferred preview keeps last_applied_bounds as None
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "tx": 20.0, "ty": 10.0, "preview": true })
        ))
        .is_ok()
    );
    assert!(
        s.slot::<PainterState>()
            .ok()
            .and_then(|ws| ws.active_transform.as_ref().map(|t| t.last_applied_bounds))
            .flatten()
            .is_none()
    );

    // Flush (preview: false) records dirty rect covering old [10..20] U new [30..40, 20..30]
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "tx": 20.0, "ty": 10.0, "preview": false })
        ))
        .is_ok()
    );
    let (doc_id, rev1) = s
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|d| d.active_doc().map(|doc| (doc.id, doc.revision)))
        .unwrap_or((0, 0));
    let (dirty_doc1, dirty_rev1, dirty_rect1, applied1) = s
        .slot::<PainterState>()
        .ok()
        .map(|ws| {
            (
                ws.last_dirty_doc_id,
                ws.last_dirty_revision,
                ws.last_dirty_rect,
                ws.active_transform.as_ref().and_then(|t| t.last_applied_bounds),
            )
        })
        .unwrap_or((0, 0, None, None));
    assert_eq!(dirty_doc1, doc_id);
    assert_eq!(dirty_rev1, rev1);
    assert!(applied1.is_some_and(|r| r.contains_point(35, 25) && !r.contains_point(12, 12)));
    assert!(dirty_rect1.is_some_and(|r| r.contains_point(12, 12) && r.contains_point(35, 25)));

    // Second update uses previous last_applied_bounds ([30..40, 20..30]) union new ([40..50, 30..40]),
    // without re-dirtying original [10..20, 10..20].
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "tx": 30.0, "ty": 20.0, "preview": false, "interactive": true })
        ))
        .is_ok()
    );
    let rev2 = s.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.revision)).unwrap_or(0);
    let (dirty_rev2, dirty_rect2, applied2, resample_after) = s
        .slot::<PainterState>()
        .ok()
        .map(|ws| {
            (
                ws.last_dirty_revision,
                ws.last_dirty_rect,
                ws.active_transform.as_ref().and_then(|t| t.last_applied_bounds),
                ws.active_transform.as_ref().map(|t| t.params.resample),
            )
        })
        .unwrap_or((0, None, None, None));
    assert_eq!(dirty_rev2, rev2);
    assert_eq!(resample_after, Some(TransformResample::Bicubic));
    assert!(applied2.is_some_and(|r| r.contains_point(45, 35)));
    assert!(
        dirty_rect2.is_some_and(|r| r.contains_point(35, 25) && r.contains_point(45, 35) && !r.contains_point(10, 10))
    );

    // Cancel after applied flush records incremental dirty rect covering applied U pristine src_bounds
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());
    let rev3 = s.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.revision)).unwrap_or(0);
    let (dirty_doc3, dirty_rev3, dirty_rect3) = s
        .slot::<PainterState>()
        .ok()
        .map(|ws| (ws.last_dirty_doc_id, ws.last_dirty_revision, ws.last_dirty_rect))
        .unwrap_or((0, 0, None));
    assert_eq!(dirty_doc3, doc_id);
    assert_eq!(dirty_rev3, rev3);
    assert!(dirty_rect3.is_some_and(|r| r.contains_point(15, 15) && r.contains_point(45, 35)));
    assert_eq!(read_active_pixel(&s, 15, 15), [220, 40, 40, 255]);
    assert_eq!(read_active_pixel(&s, 45, 35), [0, 0, 0, 0]);

    // Cancel after preview-only (nothing applied) does not record dirty for cancel revision
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    assert!(
        s.execute(CommandInvocation::new("painter.transform.update", json!({ "tx": 15.0, "preview": true }))).is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());
    let rev4 = s.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.revision)).unwrap_or(0);
    assert_ne!(s.slot::<PainterState>().ok().map(|ws| ws.last_dirty_revision).unwrap_or(0), rev4);
}

#[test]
fn interactive_fallback_keeps_nearest_and_preserves_bicubic_for_release() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(10, 10, 20, 20), Rgba8::rgb(200, 50, 90));

    // Nearest stays Nearest during interactive drag (crisp unblended edge)
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "resample": "nearest" }))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "scale_x": 2.0, "scale_y": 2.0, "preview": false, "interactive": true })
        ))
        .is_ok()
    );
    assert_eq!(read_active_pixel(&s, 5, 5), [200, 50, 90, 255]);
    assert_eq!(read_active_pixel(&s, 4, 5), [0, 0, 0, 0]);
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());

    // Bicubic downgrades to Bilinear during interactive tick without overwriting params.resample,
    // then release (interactive unset) applies Bicubic cleanly.
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "resample": "bicubic" }))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "rotation_deg": 20.0, "scale_x": 1.5, "scale_y": 1.5, "preview": false, "interactive": true })
        ))
        .is_ok()
    );
    assert_eq!(
        s.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.params.resample)),
        Some(TransformResample::Bicubic)
    );
    assert_eq!(read_active_pixel(&s, 15, 15), [200, 50, 90, 255]);

    assert!(
        s.execute(CommandInvocation::new(
            "painter.transform.update",
            json!({ "rotation_deg": 20.0, "scale_x": 1.5, "scale_y": 1.5, "preview": false })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.commit", json!({}))).is_ok());
    assert_eq!(read_active_pixel(&s, 15, 15), [200, 50, 90, 255]);
}

#[test]
fn raster_selection_accessors_return_cleared_base_and_floating() {
    let mut s = painter_session();
    fill_active_raster_rect(&mut s, PixelRect::new(0, 0, 64, 64), Rgba8::rgb(100, 120, 140));

    // RasterLayer returns None for both accessors
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    let layer_accessors = s.slot::<PainterState>().ok().and_then(|ws| {
        ws.active_transform.as_ref().map(|t| (t.target.cleared_base().is_some(), t.target.floating().is_some()))
    });
    assert_eq!(layer_accessors, Some((false, false)));
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());

    // SelectionOnly returns None for both accessors
    assert!(
        s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 18, "y1": 18 })))
            .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({ "target": "selection" }))).is_ok());
    let sel_accessors = s.slot::<PainterState>().ok().and_then(|ws| {
        ws.active_transform.as_ref().map(|t| (t.target.cleared_base().is_some(), t.target.floating().is_some()))
    });
    assert_eq!(sel_accessors, Some((false, false)));
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());

    // RasterSelection returns populated cleared_base and floating surfaces
    assert!(s.execute(CommandInvocation::new("painter.transform.begin", json!({}))).is_ok());
    let pixels = s.slot::<PainterState>().ok().and_then(|ws| {
        let sess = ws.active_transform.as_ref()?;
        let cleared = sess.target.cleared_base()?;
        let floating = sess.target.floating()?;
        Some((
            cleared.read_pixel(12, 12),
            cleared.read_pixel(2, 2),
            floating.read_pixel(12, 12),
            floating.read_pixel(2, 2),
        ))
    });
    assert_eq!(pixels, Some(([0, 0, 0, 0], [100, 120, 140, 255], [100, 120, 140, 255], [0, 0, 0, 0])));
    assert!(s.execute(CommandInvocation::new("painter.transform.cancel", json!({}))).is_ok());
}
