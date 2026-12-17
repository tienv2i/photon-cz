//! Unit & headless integration tests for Step 4.1-4.3:
//! Stroke Stabilizer, Brush Dynamics & Elliptical Dabs, and Symmetry Painting.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelSize;
use crate::paint::{ActiveStrokeSession, BrushParams, StrokePoint};
use crate::stabilizer::StrokeStabilizer;
use crate::surface::TiledSurface;
use crate::symmetry::{SymmetryMode, symmetry_axis_segments_uv, transform_dab};
use crate::tools::{PainterState, PainterTool};

fn new_painter_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    let mut session = Session::from_install(install);
    let _ = session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 128, "height": 128, "bg": "transparent" }),
    ));
    session
}

#[test]
fn stabilizer_zero_smoothing_passes_through_without_catch_up() {
    let mut stab = StrokeStabilizer::new(0.0, true);
    let p0 = StrokePoint::from_mouse(10.0, 20.0);
    let p1 = StrokePoint::from_mouse(50.0, 80.0);
    assert_eq!(stab.push(p0), vec![p0]);
    assert_eq!(stab.push(p1), vec![p1]);
    assert!(stab.finish().is_empty());
}

#[test]
fn stabilizer_smooths_lag_and_catches_up_on_finish() {
    let mut with_catch_up = StrokeStabilizer::new(80.0, true);
    let mut without_catch_up = StrokeStabilizer::new(80.0, false);

    let start = StrokePoint::from_mouse(10.0, 10.0);
    let end = StrokePoint::from_mouse(110.0, 10.0);

    let out0 = with_catch_up.push(start);
    assert_eq!(out0.len(), 1);
    assert!((out0[0].x - 10.0).abs() < 1e-6);

    let out1 = with_catch_up.push(end);
    assert_eq!(out1.len(), 1);
    assert!(out1[0].x > 10.0 && out1[0].x < 60.0, "expected smoothed lag, got {}", out1[0].x);

    let tail = with_catch_up.finish();
    assert_eq!(tail.len(), 1);
    assert!((tail[0].x - 110.0).abs() < 1e-6);

    let _ = without_catch_up.push(start);
    let _ = without_catch_up.push(end);
    assert!(without_catch_up.finish().is_empty());
}

#[test]
fn active_stroke_stabilizer_catch_up_paints_final_endpoint() {
    let size = PixelSize { width: 128, height: 64 };
    let params = BrushParams {
        size: 10.0,
        hardness: 1.0,
        opacity: 1.0,
        flow: 1.0,
        spacing: 0.25,
        color: Rgba8::rgb(200, 60, 40),
        smoothing: 90.0,
        catch_up: true,
        ..BrushParams::default()
    };
    let mut surf = TiledSurface::empty();
    let mut stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, size, None);
    let _ = stroke.push_points(&[StrokePoint::from_mouse(16.0, 32.0), StrokePoint::from_mouse(100.0, 32.0)], &mut surf);
    assert_eq!(surf.read_pixel(100, 32)[3], 0, "high smoothing should lag before stroke end");

    let tail_dirty = stroke.finish(&mut surf);
    assert!(!tail_dirty.is_empty());
    assert_eq!(surf.read_pixel(100, 32), [200, 60, 40, 255]);
}

#[test]
fn brush_dynamics_seed_is_deterministic_and_varies_with_different_seed() {
    let size = PixelSize { width: 128, height: 128 };
    let pts = [
        StrokePoint::from_mouse(20.0, 64.0),
        StrokePoint::from_mouse(64.0, 64.0),
        StrokePoint::from_mouse(108.0, 64.0),
    ];
    let make_params = |seed: u64| BrushParams {
        size: 20.0,
        hardness: 1.0,
        opacity: 1.0,
        flow: 0.7,
        spacing: 0.35,
        color: Rgba8::rgb(40, 120, 220),
        roundness: 0.4,
        angle_deg: 25.0,
        scatter: 60.0,
        size_jitter: 50.0,
        opacity_jitter: 40.0,
        angle_jitter: 70.0,
        seed,
        ..BrushParams::default()
    };

    let run = |seed: u64| {
        let mut surf = TiledSurface::empty();
        let mut s = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, make_params(seed), size, None);
        let _ = s.push_points(&pts, &mut surf);
        surf
    };

    let surf_a1 = run(42);
    let surf_a2 = run(42);
    let surf_b = run(1337);

    assert_eq!(surf_a1, surf_a2, "same PRNG seed must produce identical pixels");
    assert_ne!(surf_a1, surf_b, "different PRNG seeds with jitter/scatter must diverge");
}

