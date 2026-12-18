//! Headless unit tests for Step 3.3 interactive sidebar ops:
//! History Jump, Channels R/G/B/A, Saved Paths (fill/stroke/toSelection), Guides & Snapping.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Result, Session};
use serde_json::json;

use crate::channels::{ChannelTarget, flatten_display_rgba, sample_display_pixel};
use crate::compose::{flatten_document, sample_document_pixel};
use crate::doc::PainterDocumentSlot;
use crate::sidebar_ops::{ChannelMask, Guide, snap_coord_to_guides};
use crate::tools::PainterState;

fn make_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

fn new_doc(s: &mut Session, w: u32, h: u32, bg: [u8; 4]) -> Result<()> {
    let transparent = bg[3] == 0;
    s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": w, "height": h, "transparent": transparent }),
    ))?;
    if !transparent && bg != [255, 255, 255, 255] {
        let slot = s.slot_mut::<PainterDocumentSlot>()?;
        if let Some(doc) = slot.active_doc_mut()
            && let Some(layer) = doc.layers.first_mut()
            && let crate::doc::LayerKind::Raster(ref mut surf) = layer.kind
        {
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    surf.write_pixel(x, y, bg);
                }
            }
            doc.revision = doc.revision.saturating_add(1);
        }
    }
    Ok(())
}

#[test]
fn history_jump_navigates_backward_and_forward_directly() -> Result<()> {
    let mut s = make_session();
    new_doc(&mut s, 32, 32, [255, 255, 255, 255])?; // history idx 1 (1 layer)
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Layer A" })))?; // idx 2 (2 layers)
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Layer B" })))?; // idx 3 (3 layers)
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Layer C" })))?; // idx 4 (4 layers)

    let entries = s.history_entries();
    assert_eq!(entries.len(), 5);
    assert!(entries[4].is_current);

    // Jump straight back to index 1 (right after new_doc: 1 layer)
    s.execute(CommandInvocation::new("painter.history.jump", json!({ "index": 1 })))?;
    let slot = s.slot::<PainterDocumentSlot>()?;
    assert_eq!(slot.active_doc().map(|d| d.layers.len()), Some(1));
    assert!(s.history_entries()[1].is_current);
    assert!(s.can_redo());

    // Jump forward to index 3 (3 layers)
    s.execute(CommandInvocation::new("painter.history.jump", json!({ "index": 3 })))?;
    let slot = s.slot::<PainterDocumentSlot>()?;
    assert_eq!(slot.active_doc().map(|d| d.layers.len()), Some(3));
    assert!(s.history_entries()[3].is_current);

    // Out of range fails cleanly
    assert!(s.execute(CommandInvocation::new("painter.history.jump", json!({ "index": 99 }))).is_err());
    Ok(())
}

