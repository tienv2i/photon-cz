mod dimensions;
mod size;

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde_json::json;

use crate::{PainterDocumentSlot, PainterState, PainterTool, attach_painter_history_storage, register};

fn boot_painter_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

#[test]
fn startup_defers_system_font_scan_until_type_tool_and_undo_works() -> Result<()> {
    let mut session = boot_painter_session();

    let docs = session.slot::<PainterDocumentSlot>()?;
    assert!(docs.splash_open);
    assert!(!docs.fonts.system_loaded);
    assert_eq!(docs.fonts.families, vec!["Noto Sans".to_string()]);

    session
        .execute(CommandInvocation::new("painter.doc.new", json!({ "width": 800, "height": 600, "title": "Hero" })))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Ink" })))?;
    {
        let docs = session.slot::<PainterDocumentSlot>()?;
        assert!(!docs.splash_open);
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing active doc".into()))?;
        assert_eq!(doc.layers.len(), 2);
        assert_eq!(doc.layers[1].name, "Ink");
    }

    session.execute(CommandInvocation::new("painter.layer.setBlend", json!({ "id": 2, "blend": "multiply" })))?;
    session.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "id": 2, "opacity": 0.6 })))?;
    session.execute(CommandInvocation::new("painter.view.zoomSet", json!({ "zoom": 2.0 })))?;

    session.undo()?;
    session.execute(CommandInvocation::new("painter.doc.composite", json!({})))?;

    session.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "type" })))?;
    let ws = session.slot::<PainterState>()?;
    assert_eq!(ws.active_tool, PainterTool::Type);
    let docs_after = session.slot::<PainterDocumentSlot>()?;
    assert!(docs_after.fonts.system_loaded);
    Ok(())
}

#[test]
fn interactive_stroke_is_single_undo_step_and_fill_eyedrop_work() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 128, "height": 128, "title": "PaintTest" }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 10.0, "hardness": 100.0, "opacity": 100.0, "color": [10, 200, 30, 255] }),
    ))?;

    let history_before = session.history_entries().len();
    session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 20.0 })))?;
    session.execute(CommandInvocation::new(
        "painter.stroke.move",
        json!({ "points": [{ "x": 30.0, "y": 20.0 }, { "x": 40.0, "y": 20.0 }] }),
    ))?;
    // Mid-stroke moves must NOT pollute Undo stack yet.
    assert_eq!(session.history_entries().len(), history_before);
    session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;
    assert_eq!(session.history_entries().len(), history_before + 1);

    // Eyedrop painted pixel -> green; undo -> white canvas again!
    let drop = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 30.0, "y": 20.0 })))?;
    assert_eq!(drop.data.get("color"), Some(&json!([10, 200, 30, 255])));

    session.undo()?;
    let after_undo =
        session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 30.0, "y": 20.0 })))?;
    assert_eq!(after_undo.data.get("color"), Some(&json!([255, 255, 255, 255])));

    // Redo restores the stroke cleanly.
    session.redo()?;
    let after_redo =
        session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 30.0, "y": 20.0 })))?;
    assert_eq!(after_redo.data.get("color"), Some(&json!([10, 200, 30, 255])));

    // Paint bucket fills background cleanly with new FG color (stays white -> red on untouched corner).
    session.execute(CommandInvocation::new("painter.brush.set", json!({ "color": [200, 40, 80, 255] })))?;
    session.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 100.0, "y": 100.0 })))?;
    let filled = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 100.0, "y": 100.0 })))?;
    assert_eq!(filled.data.get("color"), Some(&json!([200, 40, 80, 255])));

    // Color set accepts hex, preserves chromatic hue, and swatches.add stores unique entry.
    session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": "#1188EE" })))?;
    let before_swatches = session.slot::<PainterState>()?.swatches.len();
    session.execute(CommandInvocation::new("painter.swatches.add", json!({ "name": "Azure" })))?;
    session.execute(CommandInvocation::new("painter.swatches.add", json!({ "name": "Dup" })))?;
    assert_eq!(session.slot::<PainterState>()?.swatches.len(), before_swatches + 1);
    Ok(())
}

#[test]
fn selection_clipboard_move_and_crop_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 100, "height": 100, "title": "SelCrop" }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 30.0, "hardness": 100.0, "opacity": 100.0, "color": [12, 120, 220, 255] }),
    ))?;

    // Select `[20, 40) x [20, 40)` then stroke across `[10..40]` -> outside selection stays white.
    session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 20.0, "y0": 20.0, "x1": 40.0, "y1": 40.0 }),
    ))?;
    session.execute(CommandInvocation::new("painter.stroke.apply", json!({ "x": 20.0, "y": 30.0 })))?;
    let inside = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 25.0, "y": 30.0 })))?;
    let outside = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 15.0, "y": 30.0 })))?;
    assert_eq!(inside.data.get("color"), Some(&json!([12, 120, 220, 255])));
    assert_eq!(outside.data.get("color"), Some(&json!([255, 255, 255, 255])));

    // Copy & Paste in Place creates layer 2 at original (20, 20), Move shifts layer 2 pixels right by 30 px.
    session.execute(CommandInvocation::new("painter.edit.copy", json!({})))?;
    session.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;
    session.execute(CommandInvocation::new("painter.edit.pasteInPlace", json!({})))?;
    session.execute(CommandInvocation::new("painter.layer.move", json!({ "dx": 30, "dy": 0 })))?;
    let moved = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 55.0, "y": 30.0 })))?;
    assert_eq!(moved.data.get("color"), Some(&json!([12, 120, 220, 255])));

    // Crop to `[50, 20) .. [90, 60)` (40x40) -> pixel at `(55, 30)` moves to `(5, 10)`, Undo restores 100x100.
    session.execute(CommandInvocation::new("painter.doc.crop", json!({ "x0": 50, "y0": 20, "x1": 90, "y1": 60 })))?;
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
        Some((40, 40))
    );
    let cropped = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 5.0, "y": 10.0 })))?;
    assert_eq!(cropped.data.get("color"), Some(&json!([12, 120, 220, 255])));

    session.undo()?;
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
        Some((100, 100))
    );
    Ok(())
}

#[test]
fn new_document_modal_and_clipboard_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();

    session.execute(CommandInvocation::new("painter.newDocDialog.open", json!({})))?;
    assert!(session.slot::<PainterDocumentSlot>()?.new_doc_modal.is_some());

    session.execute(CommandInvocation::new("painter.newDocDialog.selectCategory", json!({ "category": "print" })))?;
    session.execute(CommandInvocation::new("painter.newDocDialog.selectPreset", json!({ "id": "print-a4" })))?;
    session.execute(CommandInvocation::new(
        "painter.newDocDialog.update",
        json!({ "swap_orientation": true, "bg_preset": "transparent", "bg_mode": "canvas_color" }),
    ))?;
    session.execute(CommandInvocation::new("painter.newDocDialog.savePreset", json!({})))?;
    assert_eq!(session.slot::<PainterDocumentSlot>()?.user_presets.len(), 1);

    session.execute(CommandInvocation::new("painter.newDocDialog.confirm", json!({})))?;
    let docs = session.slot::<PainterDocumentSlot>()?;
    assert!(docs.new_doc_modal.is_none());
    assert!(!docs.splash_open);
    let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing created doc".into()))?;
    assert_eq!((doc.size.width, doc.size.height, doc.dpi), (3508, 2480, 300));
    assert_eq!(doc.layers.len(), 2);

    // Copy & New Document from Clipboard
    session.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 0, "y0": 0, "x1": 64, "y1": 32 })))?;
    session.execute(CommandInvocation::new("painter.edit.copy", json!({})))?;
    session.execute(CommandInvocation::new("painter.doc.newFromClipboard", json!({})))?;
    let clip_doc = session
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .ok_or_else(|| EngineError::Failed("missing clip doc".into()))?;
    assert_eq!((clip_doc.size.width, clip_doc.size.height), (64, 32));
    Ok(())
}

