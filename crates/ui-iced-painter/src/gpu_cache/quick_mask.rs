use iced::widget::image::Handle;
use photon_cz_engine::{PainterDocument, PixelRect, dirty_tiles_for_rect};
use photon_cz_ui_iced_kit::image_stage::SparseMaskOverlay;

use super::GPU_TILE_PX;

pub(super) fn build(doc: &PainterDocument) -> SparseMaskOverlay {
    let mut overlay = SparseMaskOverlay::new(GPU_TILE_PX, doc.selection.is_some());
    if let Some(selection) = &doc.selection {
        for ((x, y), bytes) in selection.tiles() {
            update_tile(doc, &mut overlay, (x, y), Some(bytes));
        }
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
    let x0 = tx as u32 * GPU_TILE_PX;
    let y0 = ty as u32 * GPU_TILE_PX;
    let width = doc.size.width.saturating_sub(x0).min(GPU_TILE_PX);
    let height = doc.size.height.saturating_sub(y0).min(GPU_TILE_PX);
    let alpha_at = |x: u32, y: u32| {
        let i = (y * GPU_TILE_PX + x) as usize;
        let coverage = bytes.map_or_else(|| if doc.selection.is_none() { 255 } else { 0 }, |bytes| bytes[i]);
        (255 - coverage).div_ceil(2)
    };
    let initial = alpha_at(0, 0);
    if (0..height).all(|y| (0..width).all(|x| alpha_at(x, y) == initial)) {
        overlay.set_uniform((tx, ty), initial);
        return;
    }
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for i in 0..width {
            let x = if doc.view_mirror_h { width - 1 - i } else { i };
            rgba.extend([255, 0, 0, alpha_at(x, y)]);
        }
    }
    overlay.tiles.insert((tx, ty), Some(Handle::from_rgba(width, height, rgba)));
}
