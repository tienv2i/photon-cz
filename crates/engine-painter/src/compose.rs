//! Bottom-to-top CPU multi-layer compositor and mip-pyramid generator (`L2`, zero GUI).

use std::sync::Arc;

use photon_cz_codecs::{DecodeBudget, MipLevel, build_mip_pyramid};
use photon_cz_engine_ui::Rgba8;

use crate::color::{BlendMode, composite_pixel, f32_to_rgba8, rgba8_to_f32};
use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::geom::PixelRect;
use crate::surface::{TILE_SIZE, TiledSurface};

/// Composited RGBA8 image together with optional LOD pyramid for tiled GPU upload.
#[derive(Clone, Debug)]
pub struct CompositeOutput {
    pub width: u32,
    pub height: u32,
    pub rgba8: Arc<Vec<u8>>,
    pub overview_width: u32,
    pub overview_height: u32,
    pub overview_rgba8: Arc<Vec<u8>>,
    pub pyramid: Option<Arc<Vec<MipLevel>>>,
}

/// Flattens `doc` layers bottom-to-top into straight-alpha `width x height` RGBA8 bytes.
pub fn flatten_document(doc: &PainterDocument) -> Vec<u8> {
    let w = doc.size.width;
    let h = doc.size.height;
    let mut canvas = vec![0u8; (w as usize).saturating_mul(h as usize).saturating_mul(4)];
    let full = PixelRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 };
    composite_stack_region(&doc.layers, w, full, &mut canvas);
    canvas
}

/// Re-composites ONLY `region` into an existing full-canvas `backdrop` (`width x height` RGBA8).
pub fn flatten_document_region(doc: &PainterDocument, region: PixelRect, backdrop: &mut [u8]) {
    let w = doc.size.width;
    let h = doc.size.height;
    let clipped = region.intersect(&PixelRect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 });
    if clipped.is_empty() || backdrop.len() < (w as usize).saturating_mul(h as usize).saturating_mul(4) {
        return;
    }
    for wy in clipped.y0..clipped.y1 {
        let row_start = (wy as usize * w as usize + clipped.x0 as usize) * 4;
        let row_end = (wy as usize * w as usize + clipped.x1 as usize) * 4;
        backdrop[row_start..row_end].fill(0);
    }
    composite_stack_region(&doc.layers, w, clipped, backdrop);
}

/// Evaluates a single composited pixel `(x, y)` bottom-to-top without allocating a full buffer.
pub fn sample_document_pixel(doc: &PainterDocument, x: i32, y: i32) -> [u8; 4] {
    if x < 0 || y < 0 || x >= doc.size.width as i32 || y >= doc.size.height as i32 {
        return [0, 0, 0, 0];
    }
    let mut dst = [0u8; 4];
    sample_stack_pixel(&doc.layers, x, y, &mut dst);
    dst
}

fn sample_stack_pixel(layers: &[LayerNode], x: i32, y: i32, dst: &mut [u8; 4]) {
    for layer in layers {
        if !layer.visible || layer.opacity <= 0.0 {
            continue;
        }
        let opacity = layer.opacity.clamp(0.0, 1.0);
        match &layer.kind {
            LayerKind::Raster(surface) => {
                let src = surface.read_pixel(x, y);
                if src[3] > 0 {
                    *dst = composite_u8(layer.blend, *dst, src, opacity, x as u32, y as u32);
                }
            }
            LayerKind::Vector(vec_data) => {
                let src = vec_data.cache.read_pixel(x, y);
                if src[3] > 0 {
                    *dst = composite_u8(layer.blend, *dst, src, opacity, x as u32, y as u32);
                }
            }
            LayerKind::Text(text_data) => {
                let src = text_data.cache.read_pixel(x, y);
                if src[3] > 0 {
                    *dst = composite_u8(layer.blend, *dst, src, opacity, x as u32, y as u32);
                }
            }
            LayerKind::SolidFill { color } => {
                if color.a > 0 {
                    *dst = composite_u8(
                        layer.blend,
                        *dst,
                        [color.r, color.g, color.b, color.a],
                        opacity,
                        x as u32,
                        y as u32,
                    );
                }
            }
            LayerKind::Group { children, pass_through } => {
                if (*pass_through || layer.blend == BlendMode::PassThrough) && (opacity - 1.0).abs() < 1e-4 {
                    sample_stack_pixel(children, x, y, dst);
                } else {
                    let mut isolated = [0u8; 4];
                    sample_stack_pixel(children, x, y, &mut isolated);
                    if isolated[3] > 0 {
                        *dst = composite_u8(layer.blend, *dst, isolated, opacity, x as u32, y as u32);
                    }
                }
            }
        }
    }
}

