//! Headless unit tests for retouch tools (Clone Stamp, Spot Healing, Blur/Sharpen/Smudge, Dodge/Burn).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::retouch::{BlurBrushMode, HealMode, RetouchState, ToneMode, ToneRange, dodge_burn_rgb, rec601_luma};
use crate::selection::SelectionMask;
use crate::{PainterState, register};

fn boot_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn new_doc(session: &mut Session, w: u32, h: u32, bg: [u8; 4]) -> Result<()> {
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": w, "height": h, "title": "RetouchTest", "transparent": true }),
    ))?;
    if bg[3] > 0 {
        write_active_rect(session, PixelRect::new(0, 0, w as i32, h as i32), bg)?;
        record_baseline_history(session)?;
    }
    Ok(())
}

fn read_active_px(session: &Session, x: i32, y: i32) -> Result<[u8; 4]> {
    let docs = session.slot::<PainterDocumentSlot>()?;
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let layer = doc.active_layer().ok_or_else(|| EngineError::Failed("no layer".into()))?;
    let LayerKind::Raster(surf) = &layer.kind else {
        return Err(EngineError::Failed("not raster".into()));
    };
    Ok(surf.read_pixel(x, y))
}

fn write_active_rect(session: &mut Session, rect: PixelRect, px: [u8; 4]) -> Result<()> {
    let docs = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
    let surf = doc.raster_surface_mut(id).map_err(EngineError::Failed)?;
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            surf.write_pixel(x, y, px);
        }
    }
    doc.touch();
    Ok(())
}

fn record_baseline_history(session: &mut Session) -> Result<()> {
    // Commit a no-op layer rename or opacity set so pixel edits written directly in test setup are snapshotted.
    let id = {
        let docs = session.slot::<PainterDocumentSlot>()?;
        docs.active_doc().and_then(|d| d.active_layer_id).unwrap_or(1)
    };
    session.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "id": id, "opacity": 1.0 })))?;
    Ok(())
}

#[test]
fn clone_stamp_aligned_vs_non_aligned_and_single_step_undo_cancel() -> Result<()> {
    let mut session = boot_session();
    new_doc(&mut session, 128, 128, [0, 0, 0, 0])?;
    write_active_rect(&mut session, PixelRect::new(10, 10, 30, 30), [240, 40, 20, 255])?;
    write_active_rect(&mut session, PixelRect::new(30, 10, 50, 30), [20, 200, 60, 255])?;
    record_baseline_history(&mut session)?;

    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 10.0, "hardness": 100.0, "opacity": 100.0 }),
    ))?;

    // Without source, CloneStamp begin must fail gracefully.
    assert!(
        session
            .execute(CommandInvocation::new(
                "painter.retouch.begin",
                json!({ "x": 80.0, "y": 20.0, "tool": "clone_stamp" }),
            ))
            .is_err()
    );

    // Alt+Click sets source at red block (20, 20).
    session.execute(CommandInvocation::new("painter.retouch.set_source", json!({ "x": 20.0, "y": 20.0 })))?;
    let hist_before = session.history_entries().len();

    // Stroke 1 at (80, 20) -> locks offset (-60, 0).
    session.execute(CommandInvocation::new(
        "painter.retouch.begin",
        json!({ "x": 80.0, "y": 20.0, "tool": "clone_stamp" }),
    ))?;
    session.execute(CommandInvocation::new("painter.retouch.move", json!({ "x": 84.0, "y": 20.0 })))?;
    assert_eq!(session.history_entries().len(), hist_before);
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    assert_eq!(session.history_entries().len(), hist_before + 1);
    assert_eq!(read_active_px(&session, 80, 20)?, [240, 40, 20, 255]);

    // Aligned=true: Stroke 2 at (100, 20) uses locked offset (-60, 0) -> samples (40, 20) which is GREEN!
    session.execute(CommandInvocation::new(
        "painter.retouch.begin",
        json!({ "x": 100.0, "y": 20.0, "tool": "clone_stamp" }),
    ))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    assert_eq!(read_active_px(&session, 100, 20)?, [20, 200, 60, 255]);

    // Undo restores pre-Stroke-2 cleanly; Redo re-applies it.
    session.undo()?;
    assert_eq!(read_active_px(&session, 100, 20)?, [0, 0, 0, 0]);
    session.redo()?;
    assert_eq!(read_active_px(&session, 100, 20)?, [20, 200, 60, 255]);

    // Aligned=false: Stroke 3 at (100, 80) re-anchors from original source (20, 20) -> RED!
    session.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "clone_aligned": false })))?;
    session.execute(CommandInvocation::new(
        "painter.retouch.begin",
        json!({ "x": 100.0, "y": 80.0, "tool": "clone_stamp" }),
    ))?;
    assert_eq!(read_active_px(&session, 100, 80)?, [240, 40, 20, 255]);

    // Cancel rolls back Stroke 3 without touching history.
    let hist_before_cancel = session.history_entries().len();
    session.execute(CommandInvocation::new("painter.retouch.cancel", json!({})))?;
    assert_eq!(session.history_entries().len(), hist_before_cancel);
    assert_eq!(read_active_px(&session, 100, 80)?, [0, 0, 0, 0]);
    Ok(())
}