#[test]
fn photoshop_clipboard_paste_non_destructive_and_new_doc_preset() -> Result<()> {
    let mut session = boot_painter_session();
    session
        .execute(CommandInvocation::new("painter.doc.new", json!({ "width": 20, "height": 20, "title": "PastePS" })))?;
    // Add a top layer so we have [L1 (idx 0), L2 (idx 1)], then select L1 (bottom) as active.
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Top" })))?;
    let base_id = session
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.layers.first().map(|l| l.id))
        .ok_or_else(|| EngineError::Failed("missing base layer".into()))?;
    session.execute(CommandInvocation::new("painter.layer.select", json!({ "id": base_id })))?;

    // Inject a 30x10 red system clipboard image (wider than the 20x20 canvas -> must NOT clip out-of-bounds pixels).
    let mut red_rgba = vec![0u8; 30 * 10 * 4];
    for px in red_rgba.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[200, 40, 20, 255]);
    }
    // Put a unique green marker pixel at local (0, 0) which lands at world x = -5 (out of canvas bounds!).
    red_rgba[0..4].copy_from_slice(&[10, 240, 30, 255]);
    session.execute(CommandInvocation::new(
        "painter.clipboard.set",
        json!({ "width": 30, "height": 10, "rgba": red_rgba, "from_system": true }),
    ))?;

    // Paste: must create a NEW raster layer (never flatten), inserted directly ABOVE base_id (index 1, below "Top"),
    // centered on canvas at (-5, 5), keeping the out-of-bounds green pixel at (-5, 5) intact!
    let res = session.execute(CommandInvocation::new("painter.edit.paste", json!({})))?;
    assert_eq!(res.data.get("x"), Some(&json!(-5)));
    assert_eq!(res.data.get("y"), Some(&json!(5)));
    {
        let docs = session.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        assert_eq!(doc.layers.len(), 3);
        let pasted_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("missing active".into()))?;
        assert_eq!(doc.layers[1].id, pasted_id, "pasted layer must insert directly above active layer");
        assert_eq!(doc.layers[2].name, "Top");
        let crate::doc::LayerKind::Raster(surf) = &doc.layers[1].kind else {
            return Err(EngineError::Failed("expected raster layer".into()));
        };
        assert_eq!(surf.read_pixel(-5, 5), [10, 240, 30, 255], "out-of-bounds pixel must be preserved");
    }

    // Move pasted layer right by +6 px -> green marker moves from (-5, 5) to (1, 5) inside canvas!
    session.execute(CommandInvocation::new("painter.layer.move", json!({ "dx": 6, "dy": 0 })))?;
    let sampled = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 1.0, "y": 5.0 })))?;
    assert_eq!(sampled.data.get("color"), Some(&json!([10, 240, 30, 255])));

    // Selection-centered Paste: select [10, 20) x [0, 10) and paste 4x4 -> lands at (13, 3) and clears selection.
    let blue_4x4 = [0u8, 80, 255, 255].repeat(16);
    session.execute(CommandInvocation::new(
        "painter.clipboard.set",
        json!({ "width": 4, "height": 4, "rgba": blue_4x4, "from_system": true }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 10.0, "y0": 0.0, "x1": 20.0, "y1": 10.0 }),
    ))?;
    let sel_paste = session.execute(CommandInvocation::new("painter.edit.paste", json!({})))?;
    assert_eq!(sel_paste.data.get("x"), Some(&json!(13)));
    assert_eq!(sel_paste.data.get("y"), Some(&json!(3)));
    assert!(
        session.slot::<PainterDocumentSlot>()?.active_doc().is_some_and(|d| d.selection.is_none()),
        "selection should be cleared after selection-centered paste"
    );

    // Copy Merged composites all visible layers inside selection.
    session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 13.0, "y0": 3.0, "x1": 17.0, "y1": 7.0 }),
    ))?;
    let merged = session.execute(CommandInvocation::new("painter.edit.copyMerged", json!({})))?;
    assert_eq!(merged.data.get("width"), Some(&json!(4)));
    assert_eq!(merged.data.get("height"), Some(&json!(4)));
    let clip = session
        .slot::<PainterState>()?
        .clipboard
        .clone()
        .ok_or_else(|| EngineError::Failed("missing merged clip".into()))?;
    assert_eq!(&clip.rgba[0..4], &[0, 80, 255, 255]);

    // New Document modal: selecting preset "clipboard" applies 4x4 px @ 72 PPI, and newFromClipboard closes modal.
    session.execute(CommandInvocation::new("painter.newDocDialog.open", json!({})))?;
    session.execute(CommandInvocation::new("painter.newDocDialog.selectPreset", json!({ "id": "clipboard" })))?;
    {
        let modal = session
            .slot::<PainterDocumentSlot>()?
            .new_doc_modal
            .as_ref()
            .ok_or_else(|| EngineError::Failed("missing modal".into()))?;
        assert_eq!((modal.draft.width_px, modal.draft.height_px, modal.draft.ppi), (4, 4, 72));
    }
    session.execute(CommandInvocation::new("painter.doc.newFromClipboard", json!({})))?;
    let docs = session.slot::<PainterDocumentSlot>()?;
    assert!(docs.new_doc_modal.is_none(), "newFromClipboard must close open New Document modal");
    assert_eq!(docs.active_doc().map(|d| (d.size.width, d.size.height)), Some((4, 4)));
    Ok(())
}

#[test]
fn color_mode_conversion_constrains_pixels_painting_and_supports_undo() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16 })))?;
    // Paint pure vivid green (0, 255, 0) at (4, 4).
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 6.0, "hardness": 100.0, "opacity": 100.0, "color": [0, 255, 0, 255] }),
    ))?;
    session.execute(CommandInvocation::new("painter.stroke.apply", json!({ "x": 4.0, "y": 4.0 })))?;
    let before = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_eq!(before.data.get("color"), Some(&json!([0, 255, 0, 255])));

    // Convert to Grayscale8 -> pixel becomes neutral luminance (r == g == b == 182).
    session.execute(CommandInvocation::new("painter.doc.setColorMode", json!({ "mode": "gray8" })))?;
    let gray_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_eq!(gray_px.data.get("color"), Some(&json!([182, 182, 182, 255])));

    // Painting red on a Grayscale8 document automatically paints grayscale luminance (54, 54, 54).
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 6.0, "hardness": 100.0, "opacity": 100.0, "color": [255, 0, 0, 255] }),
    ))?;
    session.execute(CommandInvocation::new("painter.stroke.apply", json!({ "x": 12.0, "y": 12.0 })))?;
    let red_on_gray =
        session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 12.0, "y": 12.0 })))?;
    assert_eq!(red_on_gray.data.get("color"), Some(&json!([54, 54, 54, 255])));

    // Undo stroke + Undo setColorMode -> original vivid green is restored!
    session.undo()?;
    session.undo()?;
    let restored = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_eq!(restored.data.get("color"), Some(&json!([0, 255, 0, 255])));

    // Convert to Cmyk8 -> out-of-gamut neon green visibly soft-proofs into printable CMYK gamut.
    session.execute(CommandInvocation::new("painter.doc.setColorMode", json!({ "mode": "cmyk8" })))?;
    let cmyk_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_ne!(cmyk_px.data.get("color"), Some(&json!([0, 255, 0, 255])));

    // Export Rgb16 PNG & Grayscale8 PNG via codecs produces valid PNG headers with expected bit-depth/color-type.
    let tmp_dir = std::env::temp_dir().join("photon_painter_color_mode_export_test");
    std::fs::create_dir_all(&tmp_dir).map_err(|e| EngineError::Failed(e.to_string()))?;
    session.execute(CommandInvocation::new("painter.doc.setColorMode", json!({ "mode": "rgb16" })))?;
    let png16_path = tmp_dir.join("out16.png");
    let doc_ref =
        session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    crate::io::save_document_to_path(doc_ref, &png16_path, 90)?;
    let bytes16 = std::fs::read(&png16_path).map_err(|e| EngineError::Failed(e.to_string()))?;
    // PNG IHDR byte 24 = bit depth (16), byte 25 = color type (6 = RGBA).
    assert_eq!((bytes16[24], bytes16[25]), (16, 6));

    session.execute(CommandInvocation::new("painter.doc.setColorMode", json!({ "mode": "gray8" })))?;
    let png_gray_path = tmp_dir.join("out_gray.png");
    let doc_gray =
        session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    crate::io::save_document_to_path(doc_gray, &png_gray_path, 90)?;
    let bytes_gray = std::fs::read(&png_gray_path).map_err(|e| EngineError::Failed(e.to_string()))?;
    // PNG IHDR byte 24 = bit depth (8), byte 25 = color type (4 = Grayscale+Alpha).
    assert_eq!((bytes_gray[24], bytes_gray[25]), (8, 4));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

