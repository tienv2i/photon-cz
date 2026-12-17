use std::sync::Arc;

use iced::widget::image::Handle;
use photon_painter_engine::painter::PixelSize;
use photon_painter_engine::{
    PainterDocument, PainterState, PainterTool, PixelRect, Rgba8, SelectionMask, dirty_tiles_for_rect,
};
use photon_painter_ui_iced_kit::image_stage::SparseMaskOverlay;

use super::{CachedGpuDocument, GPU_TILE_PX};

pub(super) struct CachedSelectionTint {
    revision: u64,
    color: Rgba8,
    pub(super) overlay: Arc<SparseMaskOverlay>,
}

struct Tint {
    color: Rgba8,
    size: PixelSize,
    mirrored: bool,
}

pub(super) fn sync(
    cache: &mut CachedGpuDocument,
    doc: &PainterDocument,
    ws: Option<&PainterState>,
    dirty: Option<PixelRect>,
) {
    let Some(ws) = ws.filter(|ws| ws.active_tool == PainterTool::SelectionBrush) else {
        cache.selection_tint = None;
        return;
    };
    let color = ws.selection_brush_tint;
    let tint = Tint { color, size: doc.size, mirrored: doc.view_mirror_h };
    if let Some(cached) = cache.selection_tint.as_mut().filter(|c| c.color == color) {
        if cached.revision == doc.revision {
            return;
        }
        if let Some(dirty) = dirty {
            let overlay = Arc::make_mut(&mut cached.overlay);
            for tile in dirty_tiles_for_rect(dirty, doc.size) {
                let coord = (tile.tx as i32, tile.ty as i32);
                let bytes = doc.selection.as_ref().and_then(|s| s.tile_bytes(coord.0, coord.1));
                tint.update(overlay, coord, bytes);
            }
            cached.revision = doc.revision;
            return;
        }
    }
    let overlay = Arc::new(tint.build(doc.selection.as_ref()));
    cache.selection_tint = Some(CachedSelectionTint { revision: doc.revision, color, overlay });
}

pub(crate) fn object_tint(mask: &SelectionMask, size: PixelSize, mirrored: bool) -> Arc<SparseMaskOverlay> {
    Arc::new(Tint { color: Rgba8::rgba(25, 172, 246, 112), size, mirrored }.build(Some(mask)))
}

impl Tint {
    fn build(&self, selection: Option<&SelectionMask>) -> SparseMaskOverlay {
        let mut overlay = SparseMaskOverlay::with_color(GPU_TILE_PX, [self.color.r, self.color.g, self.color.b], 0);
        if let Some(mask) = selection {
            for (coord, bytes) in mask.tiles() {
                self.update(&mut overlay, coord, Some(bytes));
            }
        }
        overlay
    }

    fn update(&self, overlay: &mut SparseMaskOverlay, (tx, ty): (i32, i32), bytes: Option<&[u8]>) {
        let coord = (tx, ty);
        let Some(bytes) = bytes else {
            overlay.tiles.remove(&coord);
            return;
        };
        let width = self.size.width.saturating_sub(tx as u32 * GPU_TILE_PX).min(GPU_TILE_PX);
        let height = self.size.height.saturating_sub(ty as u32 * GPU_TILE_PX).min(GPU_TILE_PX);
        if width == 0 || height == 0 {
            return;
        }
        let alpha_at = |x: u32, y: u32| {
            ((u16::from(bytes[(y * GPU_TILE_PX + x) as usize]) * u16::from(self.color.a) + 127) / 255) as u8
        };
        let first = alpha_at(0, 0);
        if (0..height).all(|y| (0..width).all(|x| alpha_at(x, y) == first)) {
            overlay.set_uniform(coord, first);
            return;
        }
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for i in 0..width {
                let x = if self.mirrored { width - 1 - i } else { i };
                rgba.extend([self.color.r, self.color.g, self.color.b, alpha_at(x, y)]);
            }
        }
        overlay.tiles.insert(coord, Some(Handle::from_rgba(width, height, rgba)));
    }
}
