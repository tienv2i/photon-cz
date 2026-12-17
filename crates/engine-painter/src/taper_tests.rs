//! Headless unit/integration tests for the 2-ended brush taper engine (`L2`).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelSize;
use crate::paint::{ActiveStrokeSession, BrushParams, StrokePoint};
use crate::surface::TiledSurface;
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

fn ink_params(taper_start: f32, taper_end: f32) -> BrushParams {
    BrushParams {
        size: 28.0,
        hardness: 1.0,
        opacity: 1.0,
        flow: 1.0,
        spacing: 0.04,
        color: Rgba8::rgb(10, 20, 30),
        taper_start,
        taper_end,
        ..BrushParams::default()
    }
}

fn thickness_at(surf: &TiledSurface, x: i32, cy: i32, half: i32) -> usize {
    (cy - half..cy + half).filter(|&y| surf.read_pixel(x, y)[3] >= 32).count()
}

fn dark_thickness_at(surf: &TiledSurface, x: i32, cy: i32, half: i32) -> usize {
    (cy - half..cy + half).filter(|&y| surf.read_pixel(x, y)[0] < 100).count()
}

#[test]
fn long_tapered_stroke_pinch_both_ends_below_middle_thickness() {
    let size = PixelSize { width: 320, height: 256 };
    let mut surf = TiledSurface::empty();
    let points: Vec<StrokePoint> =
        (0..=22).map(|i| StrokePoint::from_mouse(30.0 + f64::from(i) * 10.0, 128.0)).collect();
    let mut stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, ink_params(40.0, 40.0), size, None);
    let _ = stroke.push_points(&points, &mut surf);
    // Live stroke has no end taper yet, so the tail stays full width while drawing.
    let live_end = thickness_at(&surf, 245, 128, 24);
    let _ = stroke.finish(&mut surf);

    let start = thickness_at(&surf, 35, 128, 24);
    let middle = thickness_at(&surf, 140, 128, 24);
    let end = thickness_at(&surf, 245, 128, 24);
    assert!(start < middle, "start={start} must be thinner than middle={middle}");
    assert!(end < middle, "end={end} must be thinner than middle={middle}");
    assert!(end < live_end, "finish must apply end taper (live={live_end}, final={end})");
    assert!(middle >= 20, "middle must keep full brush diameter, got {middle}");
    assert_eq!(surf.read_pixel(10, 128), [0, 0, 0, 0], "nothing outside the stroke may be painted");
}

#[test]
fn shorter_than_combined_taper_stroke_is_smoothly_symmetric_and_finite() {
    let size = PixelSize { width: 160, height: 128 };
    let mut surf = TiledSurface::empty();
    let points: Vec<StrokePoint> =
        (0..=15).map(|i| StrokePoint::from_mouse(100.0 + f64::from(i) * 2.0, 64.0)).collect();
    let mut params = ink_params(40.0, 40.0);
    params.size = 14.0;
    let mut stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, size, None);
    let _ = stroke.push_points(&points, &mut surf);
    let _ = stroke.finish(&mut surf);

    for x in 100..=130 {
        assert!(stroke.coverage_at(x, 64).is_finite(), "non-finite coverage at x={x}");
    }
    let left = thickness_at(&surf, 101, 64, 14);
    let middle = thickness_at(&surf, 115, 64, 14);
    let right = thickness_at(&surf, 129, 64, 14);
    assert!(left < middle && right < middle, "both tips must pinch: {left}/{middle}/{right}");
    assert!(left.abs_diff(right) <= 2, "short stroke pinch must be symmetric: {left} vs {right}");
}

#[test]
fn taper_end_zero_fast_path_matches_plain_stroke_without_end_restamp() {
    let size = PixelSize { width: 128, height: 96 };
    let points = [StrokePoint::from_mouse(20.0, 48.0), StrokePoint::from_mouse(100.0, 48.0)];
    let mut plain = TiledSurface::empty();
    let mut plain_stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, ink_params(0.0, 0.0), size, None);
    let _ = plain_stroke.push_points(&points, &mut plain);
    assert!(plain_stroke.finish(&mut plain).is_empty());

    let mut fast = TiledSurface::empty();
    let mut fast_stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, ink_params(0.0, 0.0), size, None);
    let _ = fast_stroke.push_points(&points, &mut fast);
    let before: Vec<[u8; 4]> = (20..100).map(|x| fast.read_pixel(x, 48)).collect();
    assert!(fast_stroke.finish(&mut fast).is_empty());
    let after: Vec<[u8; 4]> = (20..100).map(|x| fast.read_pixel(x, 48)).collect();
    assert_eq!(before, after, "taper_end=0 must not mutate coverage at stroke end");

    for x in 18..=102 {
        for y in 34..=62 {
            assert_eq!(plain.read_pixel(x, y), fast.read_pixel(x, y), "pixel mismatch at ({x}, {y})");
        }
    }
}

fn sample_color(session: &mut Session) -> Option<serde_json::Value> {
    session
        .execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 60.0, "y": 64.0 })))
        .ok()
        .and_then(|out| out.data.get("color").cloned())
}