#[test]
fn document_background_backdrop_and_clone_to_layer_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 16, "height": 16, "transparent": true }),
    ))?;
    // Initially transparent backdrop -> sampled pixel is [0, 0, 0, 0].
    let initial = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 8.0, "y": 8.0 })))?;
    assert_eq!(initial.data.get("color"), Some(&json!([0, 0, 0, 0])));

    // Set hard-locked document background to blue -> compositor renders blue backdrop beneath empty layer.
    session.execute(CommandInvocation::new("painter.doc.setBackground", json!({ "rgba": [20, 80, 210, 255] })))?;
    let blue = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 8.0, "y": 8.0 })))?;
    assert_eq!(blue.data.get("color"), Some(&json!([20, 80, 210, 255])));

    // Clone Background to Layer twice -> auto-numbered "Background Layer" and "Background Layer 2".
    let c1 = session.execute(CommandInvocation::new("painter.doc.cloneBackgroundToLayer", json!({})))?;
    assert_eq!(c1.data.get("name"), Some(&json!("Background Layer")));
    let c2 = session.execute(CommandInvocation::new("painter.doc.cloneBackgroundToLayer", json!({})))?;
    assert_eq!(c2.data.get("name"), Some(&json!("Background Layer 2")));

    // Resetting backdrop to transparent keeps the cloned raster layers intact!
    session.execute(CommandInvocation::new("painter.doc.setBackground", json!({ "rgba": [0, 0, 0, 0] })))?;
    let still_blue = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 8.0, "y": 8.0 })))?;
    assert_eq!(still_blue.data.get("color"), Some(&json!([20, 80, 210, 255])));

    // Undo restores previous background_rgba & removes cloned layers cleanly.
    session.undo()?;
    session.undo()?;
    session.undo()?;
    assert_eq!(session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.layers.len()), Some(1));
    Ok(())
}

#[test]
fn floating_right_sidebar_mode_and_pin_commands_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    assert_eq!(session.slot::<PainterState>()?.right_sidebar_mode, crate::RightSidebarMode::Docked);
    assert!(!session.slot::<PainterState>()?.floating_sidebar_pinned);

    session.execute(CommandInvocation::new("painter.view.toggleSidebarFloating", json!({})))?;
    assert_eq!(session.slot::<PainterState>()?.right_sidebar_mode, crate::RightSidebarMode::Floating);

    session.execute(CommandInvocation::new("painter.view.toggleSidebarPinned", json!({})))?;
    assert!(session.slot::<PainterState>()?.floating_sidebar_pinned);

    session.execute(CommandInvocation::new("painter.view.toggleSidebarFlyout", json!({ "id": "color" })))?;
    assert_eq!(session.slot::<PainterDocumentSlot>()?.right_flyout.as_deref(), Some("color"));

    session.execute(CommandInvocation::new("painter.view.setSidebarMode", json!({ "mode": "docked" })))?;
    assert_eq!(session.slot::<PainterState>()?.right_sidebar_mode, crate::RightSidebarMode::Docked);
    assert!(session.slot::<PainterDocumentSlot>()?.right_flyout.is_none());
    Ok(())
}

#[test]
fn brush_section_enable_flags_preserve_stored_sliders() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "scatter": 45.0, "size_jitter": 60.0, "taper_start": 32.0 }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "scattering_enabled": false, "shape_dynamics_enabled": false, "taper_enabled": false }),
    ))?;
    {
        let ws = session.slot_mut::<PainterState>()?;
        // Stored slider values are preserved even while sections are toggled off.
        assert_eq!(ws.brush_scatter, 45.0);
        assert_eq!(ws.brush_size_jitter, 60.0);
        assert_eq!(ws.brush_taper_start, 32.0);
        let resolved = crate::paint_handlers::resolve_brush_params(ws, &json!({}));
        assert_eq!(resolved.scatter, 0.0);
        assert_eq!(resolved.size_jitter, 0.0);
        assert_eq!(resolved.taper_start, 0.0);
    }
    session.execute(CommandInvocation::new("painter.brush.set", json!({ "scattering_enabled": true })))?;
    let ws = session.slot_mut::<PainterState>()?;
    let resolved = crate::paint_handlers::resolve_brush_params(ws, &json!({}));
    assert_eq!(resolved.scatter, 45.0);
    Ok(())
}

#[test]
fn vibrance_temperature_and_tint_adjustment_works_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16 })))?;
    // Paint neutral mid-gray (128, 128, 128).
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 12.0, "hardness": 100.0, "opacity": 100.0, "color": [128, 128, 128, 255] }),
    ))?;
    session.execute(CommandInvocation::new("painter.stroke.apply", json!({ "x": 8.0, "y": 8.0 })))?;

    // Warm temperature (+80) shifts R up and B down on neutral gray.
    session.execute(CommandInvocation::new(
        "painter.adjust.vibrance",
        json!({ "vibrance": 30.0, "saturation": 0.0, "temperature": 80.0, "tint": 0.0 }),
    ))?;
    let warm = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 8.0, "y": 8.0 })))?;
    let arr =
        warm.data.get("color").and_then(|v| v.as_array()).ok_or_else(|| EngineError::Failed("missing color".into()))?;
    let r = arr[0].as_u64().unwrap_or(0);
    let b = arr[2].as_u64().unwrap_or(0);
    assert!(r > 128 && b < 128, "warm temperature should increase R ({r}) and decrease B ({b})");

    // Undo restores neutral gray.
    session.undo()?;
    let restored = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 8.0, "y": 8.0 })))?;
    assert_eq!(restored.data.get("color"), Some(&json!([128, 128, 128, 255])));
    Ok(())
}

#[test]
fn vector_boolean_combine_break_apart_fill_rule_and_toggle_closed_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    // Create two overlapping vector rectangles on separate layers.
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 8.0, "y0": 8.0, "x1": 40.0, "y1": 40.0, "fill_color": [220, 40, 40, 255], "new_layer": true }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 24.0, "y0": 8.0, "x1": 56.0, "y1": 40.0, "fill_color": [40, 40, 220, 255], "new_layer": true }),
    ))?;
    // Both overlapping rectangles land inside a single auto-created Vector Layer container.
    let vec_children = |s: &Session| -> Option<usize> {
        s.slot::<PainterDocumentSlot>().ok()?.active_doc()?.layers.get(1).and_then(|l| match &l.kind {
            crate::LayerKind::Group { children, vector_layer: true, .. } => Some(children.len()),
            _ => None,
        })
    };
    assert_eq!(session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.layers.len()), Some(2));
    assert_eq!(vec_children(&session), Some(2));

    // Geometric Boolean Subtract merges the 2 overlapping rectangles into 1 clean rectangle [8,24]x[8,40].
    let res = session.execute(CommandInvocation::new("painter.path.boolean", json!({ "op": "subtract" })))?;
    assert_eq!(res.data.get("subpaths"), Some(&json!(1)));
    assert_eq!(vec_children(&session), Some(1));

    // Fill Rule & Toggle Closed work and undo cleanly.
    session.execute(CommandInvocation::new("painter.path.setFillRule", json!({ "rule": "even_odd" })))?;
    let toggled = session.execute(CommandInvocation::new("painter.path.toggleClosed", json!({})))?;
    assert_eq!(toggled.data.get("closed"), Some(&json!(false)));
    session.undo()?;

    // Add a second vector object in the same Vector Layer, Combine into 1 compound object (2 subpaths), then Break Apart back to 2.
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 32.0, "y0": 8.0, "x1": 56.0, "y1": 40.0, "fill_color": [40, 40, 220, 255], "new_layer": true }),
    ))?;
    assert_eq!(vec_children(&session), Some(2));
    let merged = session.execute(CommandInvocation::new("painter.path.combineLayers", json!({})))?;
    assert_eq!(merged.data.get("subpaths"), Some(&json!(2)));
    assert_eq!(vec_children(&session), Some(1));

    let split = session.execute(CommandInvocation::new("painter.path.breakApart", json!({})))?;
    assert_eq!(split.data.get("count"), Some(&json!(2)));
    assert_eq!(vec_children(&session), Some(2));
    Ok(())
}

#[test]
fn vector_geom_ops_stroke_to_path_simplify_offset_and_from_selection_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 80, "height": 80 })))?;

    // Selection to Path traces rectangular selection [10, 50) x [10, 40) into a clean closed Vector layer.
    session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 10.0, "y0": 10.0, "x1": 50.0, "y1": 40.0 }),
    ))?;
    let from_sel = session.execute(CommandInvocation::new("painter.path.fromSelection", json!({})))?;
    assert_eq!(from_sel.data.get("subpaths"), Some(&json!(1)));

    // Offset Path expands outward cleanly without panicking.
    session.execute(CommandInvocation::new("painter.path.offset", json!({ "distance": 4.0 })))?;

    // Simplify Path runs cleanly on active vector layer.
    session.execute(CommandInvocation::new("painter.path.simplify", json!({ "tolerance": 1.0 })))?;

    // Stroke to Path converts a stroked rectangle into a filled outline with stroke cleared.
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({
            "kind": "rectangle",
            "x0": 12.0, "y0": 12.0, "x1": 48.0, "y1": 48.0,
            "fill_enabled": false,
            "stroke_enabled": true,
            "stroke_width": 6.0,
            "stroke_color": [20, 120, 240, 255],
            "new_layer": true
        }),
    ))?;
    let stp = session.execute(CommandInvocation::new("painter.path.strokeToPath", json!({})))?;
    assert!(stp.data.get("subpaths").and_then(|v| v.as_u64()).unwrap_or(0) >= 1);
    let has_stroke = session
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer())
        .is_some_and(|l| matches!(&l.kind, crate::doc::LayerKind::Vector(v) if v.stroke.is_some()));
    assert!(!has_stroke, "strokeToPath must convert stroke into fill and clear stroke");
    Ok(())
}

