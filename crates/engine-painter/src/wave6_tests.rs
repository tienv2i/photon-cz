//! Headless `L2` tests for Wave 6: Layer Style Live Preview, Fill Opacity, Blend If,
//! Inner Shadow, Inner Glow, Gradient Overlay, Bevel & Emboss, and 5 remaining Tier 1 Adjustments.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::json;

use crate::compose::flatten_document;
use crate::doc::PainterDocumentSlot;

fn boot_painter() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

fn composite_px(session: &Session, x: usize, y: usize) -> Result<[u8; 4]> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    let flat = flatten_document(doc);
    let off = (y * doc.size.width as usize + x) * 4;
    Ok([flat[off], flat[off + 1], flat[off + 2], flat[off + 3]])
}

#[test]
fn layer_style_live_preview_cancel_fill_opacity_blend_if_and_new_effects() -> Result<()> {
    let mut session = boot_painter();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 48, "height": 48 })))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Box" })))?;
    {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
        let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
        for y in 14..34 {
            for x in 14..34 {
                surf.write_pixel(x, y, [220, 40, 40, 255]);
            }
        }
    }

    // 1. Live Preview + Cancel rollback leaves layer untouched.
    session.execute(CommandInvocation::new("painter.effectsDialog.open", json!({})))?;
    session.execute(CommandInvocation::new(
        "painter.effects.preview",
        json!({ "fill_opacity": 0.0, "st_enabled": true, "st_size": 3.0, "st_color": "#0000FF" }),
    ))?;
    assert_eq!(composite_px(&session, 24, 24)?, [255, 255, 255, 255], "fill_opacity=0 must hide interior fill");
    assert_eq!(composite_px(&session, 12, 24)?, [0, 0, 255, 255], "stroke must stay visible at fill_opacity=0");

    session.execute(CommandInvocation::new("painter.effects.cancel", json!({})))?;
    assert_eq!(composite_px(&session, 24, 24)?, [220, 40, 40, 255], "cancel must restore original fill");
    assert_eq!(composite_px(&session, 12, 24)?, [255, 255, 255, 255], "cancel must clear preview stroke");

    // 2. Commit Inner Shadow, Inner Glow, Gradient Overlay, Bevel & Emboss.
    session.execute(CommandInvocation::new(
        "painter.layer.setEffects",
        json!({
            "is_enabled": true, "is_distance": 4.0, "is_blur": 3.0, "is_opacity": 80.0,
            "ig_enabled": true, "ig_blur": 4.0, "ig_opacity": 50.0,
            "go_enabled": true, "go_start_color": "#00FF00", "go_end_color": "#0000FF", "go_opacity": 100.0,
            "bv_enabled": true, "bv_depth": 120.0, "bv_size": 4.0
        }),
    ))?;
    let inside = composite_px(&session, 24, 24)?;
    let outside = composite_px(&session, 4, 4)?;
    assert_ne!(inside, [220, 40, 40, 255], "inner/gradient/bevel effects must modify interior pixels");
    assert_eq!(outside, [255, 255, 255, 255], "interior effects must not bleed outside layer silhouette");

    // 3. Blend If (channel R disabled -> red channel preserves white backdrop 255).
    session.execute(CommandInvocation::new("painter.layer.clearEffects", json!({})))?;
    session.execute(CommandInvocation::new("painter.layer.setEffects", json!({ "bif_ch_r": false })))?;
    let bif_px = composite_px(&session, 24, 24)?;
    assert_eq!(bif_px[0], 255, "disabling R channel in Blend If must preserve backdrop R");
    assert_eq!(bif_px[1], 40, "enabled G channel must still composite from layer");
    Ok(())
}

#[test]
fn tier1_remaining_five_adjustments_direct_and_adjustment_layers_work() -> Result<()> {
    let make_session = || -> Result<Session> {
        let mut s = boot_painter();
        s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16 })))?;
        let slot = s.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let lid = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".into()))?;
        let surf = doc.raster_surface_mut(lid).map_err(EngineError::Failed)?;
        for y in 0..16 {
            for x in 0..16 {
                surf.write_pixel(x, y, [200, 80, 40, 255]);
            }
        }
        Ok(s)
    };

    // 1. Black & White (direct): high red weight makes red-dominant pixel bright gray.
    let mut s1 = make_session()?;
    s1.execute(CommandInvocation::new("painter.adjust.blackAndWhite", json!({ "reds": 100.0, "yellows": 100.0 })))?;
    let bw = composite_px(&s1, 8, 8)?;
    assert_eq!(bw[0], bw[1]);
    assert_eq!(bw[1], bw[2]);
    assert!(bw[0] > 170, "high red weight must brighten red pixel, got {bw:?}");

    // 2. Photo Filter (direct): cooling filter shifts tint while preserving luma.
    let mut s2 = make_session()?;
    s2.execute(CommandInvocation::new(
        "painter.adjust.photoFilter",
        json!({ "color": "#0080FF", "density": 50.0, "preserve_luminosity": true }),
    ))?;
    let pf = composite_px(&s2, 8, 8)?;
    assert!(pf[2] > 40, "cooling photo filter must raise blue channel, got {pf:?}");

    // 3. Gradient Map (non-destructive adjustment layer): maps luminance across shadow->highlight.
    let mut s3 = make_session()?;
    s3.execute(CommandInvocation::new(
        "painter.layer.addAdjustment",
        json!({ "kind": "gradient_map", "shadow_color": "#0000FF", "highlight_color": "#FFFF00" }),
    ))?;
    let gm = composite_px(&s3, 8, 8)?;
    assert!(gm[0] > 60 && gm[2] > 60, "mid-luma pixel must interpolate blue->yellow, got {gm:?}");

    // 4. Channel Mixer (direct monochrome).
    let mut s4 = make_session()?;
    s4.execute(CommandInvocation::new(
        "painter.adjust.channelMixer",
        json!({ "red_r": 50.0, "red_g": 50.0, "red_b": 0.0, "monochrome": true }),
    ))?;
    let cm = composite_px(&s4, 8, 8)?;
    assert_eq!(cm[0], cm[1]);
    assert_eq!(cm[0], 140, "50% of 200 + 50% of 80 = 140");

    // 5. Shadows / Highlights lifts dark shadows.
    let mut s5 = make_session()?;
    s5.execute(CommandInvocation::new(
        "painter.adjust.shadowsHighlights",
        json!({ "shadows": 80.0, "highlights": 0.0 }),
    ))?;
    let sh = composite_px(&s5, 8, 8)?;
    assert!(sh[0] > 200 && sh[1] > 80, "shadows lift must brighten pixel, got {sh:?}");
    Ok(())
}
