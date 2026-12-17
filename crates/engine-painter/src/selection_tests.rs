//! Headless unit tests for Magic Wand, Quick Select, Selection Modify, Quick Mask, and View Rotation.

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Result, Session};
use photon_painter_engine_ui::{Rgba8, UiState};
use serde_json::json;

use crate::{PainterDocumentSlot, PainterState, PixelRect, PixelSize, SelectOp, SelectionMask, TiledSurface, register};

fn boot() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    register(&mut install);
    Session::from_install(install)
}

fn new_doc_with_blocks(session: &mut Session) -> Result<()> {
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 64, "height": 64, "title": "SelTest", "background": [255, 255, 255, 255] }),
    ))?;
    // Paint two disconnected red squares (8..20, 8..20) and (40..52, 8..20) plus a soft fringe pixel.
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
    let layer_id =
        doc.active_layer_id.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no layer".into()))?;
    let surf = doc.raster_surface_mut(layer_id).map_err(photon_painter_engine_core::EngineError::Failed)?;
    for y in 8..20 {
        for x in 8..20 {
            surf.write_pixel(x, y, [220, 20, 20, 255]);
        }
        for x in 40..52 {
            surf.write_pixel(x, y, [220, 20, 20, 255]);
        }
    }
    // Near-red fringe pixel at (20, 14) with diff=80 > tol=32 -> partial AA coverage.
    surf.write_pixel(20, 14, [220, 100, 100, 255]);
    Ok(())
}

#[test]
fn select_op_intersect_and_magic_wand_options_work_with_undo() -> Result<()> {
    let mut session = boot();
    new_doc_with_blocks(&mut session)?;

    // Persistent options setter.
    session.execute(CommandInvocation::new(
        "painter.select.options.set",
        json!({ "tolerance": 24, "contiguous": true, "anti_alias": true, "sample_all_layers": false }),
    ))?;
    let ws = session.slot::<PainterState>()?;
    assert_eq!(ws.quick_select_tolerance, 24);
    assert!(ws.quick_select_contiguous);

    // Contiguous Magic Wand hits left red square only + AA fringe at (20, 14).
    let hist = session.history_entries().len();
    session
        .execute(CommandInvocation::new("painter.select.magic_wand", json!({ "x": 12, "y": 12, "tolerance": 32 })))?;
    assert_eq!(session.history_entries().len(), hist + 1);
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(12, 12), 255);
        assert_eq!(mask.byte_at(45, 12), 0);
        let fringe = mask.byte_at(20, 14);
        assert!(fringe > 0 && fringe < 255, "expected partial AA fringe, got {fringe}");
    }

    // Non-contiguous hits both disconnected red squares.
    session.execute(CommandInvocation::new(
        "painter.select.magic_wand",
        json!({ "x": 12, "y": 12, "tolerance": 32, "contiguous": false, "anti_alias": false }),
    ))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(12, 12), 255);
        assert_eq!(mask.byte_at(45, 12), 255);
        assert_eq!(mask.byte_at(20, 14), 0);
    }

    // Intersect keeps only overlap with a rect covering the right square.
    session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 35, "y0": 0, "x1": 60, "y1": 30, "mode": "intersect" }),
    ))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(12, 12), 0);
        assert_eq!(mask.byte_at(45, 12), 255);
    }

    // Undo restores the non-contiguous selection.
    session.undo()?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(12, 12), 255);
        assert_eq!(mask.byte_at(45, 12), 255);
    }

    // Sample all layers sees a blue square painted on an upper layer.
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Top" })))?;
    {
        let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(unreachable_err)?;
        let top_id = doc.active_layer_id.ok_or_else(unreachable_err)?;
        let surf = doc.raster_surface_mut(top_id).map_err(photon_painter_engine_core::EngineError::Failed)?;
        *surf = TiledSurface::solid_rect(PixelRect::new(24, 24, 34, 34), Rgba8::rgb(20, 40, 220));
    }
    session.execute(CommandInvocation::new(
        "painter.select.magic_wand",
        json!({ "x": 12, "y": 12, "tolerance": 16, "sample_all_layers": true }),
    ))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(12, 12), 255);
        assert_eq!(mask.byte_at(28, 28), 0);
    }
    Ok(())
}