#[test]
fn elliptical_rotated_dab_respects_roundness_and_angle() {
    let size = PixelSize { width: 128, height: 128 };
    let base = BrushParams {
        size: 40.0,
        hardness: 1.0,
        opacity: 1.0,
        flow: 1.0,
        spacing: 0.5,
        color: Rgba8::rgb(255, 80, 0),
        roundness: 0.25,
        ..BrushParams::default()
    };

    // 0 degrees: major axis along X (radius 20), minor axis along Y (radius 5).
    let mut horiz = TiledSurface::empty();
    let mut s0 =
        ActiveStrokeSession::begin(1, 1, PainterTool::Brush, BrushParams { angle_deg: 0.0, ..base }, size, None);
    let _ = s0.push_points(&[StrokePoint::from_mouse(64.0, 64.0)], &mut horiz);
    assert_eq!(horiz.read_pixel(78, 64)[3], 255, "point along major X axis must be painted");
    assert_eq!(horiz.read_pixel(64, 78)[3], 0, "point beyond minor Y axis must stay unpainted");

    // 90 degrees: major axis along Y (radius 20), minor axis along X (radius 5).
    let mut vert = TiledSurface::empty();
    let mut s90 =
        ActiveStrokeSession::begin(1, 1, PainterTool::Brush, BrushParams { angle_deg: 90.0, ..base }, size, None);
    let _ = s90.push_points(&[StrokePoint::from_mouse(64.0, 64.0)], &mut vert);
    assert_eq!(vert.read_pixel(64, 78)[3], 255, "point along rotated major Y axis must be painted");
    assert_eq!(vert.read_pixel(78, 64)[3], 0, "point beyond rotated minor X axis must stay unpainted");
}

#[test]
fn symmetry_transform_dab_and_axis_overlay_counts() {
    let center = [64.0, 64.0];
    let size = PixelSize { width: 128, height: 128 };

    assert_eq!(transform_dab(SymmetryMode::Off, center, 20.0, 30.0, 15.0).len(), 1);
    assert_eq!(symmetry_axis_segments_uv(SymmetryMode::Off, center, size).len(), 0);

    let v = transform_dab(SymmetryMode::Vertical, center, 20.0, 30.0, 15.0);
    assert_eq!(v.len(), 2);
    assert!((v[1].x - 108.0).abs() < 1e-6 && (v[1].y - 30.0).abs() < 1e-6);
    assert_eq!(symmetry_axis_segments_uv(SymmetryMode::Vertical, center, size).len(), 1);

    let h = transform_dab(SymmetryMode::Horizontal, center, 20.0, 30.0, 15.0);
    assert_eq!(h.len(), 2);
    assert!((h[1].x - 20.0).abs() < 1e-6 && (h[1].y - 98.0).abs() < 1e-6);
    assert_eq!(symmetry_axis_segments_uv(SymmetryMode::Horizontal, center, size).len(), 1);

    let dual = transform_dab(SymmetryMode::DualAxes, center, 20.0, 30.0, 15.0);
    assert_eq!(dual.len(), 4);
    assert_eq!(symmetry_axis_segments_uv(SymmetryMode::DualAxes, center, size).len(), 2);

    let radial = transform_dab(SymmetryMode::Radial { segments: 6 }, center, 94.0, 64.0, 0.0);
    assert_eq!(radial.len(), 6);
    assert!((radial[3].x - 34.0).abs() < 1e-5 && (radial[3].y - 64.0).abs() < 1e-5);
    assert_eq!(symmetry_axis_segments_uv(SymmetryMode::Radial { segments: 6 }, center, size).len(), 6);
}