#[test]
fn clone_stamp_sample_all_reads_underlying_layer() -> Result<()> {
    let mut session = boot_session();
    new_doc(&mut session, 64, 64, [20, 120, 220, 255])?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Top" })))?;
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 10.0, "hardness": 100.0, "opacity": 100.0 }),
    ))?;
    session.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "clone_sample_all": true })))?;
    session.execute(CommandInvocation::new("painter.retouch.set_source", json!({ "x": 10.0, "y": 10.0 })))?;
    session.execute(CommandInvocation::new(
        "painter.retouch.begin",
        json!({ "x": 40.0, "y": 40.0, "tool": "clone_stamp" }),
    ))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    assert_eq!(read_active_px(&session, 40, 40)?, [20, 120, 220, 255]);
    Ok(())
}

#[test]
fn spot_healing_removes_blemish_in_all_three_modes() -> Result<()> {
    for mode in ["content_aware", "proximity_match", "create_texture"] {
        let mut session = boot_session();
        new_doc(&mut session, 96, 96, [120, 150, 180, 255])?;
        // Place a bright red blemish at center (44..52, 44..52).
        write_active_rect(&mut session, PixelRect::new(44, 44, 52, 52), [250, 10, 10, 255])?;
        record_baseline_history(&mut session)?;

        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 16.0, "hardness": 100.0, "opacity": 100.0 }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "heal_mode": mode })))?;
        session.execute(CommandInvocation::new(
            "painter.retouch.begin",
            json!({ "x": 48.0, "y": 48.0, "tool": "spot_healing" }),
        ))?;
        session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;

        let healed = read_active_px(&session, 48, 48)?;
        assert!(
            healed[0].abs_diff(120) <= 10 && healed[1].abs_diff(150) <= 10 && healed[2].abs_diff(180) <= 10,
            "mode {mode} failed to remove blemish: got {healed:?}"
        );

        // Single-step Undo restores blemish cleanly.
        session.undo()?;
        assert_eq!(read_active_px(&session, 48, 48)?, [250, 10, 10, 255]);
    }
    Ok(())
}