#[test]
fn quick_select_grows_along_stroke_and_subtracts() -> Result<()> {
    let mut session = boot();
    new_doc_with_blocks(&mut session)?;

    session.execute(CommandInvocation::new(
        "painter.select.quick",
        json!({ "points": [[10, 10], [16, 16]], "radius": 4.0, "tolerance": 32, "op": "replace" }),
    ))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(14, 14), 255);
        assert_eq!(mask.byte_at(2, 2), 0);
    }

    // Add second block via single-point quick select.
    session.execute(CommandInvocation::new(
        "painter.select.quick",
        json!({ "x": 45, "y": 14, "radius": 4.0, "tolerance": 32, "op": "add" }),
    ))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(14, 14), 255);
        assert_eq!(mask.byte_at(45, 14), 255);
    }

    // Subtract removes the first block.
    session.execute(CommandInvocation::new(
        "painter.select.quick",
        json!({ "x": 14, "y": 14, "radius": 4.0, "tolerance": 32, "op": "subtract" }),
    ))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let mask = doc.selection.as_ref().ok_or_else(unreachable_err)?;
        assert_eq!(mask.byte_at(14, 14), 0);
        assert_eq!(mask.byte_at(45, 14), 255);
    }
    Ok(())
}

#[test]
fn selection_modify_ops_dialogs_and_empty_noop() -> Result<()> {
    let mut session = boot();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;

    // Empty selection is a safe no-op for all 5 modify commands.
    for cmd in [
        "painter.select.modify.feather",
        "painter.select.modify.expand",
        "painter.select.modify.contract",
        "painter.select.modify.smooth",
        "painter.select.modify.border",
    ] {
        let res = session.execute(CommandInvocation::new(cmd, json!({ "radius": 3 })))?;
        assert_eq!(res.data.get("active"), Some(&json!(false)));
    }

    // Base 20x20 selection at (20..40, 20..40).
    session
        .execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 20, "y0": 20, "x1": 40, "y1": 40 })))?;

    // Expand by 4 -> covers (17, 30), undo restores (17, 30) == 0.
    session.execute(CommandInvocation::new("painter.select.modify.expand", json!({ "radius": 4 })))?;
    assert!(mask_byte(&session, 17, 30) > 200);
    session.undo()?;
    assert_eq!(mask_byte(&session, 17, 30), 0);

    // Contract by 4 -> clears edge (21, 30) while keeping center (30, 30).
    session.execute(CommandInvocation::new("painter.select.modify.contract", json!({ "radius": 4 })))?;
    assert_eq!(mask_byte(&session, 21, 30), 0);
    assert_eq!(mask_byte(&session, 30, 30), 255);
    session.undo()?;

    // Feather by 3.0 -> soft edge (partial coverage at boundary).
    session.execute(CommandInvocation::new("painter.select.modify.feather", json!({ "radius": 3.0 })))?;
    let edge = mask_byte(&session, 20, 30);
    assert!(edge > 0 && edge < 255, "expected feathered partial coverage, got {edge}");
    session.undo()?;

    // Smooth by 4 -> rounds sharp corner (20, 20) while keeping center (30, 30).
    session.execute(CommandInvocation::new("painter.select.modify.smooth", json!({ "radius": 4 })))?;
    assert_eq!(mask_byte(&session, 20, 20), 0);
    assert_eq!(mask_byte(&session, 30, 30), 255);
    session.undo()?;

    // Border by 3 -> center (30, 30) becomes 0, boundary (20, 30) stays selected.
    session.execute(CommandInvocation::new("painter.select.modify.border", json!({ "radius": 3 })))?;
    assert_eq!(mask_byte(&session, 30, 30), 0);
    assert!(mask_byte(&session, 20, 30) > 200);
    session.undo()?;

    // Dialog command opens numeric radius dialog targeting the modify command and confirms cleanly.
    session.execute(CommandInvocation::new("painter.dialog.select.feather", json!({})))?;
    {
        let dlg = session.slot::<UiState>()?.dialogs.last().ok_or_else(unreachable_err)?;
        assert_eq!(dlg.confirm_command, "painter.select.modify.feather");
        assert_eq!(dlg.field_specs.len(), 1);
        assert_eq!(dlg.field_specs[0].key, "radius");
    }
    session.execute(CommandInvocation::new("ui.dialog.setField", json!({ "field": "radius", "value": 3.0 })))?;
    session.execute(CommandInvocation::new("ui.dialog.confirm", json!({})))?;
    let confirmed_edge = mask_byte(&session, 20, 30);
    assert!(confirmed_edge > 0 && confirmed_edge < 255);
    Ok(())
}