#[test]
fn tab_close_commands_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    for name in ["A", "B", "C", "D"] {
        session.execute(CommandInvocation::new("painter.doc.new", json!({ "title": name })))?;
    }
    let ids: Vec<u64> = session.slot::<PainterDocumentSlot>()?.documents.iter().map(|d| d.id).collect();
    assert_eq!(ids.len(), 4);

    // Close right of B -> removes C, D
    session.execute(CommandInvocation::new("painter.doc.closeRight", json!({ "id": ids[1] })))?;
    assert_eq!(session.slot::<PainterDocumentSlot>()?.documents.len(), 2);

    // Paint on A so A is dirty; B stays saved -> closeSaved removes only B
    session.execute(CommandInvocation::new("painter.doc.select", json!({ "id": ids[0] })))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({})))?;
    session.execute(CommandInvocation::new("painter.doc.closeSaved", json!({})))?;
    let rem: Vec<u64> = session.slot::<PainterDocumentSlot>()?.documents.iter().map(|d| d.id).collect();
    assert_eq!(rem, vec![ids[0]]);

    // Re-add E, F -> closeOthers(E) prompts Unsaved Changes for dirty A -> Cancel keeps all, Discard leaves only E
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "title": "E" })))?;
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "title": "F" })))?;
    let e_id = session.slot::<PainterDocumentSlot>()?.documents[1].id;
    let prompt_res = session.execute(CommandInvocation::new("painter.doc.closeOthers", json!({ "id": e_id })))?;
    assert_eq!(prompt_res.data.get("prompted").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(session.slot::<PainterDocumentSlot>()?.documents.len(), 3);
    assert!(session.slot::<PainterDocumentSlot>()?.pending_unsaved.is_some());

    // Esc/Cancel via ui.dialog.cancel runs cancel_command (`painter.doc.unsavedCancel`) and clears pending_unsaved
    session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
    assert_eq!(session.slot::<PainterDocumentSlot>()?.documents.len(), 3);
    assert!(session.slot::<PainterDocumentSlot>()?.pending_unsaved.is_none());

    // Re-trigger closeOthers(E) and click Don't Save (`discard`)
    session.execute(CommandInvocation::new("painter.doc.closeOthers", json!({ "id": e_id })))?;
    session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "discard" })))?;
    assert_eq!(session.slot::<PainterDocumentSlot>()?.documents.iter().map(|d| d.id).collect::<Vec<_>>(), vec![e_id]);
    assert!(session.slot::<PainterDocumentSlot>()?.pending_unsaved.is_none());

    // Clean E closes immediately via closeAll without prompt
    session.execute(CommandInvocation::new("painter.doc.closeAll", json!({})))?;
    assert!(session.slot::<PainterDocumentSlot>()?.documents.is_empty());
    assert!(session.slot::<PainterDocumentSlot>()?.splash_open);
    Ok(())
}

#[test]
fn unsaved_dialog_save_existing_and_untitled_flow() -> Result<()> {
    let mut session = boot_painter_session();
    let dir = std::env::temp_dir().join(format!("photoncz_unsaved_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(e.to_string()))?;
    let ora_path = dir.join("saved.ora");

    // Doc 1: saved to disk, then dirtied
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 32, "height": 32, "title": "SavedDoc" }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.doc.export",
        json!({ "path": ora_path.to_string_lossy(), "quality": 92 }),
    ))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "DirtyLayer" })))?;
    let saved_doc_id = session
        .slot::<PainterDocumentSlot>()?
        .active_id
        .ok_or_else(|| EngineError::Failed("missing saved_doc_id".into()))?;

    // Doc 2: untitled, dirtied
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 32, "height": 32, "title": "Untitled-2" }),
    ))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "DirtyUntitled" })))?;
    let untitled_id = session
        .slot::<PainterDocumentSlot>()?
        .active_id
        .ok_or_else(|| EngineError::Failed("missing untitled_id".into()))?;

    // Doc 3: clean untitled
    session
        .execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "title": "Clean" })))?;

    // closeAll prompts Unsaved Changes for Doc 1 and Doc 2
    let prompt_out =
        session.execute(CommandInvocation::new("painter.doc.closeAll", json!({ "for_app_exit": true })))?;
    assert_eq!(prompt_out.data.get("prompted").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(prompt_out.data.get("dirty_count").and_then(|v| v.as_u64()), Some(2));
    {
        let ui = session.slot::<photon_painter_engine_ui::UiState>()?;
        assert_eq!(ui.dialogs.last().map(|d| d.kind.as_str()), Some("painter.unsaved"));
    }

    // Pressing Save auto-saves & closes Doc 1 (has file_path), switches to Doc 2, and asks shell for a Save As path
    session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "save" })))?;
    {
        let docs = session.slot::<PainterDocumentSlot>()?;
        assert!(!docs.documents.iter().any(|d| d.id == saved_doc_id));
        assert_eq!(docs.active_id, Some(untitled_id));
        let pending = docs.pending_unsaved.as_ref().ok_or_else(|| EngineError::Failed("expected pending".into()))?;
        assert!(pending.needs_save_dialog);
        assert!(pending.for_app_exit);
    }

    // Shell completes OS SaveFile dialog via export(mark_saved: true) + unsavedResolve(save)
    let export_path = dir.join("untitled2.png");
    session.execute(CommandInvocation::new(
        "painter.doc.export",
        json!({ "path": export_path.to_string_lossy(), "quality": 92, "mark_saved": true }),
    ))?;
    let done = session.execute(CommandInvocation::new("painter.doc.unsavedResolve", json!({ "action": "save" })))?;
    assert_eq!(done.data.get("resolved").and_then(|v| v.as_bool()), Some(true));
    assert!(session.slot::<PainterDocumentSlot>()?.documents.is_empty());
    assert!(session.slot::<PainterDocumentSlot>()?.pending_unsaved.is_none());
    assert!(ora_path.exists());
    assert!(export_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn image_size_canvas_size_color_mode_crop_and_about_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "title": "ResizeTest", "width": 40, "height": 20 }),
    ))?;

    // Image Size via dialog confirm + Undo
    session.execute(CommandInvocation::new("painter.dialog.imageSize", json!({})))?;
    session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "width", "value": 80 })))?;
    session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "height", "value": 40 })))?;
    session.execute(CommandInvocation::new("ui.dialog.confirm", json!({})))?;
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
        Some((80, 40))
    );
    session.undo()?;
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
        Some((40, 20))
    );

    // Canvas Size via dialog confirm + Undo
    session.execute(CommandInvocation::new("painter.dialog.canvasSize", json!({})))?;
    session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "width", "value": 60 })))?;
    session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "anchor", "value": "Top-Left" })))?;
    session.execute(CommandInvocation::new("ui.dialog.confirm", json!({})))?;
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
        Some((60, 20))
    );

    // Color mode + Selection Crop without explicit coords + About dialog
    session.execute(CommandInvocation::new("painter.doc.setColorMode", json!({ "mode": "gray8" })))?;
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| d.color_mode),
        Some(crate::ColorMode::Grayscale8)
    );
    session.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 4, "y0": 2, "x1": 24, "y1": 12 })))?;
    session.execute(CommandInvocation::new("painter.doc.crop", json!({})))?;
    assert_eq!(
        session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
        Some((20, 10))
    );
    session.execute(CommandInvocation::new("painter.dialog.about", json!({})))?;
    {
        let ui = session.slot::<photon_painter_engine_ui::UiState>()?;
        let about = ui.dialogs.last().ok_or_else(|| EngineError::Failed("expected about dialog".into()))?;
        for f in about.resolved_fields(&ui.i18n, ui.locale) {
            assert!(!f.label.starts_with("painter.") && !f.label.starts_with("ui."), "untranslated label: {}", f.label);
        }
        assert_eq!(about.buttons[0].resolved_label(&ui.i18n, ui.locale), "OK");
    }
    // Header `[X]` close button emits `button_id: "cancel"` even on OK-only dialogs.
    session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "cancel" })))?;
    assert!(session.slot::<photon_painter_engine_ui::UiState>()?.dialogs.is_empty());
    session.execute(CommandInvocation::new("painter.dialog.about", json!({})))?;
    session.execute(CommandInvocation::new("ui.dialog.pressButton", json!({ "button_id": "confirm" })))?;
    assert!(session.slot::<photon_painter_engine_ui::UiState>()?.dialogs.is_empty());
    Ok(())
}