#[test]
fn channels_toggle_keeps_export_intact_and_drives_display_preview_and_targeting() -> Result<()> {
    let mut s = make_session();
    new_doc(&mut s, 16, 16, [200, 120, 60, 255])?;

    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(doc.channel_mask, ChannelMask::all());
        assert_eq!(doc.channel_target, ChannelTarget::Composite);
        assert_eq!(sample_document_pixel(doc, 4, 4), [200, 120, 60, 255]);
    }

    // Disable Green and Blue -> export & sample_document_pixel remain true RGBA,
    // while display preview renders solo Red as grayscale [200, 200, 200, 255].
    s.execute(CommandInvocation::new("painter.channels.toggle", json!({ "channel": "g" })))?;
    s.execute(CommandInvocation::new("painter.channels.toggle", json!({ "channel": "b" })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(sample_document_pixel(doc, 4, 4), [200, 120, 60, 255]);
        assert_eq!(&flatten_document(doc)[0..4], &[200, 120, 60, 255]);
        assert_eq!(sample_display_pixel(doc, 4, 4), [200, 200, 200, 255]);
        assert_eq!(&flatten_display_rgba(doc)[0..4], &[200, 200, 200, 255]);
    }

    // Disable all RGB while Alpha visible -> display shows Alpha channel grayscale;
    // toggling Alpha off while R+G+B enabled keeps proper RGB display.
    s.execute(CommandInvocation::new("painter.channels.toggle", json!({ "channel": "r", "enabled": false })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(sample_display_pixel(doc, 4, 4), [255, 255, 255, 255]);
    }
    s.execute(CommandInvocation::new("painter.channels.toggle", json!({ "channel": "rgb", "enabled": true })))?;
    s.execute(CommandInvocation::new("painter.channels.toggle", json!({ "channel": "a", "enabled": false })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(sample_display_pixel(doc, 4, 4), [200, 120, 60, 255]);
    }

    // Target Red channel ONLY -> painting & inverting only modifies Red; Green & Blue stay untouched!
    s.execute(CommandInvocation::new("painter.channels.target", json!({ "target": "r" })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(doc.channel_target, ChannelTarget::ColorBits(0b001));
    }
    s.execute(CommandInvocation::new(
        "painter.stroke.apply",
        json!({ "points": [{ "x": 8.0, "y": 8.0 }], "size": 6.0, "color": [10, 250, 250, 255] }),
    ))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let px = sample_document_pixel(doc, 8, 8);
        assert_eq!(px[0], 10);
        assert_eq!(px[1], 120);
        assert_eq!(px[2], 60);
    }

    // Inverting while Red is targeted inverts ONLY Red channel (10 -> 245; G=120, B=60 untouched)
    s.execute(CommandInvocation::new("painter.adjust.invert", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let px = sample_document_pixel(doc, 8, 8);
        assert_eq!(px[0], 245);
        assert_eq!(px[1], 120);
        assert_eq!(px[2], 60);
    }

    // Extend target to Green (`extend: true`) -> R+G targeted (`rg`), B still excluded
    s.execute(CommandInvocation::new("painter.channels.target", json!({ "target": "g", "extend": true })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(doc.channel_target, ChannelTarget::ColorBits(0b011));
        // Red at (4,4) was inverted from 200 -> 55; Green stayed 120; Blue hidden in display preview -> 0
        assert_eq!(sample_display_pixel(doc, 4, 4), [55, 120, 0, 255]);
    }

    // Reset restores composite + all 4 channels
    s.execute(CommandInvocation::new("painter.channels.reset", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(doc.channel_mask, ChannelMask::all());
        assert_eq!(doc.channel_target, ChannelTarget::Composite);
        assert_eq!(sample_display_pixel(doc, 4, 4), [55, 120, 60, 255]);
    }
    Ok(())
}

#[test]
fn saved_paths_save_fill_stroke_to_selection_and_delete() -> Result<()> {
    let mut s = make_session();
    new_doc(&mut s, 64, 64, [0, 0, 0, 0])?;

    // Save an explicit square work path (10,10)..(30,30)
    let saved = s.execute(CommandInvocation::new(
        "painter.paths.save",
        json!({
            "name": "Box Path",
            "closed": true,
            "points": [[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]]
        }),
    ))?;
    let path_id = saved.data["id"].as_u64().unwrap_or(0);
    assert!(path_id >= 1);

    // Toggle visibility off then back on
    s.execute(CommandInvocation::new("painter.paths.toggleVisible", json!({ "id": path_id })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert!(!doc.saved_paths[0].visible);
    }

    // Fill path with red onto active raster layer
    s.execute(CommandInvocation::new("painter.paths.fill", json!({ "id": path_id, "color": [255, 0, 0, 255] })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(sample_document_pixel(doc, 20, 20), [255, 0, 0, 255]);
        assert_eq!(sample_document_pixel(doc, 2, 2), [0, 0, 0, 0]);
    }

    // Stroke path with blue (width 4) on a fresh layer
    s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Stroke Layer" })))?;
    s.execute(CommandInvocation::new(
        "painter.paths.stroke",
        json!({ "id": path_id, "width": 4.0, "color": [0, 0, 255, 255] }),
    ))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        // Edge of square at (10, 20) should be stroked blue
        let edge_px = sample_document_pixel(doc, 10, 20);
        assert!(edge_px[2] > 200 && edge_px[3] > 200, "expected blue stroke on edge, got {edge_px:?}");
    }

    // Convert saved path to selection
    s.execute(CommandInvocation::new("painter.paths.toSelection", json!({ "id": path_id })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let sel = doc
            .selection
            .as_ref()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("expected selection".to_string()))?;
        assert!(sel.byte_at(20, 20) > 200);
        assert_eq!(sel.byte_at(2, 2), 0);
    }

    // Select + Delete saved path
    s.execute(CommandInvocation::new("painter.paths.select", json!({ "id": path_id })))?;
    s.execute(CommandInvocation::new("painter.paths.delete", json!({ "id": path_id })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert!(doc.saved_paths.is_empty());
        assert_eq!(doc.active_path_id, None);
    }
    Ok(())
}

#[test]
fn guides_add_lock_remove_clear_and_view_toggles() -> Result<()> {
    let mut s = make_session();
    new_doc(&mut s, 100, 100, [255, 255, 255, 255])?;

    let g1 = s.execute(CommandInvocation::new("painter.guides.add", json!({ "horizontal": true, "pos_px": 25.0 })))?;
    let g1_id = g1.data["id"].as_u64().unwrap_or(0);
    s.execute(CommandInvocation::new("painter.guides.add", json!({ "orientation": "vertical", "pos_px": 50.0 })))?;

    // Lock guides -> add/remove/clear must fail
    s.execute(CommandInvocation::new("painter.guides.toggleLock", json!({})))?;
    assert!(s.execute(CommandInvocation::new("painter.guides.add", json!({ "pos_px": 75.0 }))).is_err());
    assert!(s.execute(CommandInvocation::new("painter.guides.remove", json!({ "id": g1_id }))).is_err());
    assert!(s.execute(CommandInvocation::new("painter.guides.clear", json!({}))).is_err());

    // Unlock -> remove one, then clear remaining
    s.execute(CommandInvocation::new("painter.guides.toggleLock", json!({ "locked": false })))?;
    s.execute(CommandInvocation::new("painter.guides.remove", json!({ "id": g1_id })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(doc.guides.len(), 1);
    }
    s.execute(CommandInvocation::new("painter.guides.clear", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert!(doc.guides.is_empty());
    }

    // View toggles
    s.execute(CommandInvocation::new("painter.view.toggleRulers", json!({})))?;
    s.execute(CommandInvocation::new("painter.view.toggleGuides", json!({})))?;
    s.execute(CommandInvocation::new("painter.view.toggleSnap", json!({})))?;
    let ws = s.slot::<PainterState>()?;
    assert!(ws.show_rulers);
    assert!(!ws.show_guides);
    assert!(!ws.snap_enabled);
    Ok(())
}

#[test]
fn snap_coord_to_guides_and_wired_selection_move_shape_operations() -> Result<()> {
    let guides =
        vec![Guide { id: 1, horizontal: false, pos_px: 50.0 }, Guide { id: 2, horizontal: true, pos_px: 40.0 }];
    assert!((snap_coord_to_guides(46.0, false, &guides, 8.0) - 50.0).abs() < 1e-6);
    assert!((snap_coord_to_guides(35.0, true, &guides, 8.0) - 40.0).abs() < 1e-6);
    // Outside threshold -> unchanged
    assert!((snap_coord_to_guides(20.0, false, &guides, 8.0) - 20.0).abs() < 1e-6);

    let mut s = make_session();
    new_doc(&mut s, 100, 100, [255, 255, 255, 255])?;
    s.execute(CommandInvocation::new("painter.guides.add", json!({ "horizontal": false, "pos_px": 20.0 })))?;
    s.execute(CommandInvocation::new("painter.guides.add", json!({ "horizontal": true, "pos_px": 30.0 })))?;

    // Selection rect near (22, 28)..(60, 60) snaps x0->20, y0->30
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 22, "y0": 28, "x1": 60, "y1": 60 })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let b =
            doc.selection.as_ref().and_then(crate::selection::SelectionMask::bounds).ok_or_else(|| {
                photon_painter_engine_core::EngineError::Failed("missing selection bounds".to_string())
            })?;
        assert_eq!(b.x0, 20);
        assert_eq!(b.y0, 30);
    }

    // Layer move near guide (dx=17 -> 20, dy=33 -> 30)
    let mv = s.execute(CommandInvocation::new("painter.layer.move", json!({ "dx": 17.0, "dy": 33.0 })))?;
    assert_eq!(mv.data["dx"].as_i64(), Some(20));
    assert_eq!(mv.data["dy"].as_i64(), Some(30));

    // Disable snap -> selection does NOT snap
    s.execute(CommandInvocation::new("painter.view.toggleSnap", json!({ "enabled": false })))?;
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 22, "y0": 28, "x1": 60, "y1": 60 })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let b =
            doc.selection.as_ref().and_then(crate::selection::SelectionMask::bounds).ok_or_else(|| {
                photon_painter_engine_core::EngineError::Failed("missing selection bounds".to_string())
            })?;
        assert_eq!(b.x0, 22);
        assert_eq!(b.y0, 28);
    }
    Ok(())
}

#[test]
fn alpha_channels_crud_save_load_selection_rubylith_and_spot_overlay() -> Result<()> {
    let mut s = make_session();
    new_doc(&mut s, 16, 16, [200, 200, 200, 255])?;

    // 1. Save rect selection (2..6, 2..6) into a new Alpha channel
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 2, "y0": 2, "x1": 6, "y1": 6 })))?;
    let saved =
        s.execute(CommandInvocation::new("painter.select.save_to_channel", json!({ "name": "Subject Mask" })))?;
    let ch1_id = saved.data["id"].as_u64().unwrap_or(0);
    assert!(ch1_id >= 1);

    // Deselect, then load back from Alpha channel and verify exact bounds
    s.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;
    s.execute(CommandInvocation::new("painter.select.load_from_channel", json!({ "id": ch1_id })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let sel = doc
            .selection
            .as_ref()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing reloaded sel".to_string()))?;
        assert_eq!(sel.byte_at(3, 3), 255);
        assert_eq!(sel.byte_at(10, 10), 0);
    }

    // Switch MaskedAreas -> SelectedAreas via Channel Options and confirm inverted load round-trip
    s.execute(CommandInvocation::new(
        "painter.channels.options",
        json!({ "id": ch1_id, "indicates": "selected_areas", "color": [0, 120, 255, 255], "opacity": 0.5 }),
    ))?;
    s.execute(CommandInvocation::new("painter.select.load_from_channel", json!({ "id": ch1_id })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let sel = doc
            .selection
            .as_ref()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing inverted sel".to_string()))?;
        // MaskedAreas 2..6 (val=255) becomes unselected (0) under SelectedAreas, while outside (0) becomes 255
        assert_eq!(sel.byte_at(3, 3), 0);
        assert_eq!(sel.byte_at(10, 10), 255);
    }

    // Switch back to MaskedAreas, show alpha overlay over RGB, and verify rubylith display differs from untouched export
    s.execute(CommandInvocation::new(
        "painter.channels.options",
        json!({ "id": ch1_id, "indicates": "masked_areas", "color": [255, 0, 0, 255], "opacity": 0.5 }),
    ))?;
    s.execute(CommandInvocation::new(
        "painter.channels.toggle",
        json!({ "channel": "alpha", "id": ch1_id, "enabled": true }),
    ))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        // Export at (10,10) stays pure gray [200, 200, 200, 255], display shows red rubylith tint!
        assert_eq!(sample_document_pixel(doc, 10, 10), [200, 200, 200, 255]);
        let disp = sample_display_pixel(doc, 10, 10);
        assert!(disp[0] > disp[1]);
        // Selected white area (3,3) is unmasked -> clear [200, 200, 200, 255]
        assert_eq!(sample_display_pixel(doc, 3, 3), [200, 200, 200, 255]);
    }

    // Target alpha channel -> solo grayscale + paint/invert works directly on alpha surface
    s.execute(CommandInvocation::new("painter.channels.target", json!({ "target": "alpha", "id": ch1_id })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(sample_display_pixel(doc, 3, 3), [255, 255, 255, 255]);
        assert_eq!(sample_display_pixel(doc, 10, 10), [0, 0, 0, 255]);
    }
    s.execute(CommandInvocation::new("painter.adjust.invert", json!({})))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(sample_display_pixel(doc, 3, 3), [0, 0, 0, 255]);
        assert_eq!(sample_display_pixel(doc, 10, 10), [255, 255, 255, 255]);
    }

    // Duplicate, rename, reorder, and delete Alpha channels cleanly
    s.execute(CommandInvocation::new(
        "painter.channels.new",
        json!({ "name": "Spot Teal", "spot": { "color": [0, 180, 180, 255], "solidity": 1.0 } }),
    ))?;
    s.execute(CommandInvocation::new("painter.channels.duplicate", json!({ "index": 0 })))?;
    s.execute(CommandInvocation::new("painter.channels.rename", json!({ "index": 1, "name": "Renamed Copy" })))?;
    s.execute(CommandInvocation::new("painter.channels.reorder", json!({ "index": 0, "to_index": 2 })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert_eq!(doc.alpha_channels.len(), 3);
        assert_eq!(doc.alpha_channels[0].name, "Renamed Copy");
        assert_eq!(doc.alpha_channels[2].name, "Subject Mask");
    }
    s.execute(CommandInvocation::new("painter.channels.delete", json!({ "index": 2 })))?;
    s.execute(CommandInvocation::new("painter.channels.reset", json!({})))?;

    // Load Luminosity from composite populates fractional selection (~200/255)
    s.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;
    s.execute(CommandInvocation::new("painter.select.load_from_channel", json!({ "source": "composite" })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let sel = doc
            .selection
            .as_ref()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing luma sel".to_string()))?;
        assert!(sel.byte_at(4, 4) >= 195 && sel.byte_at(4, 4) <= 205);
    }
    Ok(())
}

#[test]
fn load_selection_from_individual_color_channels() -> Result<()> {
    let mut s = make_session();
    s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 16, "height": 16, "background": "transparent" }),
    ))?;
    // Paint pure red (255, 0, 0, 255) across the whole canvas
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [255, 0, 0, 255], "target": "fg" })))?;
    s.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 4.0, "y": 4.0 })))?;

    // Red channel should be fully selected (255)
    s.execute(CommandInvocation::new("painter.select.load_from_channel", json!({ "source": "r" })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let sel = doc
            .selection
            .as_ref()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing r sel".to_string()))?;
        assert_eq!(sel.byte_at(4, 4), 255);
    }

    // Green channel should be empty (0)
    s.execute(CommandInvocation::new("painter.select.load_from_channel", json!({ "source": "g" })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        assert!(doc.selection.is_none());
    }

    // Magenta CMYK channel of pure red is 100% (255)
    s.execute(CommandInvocation::new("painter.select.load_from_channel", json!({ "source": "m" })))?;
    {
        let doc = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing doc".to_string()))?;
        let sel = doc
            .selection
            .as_ref()
            .ok_or_else(|| photon_painter_engine_core::EngineError::Failed("missing m sel".to_string()))?;
        assert_eq!(sel.byte_at(4, 4), 255);
    }
    Ok(())
}

#[test]
fn customizable_painter_shortcuts_resolve_registered_commands() -> Result<()> {
    let s = make_session();
    for sc in photon_painter_engine_ui::CUSTOMIZABLE_PAINTER_SHORTCUTS {
        assert!(
            s.registry().find(sc.command_id).is_some(),
            "customizable shortcut `{}` references unregistered command `{}`",
            sc.action_id,
            sc.command_id
        );
    }
    Ok(())
}

#[test]
fn tool_cycling_includes_blend_and_selection_brush_and_eyedrop_supports_bg() -> Result<()> {
    let mut s = make_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "background": "white" })))?;

    // Shift+A cycles PathSelect -> DirectSelect -> Blend -> PathSelect
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "path_select" })))?;
    assert_eq!(s.slot::<PainterState>()?.active_tool, crate::tools::PainterTool::PathSelect);
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "path_select", "cycle": true })))?;
    assert_eq!(s.slot::<PainterState>()?.active_tool, crate::tools::PainterTool::DirectSelect);
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "path_select", "cycle": true })))?;
    assert_eq!(s.slot::<PainterState>()?.active_tool, crate::tools::PainterTool::Blend);
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "path_select", "cycle": true })))?;
    assert_eq!(s.slot::<PainterState>()?.active_tool, crate::tools::PainterTool::PathSelect);

    // Shift+W cycles QuickSelect -> MagicWand -> ObjectSelection -> SelectionBrush -> QuickSelect
    s.execute(CommandInvocation::new(
        "painter.tool.select",
        json!({ "tool": "quick_select", "sub_mode": "quick_select" }),
    ))?;
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "quick_select", "cycle": true })))?;
    assert_eq!(s.slot::<PainterState>()?.wand_mode, crate::tools::WandToolMode::MagicWand);
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "quick_select", "cycle": true })))?;
    assert_eq!(s.slot::<PainterState>()?.wand_mode, crate::tools::WandToolMode::ObjectSelection);
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "quick_select", "cycle": true })))?;
    assert_eq!(s.slot::<PainterState>()?.active_tool, crate::tools::PainterTool::SelectionBrush);
    s.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "quick_select", "cycle": true })))?;
    assert_eq!(s.slot::<PainterState>()?.active_tool, crate::tools::PainterTool::QuickSelect);
    assert_eq!(s.slot::<PainterState>()?.wand_mode, crate::tools::WandToolMode::QuickSelect);

    // Eyedropper with target="bg" samples into bg_color without changing fg_color
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [10, 20, 30, 255], "target": "fg" })))?;
    s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [1, 2, 3, 255], "target": "bg" })))?;
    s.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 4.0, "y": 4.0, "target": "bg" })))?;
    let ws = s.slot::<PainterState>()?;
    assert_eq!(ws.fg_color, photon_painter_engine_ui::Rgba8::rgba(10, 20, 30, 255));
    assert_eq!(ws.bg_color, photon_painter_engine_ui::Rgba8::rgba(255, 255, 255, 255));
    Ok(())
}