#[test]
fn quick_mask_paints_selection_with_single_step_undo_and_rubylith_overlay() -> Result<()> {
    let mut session = boot();
    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 64, "height": 64, "background": [255, 255, 255, 255] }),
    ))?;

    // Check rubylith overlay math directly.
    let size = PixelSize { width: 8, height: 8 };
    let rect = SelectionMask::rect(PixelRect::new(0, 0, 4, 8), size);
    let overlay = rect.build_quick_mask_rgba8(size);
    // Selected pixel (1, 1) -> alpha 0; unselected pixel (6, 1) -> red with alpha ~128.
    assert_eq!(&overlay[(8 + 1) * 4..(8 + 1) * 4 + 4], &[255, 0, 0, 0]);
    assert_eq!(&overlay[(8 + 6) * 4..(8 + 6) * 4 + 4], &[255, 0, 0, 128]);

    // Toggle Quick Mask on via new command.
    session.execute(CommandInvocation::new("painter.select.quick_mask.toggle", json!({})))?;
    assert!(session.slot::<PainterState>()?.quick_mask);

    // Select all first, then paint with black brush at (20, 20) -> masks (deselects) that spot.
    session.execute(CommandInvocation::new("painter.select.all", json!({})))?;
    session.execute(CommandInvocation::new(
        "painter.brush.set",
        json!({ "size": 12.0, "hardness": 100.0, "opacity": 100.0, "color": [0, 0, 0, 255] }),
    ))?;

    let hist_before = session.history_entries().len();
    session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 20.0 })))?;
    session.execute(CommandInvocation::new("painter.stroke.move", json!({ "points": [{ "x": 26.0, "y": 20.0 }] })))?;
    assert_eq!(session.history_entries().len(), hist_before);
    session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;
    assert_eq!(session.history_entries().len(), hist_before + 1);

    // Selection at (20, 20) was masked out (0), while raster pixel stays untouched white!
    assert_eq!(mask_byte(&session, 20, 20), 0);
    assert_eq!(mask_byte(&session, 50, 50), 255);
    let drop = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 20.0, "y": 20.0 })))?;
    assert_eq!(drop.data.get("color"), Some(&json!([255, 255, 255, 255])));

    // Undo restores full selection; Redo restores masked hole.
    session.undo()?;
    assert_eq!(mask_byte(&session, 20, 20), 255);
    session.redo()?;
    assert_eq!(mask_byte(&session, 20, 20), 0);

    // Eraser unmasks (re-selects) the spot.
    session
        .execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 20.0, "tool": "eraser" })))?;
    session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;
    assert_eq!(mask_byte(&session, 20, 20), 255);

    // Cancel restores pre-stroke selection without modifying history.
    let hist_cancel = session.history_entries().len();
    session.execute(CommandInvocation::new(
        "painter.stroke.begin",
        json!({ "x": 40.0, "y": 40.0, "color": [0, 0, 0, 255] }),
    ))?;
    assert_eq!(mask_byte(&session, 40, 40), 0);
    session.execute(CommandInvocation::new("painter.stroke.cancel", json!({})))?;
    assert_eq!(mask_byte(&session, 40, 40), 255);
    assert_eq!(session.history_entries().len(), hist_cancel);

    // Light foreground brush also unmasks.
    session.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;
    session.execute(CommandInvocation::new("painter.brush.set", json!({ "color": [255, 255, 255, 255] })))?;
    session.execute(CommandInvocation::new("painter.stroke.apply", json!({ "points": [{ "x": 30.0, "y": 30.0 }] })))?;
    assert_eq!(mask_byte(&session, 30, 30), 255);
    Ok(())
}