/// Flattens `doc` and constructs overview/LOD pyramid matching `DecodeBudget`.
pub fn build_document_composite(doc: &PainterDocument) -> CompositeOutput {
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let flat = Arc::new(flatten_document(doc));
    let budget = DecodeBudget::default();
    let total_bytes = (w as u64).saturating_mul(h as u64).saturating_mul(4);

    if w > budget.single_tex_max_edge || h > budget.single_tex_max_edge || total_bytes > budget.single_tex_max_bytes {
        let levels = build_mip_pyramid(w, h, Arc::clone(&flat), budget.overview_max_edge);
        let ov = levels.last().map_or_else(|| (w, h, Arc::clone(&flat)), |m| (m.width, m.height, Arc::clone(&m.rgba8)));
        CompositeOutput {
            width: w,
            height: h,
            rgba8: flat,
            overview_width: ov.0,
            overview_height: ov.1,
            overview_rgba8: ov.2,
            pyramid: Some(Arc::new(levels)),
        }
    } else {
        CompositeOutput {
            width: w,
            height: h,
            rgba8: Arc::clone(&flat),
            overview_width: w,
            overview_height: h,
            overview_rgba8: flat,
            pyramid: None,
        }
    }
}

fn composite_stack_region(layers: &[LayerNode], doc_width: u32, region: PixelRect, backdrop: &mut [u8]) {
    for layer in layers {
        if !layer.visible || layer.opacity <= 0.0 {
            continue;
        }
        let opacity = layer.opacity.clamp(0.0, 1.0);
        match &layer.kind {
            LayerKind::Raster(surface) => {
                composite_surface_region(surface, layer.blend, opacity, doc_width, region, backdrop);
            }
            LayerKind::Vector(vec_data) => {
                composite_surface_region(&vec_data.cache, layer.blend, opacity, doc_width, region, backdrop);
            }
            LayerKind::Text(text_data) => {
                composite_surface_region(&text_data.cache, layer.blend, opacity, doc_width, region, backdrop);
            }
            LayerKind::SolidFill { color } => {
                composite_solid_region(*color, layer.blend, opacity, doc_width, region, backdrop);
            }
            LayerKind::Group { children, pass_through } => {
                if (*pass_through || layer.blend == BlendMode::PassThrough) && (opacity - 1.0).abs() < 1e-4 {
                    composite_stack_region(children, doc_width, region, backdrop);
                } else {
                    let mut isolated = vec![0u8; backdrop.len()];
                    composite_stack_region(children, doc_width, region, &mut isolated);
                    composite_buffer_region(&isolated, layer.blend, opacity, doc_width, region, backdrop);
                }
            }
        }
    }
}

fn composite_surface_region(
    surface: &TiledSurface,
    mode: BlendMode,
    opacity: f32,
    doc_width: u32,
    region: PixelRect,
    backdrop: &mut [u8],
) {
    let tile_side = TILE_SIZE as i32;
    for (&(tx, ty), tile) in surface.tiles() {
        let tile_left = tx * tile_side;
        let tile_top = ty * tile_side;
        let ix0 = tile_left.max(region.x0);
        let iy0 = tile_top.max(region.y0);
        let ix1 = (tile_left + tile_side).min(region.x1);
        let iy1 = (tile_top + tile_side).min(region.y1);
        if ix0 >= ix1 || iy0 >= iy1 {
            continue;
        }
        for wy in iy0..iy1 {
            let ly = (wy - tile_top) as usize;
            let row_tile = ly * TILE_SIZE;
            let row_doc = (wy as usize) * (doc_width as usize);
            for wx in ix0..ix1 {
                let lx = (wx - tile_left) as usize;
                let si = (row_tile + lx) * 4;
                let sa = tile[si + 3];
                if sa == 0 {
                    continue;
                }
                let src = [tile[si], tile[si + 1], tile[si + 2], sa];
                let di = (row_doc + wx as usize) * 4;
                let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
                let blended = composite_u8(mode, dst, src, opacity, wx as u32, wy as u32);
                backdrop[di..di + 4].copy_from_slice(&blended);
            }
        }
    }
}

