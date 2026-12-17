use std::sync::{Arc, Mutex};

use photon_painter_engine::painter::PixelSize;
use photon_painter_engine::{
    CommandInvocation, LayerKind, PainterDocument, PainterDocumentSlot, PixelRect, Rgba8, SelectionMask, Session,
};
use serde_json::json;

use super::{build_cached_gpu_doc, patch_cached_gpu_doc, quick_mask};
use crate::{PainterApp, PainterMsg};

#[test]
fn large_canvas_replaces_only_damage_tiles_and_parent_tiles() -> photon_painter_engine::Result<()> {
    let mut doc = PainterDocument::new(1, "LOD", PixelSize { width: 5000, height: 5000 }, 72, Rgba8::rgb(5, 10, 15));
    let mut cache = build_cached_gpu_doc(&doc, false);
    let overview = cache.overview.id();
    let before = cache.tile_handles.clone();
    let id =
        doc.active_layer_id.ok_or_else(|| photon_painter_engine::EngineError::Failed("missing raster".to_string()))?;
    doc.raster_surface_mut(id).map_err(photon_painter_engine::EngineError::Failed)?.write_pixel(
        8,
        8,
        [220, 60, 90, 255],
    );
    doc.touch();
    patch_cached_gpu_doc(&mut cache, &doc, PixelRect::new(8, 8, 9, 9), false, false);
    assert_eq!(cache.overview.id(), overview);
    let replaced: Vec<_> = cache
        .tile_handles
        .iter()
        .filter(|(key, (_, _, handle))| before.get(key).is_none_or(|(_, _, previous)| previous.id() != handle.id()))
        .map(|(key, _)| *key)
        .collect();
    assert!(!replaced.is_empty());
    assert!(replaced.iter().all(|(_, tx, ty)| (*tx, *ty) == (0, 0)));
    assert_eq!(cache.tile_handles.get(&(0, 0, 0)).map(|(w, h, _)| (*w, *h)), Some((256, 256)));
    assert!(replaced.iter().any(|(lod, _, _)| *lod > 0));
    Ok(())
}

#[test]
fn quick_mask_patches_only_changed_rubylith_tile() {
    let mut doc = PainterDocument::new(1, "Mask", PixelSize { width: 4096, height: 4096 }, 72, Rgba8::rgb(5, 10, 15));
    doc.selection = Some(SelectionMask::rect(PixelRect::new(8, 8, 460, 460), doc.size));
    let mut mask = quick_mask::build(&doc);
    let old = mask.tiles.clone();
    if let Some(selection) = doc.selection.as_mut() {
        selection.write_byte(12, 13, 127);
    }
    quick_mask::patch(&doc, &mut mask, PixelRect::new(12, 13, 13, 14));
    assert_ne!(mask.tiles.get(&(0, 0)), old.get(&(0, 0)));
    assert_eq!(mask.tiles.get(&(1, 0)), old.get(&(1, 0)));
    assert_eq!(mask.tiles.len(), old.len());
}

#[test]
fn marching_ants_animation_keeps_existing_contours_and_cache() {
    let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(Session::painter())), 0, [1200.0, 800.0]);
    app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
    app.exec("test", CommandInvocation::new("painter.select.all", json!({})));
    let edges = Arc::clone(&app.snapshot.selection_edges_uv);
    let overview = app.gpu_cache.as_ref().map(|c| c.overview.id());
    let _ = app.update(PainterMsg::SelectionAnimationTick);
    assert!((app.selection_phase - 0.99).abs() < 0.001);
    assert!(Arc::ptr_eq(&edges, &app.snapshot.selection_edges_uv));
    assert_eq!(app.gpu_cache.as_ref().map(|c| c.overview.id()), overview);
}