#[test]
fn view_rotation_normalizes_and_resets_without_history() -> Result<()> {
    let mut session = boot();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    let hist = session.history_entries().len();

    session.execute(CommandInvocation::new("painter.view.rotate", json!({ "angle_deg": 45.0 })))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert!((doc.view_rotation_deg - 45.0).abs() < 1e-4);
        assert!((doc.view_rotation_rad() - 45.0_f32.to_radians()).abs() < 1e-4);
    }

    // Delta wrapping past +180 normalizes into (-180, 180].
    session.execute(CommandInvocation::new("painter.view.rotate", json!({ "delta_deg": 180.0 })))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert!((doc.view_rotation_deg - (-135.0)).abs() < 1e-4);
    }

    session.execute(CommandInvocation::new("painter.view.rotate.reset", json!({})))?;
    {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert_eq!(doc.view_rotation_deg, 0.0);
    }
    assert_eq!(session.history_entries().len(), hist);
    // Sanity check SelectOp::Intersect direct method.
    let sz = PixelSize { width: 32, height: 32 };
    let a = SelectionMask::rect(PixelRect::new(0, 0, 16, 16), sz);
    let b = SelectionMask::rect(PixelRect::new(8, 8, 24, 24), sz);
    let inter = a.combine(&b, SelectOp::Intersect, sz);
    assert_eq!(inter.bounds(), Some(PixelRect::new(8, 8, 16, 16)));

    // Elliptical Marquee selects center and excludes corner inside bounding rect.
    session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 10, "y0": 10, "x1": 30, "y1": 30, "shape": "ellipse" }),
    ))?;
    assert_eq!(mask_byte(&session, 20, 20), 255);
    assert_eq!(mask_byte(&session, 10, 10), 0);
    Ok(())
}

#[test]
fn move_phase2_float_drop_copy_undo_and_selection_translate() -> Result<()> {
    let mut s = boot();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64, "transparent": true })))?;
    let layer_id =
        s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer_id).ok_or_else(unreachable_err)?;
    {
        let docs = s.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(unreachable_err)?;
        let surf = doc.raster_surface_mut(layer_id).map_err(photon_painter_engine_core::EngineError::Failed)?;
        *surf =
            TiledSurface::solid_rect(PixelRect::new(4, 4, 24, 24), photon_painter_engine_ui::Rgba8::rgb(40, 180, 90));
    }

    // Select [10, 10)..(20, 20), float by (+20, +10), then drop (1 Undo step).
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 10, "y0": 10, "x1": 20, "y1": 20 })))?;
    let hist_before = s.history_entries().len();
    s.execute(CommandInvocation::new("painter.select.float", json!({ "dx": 20.0, "dy": 10.0 })))?;
    s.execute(CommandInvocation::new("painter.select.drop", json!({})))?;
    assert_eq!(s.history_entries().len(), hist_before + 1);
    {
        let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let crate::LayerKind::Raster(ref surf) = doc.layer(layer_id).ok_or_else(unreachable_err)?.kind else {
            return Err(unreachable_err());
        };
        assert_eq!(surf.read_pixel(15, 15), [0, 0, 0, 0]);
        assert_eq!(surf.read_pixel(6, 6), [40, 180, 90, 255]);
        assert_eq!(surf.read_pixel(35, 25), [40, 180, 90, 255]);
        assert_eq!(doc.selection.as_ref().and_then(SelectionMask::bounds), Some(PixelRect::new(30, 20, 40, 30)));
    }

    // 1 Undo restores both cut pixels and original selection!
    s.undo()?;
    {
        let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let crate::LayerKind::Raster(ref surf) = doc.layer(layer_id).ok_or_else(unreachable_err)?.kind else {
            return Err(unreachable_err());
        };
        assert_eq!(surf.read_pixel(15, 15), [40, 180, 90, 255]);
        assert_eq!(surf.read_pixel(35, 25), [0, 0, 0, 0]);
        assert_eq!(doc.selection.as_ref().and_then(SelectionMask::bounds), Some(PixelRect::new(10, 10, 20, 20)));
    }

    // Copy-float leaves original pixels intact and duplicates to (+30, 0).
    s.execute(CommandInvocation::new("painter.select.float", json!({ "dx": 30.0, "dy": 0.0, "copy": true })))?;
    s.execute(CommandInvocation::new("painter.select.drop", json!({})))?;
    {
        let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        let crate::LayerKind::Raster(ref surf) = doc.layer(layer_id).ok_or_else(unreachable_err)?.kind else {
            return Err(unreachable_err());
        };
        assert_eq!(surf.read_pixel(15, 15), [40, 180, 90, 255]);
        assert_eq!(surf.read_pixel(45, 15), [40, 180, 90, 255]);
    }

    // Selection translate moves outline without touching pixels.
    s.execute(CommandInvocation::new("painter.select.translate", json!({ "dx": 2, "dy": -5 })))?;
    assert_eq!(mask_byte(&s, 45, 10), 255);
    assert_eq!(mask_byte(&s, 45, 18), 0);
    Ok(())
}