fn composite_solid_region(
    color: Rgba8,
    mode: BlendMode,
    opacity: f32,
    doc_width: u32,
    region: PixelRect,
    backdrop: &mut [u8],
) {
    if color.a == 0 {
        return;
    }
    let src = [color.r, color.g, color.b, color.a];
    for wy in region.y0..region.y1 {
        let row = (wy as usize) * (doc_width as usize);
        for wx in region.x0..region.x1 {
            let di = (row + wx as usize) * 4;
            let dst = [backdrop[di], backdrop[di + 1], backdrop[di + 2], backdrop[di + 3]];
            let blended = composite_u8(mode, dst, src, opacity, wx as u32, wy as u32);
            backdrop[di..di + 4].copy_from_slice(&blended);
        }
    }
}

fn composite_buffer_region(
    src_buf: &[u8],
    mode: BlendMode,
    opacity: f32,
    doc_width: u32,
    region: PixelRect,
    backdrop: &mut [u8],
) {
    for wy in region.y0..region.y1 {
        let row = (wy as usize) * (doc_width as usize);
        for wx in region.x0..region.x1 {
            let i = (row + wx as usize) * 4;
            let sa = src_buf[i + 3];
            if sa == 0 {
                continue;
            }
            let src = [src_buf[i], src_buf[i + 1], src_buf[i + 2], sa];
            let dst = [backdrop[i], backdrop[i + 1], backdrop[i + 2], backdrop[i + 3]];
            let blended = composite_u8(mode, dst, src, opacity, wx as u32, wy as u32);
            backdrop[i..i + 4].copy_from_slice(&blended);
        }
    }
}

#[inline]
pub(crate) fn composite_u8(mode: BlendMode, dst: [u8; 4], src: [u8; 4], opacity: f32, x: u32, y: u32) -> [u8; 4] {
    if mode == BlendMode::Normal && opacity >= 1.0 - 1e-6 && src[3] == 255 {
        return src;
    }
    f32_to_rgba8(composite_pixel(mode, rgba8_to_f32(dst), rgba8_to_f32(src), opacity, x, y))
}

#[cfg(test)]
mod tests {
    use super::flatten_document;
    use crate::color::BlendMode;
    use crate::doc::{LayerKind, LayerNode, PainterDocument};
    use crate::geom::{PixelRect, PixelSize};
    use crate::surface::TiledSurface;
    use photon_cz_engine_ui::Rgba8;

    #[test]
    fn multi_layer_blend_and_visibility_work() {
        let mut doc = PainterDocument::new(1, "Test", PixelSize { width: 4, height: 4 }, 72, Rgba8::rgb(255, 255, 255));
        let red_surface =
            TiledSurface::solid_rect(PixelRect { x0: 0, y0: 0, x1: 4, y1: 4 }, Rgba8::rgba(255, 0, 0, 255));
        doc.layers.push(LayerNode {
            id: 2,
            name: "Multiply Red".to_string(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Multiply,
            kind: LayerKind::Raster(red_surface),
        });
        let flat = flatten_document(&doc);
        assert_eq!(&flat[0..4], &[255, 0, 0, 255]);

        // Semi-transparent layer over white
        doc.layers[1].blend = BlendMode::Normal;
        doc.layers[1].opacity = 0.5;
        let half = flatten_document(&doc);
        assert_eq!(half[0], 255);
        assert!((i16::from(half[1]) - 128).abs() <= 1);
        assert_eq!(half[3], 255);

        // Hide background -> red transparent over empty backdrop
        doc.layers[0].visible = false;
        let transparent_bg = flatten_document(&doc);
        assert!((i16::from(transparent_bg[3]) - 128).abs() <= 1);
    }
}
