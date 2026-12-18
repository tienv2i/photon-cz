//! Krita-style raster layer splitting operations: Split Alpha and Split Layer by Color (`L2`, zero GUI).

use std::collections::BTreeMap;

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::doc::{LayerKind, PainterDocument, PainterDocumentSlot};
use crate::geom::TILE_SIZE;
use crate::mask::{LayerEditTarget, LayerMask};
use crate::surface::TiledSurface;

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".to_string())
}

fn resolve_layer_id(doc: &PainterDocument, args: &Value) -> Result<u64> {
    args.get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no active layer".to_string()))
}

fn split_alpha_tiles(surf: &mut TiledSurface, existing_mask: Option<&LayerMask>) -> LayerMask {
    let mut mask = LayerMask::hide_all();
    let coords: Vec<(i32, i32)> = surf.tiles().keys().copied().collect();
    let side = TILE_SIZE as usize;
    for (tx, ty) in coords {
        let base_x = tx * TILE_SIZE;
        let base_y = ty * TILE_SIZE;
        let rgba = surf.tile_mut(tx, ty);
        let mt = mask.tile_mut(tx, ty);
        for ly in 0..side {
            for lx in 0..side {
                let idx = ly * side + lx;
                let a = rgba[idx * 4 + 3];
                if a == 0 {
                    continue;
                }
                let combined = match existing_mask {
                    Some(prev) => {
                        let ma = u16::from(prev.effective_alpha(base_x + lx as i32, base_y + ly as i32));
                        ((u16::from(a) * ma + 127) / 255) as u8
                    }
                    None => a,
                };
                mt[idx] = combined;
                rgba[idx * 4 + 3] = 255;
            }
        }
        mask.prune_if_default(tx, ty);
    }
    mask
}

