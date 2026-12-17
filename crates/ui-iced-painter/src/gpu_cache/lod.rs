use std::sync::Arc;

use iced::widget::image::Handle;
use photon_painter_engine::{
    MipLevel, PainterDocument, PixelRect, TileRect, dirty_tiles_for_rect, downsample_2x_region,
};

use super::{CachedGpuDocument, GPU_TILE_PX, TileHandleMap, display_pixel};

pub(super) fn build_tiles(doc: &PainterDocument, rgba: &[u8], parents: &[MipLevel]) -> TileHandleMap {
    let size = doc.size;
    let mut handles = TileHandleMap::new();
    if !parents.is_empty() || size.width > GPU_TILE_PX || size.height > GPU_TILE_PX {
        let tiles = dirty_tiles_for_rect(PixelRect::from_size(size), size);
        patch_level(doc, Level { id: 0, size, rgba }, &tiles, &mut handles);
    }
    for mip in parents {
        let size = photon_painter_engine::painter::PixelSize { width: mip.width, height: mip.height };
        let tiles = dirty_tiles_for_rect(PixelRect::from_size(size), size);
        patch_level(doc, Level { id: mip.level, size, rgba: &mip.rgba8 }, &tiles, &mut handles);
    }
    handles
}

pub(super) fn patch_tiles(c: &mut CachedGpuDocument, doc: &PainterDocument, tiles: &[TileRect]) {
    use photon_painter_engine::painter::PixelSize;
    let size = doc.size;
    patch_level(doc, Level { id: 0, size, rgba: &c.flat_rgba }, tiles, &mut c.tile_handles);
    let Some(levels) = c.mip_levels.as_mut() else { return };
    let mut rect = tiles.iter().fold(PixelRect::EMPTY, |rect, tile| rect.union(&tile.bounds));
    let mut previous = Level { id: 0, size, rgba: &c.flat_rgba };
    for mip in levels {
        rect = PixelRect::new(rect.x0 / 2, rect.y0 / 2, (rect.x1 + 1) / 2, (rect.y1 + 1) / 2);
        let region = [rect.x0 as u32, rect.y0 as u32, rect.x1 as u32, rect.y1 as u32];
        downsample_2x_region(
            previous.size.width,
            previous.size.height,
            previous.rgba,
            Arc::make_mut(&mut mip.rgba8).as_mut_slice(),
            region,
        );
        let size = PixelSize { width: mip.width, height: mip.height };
        previous = Level { id: mip.level, size, rgba: &mip.rgba8 };
        let dirty = dirty_tiles_for_rect(rect, size);
        patch_level(doc, previous, &dirty, &mut c.tile_handles);
    }
}

#[derive(Clone, Copy)]
struct Level<'a> {
    id: u8,
    size: photon_painter_engine::painter::PixelSize,
    rgba: &'a [u8],
}

fn patch_level(doc: &PainterDocument, level: Level<'_>, tiles: &[TileRect], handles: &mut TileHandleMap) {
    let channel_display = super::requires_channel_display(doc);
    for tile in tiles {
        let bounds = tile.bounds;
        let mut pixels = Vec::with_capacity(bounds.width() as usize * bounds.height() as usize * 4);
        for y in bounds.y0..bounds.y1 {
            for i in bounds.x0..bounds.x1 {
                let x = if doc.view_mirror_h { bounds.x1 - 1 - (i - bounds.x0) } else { i };
                let offset = (y as usize * level.size.width as usize + x as usize) * 4;
                let rgba = [level.rgba[offset], level.rgba[offset + 1], level.rgba[offset + 2], level.rgba[offset + 3]];
                pixels.extend(display_pixel(doc, level.size, [x, y], rgba, channel_display));
            }
        }
        let (width, height) = (bounds.width(), bounds.height());
        handles.insert((level.id, tile.tx, tile.ty), (width, height, Handle::from_rgba(width, height, pixels)));
    }
}
