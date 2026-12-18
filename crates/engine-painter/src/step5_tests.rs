//! Unit & headless integration tests for Step 5.1 & 5.2:
//! Dirty-Tile Compositing & Mip Pyramid + Undo History RAM Management (`spill`).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use crate::color::BlendMode;
use crate::compose::{build_document_composite, flatten_document};
use crate::dirty_tiles::{
    TileRect, dirty_tiles_for_rect, update_composite_dirty_tiles, update_document_composite_incremental,
};
use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::geom::{PixelRect, PixelSize};
use crate::spill::{MemoryStats, TileSpillStore};
use crate::surface::{TILE_BYTES, TiledSurface};

fn new_painter_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    Session::from_install(install)
}

#[test]
fn dirty_tiles_for_rect_clips_and_splits_on_256_grid() {
    let size = PixelSize { width: 600, height: 400 };

    // Out of bounds / empty yields zero tiles
    assert!(dirty_tiles_for_rect(PixelRect { x0: 700, y0: 0, x1: 800, y1: 100 }, size).is_empty());
    assert!(dirty_tiles_for_rect(PixelRect { x0: 10, y0: 10, x1: 10, y1: 50 }, size).is_empty());

    // Single tile inside (0, 0)
    let single = dirty_tiles_for_rect(PixelRect { x0: 12, y0: 24, x1: 200, y1: 180 }, size);
    assert_eq!(single, vec![TileRect { tx: 0, ty: 0, bounds: PixelRect { x0: 0, y0: 0, x1: 256, y1: 256 } }]);

    // Rect crossing tile boundary into 2x2 tiles (tx=0..=1, ty=0..=1), clamped at y=400
    let cross = dirty_tiles_for_rect(PixelRect { x0: 250, y0: 250, x1: 500, y1: 390 }, size);
    assert_eq!(cross.len(), 4);
    assert_eq!(cross[0], TileRect { tx: 0, ty: 0, bounds: PixelRect { x0: 0, y0: 0, x1: 256, y1: 256 } });
    assert_eq!(cross[1], TileRect { tx: 1, ty: 0, bounds: PixelRect { x0: 256, y0: 0, x1: 512, y1: 256 } });
    assert_eq!(cross[2], TileRect { tx: 0, ty: 1, bounds: PixelRect { x0: 0, y0: 256, x1: 256, y1: 400 } });
    assert_eq!(cross[3], TileRect { tx: 1, ty: 1, bounds: PixelRect { x0: 256, y0: 256, x1: 512, y1: 400 } });

    // Far bottom-right corner tile is clamped to (512..600, 256..400)
    let corner = dirty_tiles_for_rect(PixelRect { x0: 550, y0: 350, x1: 650, y1: 450 }, size);
    assert_eq!(corner, vec![TileRect { tx: 2, ty: 1, bounds: PixelRect { x0: 512, y0: 256, x1: 600, y1: 400 } }]);
}

#[test]
fn dirty_tile_incremental_composite_matches_full_flatten_byte_for_byte() {
    let size = PixelSize { width: 600, height: 400 };
    let mut doc = PainterDocument::new(1, "DirtyTileTest", size, 72, Rgba8::rgb(240, 244, 248));

    let base_rect = PixelRect { x0: 20, y0: 20, x1: 580, y1: 380 };
    let mut top_surface = TiledSurface::solid_rect(base_rect, Rgba8::rgba(40, 120, 220, 160));
    let mut top_layer = LayerNode::new(2, "Paint", LayerKind::Raster(top_surface.clone()));
    top_layer.blend = BlendMode::Multiply;
    top_layer.opacity = 0.75;
    doc.layers.push(top_layer);

    // Initial full composite
    let mut incremental_buf = flatten_document(&doc);
    let initial_composite = build_document_composite(&doc);

    // Mutate pixels spanning tile boundary (240..280, 240..280)
    let edit_rect = PixelRect { x0: 240, y0: 240, x1: 280, y1: 280 };
    for y in edit_rect.y0..edit_rect.y1 {
        for x in edit_rect.x0..edit_rect.x1 {
            top_surface.write_pixel(x, y, [220, 60, 30, 255]);
        }
    }
    if let LayerKind::Raster(ref mut surf) = doc.layers[1].kind {
        *surf = top_surface;
    }

    // 1. Direct dirty-tile buffer update
    let updated_tiles = update_composite_dirty_tiles(&doc, edit_rect, &mut incremental_buf);
    assert_eq!(updated_tiles.len(), 4);
    let full_buf = flatten_document(&doc);
    assert_eq!(incremental_buf, full_buf, "dirty-tile RGBA buffer must match full flatten byte-for-byte");

    // 2. Incremental CompositeOutput update
    let updated_comp = update_document_composite_incremental(&doc, edit_rect, &initial_composite);
    let full_comp = build_document_composite(&doc);
    assert_eq!(updated_comp.rgba8.as_slice(), full_comp.rgba8.as_slice());
    assert_eq!(updated_comp.overview_rgba8.as_slice(), full_comp.overview_rgba8.as_slice());

    // 3. Dimension mismatch falls back cleanly to full rebuild
    doc.size = PixelSize { width: 320, height: 240 };
    let resized_comp = update_document_composite_incremental(&doc, edit_rect, &updated_comp);
    assert_eq!(resized_comp.width, 320);
    assert_eq!(resized_comp.height, 240);
    assert_eq!(resized_comp.rgba8.as_slice(), flatten_document(&doc).as_slice());
}

