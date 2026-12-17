use photon_painter_engine_core::{EngineError, Result};
use serde_json::{Value, json};

use crate::dirty_tiles::dirty_tiles_for_rect;
use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::geom::PixelRect;
use crate::mask::LayerMask;
use crate::selection::SelectionMask;
use crate::selection_extra_handlers::selection_result;
use crate::surface::TiledSurface;

use super::guided::box_mean;
use super::refine::{RefineOutput, RefineParams, values};

pub(super) fn apply_output(
    doc: &mut PainterDocument,
    mask: SelectionMask,
    params: &RefineParams,
    title: String,
) -> Result<Value> {
    let output =
        if params.decontaminate && !matches!(params.output, RefineOutput::NewLayer | RefineOutput::NewLayerWithMask) {
            RefineOutput::NewLayerWithMask
        } else {
            params.output
        };
    match output {
        RefineOutput::Selection => {
            doc.set_selection((!mask.is_empty()).then_some(mask), true);
            Ok(selection_result(doc.selection.as_ref()))
        }
        RefineOutput::LayerMask => {
            let id = doc.active_layer_id.ok_or_else(no_layer)?;
            let layer = doc.layer_mut(id).filter(|layer| !layer.locked).ok_or_else(no_layer)?;
            layer.mask = Some(LayerMask::from_selection(&mask));
            doc.touch();
            Ok(json!({ "output": "layer_mask", "layer_id": id }))
        }
        RefineOutput::NewLayer | RefineOutput::NewLayerWithMask => output_layer(doc, &mask, params, title, output),
    }
}

fn output_layer(
    doc: &mut PainterDocument,
    mask: &SelectionMask,
    params: &RefineParams,
    title: String,
    output: RefineOutput,
) -> Result<Value> {
    let source = doc.active_layer().ok_or_else(no_layer)?;
    let LayerKind::Raster(surface) = &source.kind else {
        return Err(EngineError::Failed("Select & Mask needs a raster source when creating a layer".to_string()));
    };
    let source_mask = source.mask.as_ref();
    let mut copy = TiledSurface::empty();
    let bounds = mask.bounds().unwrap_or(PixelRect::EMPTY);
    for tile in dirty_tiles_for_rect(bounds, doc.size) {
        let Some(coverage) = mask.tile_bytes(tile.tx as i32, tile.ty as i32) else { continue };
        for y in tile.bounds.y0..tile.bounds.y1 {
            for x in tile.bounds.x0..tile.bounds.x1 {
                let local = (y - tile.bounds.y0) as usize * crate::surface::TILE_SIZE + (x - tile.bounds.x0) as usize;
                let strength = coverage[local];
                if strength == 0 {
                    continue;
                }
                let mut pixel = surface.read_pixel(x, y);
                if let Some(existing) = source_mask {
                    pixel[3] = multiply_alpha(pixel[3], existing.effective_alpha(x, y));
                }
                if output == RefineOutput::NewLayer {
                    pixel[3] = multiply_alpha(pixel[3], strength);
                }
                copy.write_pixel(x, y, pixel);
            }
        }
    }
    if params.decontaminate {
        decontaminate_surface(doc, surface, &mut copy, mask, params);
    }
    let id = doc.alloc_layer_id();
    let mut layer = LayerNode::new(id, title, LayerKind::Raster(copy));
    if output == RefineOutput::NewLayerWithMask {
        layer.mask = Some(LayerMask::from_selection(mask));
    }
    doc.layers.push(layer);
    doc.active_layer_id = Some(id);
    doc.touch();
    let output = if output == RefineOutput::NewLayerWithMask { "new_layer_with_mask" } else { "new_layer" };
    Ok(json!({ "output": output, "layer_id": id }))
}

fn no_layer() -> EngineError {
    EngineError::Failed("no editable layer for Select & Mask output".to_string())
}

fn multiply_alpha(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

fn decontaminate_surface(
    doc: &PainterDocument,
    source: &TiledSurface,
    target: &mut TiledSurface,
    mask: &SelectionMask,
    params: &RefineParams,
) {
    let Some(bounds) = mask.bounds() else { return };
    let radius = params.radius.clamp(3.0, 64.0).ceil() as usize;
    let amount = params.decontaminate_amount.clamp(0.0, 100.0) / 100.0;
    for tile in dirty_tiles_for_rect(bounds, doc.size) {
        let fringe = |x, y| matches!(mask.byte_at(x, y), 6..=249);
        if !(tile.bounds.y0..tile.bounds.y1).any(|y| (tile.bounds.x0..tile.bounds.x1).any(|x| fringe(x, y))) {
            continue;
        }
        let ext = tile.bounds.inflate((radius * 4) as i32).intersect(&PixelRect::from_size(doc.size));
        let (w, h) = (ext.width() as usize, ext.height() as usize);
        let pixels = values(ext, |x, y| source.read_pixel(x, y));
        let weights =
            values(
                ext,
                |x, y| {
                    if mask.byte_at(x, y) >= 250 { f32::from(source.read_pixel(x, y)[3]) / 255.0 } else { 0.0 }
                },
            );
        let mean = |r| means(&pixels, &weights, w, h, r);
        let [near, far] = [mean(radius), mean(radius * 4)];
        for y in tile.bounds.y0..tile.bounds.y1 {
            for x in tile.bounds.x0..tile.bounds.x1 {
                if !fringe(x, y) {
                    continue;
                }
                let i = (y - ext.y0) as usize * w + (x - ext.x0) as usize;
                let (den, rgb) = if near.0[i] > 1e-4 { &near } else { &far };
                if den[i] <= 1e-4 {
                    continue;
                }
                let mut out = target.read_pixel(x, y);
                let k = amount * ((1.0 - mask.coverage_at(x, y)) * 4.0).min(1.0);
                for c in 0..3 {
                    let original = f32::from(out[c]);
                    out[c] = (original + (rgb[c][i] / den[i] - original) * k).round().clamp(0.0, 255.0) as u8;
                }
                target.write_pixel(x, y, out);
            }
        }
    }
}

fn means(pixels: &[[u8; 4]], weights: &[f32], w: usize, h: usize, r: usize) -> (Vec<f32>, [Vec<f32>; 3]) {
    let channels = [0, 1, 2].map(|c| {
        let weighted: Vec<_> = pixels.iter().zip(weights).map(|(p, k)| f32::from(p[c]) * k).collect();
        box_mean(&weighted, w, h, r)
    });
    (box_mean(weights, w, h, r), channels)
}