#[test]
fn adjustments_filters_histogram_and_live_preview_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })))?;

    // Paint a colored block on Background/Layer
    session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [200, 100, 50, 255] })))?;
    session.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 0, "y0": 0, "x1": 16, "y1": 16 })))?;
    session.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 4.0, "y": 4.0 })))?;

    // Invert inside selection + Undo restores exact color
    session.execute(CommandInvocation::new("painter.adjust.invert", json!({})))?;
    let inverted = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_eq!(inverted.data.get("color"), Some(&json!([55, 155, 205, 255])));
    session.undo()?;
    let restored = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_eq!(restored.data.get("color"), Some(&json!([200, 100, 50, 255])));

    // Live Preview modal -> preview change -> cancel rollback -> reopen -> confirm -> Undo rollback!
    session.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;
    session.execute(CommandInvocation::new("painter.dialog.brightnessContrast", json!({})))?;
    session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "brightness", "value": -50 })))?;
    let mid_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_ne!(mid_px.data.get("color"), Some(&json!([200, 100, 50, 255])));
    session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
    let cancelled = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_eq!(cancelled.data.get("color"), Some(&json!([200, 100, 50, 255])));

    session.execute(CommandInvocation::new("painter.dialog.brightnessContrast", json!({})))?;
    session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "brightness", "value": -50 })))?;
    session.execute(CommandInvocation::new("ui.dialog.confirm", json!({})))?;
    session.undo()?;
    let undone_commit =
        session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0 })))?;
    assert_eq!(undone_commit.data.get("color"), Some(&json!([200, 100, 50, 255])));

    // Gaussian Blur + Sharpen + Histogram
    session.execute(CommandInvocation::new("painter.filter.gaussianBlur", json!({ "radius": 2.0 })))?;
    session.execute(CommandInvocation::new("painter.filter.sharpen", json!({ "amount": 50.0, "radius": 1.0 })))?;
    let hist = session.execute(CommandInvocation::new("painter.panel.histogram", json!({})))?;
    assert_eq!(hist.data.get("sample_count"), Some(&json!(1024)));
    Ok(())
}

#[test]
fn vector_shapes_boolean_ops_pen_text_and_rasterize_work_headlessly() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 120, "height": 120, "title": "VecText" }),
    ))?;

    // 1. Create a filled red rectangle on a new Vector layer `[10, 10) .. [90, 90)`.
    session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [220, 40, 40, 255] })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.set",
        json!({ "kind": "rectangle", "add_to_active": true, "path_op": "combine" }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "x0": 10.0, "y0": 10.0, "x1": 90.0, "y1": 90.0 }),
    ))?;
    let center_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 50.0, "y": 50.0 })))?;
    assert_eq!(center_px.data.get("color"), Some(&json!([220, 40, 40, 255])));

    // 2. Boolean Subtract an inner ellipse `[35, 35) .. [65, 65)` from active Vector layer -> center reveals white BG!
    session.execute(CommandInvocation::new(
        "painter.shape.set",
        json!({ "kind": "ellipse", "path_op": "subtract", "add_to_active": true }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "x0": 35.0, "y0": 35.0, "x1": 65.0, "y1": 65.0 }),
    ))?;
    let hole_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 50.0, "y": 50.0 })))?;
    assert_eq!(hole_px.data.get("color"), Some(&json!([255, 255, 255, 255])));
    let rim_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 20.0, "y": 20.0 })))?;
    assert_eq!(rim_px.data.get("color"), Some(&json!([220, 40, 40, 255])));

    // 3. Convert active Vector path into SelectionMask, verify selection, then Pen triangle path.
    session.execute(CommandInvocation::new("painter.path.toSelection", json!({})))?;
    assert!(session.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.selection.as_ref()).is_some());
    session.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;

    session.execute(CommandInvocation::new(
        "painter.shape.set",
        json!({ "add_to_active": false, "path_op": "combine" }),
    ))?;
    session.execute(CommandInvocation::new("painter.pen.begin", json!({ "x": 5.0, "y": 5.0 })))?;
    session.execute(CommandInvocation::new("painter.pen.addPoint", json!({ "x": 25.0, "y": 5.0 })))?;
    session.execute(CommandInvocation::new("painter.pen.addPoint", json!({ "x": 15.0, "y": 20.0 })))?;
    session.execute(CommandInvocation::new("painter.pen.close", json!({ "closed": true })))?;

    // 4. Create a crisp Text layer using bundled Noto Sans & verify ink coverage + Rasterize Layer + Undo.
    session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [10, 20, 200, 255] })))?;
    let text_out = session.execute(CommandInvocation::new(
        "painter.text.create",
        json!({ "body": "HI", "family": "Noto Sans", "size_pt": 48.0, "x": 10.0, "y": 50.0 }),
    ))?;
    let text_layer_id = text_out.data.get("layer_id").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let doc = session
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .ok_or_else(|| EngineError::Failed("missing active doc".into()))?;
    let crate::LayerKind::Text(ref tdata) =
        doc.layer(text_layer_id).ok_or_else(|| EngineError::Failed("missing text layer".into()))?.kind
    else {
        return Err(EngineError::Failed("expected Text layer".into()));
    };
    assert!(!tdata.cache.tiles().is_empty(), "expected non-empty rasterized glyph cache");

    // Rasterize Text layer into Raster pixels cleanly and undo back to Text.
    session.execute(CommandInvocation::new("painter.layer.rasterize", json!({ "id": text_layer_id })))?;
    let rasterized_kind = session
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.layer(text_layer_id))
        .map(|l| l.kind.kind_name());
    assert_eq!(rasterized_kind, Some("Raster"));
    session.undo()?;
    let restored_kind = session
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.layer(text_layer_id))
        .map(|l| l.kind.kind_name());
    assert_eq!(restored_kind, Some("Text"));
    Ok(())
}

#[test]
fn gradient_direct_selection_and_brush_presets_work_with_single_step_undo() -> Result<()> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 64, "height": 64, "title": "Priority6" }),
    ))?;

    // 1. Brush presets: select built-in, save custom, delete custom, reset defaults.
    session.execute(CommandInvocation::new("painter.brushes.select", json!({ "id": "soft_airbrush" })))?;
    assert!((session.slot::<PainterState>()?.brush_size - 72.0).abs() < 1e-3);
    session.execute(CommandInvocation::new("painter.brush.set", json!({ "size": 33.0 })))?;
    assert_eq!(session.slot::<PainterState>()?.active_brush_preset_id, None);
    let added = session.execute(CommandInvocation::new("painter.brushes.add", json!({ "name": "My Ink 33" })))?;
    let custom_id = added.data.get("id").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
    assert!(!custom_id.is_empty());
    session.execute(CommandInvocation::new("painter.brushes.delete", json!({ "id": custom_id })))?;
    session.execute(CommandInvocation::new("painter.brushes.add", json!({ "name": "Temp" })))?;
    let reset_res = session.execute(CommandInvocation::new("painter.brushes.reset", json!({})))?;
    assert_eq!(reset_res.data.get("count"), Some(&json!(crate::tools::default_brush_presets().len())));

    // 2. Gradient tool on active raster layer + Undo.
    session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [255, 0, 0, 255] })))?;
    session
        .execute(CommandInvocation::new("painter.colors.set", json!({ "target": "bg", "color": [0, 0, 255, 255] })))?;
    session.execute(CommandInvocation::new(
        "painter.gradient.set",
        json!({ "kind": "linear", "preset": "fg_bg", "reverse": false, "opacity": 100.0 }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.tool.gradient",
        json!({ "x0": 0.0, "y0": 32.0, "x1": 64.0, "y1": 32.0 }),
    ))?;
    let left_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 1.0, "y": 32.0 })))?;
    let right_px = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 62.0, "y": 32.0 })))?;
    assert_ne!(left_px.data.get("color"), right_px.data.get("color"));
    session.undo()?;
    let undone_bg = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 1.0, "y": 32.0 })))?;
    assert_eq!(undone_bg.data.get("color"), Some(&json!([255, 255, 255, 255])));

    // 3. Direct Selection anchor drag & toggleSmooth on Vector shape + single-step Undo/Redo!
    session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [20, 180, 60, 255] })))?;
    session.execute(CommandInvocation::new(
        "painter.shape.create",
        json!({ "kind": "rectangle", "x0": 10.0, "y0": 10.0, "x1": 30.0, "y1": 30.0 }),
    ))?;
    let hit = session.execute(CommandInvocation::new(
        "painter.path.moveNodeBegin",
        json!({ "x": 30.0, "y": 30.0, "tolerance": 6.0 }),
    ))?;
    assert_eq!(hit.data.get("hit"), Some(&json!(true)));
    session.execute(CommandInvocation::new("painter.path.moveNodeStep", json!({ "x": 55.0, "y": 55.0 })))?;
    session.execute(CommandInvocation::new("painter.path.moveNodeEnd", json!({})))?;
    // After extending bottom-right anchor from (30,30) to (55,55), pixel (40,40) is green!
    let extended = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 40.0, "y": 40.0 })))?;
    assert_eq!(extended.data.get("color"), Some(&json!([20, 180, 60, 255])));
    // 1 Undo restores original rectangle so (40,40) is white again!
    session.undo()?;
    let reverted = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 40.0, "y": 40.0 })))?;
    assert_eq!(reverted.data.get("color"), Some(&json!([255, 255, 255, 255])));

    // Zero-delta anchor click must NOT push a no-op entry onto Undo history.
    let hist_before_click = session.history_entries().len();
    session.execute(CommandInvocation::new(
        "painter.path.moveNodeBegin",
        json!({ "x": 10.0, "y": 10.0, "tolerance": 6.0 }),
    ))?;
    let click_end = session.execute(CommandInvocation::new("painter.path.moveNodeEnd", json!({})))?;
    assert_eq!(click_end.data.get("moved"), Some(&json!(false)));
    assert_eq!(session.history_entries().len(), hist_before_click);

    // Smooth toggle on selected node works cleanly, then Alt-break handle drag disables smooth.
    let smooth_res = session.execute(CommandInvocation::new("painter.path.toggleSmooth", json!({})))?;
    assert_eq!(smooth_res.data.get("smooth"), Some(&json!(true)));
    session.execute(CommandInvocation::new(
        "painter.path.moveNodeBegin",
        json!({ "subpath_idx": 0, "knot_idx": 0, "handle": "out_ctrl", "x": 10.0, "y": 10.0, "break_smooth": true }),
    ))?;
    session.execute(CommandInvocation::new("painter.path.moveNodeStep", json!({ "x": 20.0, "y": 14.0 })))?;
    session.execute(CommandInvocation::new("painter.path.moveNodeEnd", json!({})))?;
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("doc".into()))?;
    let crate::LayerKind::Vector(ref vd) = doc.active_layer().ok_or_else(|| EngineError::Failed("layer".into()))?.kind
    else {
        return Err(EngineError::Failed("expected vector layer".into()));
    };
    assert!(!vd.path.subpaths[0].knots[0].smooth);
    Ok(())
}

