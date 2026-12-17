use iced::widget::image::Handle;
use photon_painter_engine::{PainterDocument, PixelRect, dirty_tiles_for_rect};
use photon_painter_ui_iced_kit::image_stage::SparseMaskOverlay;

use super::GPU_TILE_PX;

pub(super) fn build(doc: &PainterDocument) -> SparseMaskOverlay {
    let Some(selection) = &doc.selection else {
        return SparseMaskOverlay::new(GPU_TILE_PX, false);
    };
    let nx = doc.size.width.div_ceil(GPU_TILE_PX) as i32;
    let ny = doc.size.height.div_ceil(GPU_TILE_PX) as i32;
    let total = (nx as usize).saturating_mul(ny as usize);
    let mut populated = 0usize;
    let mut bright = 0usize;
    for (_, bytes) in selection.tiles() {
        populated += 1;
        if bytes.first().copied() == Some(255) {
            bright += 1;
        }
    }
    if populated * 2 >= total && bright * 2 >= populated {
        let mut overlay = SparseMaskOverlay::new(GPU_TILE_PX, false);
        for ty in 0..ny {
            for tx in 0..nx {
                let bytes = selection.tile_bytes(tx, ty);
                update_tile(doc, &mut overlay, (tx, ty), bytes);
            }
        }
        return overlay;
    }
    let mut overlay = SparseMaskOverlay::new(GPU_TILE_PX, true);
    for ((x, y), bytes) in selection.tiles() {
        update_tile(doc, &mut overlay, (x, y), Some(bytes));
    }
    overlay
}

pub(super) fn patch(doc: &PainterDocument, overlay: &mut SparseMaskOverlay, rect: PixelRect) {
    for tile in dirty_tiles_for_rect(rect, doc.size) {
        let coord = (tile.tx as i32, tile.ty as i32);
        let bytes = doc.selection.as_ref().and_then(|mask| mask.tile_bytes(coord.0, coord.1));
        update_tile(doc, overlay, coord, bytes);
    }
}

fn update_tile(doc: &PainterDocument, overlay: &mut SparseMaskOverlay, (tx, ty): (i32, i32), bytes: Option<&[u8]>) {
    let Some(bytes) = bytes else {
        let uniform_alpha = if doc.selection.is_none() { 0 } else { 128 };
        overlay.set_uniform((tx, ty), uniform_alpha);
        return;
    };
    let x0 = tx as u32 * GPU_TILE_PX;
    let y0 = ty as u32 * GPU_TILE_PX;
    let width = doc.size.width.saturating_sub(x0).min(GPU_TILE_PX);
    let height = doc.size.height.saturating_sub(y0).min(GPU_TILE_PX);
    if width == 0 || height == 0 {
        return;
    }
    if width == GPU_TILE_PX && height == GPU_TILE_PX {
        let first_cov = bytes[0];
        if bytes.iter().all(|&b| b == first_cov) {
            overlay.set_uniform((tx, ty), (255 - first_cov).div_ceil(2));
            return;
        }
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let first_alpha = (255 - bytes[0]).div_ceil(2);
    let mut all_same = true;
    let mirror = doc.view_mirror_h;
    for y in 0..height as usize {
        let src_row = y * GPU_TILE_PX as usize;
        let dst_row = y * width as usize * 4;
        for i in 0..width as usize {
            let sx = if mirror { width as usize - 1 - i } else { i };
            let alpha = (255 - bytes[src_row + sx]).div_ceil(2);
            all_same &= alpha == first_alpha;
            let o = dst_row + i * 4;
            rgba[o] = 255;
            rgba[o + 1] = 0;
            rgba[o + 2] = 0;
            rgba[o + 3] = alpha;
        }
    }
    if all_same {
        overlay.set_uniform((tx, ty), first_alpha);
        return;
    }
    overlay.tiles.insert((tx, ty), Some(Handle::from_rgba(width, height, rgba)));
}