fn layer_rgba(session: &Session, layer_id: u64) -> Result<Vec<u8>> {
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    let crate::LayerKind::Raster(ref surf) = doc.layer(layer_id).ok_or_else(unreachable_err)?.kind else {
        return Err(unreachable_err());
    };
    Ok(surf.to_rgba8(doc.size.width, doc.size.height))
}

fn selection_bounds(session: &Session) -> Option<PixelRect> {
    session
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|d| d.active_doc().and_then(|doc| doc.selection.as_ref().and_then(SelectionMask::bounds)))
}

#[test]
fn deferred_float_matches_non_deferred_pixels_mask_and_undo() -> Result<()> {
    let setup = || -> Result<(Session, u64)> {
        let mut s = boot();
        s.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 64, "height": 64, "transparent": true }),
        ))?;
        let layer_id = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .and_then(|d| d.active_layer_id)
            .ok_or_else(unreachable_err)?;
        {
            let docs = s.slot_mut::<PainterDocumentSlot>()?;
            let doc = docs.active_doc_mut().ok_or_else(unreachable_err)?;
            let surf = doc.raster_surface_mut(layer_id).map_err(photon_painter_engine_core::EngineError::Failed)?;
            *surf = TiledSurface::solid_rect(PixelRect::new(4, 4, 24, 24), Rgba8::rgb(40, 180, 90));
        }
        s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 10, "y0": 10, "x1": 20, "y1": 20 })))?;
        Ok((s, layer_id))
    };

    // Reference: non-deferred float + drop.
    let (mut normal, normal_layer) = setup()?;
    let original_px = layer_rgba(&normal, normal_layer)?;
    normal.execute(CommandInvocation::new("painter.select.float", json!({ "dx": 20.0, "dy": 10.0 })))?;
    normal.execute(CommandInvocation::new("painter.select.drop", json!({})))?;
    let normal_px = layer_rgba(&normal, normal_layer)?;
    let normal_sel = selection_bounds(&normal);
    normal.undo()?;
    assert_eq!(layer_rgba(&normal, normal_layer)?, original_px);
    assert_eq!(selection_bounds(&normal), Some(PixelRect::new(10, 10, 20, 20)));

    // Deferred: drag stays at the base position, then drop materializes identical output.
    let (mut deferred, deferred_layer) = setup()?;
    let hist_before = deferred.history_entries().len();
    deferred
        .execute(CommandInvocation::new("painter.select.float", json!({ "dx": 20.0, "dy": 10.0, "preview": true })))?;
    assert_eq!(selection_bounds(&deferred), Some(PixelRect::new(10, 10, 20, 20)));
    assert_eq!(layer_rgba(&deferred, deferred_layer)?, original_px);
    deferred.execute(CommandInvocation::new(
        "painter.select.float",
        json!({ "dx": 20.0, "dy": 10.0, "absolute": true, "preview": true }),
    ))?;
    assert_eq!(selection_bounds(&deferred), Some(PixelRect::new(10, 10, 20, 20)));
    deferred.execute(CommandInvocation::new("painter.select.drop", json!({})))?;
    assert_eq!(layer_rgba(&deferred, deferred_layer)?, normal_px);
    assert_eq!(selection_bounds(&deferred), normal_sel);
    assert_eq!(deferred.history_entries().len(), hist_before + 1);

    // Undo/redo parity with the non-deferred path.
    deferred.undo()?;
    assert_eq!(layer_rgba(&deferred, deferred_layer)?, original_px);
    assert_eq!(selection_bounds(&deferred), Some(PixelRect::new(10, 10, 20, 20)));
    deferred.redo()?;
    assert_eq!(layer_rgba(&deferred, deferred_layer)?, normal_px);
    assert_eq!(selection_bounds(&deferred), normal_sel);

    // Cancel restores the pre-drag pixels and selection without history.
    deferred.undo()?;
    let hist_cancel = deferred.history_entries().len();
    deferred
        .execute(CommandInvocation::new("painter.select.float", json!({ "dx": 6.0, "dy": 3.0, "preview": true })))?;
    deferred.execute(CommandInvocation::new("painter.select.floatCancel", json!({})))?;
    assert_eq!(deferred.history_entries().len(), hist_cancel);
    assert_eq!(layer_rgba(&deferred, deferred_layer)?, original_px);
    assert_eq!(selection_bounds(&deferred), Some(PixelRect::new(10, 10, 20, 20)));
    Ok(())
}