#[test]
fn picker_preview_patches_the_canvas_and_cancel_leaves_no_trace() -> photon_painter_engine::Result<()> {
    let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(Session::painter())), 0, [1200.0, 800.0]);
    app.exec(
        "test",
        CommandInvocation::new("painter.doc.new", json!({ "width": 3840, "height": 2160, "transparent": true })),
    );
    app.exec(
        "test",
        CommandInvocation::new(
            "painter.text.create",
            json!({ "body": "Preview", "x": 40.0, "y": 160.0, "size_pt": 120.0 }),
        ),
    );
    let (layer_id, original, revision) = {
        let guard = app.session.lock().map_err(|_| photon_painter_engine::EngineError::Failed("lock".into()))?;
        let slot = guard.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine::EngineError::Failed("no doc".into()))?;
        let layer = doc.layers.iter().find_map(|layer| match &layer.kind {
            LayerKind::Text(data) => Some((layer.id, data.color)),
            _ => None,
        });
        let (id, color) = layer.ok_or_else(|| photon_painter_engine::EngineError::Failed("no text layer".into()))?;
        (id, color, doc.revision)
    };
    let overview_before = app.gpu_cache.as_ref().map(|c| c.overview.id());
    app.exec(
        "test",
        CommandInvocation::new(
            "painter.colorPicker.open",
            json!({
                "target": "fg",
                "color": [original.r, original.g, original.b, original.a],
                "title_key": "painter.colorPicker.title_text",
                "preview_command": "painter.text.recolor",
                "preview_params": { "layer": layer_id },
            }),
        ),
    );
    assert!(app.snapshot.color_picker_preview.is_none(), "the opening colour has nothing to preview");

    app.exec("test", CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#E7883C" })));
    let preview = app
        .snapshot
        .color_picker_preview
        .ok_or_else(|| photon_painter_engine::EngineError::Failed("no preview spec".into()))?;
    assert_ne!(preview.key, 0, "the preview key is tagged");
    assert!(preview.damage[2] > preview.damage[0] && preview.damage[3] > preview.damage[1]);
    assert!(preview.damage[2] - preview.damage[0] < 3840, "only the text layer's area is damaged");
    assert_ne!(app.gpu_cache.as_ref().map(|c| c.preview_key), Some(0));
    if let (Some(before), Some(cache)) = (overview_before, app.gpu_cache.as_ref()) {
        assert_eq!(cache.overview.id(), before, "the preview patches tiles instead of rebuilding the overview");
    }
    {
        let guard = app.session.lock().map_err(|_| photon_painter_engine::EngineError::Failed("lock".into()))?;
        let slot = guard.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine::EngineError::Failed("no doc".into()))?;
        assert_eq!(doc.revision, revision, "the preview never bumps the document revision");
        let color = doc.layers.iter().find_map(|layer| match &layer.kind {
            LayerKind::Text(data) if layer.id == layer_id => Some(data.color),
            _ => None,
        });
        assert_eq!(color, Some(original), "the live text layer keeps its colour until OK");
    }

    app.exec("test", CommandInvocation::new("ui.dialog.cancel", json!({})));
    assert!(app.snapshot.color_picker_preview.is_none(), "Cancel drops the preview");
    assert_eq!(app.gpu_cache.as_ref().map(|c| c.preview_key), Some(0));
    {
        let guard = app.session.lock().map_err(|_| photon_painter_engine::EngineError::Failed("lock".into()))?;
        let slot = guard.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine::EngineError::Failed("no doc".into()))?;
        let color = doc.layers.iter().find_map(|layer| match &layer.kind {
            LayerKind::Text(data) if layer.id == layer_id => Some(data.color),
            _ => None,
        });
        assert_eq!(color, Some(original), "Cancel leaves no trace");
    }
    Ok(())
}

#[test]
fn quick_mask_stroke_begin_and_move_on_4k_stay_sparse_and_skip_full_snapshot_rebuild()
-> photon_painter_engine::Result<()> {
    let session = Arc::new(Mutex::new(Session::painter()));
    let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1200.0, 800.0]);
    app.exec("test", CommandInvocation::new("painter.doc.new", json!({ "width": 4096, "height": 4096 })));
    app.exec("test", CommandInvocation::new("painter.colors.set", json!({ "target": "fg", "color": "#000000" })));
    app.exec("test", CommandInvocation::new("painter.view.toggleQuickMask", json!({})));
    assert_eq!(app.snapshot.quick_mask_tiles.as_ref().map_or(999, |m| m.tiles.len()), 0);

    // Paint begin + move using the stroke hot-path: must NOT rebuild menu_bar & keeps sparse tiles!
    let menu_before = app.snapshot.menu_bar.menus.len();
    let overview_before = app.gpu_cache.as_ref().map(|c| c.overview.id());
    app.exec_stroke_move(
        "canvas.stroke.begin",
        CommandInvocation::new("painter.stroke.begin", json!({ "x": 300.0, "y": 300.0 })),
    );
    app.exec_stroke_move(
        "canvas.stroke.move",
        CommandInvocation::new("painter.stroke.move", json!({ "x": 340.0, "y": 300.0 })),
    );
    // Sub-spacing move emits no dab: must not bump revision or rebuild the GPU cache!
    let rev_before_sub = session
        .lock()
        .ok()
        .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.revision)));
    app.exec_stroke_move(
        "canvas.stroke.move",
        CommandInvocation::new("painter.stroke.move", json!({ "x": 340.1, "y": 300.0 })),
    );
    let rev_after_sub = session
        .lock()
        .ok()
        .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.revision)));
    assert_eq!(rev_before_sub, rev_after_sub, "sub-spacing quick mask move must not bump document revision");
    assert_eq!(app.snapshot.menu_bar.menus.len(), menu_before);
    assert_eq!(app.gpu_cache.as_ref().map(|c| c.overview.id()), overview_before);
    let tile_count = app.snapshot.quick_mask_tiles.as_ref().map_or(999, |m| m.tiles.len());
    assert!(tile_count <= 2, "expected <= 2 painted tiles on 4K canvas, got {tile_count}");

    // Ending the stroke must also keep the base overview handle (selection-only sync, no full rebuild).
    app.exec("canvas.stroke.end", CommandInvocation::new("painter.stroke.end", json!({})));
    assert_eq!(
        app.gpu_cache.as_ref().map(|c| c.overview.id()),
        overview_before,
        "ending a quick mask stroke must not rebuild the base canvas composite"
    );

    // Patching cached GPU doc preserves sparse tiles instead of rebuilding all 256 tiles.
    if let (Some(cache), Ok(guard)) = (app.gpu_cache.as_mut(), session.lock())
        && let Ok(slot) = guard.slot::<PainterDocumentSlot>()
        && let Some(doc) = slot.active_doc()
    {
        patch_cached_gpu_doc(cache, doc, PixelRect::new(280, 280, 360, 320), true, false);
        assert!(cache.quick_mask_tiles.as_ref().is_some_and(|m| m.tiles.len() <= 2));
    }
    Ok(())
}