#[test]
fn blur_sharpen_and_smudge_behave_without_transparent_fringes() -> Result<()> {
    // 1. Blur reduces checkerboard contrast and preserves opaque color next to transparency.
    let mut session = boot_session();
    new_doc(&mut session, 64, 64, [0, 0, 0, 0])?;
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let surf = doc.raster_surface_mut(1).map_err(EngineError::Failed)?;
        for y in 0..32 {
            for x in 0..64 {
                let v = if (x + y) % 2 == 0 { 40 } else { 220 };
                surf.write_pixel(x, y, [v, v, v, 255]);
            }
        }
        // Bottom half: opaque pure red on left (x < 32), transparent on right (x >= 32).
        for y in 32..64 {
            for x in 0..32 {
                surf.write_pixel(x, y, [255, 0, 0, 255]);
            }
        }
    }
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 16.0, "hardness": 100.0, "opacity": 100.0 }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.retouch.options.set",
        json!({ "blur_mode": "blur", "blur_strength": 1.0 }),
    ))?;
    session
        .execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 16.0, "y": 16.0, "tool": "blur" })))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    let blurred_px = read_active_px(&session, 16, 16)?;
    assert!(blurred_px[0] > 70 && blurred_px[0] < 190, "expected blurred mid-grey, got {blurred_px:?}");

    // Blur across opaque-red/transparent boundary: green/blue stay 0 and red stays ~255 (no dark fringe).
    session
        .execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 32.0, "y": 48.0, "tool": "blur" })))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    let edge_px = read_active_px(&session, 32, 48)?;
    assert!(edge_px[3] > 0 && edge_px[0] >= 250 && edge_px[1] == 0 && edge_px[2] == 0, "dark fringe: {edge_px:?}");

    // 2. Sharpen increases contrast along a soft ramp edge.
    let mut sharp_sess = boot_session();
    new_doc(&mut sharp_sess, 64, 64, [100, 100, 100, 255])?;
    write_active_rect(&mut sharp_sess, PixelRect::new(32, 0, 64, 64), [160, 160, 160, 255])?;
    sharp_sess.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 16.0, "hardness": 100.0, "opacity": 100.0 }),
    ))?;
    sharp_sess.execute(CommandInvocation::new(
        "painter.retouch.options.set",
        json!({ "blur_mode": "sharpen", "blur_strength": 1.0 }),
    ))?;
    sharp_sess
        .execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 32.0, "y": 32.0, "tool": "blur" })))?;
    sharp_sess.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    let left_edge = read_active_px(&sharp_sess, 31, 32)?[0];
    let right_edge = read_active_px(&sharp_sess, 32, 32)?[0];
    assert!(left_edge < 100 && right_edge > 160, "expected sharpened step edge, got {left_edge}..{right_edge}");

    // 3. Smudge carries color into neighboring pixels & finger painting seeds from fg_color.
    let mut smudge_sess = boot_session();
    new_doc(&mut smudge_sess, 64, 64, [0, 0, 0, 0])?;
    write_active_rect(&mut smudge_sess, PixelRect::new(8, 20, 24, 44), [250, 20, 20, 255])?;
    smudge_sess.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 12.0, "hardness": 100.0, "opacity": 100.0, "spacing": 0.25 }),
    ))?;
    smudge_sess.execute(CommandInvocation::new(
        "painter.retouch.options.set",
        json!({ "blur_mode": "smudge", "blur_strength": 0.85, "smudge_finger_painting": false }),
    ))?;
    smudge_sess
        .execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 16.0, "y": 32.0, "tool": "blur" })))?;
    smudge_sess.execute(CommandInvocation::new("painter.retouch.move", json!({ "x": 32.0, "y": 32.0 })))?;
    smudge_sess.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    let carried = read_active_px(&smudge_sess, 30, 32)?;
    assert!(carried[3] > 30 && carried[0] > 230 && carried[1] < 35, "smudge carried: {carried:?}");

    // Finger painting seeds empty canvas with fg_color.
    smudge_sess.execute(CommandInvocation::new("painter.brush.set", json!({ "color": [30, 210, 90, 255] })))?;
    smudge_sess.execute(CommandInvocation::new(
        "painter.retouch.options.set",
        json!({ "blur_mode": "smudge", "blur_strength": 0.9, "smudge_finger_painting": true }),
    ))?;
    smudge_sess
        .execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 50.0, "y": 12.0, "tool": "blur" })))?;
    smudge_sess.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    let finger = read_active_px(&smudge_sess, 50, 12)?;
    assert!(finger[3] > 150 && finger[1] > 190, "finger painting failed: {finger:?}");
    Ok(())
}