#[test]
fn symmetry_stroke_paints_mirrored_and_radial_pixels() {
    let size = PixelSize { width: 128, height: 128 };
    let center = [64.0, 64.0];
    let params = BrushParams {
        size: 10.0,
        hardness: 1.0,
        opacity: 1.0,
        flow: 1.0,
        color: Rgba8::rgb(20, 210, 140),
        ..BrushParams::default()
    };

    // DualAxes paints all 4 mirrored corners for a single dab at (24, 34).
    let mut dual_surf = TiledSurface::empty();
    let mut dual = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, size, None)
        .with_symmetry(SymmetryMode::DualAxes, center);
    let _ = dual.push_points(&[StrokePoint::from_mouse(24.0, 34.0)], &mut dual_surf);
    assert_eq!(dual.dab_count, 4);
    for (x, y) in [(24, 34), (104, 34), (24, 94), (104, 94)] {
        assert_eq!(dual_surf.read_pixel(x, y), [20, 210, 140, 255], "expected painted pixel at ({x}, {y})");
    }

    // Radial 4-segment paints at 0°, 90°, 180°, 270° around (64, 64).
    let mut rad_surf = TiledSurface::empty();
    let mut rad = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, size, None)
        .with_symmetry(SymmetryMode::Radial { segments: 4 }, center);
    let _ = rad.push_points(&[StrokePoint::from_mouse(94.0, 64.0)], &mut rad_surf);
    assert_eq!(rad.dab_count, 4);
    for (x, y) in [(94, 64), (64, 94), (34, 64), (64, 34)] {
        assert_eq!(rad_surf.read_pixel(x, y), [20, 210, 140, 255], "expected radial pixel at ({x}, {y})");
    }
}

#[test]
fn engine_commands_configure_brush_dynamics_and_symmetry_end_to_end() {
    let mut session = new_painter_session();

    let res = session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({
            "size": 14.0,
            "hardness": 100.0,
            "smoothing": 65.0,
            "catch_up": true,
            "angle_deg": 45.0,
            "roundness": 0.5,
            "scatter": 12.0,
            "size_jitter": 20.0,
            "opacity_jitter": 15.0,
            "angle_jitter": 30.0
        }),
    ));
    assert!(res.is_ok(), "painter.brush.set failed: {res:?}");

    if let Ok(ws) = session.slot::<PainterState>() {
        assert!((ws.brush_smoothing - 65.0).abs() < 1e-4);
        assert!(ws.brush_catch_up);
        assert!((ws.brush_angle_deg - 45.0).abs() < 1e-4);
        assert!((ws.brush_roundness - 0.5).abs() < 1e-4);
        assert!((ws.brush_scatter - 12.0).abs() < 1e-4);
        assert!((ws.brush_size_jitter - 20.0).abs() < 1e-4);
        assert!((ws.brush_opacity_jitter - 15.0).abs() < 1e-4);
        assert!((ws.brush_angle_jitter - 30.0).abs() < 1e-4);
    }

    let sym_res = session.execute(CommandInvocation::new("painter.symmetry.set", json!({ "mode": "vertical" })));
    assert!(sym_res.is_ok(), "painter.symmetry.set failed: {sym_res:?}");

    let stroke_res = session.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({
            "points": [{ "x": 20.0, "y": 64.0 }],
            "scatter": 0.0,
            "size_jitter": 0.0,
            "opacity_jitter": 0.0,
            "angle_jitter": 0.0,
            "roundness": 1.0,
            "color": [250, 30, 90, 255]
        }),
    ));
    assert!(stroke_res.is_ok(), "painter.stroke.apply failed: {stroke_res:?}");

    let docs = session.slot::<PainterDocumentSlot>();
    assert!(docs.is_ok());
    if let Ok(slot) = docs
        && let Some(doc) = slot.active_doc()
        && let Some(layer) = doc.active_layer()
        && let LayerKind::Raster(surf) = &layer.kind
    {
        assert_eq!(doc.symmetry_mode, SymmetryMode::Vertical);
        assert_eq!(surf.read_pixel(20, 64), [250, 30, 90, 255]);
        assert_eq!(surf.read_pixel(108, 64), [250, 30, 90, 255]);
    }
}