#[test]
fn painter_open_history_persists_across_sessions_and_deduplicates_paths() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("photon_painter_painter_history_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(e.to_string()))?;
    let history_path = dir.join("painter_history.json");
    let img_a = dir.join("alpha.png");
    let img_b = dir.join("beta.png");
    let rgba = vec![255u8; 4 * 4 * 4];
    photon_painter_codecs::save_rgba8_png(&img_a, 4, 4, &rgba)?;
    photon_painter_codecs::save_rgba8_png(&img_b, 4, 4, &rgba)?;

    // Session 1: open alpha, open beta, re-open alpha (dedups tab + moves alpha to top)
    let mut s1 = boot_painter_session();
    attach_painter_history_storage(&mut s1, Some(history_path.clone()))?;
    s1.execute(CommandInvocation::new("painter.doc.open", json!({ "path": img_a.to_string_lossy() })))?;
    s1.execute(CommandInvocation::new("painter.doc.open", json!({ "path": img_b.to_string_lossy() })))?;
    let reopened =
        s1.execute(CommandInvocation::new("painter.doc.open", json!({ "path": img_a.to_string_lossy() })))?;
    assert_eq!(reopened.data.get("format"), Some(&json!("already_open")));
    assert_eq!(s1.slot::<PainterDocumentSlot>()?.documents.len(), 2);

    // Session 2: fresh session loads persisted open history in MRU order [alpha, beta]
    let mut s2 = boot_painter_session();
    attach_painter_history_storage(&mut s2, Some(history_path.clone()))?;
    let recent = &s2.slot::<PainterDocumentSlot>()?.recent_files;
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].file_name, "alpha.png");
    assert_eq!(recent[1].file_name, "beta.png");

    // Remove beta and verify persistence
    let beta_path = recent[1].path.clone();
    s2.execute(CommandInvocation::new("painter.doc.removeRecent", json!({ "path": beta_path })))?;

    let mut s3 = boot_painter_session();
    attach_painter_history_storage(&mut s3, Some(history_path.clone()))?;
    assert_eq!(s3.slot::<PainterDocumentSlot>()?.recent_files.len(), 1);
    assert_eq!(s3.slot::<PainterDocumentSlot>()?.recent_files[0].file_name, "alpha.png");

    // Clear all and verify persistence
    s3.execute(CommandInvocation::new("painter.doc.clearRecent", json!({})))?;
    let mut s4 = boot_painter_session();
    attach_painter_history_storage(&mut s4, Some(history_path))?;
    assert!(s4.slot::<PainterDocumentSlot>()?.recent_files.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn move_phase1_translates_group_mask_snaps_bbox_and_rolls_back_cleanly() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 120, "height": 120, "transparent": true })))?;

    // Paint a 20x20 square at (40, 40)..(60, 60) on active layer, attach a mask at (40, 40)..(60, 60).
    let layer_id = s
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer_id)
        .ok_or_else(|| EngineError::Failed("missing active layer".into()))?;
    {
        let docs = s.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        let surf = doc.raster_surface_mut(layer_id).map_err(EngineError::Failed)?;
        *surf = crate::TiledSurface::solid_rect(
            crate::PixelRect::new(40, 40, 60, 60),
            photon_painter_engine_ui::Rgba8::rgb(220, 40, 40),
        );
        let mut mask = crate::LayerMask::hide_all();
        for y in 40..60 {
            for x in 40..60 {
                mask.write_raw_byte(x, y, 255);
            }
        }
        if let Some(l) = doc.layer_mut(layer_id) {
            l.mask = Some(mask);
        }
    }

    // 1. Guide at x = 20: moving left by -17 (x0 = 40 - 17 = 23) snaps bbox left edge to x = 20 (dx = -20)!
    s.execute(CommandInvocation::new("painter.guides.add", json!({ "horizontal": false, "pos_px": 20.0 })))?;
    let rev_before = s.slot::<PainterDocumentSlot>()?.active_doc().map_or(0, |d| d.revision);
    let dirty_before = s.slot::<PainterDocumentSlot>()?.active_doc().is_some_and(|d| d.dirty);
    s.execute(CommandInvocation::new("painter.layer.moveBegin", json!({})))?;
    let step = s.execute(CommandInvocation::new("painter.layer.moveStep", json!({ "dx": -17.0, "dy": 0.0 })))?;
    assert_eq!(step.data.get("dx"), Some(&json!(-20)));

    // 2. Cancel restores layer, mask, revision, and dirty state.
    s.execute(CommandInvocation::new("painter.layer.moveCancel", json!({})))?;
    {
        let docs = s.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        assert_eq!(doc.revision, rev_before);
        assert_eq!(doc.dirty, dirty_before);
        let l = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("missing layer".into()))?;
        assert_eq!(l.mask.as_ref().map(|m| m.raw_byte_at(45, 45)), Some(255));
        assert_eq!(l.mask.as_ref().map(|m| m.raw_byte_at(25, 45)), Some(0));
    }

    // 3. Commit move by (-17 -> -20, 5): both content and linked mask move together!
    s.execute(CommandInvocation::new("painter.layer.moveBegin", json!({})))?;
    s.execute(CommandInvocation::new("painter.layer.moveStep", json!({ "dx": -17.0, "dy": 5.0, "absolute": true })))?;
    s.execute(CommandInvocation::new("painter.layer.moveEnd", json!({})))?;
    {
        let docs = s.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        let l = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("missing layer".into()))?;
        let crate::LayerKind::Raster(ref surf) = l.kind else {
            return Err(EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(20, 45), [220, 40, 40, 255]);
        assert_eq!(surf.read_pixel(50, 50), [0, 0, 0, 0]);
        assert_eq!(l.mask.as_ref().map(|m| m.raw_byte_at(20, 45)), Some(255));
        assert_eq!(l.mask.as_ref().map(|m| m.raw_byte_at(45, 45)), Some(0));
    }

    // 4. Group move translates descendant children recursively and refuses locked child.
    s.execute(CommandInvocation::new("painter.layer.group", json!({})))?;
    s.execute(CommandInvocation::new("painter.layer.move", json!({ "dx": 5.0, "dy": 10.0 })))?;
    {
        let docs = s.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        let grp = doc.active_layer().ok_or_else(|| EngineError::Failed("missing group".into()))?;
        let crate::LayerKind::Group { ref children, .. } = grp.kind else {
            return Err(EngineError::Failed("expected group".into()));
        };
        let crate::LayerKind::Raster(ref surf) = children[0].kind else {
            return Err(EngineError::Failed("expected child raster".into()));
        };
        assert_eq!(surf.read_pixel(25, 55), [220, 40, 40, 255]);
    }
    Ok(())
}

