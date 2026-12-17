//! Headless DoD tests for Step 2: LayerMask, Clipping Mask, Adjustment Layers, Layer Effects, and PSD/ORA round-trip.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use crate::compose::flatten_document;
use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::io::{open_document_from_path, save_document_to_path};
use crate::mask::LayerEditTarget;
use crate::register;

fn painter_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn px_at(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y as usize) * (w as usize) + (x as usize)) * 4;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

#[test]
fn layer_mask_paint_is_non_destructive_and_apply_bakes_alpha() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "bg_preset": "white" })))?;
    // Add Layer 2 filled solid red
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Red" })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [255, 0, 0, 255] })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 8, "y": 8 })))?;

    // Attach Reveal All mask (switches edit target to Mask)
    s.execute(CommandInvocation::new("painter.mask.add", json!({ "mode": "reveal_all" })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?;
        assert_eq!(doc.edit_target, LayerEditTarget::Mask);
    }

    // Paint black on the mask at (8, 8) to hide red pixels non-destructively
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [0, 0, 0, 255] })))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 8.0, "y": 8.0 }], "size": 6.0, "hardness": 1.0, "opacity": 1.0, "flow": 1.0 }),
    ))?;

    // Composite shows white background at (8, 8), red at (1, 1)
    let flat_masked = {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?;
        // Underlying raster pixel at (8, 8) MUST still be intact red!
        let layer =
            doc.active_layer().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("layer".into()))?;
        let LayerKind::Raster(ref surf) = layer.kind else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(8, 8), [255, 0, 0, 255]);
        flatten_document(doc)
    };
    assert_eq!(px_at(&flat_masked, 16, 8, 8), [255, 255, 255, 255]);
    assert_eq!(px_at(&flat_masked, 16, 1, 1), [255, 0, 0, 255]);

    // Toggle mask off -> red reappears at (8, 8)
    s.execute(CommandInvocation::new("painter.mask.toggle", json!({ "enabled": false })))?;
    let flat_disabled = flatten_document(
        s.slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?,
    );
    assert_eq!(px_at(&flat_disabled, 16, 8, 8), [255, 0, 0, 255]);

    // Re-enable and Apply Mask -> bakes alpha=0 at (8, 8) and removes mask
    s.execute(CommandInvocation::new("painter.mask.toggle", json!({ "enabled": true })))?;
    s.execute(CommandInvocation::new("painter.mask.apply", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?;
        let layer =
            doc.active_layer().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("layer".into()))?;
        assert!(layer.mask.is_none());
        assert_eq!(doc.edit_target, LayerEditTarget::Content);
        let LayerKind::Raster(ref surf) = layer.kind else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(8, 8)[3], 0);
        assert_eq!(surf.read_pixel(1, 1), [255, 0, 0, 255]);
    }
    Ok(())
}

#[test]
fn clipping_mask_clips_overlay_to_base_layer_alpha() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 16, "height": 16, "bg_preset": "transparent" }),
    ))?;

    // Base layer (Background): paint a small red square in top-left (0..6, 0..6) via selection + fill
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 0, "y0": 0, "x1": 6, "y1": 6 })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [255, 0, 0, 255] })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 2, "y": 2 })))?;
    s.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;

    // Overlay layer: solid green covering entire 16x16 canvas
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Green Overlay" })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [0, 255, 0, 255] })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 10, "y": 10 })))?;

    // Clip Green Overlay to Base layer
    s.execute(CommandInvocation::new("painter.layer.toggleClippingMask", json!({})))?;

    let flat = flatten_document(
        s.slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?,
    );
    // Inside base (2, 2): green
    assert_eq!(px_at(&flat, 16, 2, 2), [0, 255, 0, 255]);
    // Outside base (12, 12): completely transparent (clipped!)
    assert_eq!(px_at(&flat, 16, 12, 12), [0, 0, 0, 0]);
    Ok(())
}

#[test]
fn adjustment_layer_repeated_updates_never_degrade_source_pixels() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 8, "height": 8, "bg_preset": "white" })))?;
    // Fill base with mid-gray (120, 120, 120)
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [120, 120, 120, 255] })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 4, "y": 4 })))?;

    // Add Brightness/Contrast adjustment layer
    s.execute(CommandInvocation::new(
        "painter.layer.addAdjustment",
        json!({ "kind": "brightness_contrast", "brightness": 80.0, "contrast": 50.0 }),
    ))?;
    let bright = flatten_document(
        s.slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?,
    );
    assert!(px_at(&bright, 8, 4, 4)[0] > 200);

    // Push to extreme dark, then back to neutral (0, 0) -> exact original pixel 120!
    s.execute(CommandInvocation::new(
        "painter.layer.updateAdjustment",
        json!({ "brightness": -100.0, "contrast": 100.0 }),
    ))?;
    s.execute(CommandInvocation::new("painter.layer.updateAdjustment", json!({ "brightness": 0.0, "contrast": 0.0 })))?;

    let restored = flatten_document(
        s.slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?,
    );
    assert_eq!(px_at(&restored, 8, 4, 4), [120, 120, 120, 255]);

    // Also test Invert adjustment layer
    s.execute(CommandInvocation::new("painter.layer.addAdjustment", json!({ "kind": "invert" })))?;
    let inverted = flatten_document(
        s.slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?,
    );
    assert_eq!(px_at(&inverted, 8, 4, 4), [135, 135, 135, 255]);
    Ok(())
}