#[test]
fn multi_step_stroke_in_same_tile_preserves_earlier_dabs() {
    let mut session = new_painter_session();
    assert!(session.execute(CommandInvocation::new("painter.layer.add", json!({}))).is_ok());
    let params = json!({ "size": 12.0, "hardness": 1.0, "opacity": 1.0, "flow": 1.0, "color": [220, 40, 40, 255] });
    let mut begin = params.clone();
    begin["x"] = json!(20.0);
    begin["y"] = json!(20.0);
    assert!(session.execute(CommandInvocation::new("painter.stroke.begin", begin)).is_ok());
    assert!(session.execute(CommandInvocation::new("painter.stroke.move", json!({ "x": 60.0, "y": 20.0 }))).is_ok());
    assert!(session.execute(CommandInvocation::new("painter.stroke.move", json!({ "x": 100.0, "y": 20.0 }))).is_ok());
    assert!(session.execute(CommandInvocation::new("painter.stroke.end", json!({}))).is_ok());

    let docs = session.slot::<PainterDocumentSlot>();
    assert!(docs.is_ok());
    if let Ok(slot) = docs
        && let Some(doc) = slot.active_doc()
        && let Some(layer) = doc.active_layer()
        && let LayerKind::Raster(surf) = &layer.kind
    {
        // All three segments inside the same 256x256 tile must remain intact.
        assert_eq!(surf.read_pixel(20, 20), [220, 40, 40, 255]);
        assert_eq!(surf.read_pixel(60, 20), [220, 40, 40, 255]);
        assert_eq!(surf.read_pixel(100, 20), [220, 40, 40, 255]);
    }
}

#[test]
fn brush_blend_modes_behind_and_clear_work_headlessly() {
    let mut session = new_painter_session();
    assert!(session.execute(CommandInvocation::new("painter.layer.add", json!({}))).is_ok());
    // Paint opaque red circle at (24, 32).
    assert!(
        session
            .execute(CommandInvocation::new(
                "painter.stroke.apply",
                json!({
                    "points": [{ "x": 24.0, "y": 32.0 }],
                    "size": 16.0, "hardness": 1.0, "opacity": 1.0,
                    "color": [220, 20, 20, 255]
                }),
            ))
            .is_ok()
    );
    // Paint green Behind across (24, 32) -> (40, 32): red stays untouched, transparent (40, 32) becomes green.
    assert!(
        session
            .execute(CommandInvocation::new(
                "painter.stroke.apply",
                json!({
                    "points": [{ "x": 24.0, "y": 32.0 }, { "x": 40.0, "y": 32.0 }],
                    "size": 16.0, "hardness": 1.0, "opacity": 1.0,
                    "blend_mode": "behind",
                    "color": [20, 220, 20, 255]
                }),
            ))
            .is_ok()
    );
    if let Ok(slot) = session.slot::<PainterDocumentSlot>()
        && let Some(doc) = slot.active_doc()
        && let Some(layer) = doc.active_layer()
        && let LayerKind::Raster(surf) = &layer.kind
    {
        assert_eq!(surf.read_pixel(24, 32), [220, 20, 20, 255]);
        assert_eq!(surf.read_pixel(40, 32), [20, 220, 20, 255]);
    }
    // Paint Clear at (40, 32): erases green pixel back to transparent.
    assert!(
        session
            .execute(CommandInvocation::new(
                "painter.stroke.apply",
                json!({
                    "points": [{ "x": 40.0, "y": 32.0 }],
                    "size": 16.0, "hardness": 1.0, "opacity": 1.0,
                    "blend_mode": "clear"
                }),
            ))
            .is_ok()
    );
    if let Ok(slot) = session.slot::<PainterDocumentSlot>()
        && let Some(doc) = slot.active_doc()
        && let Some(layer) = doc.active_layer()
        && let LayerKind::Raster(surf) = &layer.kind
    {
        assert_eq!(surf.read_pixel(40, 32)[3], 0);
    }
}

#[test]
fn layer_mask_stroke_has_zero_per_dab_opacity_stacking() {
    let mut session = new_painter_session();
    assert!(session.execute(CommandInvocation::new("painter.mask.add", json!({ "mode": "reveal_all" }))).is_ok());
    // Paint 50% opacity black back and forth over (32, 32): coverage buffer must cap reduction at 50% (~128).
    assert!(
        session
            .execute(CommandInvocation::new(
                "painter.stroke.apply",
                json!({
                    "points": [
                        { "x": 20.0, "y": 32.0 },
                        { "x": 44.0, "y": 32.0 },
                        { "x": 20.0, "y": 32.0 }
                    ],
                    "size": 14.0, "hardness": 1.0, "opacity": 0.5, "flow": 1.0,
                    "color": [0, 0, 0, 255]
                }),
            ))
            .is_ok()
    );
    if let Ok(slot) = session.slot::<PainterDocumentSlot>()
        && let Some(doc) = slot.active_doc()
        && let Some(layer) = doc.active_layer()
        && let Some(mask) = layer.mask.as_ref()
    {
        let v = mask.raw_byte_at(32, 32);
        assert!((120..=136).contains(&v), "expected ~128 without opacity stacking, got {v}");
    }
}
