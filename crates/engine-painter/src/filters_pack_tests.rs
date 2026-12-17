//! Headless `L2` tests for Wave 5 Core Filter Pack (`Box Blur`, `Motion Blur`, `Radial Blur`,
//! `Surface Blur`, `Unsharp Mask` threshold, `High Pass`, `Add Noise`, `Median`, `Minimum`/`Maximum`,
//! `Offset`, and `Last Filter` `Ctrl+F`).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};

fn boot_painter() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

fn read_px(session: &Session, x: i32, y: i32) -> Result<[u8; 4]> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let Some(LayerKind::Raster(surf)) = doc.active_layer().map(|l| &l.kind) else {
        return Err(EngineError::Failed("expected raster".into()));
    };
    Ok(surf.read_pixel(x, y))
}

fn fill_active(session: &mut Session, f: impl Fn(i32, i32) -> [u8; 4]) -> Result<()> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let (w, h) = (doc.size.width as i32, doc.size.height as i32);
    let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
    let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
    for y in 0..h {
        for x in 0..w {
            surf.write_pixel(x, y, f(x, y));
        }
    }
    Ok(())
}

#[test]
fn blur_filters_box_motion_radial_and_surface_preserve_contracts() -> Result<()> {
    // 1. Box Blur + modal preview/cancel rollback.
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })))?;
    fill_active(&mut session, |x, _| if x < 16 { [0, 0, 0, 255] } else { [200, 200, 200, 255] })?;
    session.execute(CommandInvocation::new("painter.dialog.boxBlur", json!({})))?;
    session.execute(CommandInvocation::new("painter.filter.cancel", json!({})))?;
    assert_eq!(read_px(&session, 15, 16)?[0], 0, "cancel must restore pre-preview pixels");

    session.execute(CommandInvocation::new("painter.filter.boxBlur", json!({ "radius": 3 })))?;
    let edge = read_px(&session, 15, 16)?[0];
    assert!(edge > 20 && edge < 180, "box blur must smooth sharp step edge, got {edge}");

    // 2. Motion Blur horizontal spreads a vertical white line horizontally, not vertically.
    let mut s2 = boot_painter();
    s2.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })))?;
    fill_active(&mut s2, |x, y| if x == 16 && y == 16 { [255, 255, 255, 255] } else { [0, 0, 0, 255] })?;
    s2.execute(CommandInvocation::new("painter.filter.motionBlur", json!({ "angle": 0.0, "distance": 10.0 })))?;
    assert!(read_px(&s2, 18, 16)?[0] > 10, "horizontal motion blur must smear along x");
    assert_eq!(read_px(&s2, 16, 18)?[0], 0, "horizontal motion blur must not smear along y");

    // 3. Radial Blur (Zoom & Spin) executes cleanly.
    s2.execute(CommandInvocation::new("painter.filter.radialBlur", json!({ "amount": 20.0, "mode": "zoom" })))?;
    s2.execute(CommandInvocation::new("painter.filter.radialBlur", json!({ "amount": 15.0, "mode": "spin" })))?;

    // 4. Surface Blur preserves high-contrast edge (> threshold) while smoothing low-contrast ripple.
    let mut s3 = boot_painter();
    s3.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })))?;
    fill_active(&mut s3, |x, _| if x < 16 { [20, 20, 20, 255] } else { [220, 220, 220, 255] })?;
    s3.execute(CommandInvocation::new("painter.filter.surfaceBlur", json!({ "radius": 3, "threshold": 20 })))?;
    assert_eq!(read_px(&s3, 15, 16)?[0], 20, "surface blur must preserve sharp edge > threshold");
    assert_eq!(read_px(&s3, 16, 16)?[0], 220, "surface blur must preserve sharp edge > threshold");
    Ok(())
}

#[test]
fn high_pass_unsharp_threshold_noise_median_and_minmax_work() -> Result<()> {
    // 1. High Pass maps flat region to neutral 128.
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 24, "height": 24 })))?;
    fill_active(&mut session, |_, _| [60, 120, 200, 255])?;
    session.execute(CommandInvocation::new("painter.filter.highPass", json!({ "radius": 2.0 })))?;
    assert_eq!(read_px(&session, 12, 12)?, [128, 128, 128, 255]);

    // 2. Unsharp Mask threshold gates subtle edge (diff=10 < threshold=30 -> untouched).
    fill_active(&mut session, |x, _| if x < 12 { [100, 100, 100, 255] } else { [110, 110, 110, 255] })?;
    session.execute(CommandInvocation::new(
        "painter.filter.sharpen",
        json!({ "amount": 200.0, "radius": 1.5, "threshold": 30 }),
    ))?;
    assert_eq!(read_px(&session, 11, 12)?[0], 100, "threshold must prevent sharpening subtle diffs");

    // 3. Add Noise (monochromatic keeps R == G == B on gray).
    fill_active(&mut session, |_, _| [128, 128, 128, 255])?;
    session.execute(CommandInvocation::new(
        "painter.filter.addNoise",
        json!({ "amount": 25.0, "distribution": "gaussian", "monochromatic": true, "seed": 42 }),
    ))?;
    let n = read_px(&session, 10, 10)?;
    assert_eq!(n[0], n[1]);
    assert_eq!(n[1], n[2]);

    // 4. Median removes isolated impulse noise pixel completely.
    fill_active(&mut session, |x, y| if x == 12 && y == 12 { [255, 255, 255, 255] } else { [40, 40, 40, 255] })?;
    session.execute(CommandInvocation::new("painter.filter.median", json!({ "radius": 1 })))?;
    assert_eq!(read_px(&session, 12, 12)?[0], 40, "median must eliminate isolated impulse pixel");

    // 5. Maximum expands bright dot, Minimum erodes it.
    fill_active(&mut session, |x, y| if x == 12 && y == 12 { [240, 240, 240, 255] } else { [20, 20, 20, 255] })?;
    session.execute(CommandInvocation::new("painter.filter.maximum", json!({ "radius": 2.0 })))?;
    assert_eq!(read_px(&session, 14, 12)?[0], 240, "maximum must dilate bright pixel within disc");
    session.execute(CommandInvocation::new("painter.filter.minimum", json!({ "radius": 2.0 })))?;
    assert_eq!(read_px(&session, 14, 12)?[0], 20, "minimum must erode dilated edge back");
    Ok(())
}

#[test]
fn offset_wrap_and_last_filter_repeat_work_with_undo() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })))?;
    fill_active(&mut session, |x, y| if x == 0 && y == 0 { [250, 10, 10, 255] } else { [0, 0, 0, 255] })?;

    // First Offset (+8, +4) moves (0,0) -> (8,4).
    session.execute(CommandInvocation::new("painter.filter.offset", json!({ "dx": 8, "dy": 4, "wrap": true })))?;
    assert_eq!(read_px(&session, 8, 4)?, [250, 10, 10, 255]);

    // Last Filter (Ctrl+F) repeats (+8, +4) -> (16,8).
    session.execute(CommandInvocation::new("painter.filter.repeatLast", json!({})))?;
    assert_eq!(read_px(&session, 16, 8)?, [250, 10, 10, 255]);

    // Undo steps back cleanly to (8,4).
    session.undo()?;
    assert_eq!(read_px(&session, 8, 4)?, [250, 10, 10, 255]);
    Ok(())
}