#[test]
fn deferred_outline_move_keeps_mask_until_end_and_undoes_cleanly() -> Result<()> {
    let mut s = boot();
    s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    s.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 24, "y1": 24 })))?;
    let hist_before = s.history_entries().len();

    s.execute(CommandInvocation::new("painter.select.outlineMoveBegin", json!({ "preview": true })))?;
    s.execute(CommandInvocation::new("painter.select.outlineMoveStep", json!({ "dx": 5, "dy": 3, "absolute": true })))?;
    // Deferred steps never rebuild the mask mid-drag.
    assert_eq!(mask_byte(&s, 10, 10), 255);
    assert_eq!(mask_byte(&s, 26, 20), 0);
    s.execute(CommandInvocation::new(
        "painter.select.outlineMoveStep",
        json!({ "dx": 10, "dy": 6, "absolute": true }),
    ))?;
    assert_eq!(mask_byte(&s, 10, 10), 255);

    s.execute(CommandInvocation::new("painter.select.outlineMoveEnd", json!({})))?;
    assert_eq!(s.history_entries().len(), hist_before + 1);
    assert_eq!(mask_byte(&s, 18, 14), 255);
    assert_eq!(mask_byte(&s, 10, 10), 0);

    s.undo()?;
    assert_eq!(mask_byte(&s, 10, 10), 255);
    assert_eq!(mask_byte(&s, 26, 20), 0);

    // Cancel restores the pre-drag selection without adding history.
    let hist_cancel = s.history_entries().len();
    s.execute(CommandInvocation::new("painter.select.outlineMoveBegin", json!({ "preview": true })))?;
    s.execute(CommandInvocation::new("painter.select.outlineMoveStep", json!({ "dx": 4, "dy": 4, "absolute": true })))?;
    s.execute(CommandInvocation::new("painter.select.outlineMoveCancel", json!({})))?;
    assert_eq!(s.history_entries().len(), hist_cancel);
    assert_eq!(mask_byte(&s, 10, 10), 255);

    // Scripted/non-preview steps still translate live for headless callers.
    s.execute(CommandInvocation::new("painter.select.outlineMoveBegin", json!({})))?;
    s.execute(CommandInvocation::new("painter.select.outlineMoveStep", json!({ "dx": 2, "dy": 0, "absolute": true })))?;
    assert_eq!(mask_byte(&s, 12, 10), 255);
    s.execute(CommandInvocation::new("painter.select.outlineMoveEnd", json!({})))?;
    Ok(())
}