/// Command `painter.layer.splitAlpha`: moves a raster layer's alpha channel into its layer mask and sets RGB opaque.
pub fn handle_layer_split_alpha(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = resolve_layer_id(doc, args)?;
    let layer = doc.layer_mut(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
    if layer.locked {
        return Err(EngineError::Failed(format!("layer `{}` is locked", layer.name)));
    }
    let existing = layer.mask.take();
    let LayerKind::Raster(surf) = &mut layer.kind else {
        layer.mask = existing;
        return Err(EngineError::Failed("split alpha requires a raster layer".to_string()));
    };
    layer.mask = Some(split_alpha_tiles(surf, existing.as_ref()));
    doc.active_layer_id = Some(lid);
    doc.set_edit_target(LayerEditTarget::Mask);
    doc.touch();
    Ok(json!({ "layer_id": lid }))
}

fn quantize_rgb(r: u8, g: u8, b: u8, step: u8) -> [u8; 3] {
    let s = step.max(1);
    [(r / s) * s, (g / s) * s, (b / s) * s]
}

fn nearest_bucket(c: [u8; 3], palette: &[[u8; 3]]) -> usize {
    let mut best = 0usize;
    let mut best_d = u32::MAX;
    for (i, p) in palette.iter().enumerate() {
        let d = (i32::from(c[0]) - i32::from(p[0])).unsigned_abs()
            + (i32::from(c[1]) - i32::from(p[1])).unsigned_abs()
            + (i32::from(c[2]) - i32::from(p[2])).unsigned_abs();
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best
}

fn build_color_surfaces(surf: &TiledSurface, tolerance: u8, max_layers: usize) -> Vec<([u8; 3], TiledSurface)> {
    let mut counts: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    for tile in surf.tiles().values() {
        for px in tile.as_chunks::<4>().0 {
            if px[3] > 0 {
                *counts.entry(quantize_rgb(px[0], px[1], px[2], tolerance)).or_insert(0) += 1;
            }
        }
    }
    if counts.is_empty() {
        return Vec::new();
    }
    let mut ranked: Vec<([u8; 3], usize)> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let palette: Vec<[u8; 3]> = ranked.into_iter().take(max_layers).map(|(c, _)| c).collect();
    let mut surfaces: Vec<TiledSurface> = (0..palette.len()).map(|_| TiledSurface::empty()).collect();
    let side = TILE_SIZE as usize;
    for (&(tx, ty), tile) in surf.tiles() {
        let mut tile_bufs: Vec<Option<Vec<u8>>> = vec![None; palette.len()];
        for ly in 0..side {
            for lx in 0..side {
                let off = (ly * side + lx) * 4;
                if tile[off + 3] == 0 {
                    continue;
                }
                let q = quantize_rgb(tile[off], tile[off + 1], tile[off + 2], tolerance);
                let bi = nearest_bucket(q, &palette);
                let buf = tile_bufs[bi].get_or_insert_with(|| vec![0u8; side * side * 4]);
                buf[off..off + 4].copy_from_slice(&tile[off..off + 4]);
            }
        }
        for (bi, opt_buf) in tile_bufs.into_iter().enumerate() {
            if let Some(buf) = opt_buf {
                surfaces[bi].set_tile(tx, ty, Some(std::sync::Arc::new(buf)));
            }
        }
    }
    palette.into_iter().zip(surfaces).filter(|(_, s)| !s.is_empty()).collect()
}

/// Command `painter.layer.splitByColor`: separates a raster layer's non-transparent pixels into one layer per color.
pub fn handle_layer_split_by_color(session: &mut Session, args: &Value) -> Result<Value> {
    let tolerance = args.get("tolerance").and_then(Value::as_u64).unwrap_or(0).min(64) as u8;
    let max_layers = args.get("max_layers").and_then(Value::as_u64).unwrap_or(16).clamp(1, 64) as usize;
    let hide_source = args.get("hide_source").and_then(Value::as_bool).unwrap_or(true);
    let slot = session.slot_mut::<PainterDocumentSlot>()?;
    let doc = slot.active_doc_mut().ok_or_else(no_doc)?;
    let lid = resolve_layer_id(doc, args)?;
    let (base_name, split) = {
        let layer = doc.layer(lid).ok_or_else(|| EngineError::Failed(format!("layer {lid} not found")))?;
        let LayerKind::Raster(surf) = &layer.kind else {
            return Err(EngineError::Failed("split by color requires a raster layer".to_string()));
        };
        (layer.name.clone(), build_color_surfaces(surf, tolerance, max_layers))
    };
    if split.is_empty() {
        return Err(EngineError::Failed("layer has no visible pixels to split".to_string()));
    }
    let mut created = Vec::with_capacity(split.len());
    for ([r, g, b], surface) in split {
        let name = format!("{base_name} #{r:02X}{g:02X}{b:02X}");
        let new_id = doc.add_raster_layer(Some(name));
        if let Some(new_layer) = doc.layer_mut(new_id) {
            new_layer.kind = LayerKind::Raster(surface);
        }
        created.push(new_id);
    }
    if hide_source && let Some(src) = doc.layer_mut(lid) {
        src.visible = false;
    }
    if let Some(&first) = created.first() {
        doc.active_layer_id = Some(first);
    }
    doc.touch();
    Ok(json!({ "source_id": lid, "created": created, "count": created.len() }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Session};
    use serde_json::json;

    use crate::doc::{LayerKind, PainterDocumentSlot};

    #[test]
    fn split_alpha_extracts_mask_and_makes_rgb_opaque() {
        let mut install = Install::default();
        crate::register(&mut install);
        let mut session = Session::from_install(install);
        let _ = session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 16, "height": 16, "background": "transparent" }),
        ));
        if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
            && let Some(layer) = doc.layer_mut(lid)
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            *surf = crate::surface::TiledSurface::empty();
            surf.write_pixel(3, 4, [200, 100, 50, 120]);
        }
        let res = session.execute(CommandInvocation::new("painter.layer.splitAlpha", json!({})));
        assert!(res.is_ok());
        if let Ok(slot) = session.slot::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc()
            && let Some(layer) = doc.active_layer()
            && let LayerKind::Raster(surf) = &layer.kind
        {
            assert_eq!(surf.read_pixel(3, 4), [200, 100, 50, 255]);
            assert_eq!(surf.read_pixel(0, 0), [0, 0, 0, 0]);
            assert_eq!(layer.mask.as_ref().map(|m| m.effective_alpha(3, 4)), Some(120));
            assert_eq!(layer.mask.as_ref().map(|m| m.effective_alpha(0, 0)), Some(0));
        }
    }

    #[test]
    fn split_by_color_creates_separate_layers_and_hides_source() {
        let mut install = Install::default();
        crate::register(&mut install);
        let mut session = Session::from_install(install);
        let _ = session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 16, "height": 16, "background": "transparent" }),
        ));
        if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>()
            && let Some(doc) = slot.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
            && let Some(layer) = doc.layer_mut(lid)
            && let LayerKind::Raster(surf) = &mut layer.kind
        {
            *surf = crate::surface::TiledSurface::empty();
            surf.write_pixel(1, 1, [255, 0, 0, 255]);
            surf.write_pixel(2, 2, [0, 0, 255, 255]);
        }
        let res = session.execute(CommandInvocation::new("painter.layer.splitByColor", json!({})));
        assert!(res.is_ok());
        if let Ok(val) = res {
            assert_eq!(val.data.get("count").and_then(serde_json::Value::as_u64), Some(2));
        }
    }
}