#[test]
fn move_phase3_auto_select_pick_align_and_alt_duplicate_drag() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 100, "height": 100, "transparent": true })))?;
    let layer1 = s
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer_id)
        .ok_or_else(|| EngineError::Failed("missing l1".into()))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Layer 2" })))?;
    let layer2 = s
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.active_layer_id)
        .ok_or_else(|| EngineError::Failed("missing l2".into()))?;
    {
        let docs = s.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        *doc.raster_surface_mut(layer1).map_err(EngineError::Failed)? = crate::TiledSurface::solid_rect(
            crate::PixelRect::new(10, 10, 30, 30),
            photon_painter_engine_ui::Rgba8::rgb(255, 0, 0),
        );
        *doc.raster_surface_mut(layer2).map_err(EngineError::Failed)? = crate::TiledSurface::solid_rect(
            crate::PixelRect::new(50, 50, 70, 70),
            photon_painter_engine_ui::Rgba8::rgb(0, 0, 255),
        );
    }

    // 1. pickAt selects layer1 when clicking (15, 15).
    let pick = s.execute(CommandInvocation::new("painter.layer.pickAt", json!({ "x": 15.0, "y": 15.0 })))?;
    assert_eq!(pick.data.get("layer_id"), Some(&json!(layer1)));
    assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer_id), Some(layer1));

    // 2. Align right -> layer1 [10..30] aligns right edge to canvas 100 -> [80..100].
    s.execute(CommandInvocation::new("painter.layer.align", json!({ "mode": "right" })))?;
    {
        let docs = s.slot::<PainterDocumentSlot>()?;
        let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        let crate::LayerKind::Raster(ref surf) =
            doc.layer(layer1).ok_or_else(|| EngineError::Failed("l1".into()))?.kind
        else {
            return Err(EngineError::Failed("expected raster".into()));
        };
        assert_eq!(surf.read_pixel(85, 15), [255, 0, 0, 255]);
        assert_eq!(surf.read_pixel(15, 15), [0, 0, 0, 0]);
    }

    // 3. Duplicate + moveBegin -> moveEnd creates 1 extra layer and 1 Undo step removes it cleanly.
    let hist = s.history_entries().len();
    let count_before = s.slot::<PainterDocumentSlot>()?.active_doc().map_or(0, |d| d.layers.len());
    s.execute(CommandInvocation::new("painter.layer.moveBegin", json!({ "duplicate": true })))?;
    s.execute(CommandInvocation::new("painter.layer.moveStep", json!({ "dx": -20.0, "dy": 0.0, "absolute": true })))?;
    s.execute(CommandInvocation::new("painter.layer.moveEnd", json!({})))?;
    assert_eq!(s.history_entries().len(), hist + 1);
    assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().map_or(0, |d| d.layers.len()), count_before + 1);
    s.undo()?;
    assert_eq!(s.slot::<PainterDocumentSlot>()?.active_doc().map_or(0, |d| d.layers.len()), count_before);
    Ok(())
}

#[test]
fn move_cancel_restores_origin_after_document_switch_and_rejects_zero_distance() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    s.execute(CommandInvocation::new("painter.doc.select", json!({ "id": 1 })))?;
    let before = s.history_entries().len();
    s.execute(CommandInvocation::new("painter.layer.moveBegin", json!({ "duplicate": true })))?;
    assert!(s.execute(CommandInvocation::new("painter.layer.moveEnd", json!({}))).is_err());
    assert_eq!(s.history_entries().len(), before);
    assert_eq!(s.slot::<PainterDocumentSlot>()?.documents[0].layers.len(), 1);

    s.execute(CommandInvocation::new("painter.layer.moveBegin", json!({ "duplicate": true })))?;
    s.execute(CommandInvocation::new("painter.layer.moveStep", json!({ "dx": 10 })))?;
    assert!(s.slot_mut::<PainterDocumentSlot>()?.select_document(2));
    assert!(s.execute(CommandInvocation::new("painter.layer.moveStep", json!({ "dx": 20 }))).is_err());
    let cancel = s.execute(CommandInvocation::new("painter.layer.moveCancel", json!({})))?;
    assert_eq!(cancel.data["cancelled"], true);
    assert_eq!(s.slot::<PainterDocumentSlot>()?.documents[0].layers.len(), 1);
    Ok(())
}

#[test]
fn move_pick_ignores_zero_opacity_groups() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Ink" })))?;
    s.execute(CommandInvocation::new("painter.stroke.apply", json!({ "points": [{ "x": 20, "y": 20 }] })))?;
    let group = s.execute(CommandInvocation::new("painter.layer.group", json!({ "id": 2 })))?;
    let group_id = &group.data["group_id"];
    s.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "id": group_id, "opacity": 0 })))?;
    let pick = s.execute(CommandInvocation::new("painter.layer.pickAt", json!({ "x": 20, "y": 20 })))?;
    assert_eq!(pick.data["layer_id"], 1);
    Ok(())
}

#[test]
fn move_marquee_selects_layers_distributes_and_drags_together() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 100, "height": 100, "transparent": true })))?;
    for (id, x) in [(2, 10), (3, 30), (4, 60)] {
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Ink" })))?;
        let doc = s
            .slot_mut::<PainterDocumentSlot>()?
            .active_doc_mut()
            .ok_or_else(|| EngineError::Failed("missing doc".into()))?;
        *doc.raster_surface_mut(id).map_err(EngineError::Failed)? = crate::TiledSurface::solid_rect(
            crate::PixelRect::new(x, 10, x + 10, 20),
            photon_painter_engine_ui::Rgba8::rgb(255, 0, 0),
        );
    }
    let pick =
        s.execute(CommandInvocation::new("painter.layer.selectRect", json!({ "x0": 0, "y0": 0, "x1": 75, "y1": 30 })))?;
    assert_eq!(pick.data["layer_ids"], json!([4, 3, 2]));
    s.execute(CommandInvocation::new("painter.layer.pickAt", json!({ "x": 15, "y": 15 })))?;
    s.execute(CommandInvocation::new("painter.layer.align", json!({ "mode": "distribute_x" })))?;
    let before = s.history_entries().len();
    s.execute(CommandInvocation::new("painter.layer.moveBegin", json!({})))?;
    s.execute(CommandInvocation::new("painter.layer.moveStep", json!({ "dx": 0, "dy": 20 })))?;
    s.execute(CommandInvocation::new("painter.layer.moveEnd", json!({})))?;
    assert_eq!(s.history_entries().len(), before + 1);
    let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    for (id, x) in [(2, 0), (3, 45), (4, 90)] {
        assert_eq!(
            doc.layer(id).and_then(|layer| crate::selection_handlers::layer_content_bounds(layer, false)),
            Some(crate::PixelRect::new(x, 30, x + 10, 40))
        );
    }
    Ok(())
}

#[test]
fn next_edit_commits_float_before_mutating_document() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 24, "y1": 24 })))?;
    s.execute(CommandInvocation::new("painter.select.float", json!({ "dx": 12 })))?;
    let history = s.history_entries().len();
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Separate edit" })))?;
    assert_eq!(s.history_entries().len(), history + 2);
    assert!(s.slot::<PainterState>()?.active_float.is_none());
    s.undo()?;
    let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    assert_eq!(doc.layers.len(), 1);
    assert_eq!(doc.selection.as_ref().and_then(crate::SelectionMask::bounds).map(|b| b.x0), Some(20));
    Ok(())
}