#[test]
fn dodge_and_burn_cap_within_one_stroke_and_respect_selection() -> Result<()> {
    let mut session = boot_session();
    new_doc(&mut session, 64, 64, [128, 128, 128, 255])?;
    // Restrict selection to x in [20, 44).
    {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        doc.selection = Some(SelectionMask::rect(PixelRect::new(20, 20, 44, 44), doc.size));
    }
    record_baseline_history(&mut session)?;

    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 24.0, "hardness": 100.0, "opacity": 100.0, "flow": 100.0, "spacing": 0.25 }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.retouch.options.set",
        json!({
            "dodge_mode": "dodge",
            "dodge_range": "midtones",
            "dodge_exposure": 0.5,
            "dodge_protect_tones": true
        }),
    ))?;

    // Back-and-forth overlapping passes in ONE stroke must NOT compound past single-pass dodge.
    session
        .execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 32.0, "y": 32.0, "tool": "dodge" })))?;
    let after_one_dab = read_active_px(&session, 32, 32)?[0];
    session.execute(CommandInvocation::new(
        "painter.retouch.move",
        json!({ "points": [{ "x": 22.0, "y": 32.0 }, { "x": 42.0, "y": 32.0 }, { "x": 32.0, "y": 32.0 }] }),
    ))?;
    let after_drag = read_active_px(&session, 32, 32)?[0];
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;

    assert!(after_one_dab > 145, "dodge should lighten midgrey, got {after_one_dab}");
    assert_eq!(after_one_dab, after_drag, "single stroke must not compound over itself");
    // Selection clipping: x=16 is within brush radius of (22, 32) but outside selection!
    assert_eq!(read_active_px(&session, 16, 32)?, [128, 128, 128, 255]);

    // Burn darkens back down cleanly.
    session.execute(CommandInvocation::new(
        "painter.retouch.options.set",
        json!({ "dodge_mode": "burn", "dodge_range": "midtones", "dodge_exposure": 0.8 }),
    ))?;
    session
        .execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 32.0, "y": 32.0, "tool": "dodge" })))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    let after_burn = read_active_px(&session, 32, 32)?[0];
    assert!(after_burn < after_drag, "burn should darken, got {after_burn} vs {after_drag}");

    // Protect Tones keeps hue ratio on saturated warm color.
    let src = [0.6f32, 0.3, 0.2];
    let dodged = dodge_burn_rgb(src, 0.7, ToneRange::Midtones, false, true);
    assert!(rec601_luma(dodged) > rec601_luma(src));
    assert!((dodged[0] / dodged[1] - src[0] / src[1]).abs() < 0.05);
    Ok(())
}

#[test]
fn options_set_updates_retouch_slot_and_tool_resolution() -> Result<()> {
    let mut session = boot_session();
    session.execute(CommandInvocation::new(
        "painter.retouch.options.set",
        json!({
            "clone_aligned": false,
            "clone_sample_all": true,
            "heal_mode": "proximity_match",
            "heal_sample_all": true,
            "blur_mode": "smudge",
            "blur_strength": 0.75,
            "blur_sample_all": true,
            "smudge_finger_painting": true,
            "dodge_mode": "burn",
            "dodge_range": "highlights",
            "dodge_exposure": 0.35,
            "dodge_protect_tones": false
        }),
    ))?;
    let state = session.slot::<RetouchState>()?;
    assert!(!state.clone_aligned);
    assert!(state.clone_sample_all);
    assert_eq!(state.heal_mode, HealMode::ProximityMatch);
    assert!(state.heal_sample_all);
    assert_eq!(state.blur_mode, BlurBrushMode::Smudge);
    assert!((state.blur_strength - 0.75).abs() < 1e-5);
    assert!(state.blur_sample_all);
    assert!(state.smudge_finger_painting);
    assert_eq!(state.dodge_mode, ToneMode::Burn);
    assert_eq!(state.dodge_range, ToneRange::Highlights);
    assert!((state.dodge_exposure - 0.35).abs() < 1e-5);
    assert!(!state.dodge_protect_tones);

    // Selecting active_tool = Dodge allows retouch.begin without explicit `tool` param.
    new_doc(&mut session, 32, 32, [120, 120, 120, 255])?;
    session.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "dodge" })))?;
    assert_eq!(session.slot::<PainterState>()?.active_tool.id(), "dodge");
    session.execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 16.0, "y": 16.0 })))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;

    // Sponge mode desaturates vivid chromatic pixels toward Rec.601 luma.
    new_doc(&mut session, 32, 32, [240, 40, 40, 255])?;
    session.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "dodge", "sub_mode": "sponge" })))?;
    assert_eq!(session.slot::<RetouchState>()?.dodge_mode, ToneMode::Sponge);
    session.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "dodge_exposure": 0.8 })))?;
    session.execute(CommandInvocation::new("painter.retouch.begin", json!({ "x": 16.0, "y": 16.0 })))?;
    session.execute(CommandInvocation::new("painter.retouch.end", json!({})))?;
    let px = read_active_px(&session, 16, 16)?;
    assert!(px[0] < 235 && px[1] > 45, "sponge should reduce saturation: {px:?}");
    Ok(())
}