#[test]
fn tile_spill_store_compresses_spills_under_budget_and_restores_losslessly() -> std::io::Result<()> {
    // Tight RAM budget: 4 KiB forces multiple 256 KiB tiles to spill to disk.
    let mut store = TileSpillStore::new(4 * 1024);

    // Build 4 distinct 256x256 RGBA8 tiles with realistic banded/painted regions.
    let mut originals = Vec::new();
    let mut ids = Vec::new();
    for seed in 0u8..4 {
        let mut tile = vec![0u8; TILE_BYTES];
        for (i, chunk) in tile.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i % 256) as u8;
            let y = (i / 256) as u8;
            let band = (x / 16).wrapping_add(y / 16);
            chunk[0] = band.wrapping_mul(17).wrapping_add(seed.wrapping_mul(37));
            chunk[1] = (y / 8).wrapping_mul(9).wrapping_add(seed.wrapping_mul(29));
            chunk[2] = (x / 8).wrapping_mul(11) ^ seed.wrapping_mul(19);
            chunk[3] = if (y % 32) < 28 { 255 } else { 128 };
        }
        let id = store.store(&tile)?;
        originals.push(tile);
        ids.push(id);
    }

    let stats = store.stats();
    assert_eq!(stats.total_tiles, 4);
    assert_eq!(stats.uncompressed_bytes, 4 * TILE_BYTES);
    assert!(
        stats.resident_bytes <= store.max_ram_bytes(),
        "resident compressed RAM ({}) must stay within budget ({})",
        stats.resident_bytes,
        store.max_ram_bytes()
    );
    assert!(stats.disk_tiles > 0, "expected oldest tiles to spill to disk");
    assert!(stats.disk_bytes > 0);
    assert!(
        stats.resident_bytes + stats.disk_bytes < stats.uncompressed_bytes,
        "zlib compression should shrink patterned tiles"
    );

    // Verify lossless round-trip for every tile (both disk-spilled and RAM-resident).
    for (&id, expected) in ids.iter().zip(originals.iter()) {
        let loaded = store.load(id)?;
        assert_eq!(loaded.as_deref(), Some(expected.as_slice()));
    }

    let spill_dir = store.spill_dir().to_path_buf();
    let purged = store.purge();
    assert_eq!(purged, 4);
    let after = store.stats();
    assert_eq!(after.total_tiles, 0);
    assert_eq!(after.resident_bytes, 0);
    assert_eq!(after.disk_tiles, 0);
    assert_eq!(after.disk_bytes, 0);
    assert!(!spill_dir.exists(), "purge should clean up empty temp spill directory");
    Ok(())
}

