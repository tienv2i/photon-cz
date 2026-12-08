use std::sync::{Arc, Mutex};

use photon_cz_engine::painter::PixelSize;
use photon_cz_engine::{CommandInvocation, PainterDocument, PixelRect, Rgba8, SelectionMask, Session};
use serde_json::json;

use super::{build_cached_gpu_doc, patch_cached_gpu_doc, quick_mask};
use crate::{PainterApp, PainterMsg};

#[test]
fn large_canvas_replaces_only_damage_tiles_and_parent_tiles() -> photon_cz_engine::Result<()> {
    let mut doc = PainterDocument::new(1, "LOD", PixelSize { width: 5000, height: 5000 }, 72, Rgba8::rgb(5, 10, 15));
    let mut cache = build_cached_gpu_doc(&doc, false);
    let overview = cache.overview.id();
    let before = cache.tile_handles.clone();
    let id = doc.active_layer_id.ok_or_else(|| photon_cz_engine::EngineError::Failed("missing raster".to_string()))?;
    doc.raster_surface_mut(id).map_err(photon_cz_engine::EngineError::Failed)?.write_pixel(8, 8, [220, 60, 90, 255]);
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