#[test]
fn studio_dialogs_reject_locked_layers_and_atomic_write_commits_cleanly() -> Result<()> {
    let mut s = make_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "background": "white" })))?;
    s.execute(CommandInvocation::new("painter.layer.toggleLock", json!({})))?;

    assert!(s.execute(CommandInvocation::new("painter.filter.liquify.open", json!({}))).is_err());
    assert!(s.execute(CommandInvocation::new("painter.filter.cameraRaw.open", json!({}))).is_err());
    assert!(s.execute(CommandInvocation::new("painter.filter.aiStudio.open", json!({}))).is_err());

    let tmp_dir = std::env::temp_dir().join(format!("photon_atomic_test_{}", std::process::id()));
    let target = tmp_dir.join("sample.bin");
    crate::io::write_bytes_atomic(&target, b"hello atomic")?;
    assert_eq!(std::fs::read(&target).ok().as_deref(), Some(b"hello atomic".as_slice()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

#[test]
fn fill_options_eyedrop_area_sponge_saturate_and_crop_ratio_work() -> Result<()> {
    let mut s = make_session();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16, "background": "white" })))?;

    // Fill options & non-contiguous fill
    s.execute(CommandInvocation::new(
        "painter.fill.set",
        json!({ "tolerance": 10, "contiguous": false, "anti_alias": true, "sample_all_layers": true }),
    ))?;
    {
        let ws = s.slot::<PainterState>()?;
        assert_eq!(ws.fill_tolerance, 10);
        assert!(!ws.fill_contiguous);
        assert!(ws.fill_sample_all_layers);
    }

    // Eyedropper 3x3 average & Crop ratio
    s.execute(CommandInvocation::new(
        "painter.eyedrop.set",
        json!({ "sample_size": "3", "sample_all_layers": false }),
    ))?;
    s.execute(CommandInvocation::new("painter.crop.set", json!({ "ratio": "16:9" })))?;
    {
        let ws = s.slot::<PainterState>()?;
        assert_eq!(ws.eyedrop_sample_size, 3);
        assert!(!ws.eyedrop_sample_all_layers);
        assert_eq!(ws.crop_ratio, "16:9");
    }

    // Sponge saturate vs desaturate math
    let orig = [0.8_f32, 0.4, 0.4];
    let desat = crate::retouch::sponge_rgb_mode(orig, 0.5, false);
    let sat = crate::retouch::sponge_rgb_mode(orig, 0.5, true);
    assert!(desat[0] - desat[1] < orig[0] - orig[1]);
    assert!(sat[0] - sat[1] > orig[0] - orig[1]);

    s.execute(CommandInvocation::new("painter.retouch.options.set", json!({ "sponge_mode": "saturate" })))?;
    assert_eq!(s.slot::<crate::retouch::RetouchState>()?.sponge_mode, crate::retouch::SpongeMode::Saturate);
    Ok(())
}