#[test]
fn brush_set_preset_and_undo_redo_keep_taper_settings_headlessly() {
    let mut session = new_painter_session();
    let set = session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({
            "taper_start": 300.0,
            "taper_end": -5.0,
            "taper_tip_size": 2.0,
            "taper_opacity": true
        }),
    ));
    assert!(set.is_ok(), "painter.brush.set failed: {set:?}");
    let set = set.map(|out| out.data).unwrap_or_default();
    assert_eq!(set.get("taper_start"), Some(&json!(200.0)));
    assert_eq!(set.get("taper_end"), Some(&json!(0.0)));
    assert_eq!(set.get("taper_tip_size"), Some(&json!(1.0)));
    assert_eq!(set.get("taper_opacity"), Some(&json!(true)));
    assert!(session.execute(CommandInvocation::new("painter.brush.set", json!({ "taper_start": "NaN" }))).is_err());

    let selected = session.execute(CommandInvocation::new("painter.brushes.select", json!({ "id": "tapered_ink" })));
    assert!(selected.is_ok(), "tapered_ink preset missing: {selected:?}");
    let selected = selected.map(|out| out.data).unwrap_or_default();
    assert_eq!(selected.get("taper_start"), Some(&json!(36.0)));
    assert_eq!(selected.get("taper_end"), Some(&json!(48.0)));
    assert!(session.slot::<PainterState>().is_ok_and(|w| {
        w.brush_size == 18.0 && w.brush_taper_tip_size == 0.05 && !w.brush_taper_opacity && w.brush_spacing == 0.04
    }));

    let saved = session.execute(CommandInvocation::new("painter.brushes.add", json!({ "name": "Taper Copy" })));
    assert!(saved.is_ok(), "painter.brushes.add failed: {saved:?}");
    let saved = saved.map(|out| out.data).unwrap_or_default();
    let custom_id = saved.get("id").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
    assert!(!custom_id.is_empty());
    let captured =
        session.slot::<PainterState>().ok().and_then(|w| w.brush_presets.iter().find(|p| p.id == custom_id).cloned());
    assert!(captured.is_some_and(|p| p.taper_start == 36.0 && p.taper_end == 48.0));

    let painted = session.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 40.0, "y": 64.0 }, { "x": 96.0, "y": 64.0 }], "color": [220, 30, 40, 255] }),
    ));
    assert!(painted.is_ok(), "painter.stroke.apply failed: {painted:?}");
    assert_eq!(sample_color(&mut session), Some(json!([220, 30, 40, 255])));
    assert!(session.undo().is_ok(), "undo stroke");
    assert_eq!(sample_color(&mut session), Some(json!([255, 255, 255, 255])));
    assert!(session.redo().is_ok(), "redo stroke");
    assert_eq!(sample_color(&mut session), Some(json!([220, 30, 40, 255])));
    assert!(session.slot::<PainterState>().is_ok_and(|w| w.brush_taper_end == 48.0));
}

#[test]
fn eraser_tail_is_restored_to_pre_stroke_alpha_by_taper() {
    let size = PixelSize { width: 320, height: 256 };
    let mut surf = TiledSurface::empty();
    for y in 100..156 {
        for x in 0..256 {
            surf.write_pixel(x, y, [200, 200, 200, 255]);
        }
    }
    let points: Vec<StrokePoint> =
        (0..=22).map(|i| StrokePoint::from_mouse(30.0 + f64::from(i) * 10.0, 128.0)).collect();
    let mut params = ink_params(40.0, 40.0);
    params.erase = true;
    let mut stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Eraser, params, size, None);
    let _ = stroke.push_points(&points, &mut surf);
    let _ = stroke.finish(&mut surf);

    assert_eq!(surf.read_pixel(140, 138)[3], 0, "middle of an eraser stroke must be fully erased off-axis");
    assert_eq!(surf.read_pixel(245, 138)[3], 255, "tapered eraser tail must restore pre-stroke alpha off-axis");
}

#[test]
fn tapered_stroke_via_session_command_rests_at_end() {
    let mut session = new_painter_session();
    assert!(
        session
            .execute(CommandInvocation::new(
                "painter.brush.set",
                json!({ "size": 28.0, "hardness": 100.0, "taper_start": 40.0, "taper_end": 40.0, "color": [0, 0, 0, 255] })
            ))
            .is_ok()
    );
    let points: Vec<serde_json::Value> =
        (0..=22).map(|i| json!({ "x": 20.0 + f64::from(i) * 4.0, "y": 64.0 })).collect();
    let applied =
        session.execute(CommandInvocation::new("painter.stroke.apply", json!({ "points": points, "spacing": 0.04 })));
    assert!(applied.is_ok(), "tapered stroke.apply failed: {applied:?}");
    if let Ok(slot) = session.slot::<PainterDocumentSlot>()
        && let Some(doc) = slot.active_doc()
        && let Some(layer) = doc.active_layer()
        && let LayerKind::Raster(surf) = &layer.kind
    {
        let mid = dark_thickness_at(surf, 54, 64, 24);
        let end = dark_thickness_at(surf, 104, 64, 24);
        assert!(end < mid, "end taper via command must pinch the tail: end={end}, mid={mid}");
    }
}