#[test]
fn memory_stats_and_purge_history_commands_work_headlessly() -> Result<()> {
    let mut session = new_painter_session();

    session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 512, "height": 512 })))?;
    session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 32.0, "y": 32.0 })))?;
    session.execute(CommandInvocation::new("painter.stroke.move", json!({ "x": 96.0, "y": 96.0 })))?;
    session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;
    session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Layer 2" })))?;

    // Also place a tile into the session's TileSpillStore to verify stats + purge coverage.
    {
        let spill = session.slot_mut::<TileSpillStore>()?;
        spill.store(&vec![42u8; TILE_BYTES]).map_err(|e| EngineError::Failed(format!("spill store failed: {e}")))?;
    }

    let stats_out = session.execute(CommandInvocation::new("painter.memory.stats", json!({})))?;
    let stats: MemoryStats = serde_json::from_value(stats_out.data)
        .map_err(|e| EngineError::Failed(format!("invalid MemoryStats JSON: {e}")))?;
    assert!(stats.active_tile_count >= 4, "512x512 doc should have at least 4 tiles");
    assert!(stats.active_ram_bytes >= 4 * TILE_BYTES);
    assert!(stats.resident_compressed_tiles + stats.spilled_disk_tiles >= 1);
    assert!(stats.undo_depth >= 2, "expected undo history entries before purge");
    assert!(stats.history_depth >= 3);

    let purge_out = session.execute(CommandInvocation::new("painter.memory.purgeHistory", json!({})))?;
    assert!(purge_out.data["cleared_history"].as_u64().unwrap_or(0) >= 2);
    assert!(purge_out.data["purged_spill_tiles"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(purge_out.data["history_depth"].as_u64(), Some(1));
    assert_eq!(purge_out.data["can_undo"].as_bool(), Some(false));
    assert_eq!(purge_out.data["can_redo"].as_bool(), Some(false));
    assert!(!session.can_undo());
    assert!(!session.can_redo());

    let stats_after_out = session.execute(CommandInvocation::new("painter.memory.stats", json!({})))?;
    let stats_after: MemoryStats = serde_json::from_value(stats_after_out.data)
        .map_err(|e| EngineError::Failed(format!("invalid MemoryStats JSON: {e}")))?;
    assert_eq!(stats_after.undo_depth, 0);
    assert_eq!(stats_after.redo_depth, 0);
    assert_eq!(stats_after.history_depth, 1);
    assert_eq!(stats_after.resident_compressed_tiles, 0);
    assert_eq!(stats_after.spilled_disk_tiles, 0);
    assert!(stats_after.active_tile_count >= 4, "active document tiles remain intact after history purge");
    Ok(())
}

#[test]
fn history_undo_redo_spills_tiles_to_disk_and_restores_losslessly() -> Result<()> {
    let mut session = new_painter_session();
    // Tiny RAM budget so history tiles spill straight to disk.
    session
        .slot_mut::<TileSpillStore>()?
        .set_max_ram_bytes(256)
        .map_err(|e| EngineError::Failed(format!("set_max_ram_bytes failed: {e}")))?;

    session.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "width": 256, "height": 256, "background": "white" }),
    ))?;
    session.execute(CommandInvocation::new(
        "painter.colors.set",
        json!({ "color": [220, 40, 20, 255], "target": "fg" }),
    ))?;
    session.execute(CommandInvocation::new("painter.brush.set", json!({ "size": 32.0, "hardness": 100.0 })))?;

    // Stroke 1 at (40, 40)
    session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 40.0, "y": 40.0 })))?;
    session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;

    // Stroke 2 with blue at (180, 180)
    session.execute(CommandInvocation::new(
        "painter.colors.set",
        json!({ "color": [20, 60, 230, 255], "target": "fg" }),
    ))?;
    session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 180.0, "y": 180.0 })))?;
    session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;

    let stats_out = session.execute(CommandInvocation::new("painter.memory.stats", json!({})))?;
    let stats: MemoryStats = serde_json::from_value(stats_out.data)
        .map_err(|e| EngineError::Failed(format!("invalid MemoryStats JSON: {e}")))?;
    assert!(stats.spilled_disk_tiles > 0, "expected history tiles to spill to disk under 256B budget");

    let sample_px = |s: &Session, x: i32, y: i32| -> [u8; 4] {
        s.slot::<crate::doc::PainterDocumentSlot>()
            .ok()
            .and_then(|d| d.active_doc())
            .and_then(|doc| doc.active_layer())
            .and_then(|l| match &l.kind {
                LayerKind::Raster(surf) => Some(surf.read_pixel(x, y)),
                _ => None,
            })
            .unwrap_or([0, 0, 0, 0])
    };

    assert_eq!(sample_px(&session, 40, 40), [220, 40, 20, 255]);
    assert_eq!(sample_px(&session, 180, 180), [20, 60, 230, 255]);

    // Undo stroke 2 -> restored from spilled tile
    session.undo()?;
    assert_eq!(sample_px(&session, 40, 40), [220, 40, 20, 255]);
    assert_eq!(sample_px(&session, 180, 180), [255, 255, 255, 255]);

    // Redo stroke 2 -> restored from spilled tile
    session.redo()?;
    assert_eq!(sample_px(&session, 180, 180), [20, 60, 230, 255]);
    Ok(())
}