#[test]
fn layer_effects_render_non_destructively_and_dialog_opens() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 24, "height": 24, "bg_preset": "transparent" }),
    ))?;
    // Paint a centered 8x8 white box at (8..16, 8..16)
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 16, "y1": 16 })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [255, 255, 255, 255] })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 12, "y": 12 })))?;
    s.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;

    // Enable Color Overlay (red) + Outside Stroke (blue, 2px) + Drop Shadow
    s.execute(CommandInvocation::new(
        "painter.layer.setEffects",
        json!({
            "color_overlay": { "enabled": true, "color": [220, 20, 20, 255], "opacity": 1.0 },
            "stroke": { "enabled": true, "color": [0, 0, 255, 255], "size": 2.0, "position": "outside", "opacity": 1.0 },
            "drop_shadow": { "enabled": true, "color": [0, 0, 0, 255], "distance": 4.0, "blur_radius": 2.0, "opacity": 0.8 }
        }),
    ))?;

    let flat = flatten_document(
        s.slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?,
    );
    // Center pixel (12, 12) has red Color Overlay
    assert_eq!(px_at(&flat, 24, 12, 12), [220, 20, 20, 255]);
    // 1px outside box (7, 12) has blue Outside Stroke
    assert_eq!(px_at(&flat, 24, 7, 12), [0, 0, 255, 255]);
    // Shadow cast to bottom-right (18, 18) has non-zero alpha
    assert!(px_at(&flat, 24, 18, 18)[3] > 0);

    // Open Layer Style modal dialog cleanly
    let dlg = s.execute(CommandInvocation::new("painter.effectsDialog.open", json!({})))?;
    assert_eq!(dlg.data.get("dialog").and_then(|v| v.as_str()), Some("painter.layer_style"));

    // Clear effects -> original white pixel restored
    s.execute(CommandInvocation::new("painter.layer.clearEffects", json!({})))?;
    let cleared = flatten_document(
        s.slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?,
    );
    assert_eq!(px_at(&cleared, 24, 12, 12), [255, 255, 255, 255]);
    assert_eq!(px_at(&cleared, 24, 7, 12)[3], 0);
    Ok(())
}

#[test]
fn psd_and_ora_roundtrip_preserve_mask_clipping_and_adjustment() -> Result<()> {
    let mut s = painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 12, "height": 12, "bg_preset": "white" })))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Masked Clipped" })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [0, 128, 255, 255] })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 6, "y": 6 })))?;

    // Add mask & paint black spot on mask + enable clipping mask
    s.execute(CommandInvocation::new("painter.mask.add", json!({ "mode": "reveal_all" })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [0, 0, 0, 255] })))?;
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 6.0, "y": 6.0 }], "size": 4.0, "hardness": 1.0, "opacity": 1.0, "flow": 1.0 }),
    ))?;
    s.execute(CommandInvocation::new("painter.layer.toggleClippingMask", json!({ "clip": true })))?;

    // Add Brightness/Contrast adjustment layer
    s.execute(CommandInvocation::new(
        "painter.layer.addAdjustment",
        json!({ "kind": "brightness_contrast", "brightness": 20.0, "contrast": 10.0 }),
    ))?;

    let doc = s
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".into()))?
        .clone();

    let dir = std::env::temp_dir().join(format!("photon_painter_step2_io_{}", std::process::id()));
    let psd_path = dir.join("non_destructive.psd");
    let ora_path = dir.join("non_destructive.ora");

    // 1. PSD round-trip
    save_document_to_path(&doc, &psd_path, 95)?;
    let reopened_psd = open_document_from_path(&psd_path, 2)?;
    assert_eq!(reopened_psd.document.layers.len(), 3);
    let masked_layer = &reopened_psd.document.layers[1];
    assert!(masked_layer.clip_to_below);
    let mask = masked_layer
        .mask
        .as_ref()
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("expected preserved PSD layer mask".into()))?;
    assert_eq!(mask.effective_alpha(6, 6), 0);
    assert_eq!(mask.effective_alpha(0, 0), 255);
    assert!(matches!(reopened_psd.document.layers[2].kind, LayerKind::Adjustment(_)));
    assert_eq!(flatten_document(&doc), flatten_document(&reopened_psd.document));

    // 2. ORA round-trip (mask + clipping preserved on raster layers)
    save_document_to_path(&doc, &ora_path, 95)?;
    let reopened_ora = open_document_from_path(&ora_path, 3)?;
    let ora_masked = &reopened_ora.document.layers[1];
    assert!(ora_masked.clip_to_below);
    let ora_mask = ora_masked
        .mask
        .as_ref()
        .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("expected preserved ORA layer mask".into()))?;
    assert_eq!(ora_mask.effective_alpha(6, 6), 0);
    assert_eq!(ora_mask.effective_alpha(0, 0), 255);
    let _ = Rgba8::rgb(0, 0, 0);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