fn mask_byte(session: &Session, x: i32, y: i32) -> u8 {
    session
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|s| s.active_doc())
        .and_then(|d| d.selection.as_ref())
        .map_or(0, |m| m.byte_at(x, y))
}

fn unreachable_err() -> photon_painter_engine_core::EngineError {
    photon_painter_engine_core::EngineError::Failed("unexpected missing test state".into())
}

#[test]
fn shape_selection_options_feather_and_preserve_clean_history() -> Result<()> {
    let mut session = boot();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
    session.execute(CommandInvocation::new("painter.select.options.set", json!({ "feather": 3.0 })))?;
    session.execute(CommandInvocation::new("painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 32, "y1": 32 })))?;
    let selected = |session: &Session| -> Result<SelectionMask> {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
        assert!(!doc.dirty);
        doc.selection.clone().ok_or_else(unreachable_err)
    };
    assert!((1..255).contains(&selected(&session)?.byte_at(8, 12)));

    let triangle = [[8.0, 8.0], [32.0, 8.0], [8.0, 32.0]];
    session.execute(CommandInvocation::new("painter.select.lasso", json!({ "points": triangle, "feather": 0.0 })))?;
    assert!((1..255).contains(&selected(&session)?.byte_at(20, 19)));
    session
        .execute(CommandInvocation::new("painter.select.lasso", json!({ "points": triangle, "anti_alias": false })))?;
    assert!((1..255).contains(&selected(&session)?.byte_at(20, 18)));

    let empty = session.execute(CommandInvocation::new(
        "painter.select.rect",
        json!({ "x0": 70, "y0": 70, "x1": 80, "y1": 80, "mode": "intersect" }),
    ))?;
    assert_eq!(empty.data["warning_key"], "painter.select.warning.empty");
    session.undo()?;
    let _ = selected(&session)?;
    session.redo()?;
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    assert!(!doc.dirty);
    assert!(doc.selection.is_none());

    let edges = session.execute(CommandInvocation::new("painter.view.toggleSelectionEdges", json!({})))?;
    assert_eq!(edges.data["show_selection_edges"], false);
    Ok(())
}

#[test]
fn quick_select_custom_diameter_changes_single_click_result() -> Result<()> {
    let mut session = boot();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 100, "height": 100 })))?;
    let args = json!({ "points": [[50, 50]], "op": "replace" });
    let default = session.execute(CommandInvocation::new("painter.select.quick", args.clone()))?;
    let mut custom = args;
    custom["size"] = json!(4);
    let small = session.execute(CommandInvocation::new("painter.select.quick", custom))?;
    assert_eq!(default.data["bounds"]["x0"], 5);
    assert_eq!(small.data["bounds"]["x0"], 44);
    Ok(())
}

#[test]
fn undoing_selection_after_save_keeps_document_clean() -> Result<()> {
    let mut session = boot();
    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16 })))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Ink" })))?;
    session.execute(CommandInvocation::new("painter.select.all", json!({})))?;
    let path = std::env::temp_dir().join(format!("photoncz_selection_history_{}.ora", std::process::id()));
    session.execute(CommandInvocation::new("painter.doc.export", json!({ "path": path })))?;
    let _ = std::fs::remove_file(&path);
    session.undo()?;
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    assert!(!doc.dirty);
    assert!(doc.selection.is_none());
    assert_eq!(doc.file_path.as_deref(), path.to_str());
    session.redo()?;
    let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(unreachable_err)?;
    assert!(!doc.dirty);
    assert!(doc.selection.is_some());
    Ok(())
}

mod refine;
mod smart;
mod studio;