#[test]
fn pen_tool_bezier_drag_handle_and_undo() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 120, "height": 120 })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [220, 40, 40, 255] })))?;
    s.execute(CommandInvocation::new(
        "painter.shape.set",
        json!({ "fill_enabled": true, "stroke_enabled": false, "add_to_active": false }),
    ))?;

    // Build a closed arch whose top edge bows upward via cubic Bézier handles:
    // anchor 0 at (20, 80) with out_ctrl dragged up to (20, 10) -> symmetric in_ctrl at (20, 150)
    s.execute(CommandInvocation::new("painter.pen.addPoint", json!({ "x": 20.0, "y": 80.0 })))?;
    let drag1 = s.execute(CommandInvocation::new(
        "painter.pen.dragHandle",
        json!({ "x": 20.0, "y": 10.0, "break_smooth": false }),
    ))?;
    assert_eq!(drag1.data.get("smooth"), Some(&json!(true)));
    assert_eq!(drag1.data.get("in_ctrl"), Some(&json!([20.0, 150.0])));
    assert_eq!(drag1.data.get("out_ctrl"), Some(&json!([20.0, 10.0])));

    // anchor 1 at (100, 80): first drag smoothly so in_ctrl goes up to (100, 10), then Alt-drag out_ctrl to (100, 80)
    s.execute(CommandInvocation::new("painter.pen.addPoint", json!({ "x": 100.0, "y": 80.0 })))?;
    s.execute(CommandInvocation::new(
        "painter.pen.dragHandle",
        json!({ "x": 100.0, "y": 150.0, "break_smooth": false }),
    ))?;
    let drag2 = s.execute(CommandInvocation::new(
        "painter.pen.dragHandle",
        json!({ "x": 100.0, "y": 80.0, "break_smooth": true }),
    ))?;
    assert_eq!(drag2.data.get("smooth"), Some(&json!(false)));
    assert_eq!(drag2.data.get("in_ctrl"), Some(&json!([100.0, 10.0])));
    assert_eq!(drag2.data.get("out_ctrl"), Some(&json!([100.0, 80.0])));

    // Test popPoint removes an accidental extra anchor
    s.execute(CommandInvocation::new("painter.pen.addPoint", json!({ "x": 60.0, "y": 110.0 })))?;
    let pop = s.execute(CommandInvocation::new("painter.pen.popPoint", json!({})))?;
    assert_eq!(pop.data.get("points"), Some(&json!(2)));
    assert_eq!(pop.data.get("removed"), Some(&json!(true)));

    // Add bottom-right and bottom-left corners to close cleanly below y=80
    s.execute(CommandInvocation::new("painter.pen.addPoint", json!({ "x": 100.0, "y": 100.0 })))?;
    s.execute(CommandInvocation::new("painter.pen.addPoint", json!({ "x": 20.0, "y": 100.0 })))?;

    // Save active pen path as a work path and verify it preserves the Bézier handles
    s.execute(CommandInvocation::new("painter.paths.save", json!({ "name": "Arch" })))?;
    let saved_out_ctrl = s
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .and_then(|d| d.saved_paths.first())
        .and_then(|p| p.path.subpaths.first())
        .and_then(|sub| sub.knots.first())
        .map(|k| k.out_ctrl);
    assert_eq!(saved_out_ctrl, Some([20.0, 10.0]));

    // Commit pen path to Vector layer
    let close_out = s.execute(CommandInvocation::new("painter.pen.close", json!({ "closed": true })))?;
    let layer_id = close_out.data.get("layer_id").and_then(serde_json::Value::as_u64).unwrap_or(0);
    assert!(layer_id > 0);
    assert!(s.slot::<PainterState>()?.active_pen.is_none());

    // The cubic Bézier between (20,80) [out=(20,10)] and (100,80) [in=(100,10)] peaks at y = 27.5 at x = 60.
    // A straight polygon between y=80 anchors would be empty at (60, 45); the curved Bézier must be filled!
    let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    let crate::LayerKind::Vector(ref vec_data) =
        doc.layer(layer_id).ok_or_else(|| EngineError::Failed("missing vector layer".into()))?.kind
    else {
        return Err(EngineError::Failed("expected Vector layer".into()));
    };
    let mid_arc_px = vec_data.cache.read_pixel(60, 45);
    assert_eq!(mid_arc_px, [220, 40, 40, 255], "expected curved Bézier interior pixel to be filled");
    assert_eq!(vec_data.path.subpaths[0].knots[0].out_ctrl, [20.0, 10.0]);
    assert!(!vec_data.path.subpaths[0].knots[1].smooth);

    // Undo / Redo removes and restores the vector layer cleanly
    s.undo()?;
    assert!(
        s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.layer(layer_id)).is_none(),
        "undo should remove committed pen vector layer"
    );
    s.redo()?;
    assert!(
        s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.layer(layer_id)).is_some(),
        "redo should restore committed pen vector layer"
    );

    // Backward compatibility: explicit `points` array on `painter.pen.close`
    let compat = s.execute(CommandInvocation::new(
        "painter.pen.close",
        json!({ "points": [[10.0, 10.0], [30.0, 10.0], [20.0, 30.0]], "closed": true }),
    ))?;
    assert!(compat.data.get("layer_id").and_then(serde_json::Value::as_u64).is_some());
    Ok(())
}

#[test]
fn brush_set_updates_active_stroke_size_live_mid_stroke() -> Result<()> {
    let mut s = boot_painter_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [20, 200, 40, 255] })))?;
    s.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 4.0, "hardness": 100.0, "opacity": 100.0, "flow": 100.0 }),
    ))?;

    // Begin stroke at (20, 64) with small 4 px brush
    s.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 64.0 })))?;
    s.execute(CommandInvocation::new("painter.stroke.move", json!({ "x": 40.0, "y": 64.0 })))?;

    // Resize brush mid-stroke to 32 px (e.g. pressing `]` while painting)
    s.execute(CommandInvocation::new("painter.brush.set", json!({ "size": 32.0 })))?;
    assert_eq!(s.slot::<PainterState>()?.active_stroke.as_ref().map(|st| st.params.size), Some(32.0));

    // Continue stroke to (90, 64) and commit
    s.execute(CommandInvocation::new("painter.stroke.move", json!({ "x": 90.0, "y": 64.0 })))?;
    s.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;

    let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("missing doc".into()))?;
    let crate::LayerKind::Raster(ref surf) =
        doc.active_layer().ok_or_else(|| EngineError::Failed("missing active layer".into()))?.kind
    else {
        return Err(EngineError::Failed("expected Raster layer".into()));
    };
    // 10 px above the early narrow segment (x=25, y=54) must remain untouched white canvas
    assert_eq!(surf.read_pixel(25, 54), [255, 255, 255, 255], "early narrow segment should stay 4 px wide");
    // 10 px above the widened segment (x=85, y=54) must be painted by the 32 px mid-stroke resize
    assert_eq!(
        surf.read_pixel(85, 54),
        [20, 200, 40, 255],
        "later segment should reflect live 32 px mid-stroke resize"
    );
    Ok(())
}

#[test]
fn doc_open_is_not_undoable_handles_file_uri_focus_and_clears_quick_mask() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("photon_painter_open_phase1_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(e.to_string()))?;
    let img_a = dir.join("first image.png");
    let img_b = dir.join("second.png");
    let rgba = vec![128u8; 4 * 4 * 4];
    photon_painter_codecs::save_rgba8_png(&img_a, 4, 4, &rgba)?;
    photon_painter_codecs::save_rgba8_png(&img_b, 4, 4, &rgba)?;

    let mut s = boot_painter_session();
    let hist_before = s.history_entries().len();
    let uri_a = format!("file://{}", img_a.to_string_lossy().replace(' ', "%20"));
    let rev0 = s.revision();
    let out_a = s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": uri_a })))?;
    let id_a = out_a.data["doc_id"].as_u64().ok_or_else(|| EngineError::Failed("missing doc_id".into()))?;
    assert!(s.revision() > rev0, "doc.open must still bump revision for RPC wakeups");
    assert_eq!(s.history_entries().len(), hist_before, "doc.open must not append an undo snapshot");

    // Enable Quick Mask on Tab A, then open Tab B in background (`focus: false`).
    s.slot_mut::<PainterState>()?.quick_mask = true;
    let out_b = s.execute(CommandInvocation::new(
        "painter.doc.open",
        json!({ "path": img_b.to_string_lossy(), "focus": false }),
    ))?;
    let id_b = out_b.data["doc_id"].as_u64().ok_or_else(|| EngineError::Failed("missing doc_id".into()))?;
    assert_eq!(s.slot::<PainterDocumentSlot>()?.active_id, Some(id_a), "background open must keep Tab A active");
    assert!(s.slot::<PainterState>()?.quick_mask, "background open must not clear Tab A quick mask");

    // Focusing already-open Tab B clears quick_mask and still adds no undo snapshot.
    let reopened_b =
        s.execute(CommandInvocation::new("painter.doc.open", json!({ "path": img_b.to_string_lossy() })))?;
    assert_eq!(reopened_b.data["format"], json!("already_open"));
    assert_eq!(s.slot::<PainterDocumentSlot>()?.active_id, Some(id_b));
    assert!(!s.slot::<PainterState>()?.quick_mask, "switching active tab must clear quick_mask");
    assert_eq!(s.history_entries().len(), hist_before, "reopening an open tab must not append an undo snapshot");

    // Switching via painter.doc.select also clears quick_mask.
    s.slot_mut::<PainterState>()?.quick_mask = true;
    s.execute(CommandInvocation::new("painter.doc.select", json!({ "id": id_a })))?;
    assert!(!s.slot::<PainterState>()?.quick_mask, "doc.select must clear quick_mask when changing tabs");

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
