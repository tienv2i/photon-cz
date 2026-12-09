use std::collections::BTreeMap;

use iced::widget::image::Handle;
use iced::{Point, Rectangle, Size};

use super::{ImageRenderer, UvMap, draw_rotated_image};

/// Sparse rubylith tiles over a uniform background. An explicit empty entry clears one tile.
#[derive(Debug, Clone)]
pub struct SparseMaskOverlay {
    tile_size: u32,
    rgb: [u8; 3],
    default_alpha: u8,
    uniform: BTreeMap<u8, Handle>,
    pub tiles: BTreeMap<(i32, i32), Option<Handle>>,
}

impl SparseMaskOverlay {
    pub fn new(tile_size: u32, default_masked: bool) -> Self {
        Self::with_color(tile_size, [255, 0, 0], if default_masked { 128 } else { 0 })
    }

    pub fn with_color(tile_size: u32, rgb: [u8; 3], default_alpha: u8) -> Self {
        let mut uniform = BTreeMap::new();
        if default_alpha != 0 {
            uniform.insert(default_alpha, Handle::from_rgba(1, 1, vec![rgb[0], rgb[1], rgb[2], default_alpha]));
        }
        Self { tile_size: tile_size.max(1), rgb, default_alpha, uniform, tiles: BTreeMap::new() }
    }

    pub fn set_uniform(&mut self, coord: (i32, i32), alpha: u8) {
        if alpha == self.default_alpha {
            self.tiles.remove(&coord);
        } else if alpha == 0 {
            self.tiles.insert(coord, None);
        } else {
            let handle = self
                .uniform
                .entry(alpha)
                .or_insert_with(|| Handle::from_rgba(1, 1, vec![self.rgb[0], self.rgb[1], self.rgb[2], alpha]));
            self.tiles.insert(coord, Some(handle.clone()));
        }
    }

    fn is_uniform(&self, handle: &Handle) -> bool {
        let id = handle.id();
        self.uniform.values().any(|h| h.id() == id)
    }

    fn tile_handle<'a>(&'a self, tx: u32, ty: u32, base: Option<&'a Handle>) -> Option<&'a Handle> {
        self.tiles.get(&(tx as i32, ty as i32)).map_or(base, Option::as_ref)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_region<Renderer: ImageRenderer<Handle = Handle>>(
        renderer: &mut Renderer,
        map: &UvMap,
        rad: f32,
        clip: Rectangle,
        size: [u32; 2],
        px_rect: [u32; 4],
        handle: &Handle,
    ) {
        let [width, height] = size;
        let [x0, y0, x1, y1] = px_rect;
        if x0 >= x1 || y0 >= y1 || width == 0 || height == 0 {
            return;
        }
        let w = (x1 - x0) as f32;
        let h = (y1 - y0) as f32;
        let u = (x0 as f32 + w * 0.5) / width as f32;
        let v = (y0 as f32 + h * 0.5) / height as f32;
        let (cx, cy) = map.map([u, v]);
        let dw = map.draw_w * w / width as f32;
        let dh = map.draw_h * h / height as f32;
        let r = dw.hypot(dh) * 0.5;
        if cx + r < clip.x || cy + r < clip.y || cx - r > clip.x + clip.width || cy - r > clip.y + clip.height {
            return;
        }
        let bounds = Rectangle::new(Point::new(cx - dw * 0.5, cy - dh * 0.5), Size::new(dw, dh));
        draw_rotated_image(renderer, handle, rad, bounds, clip);
    }

    /// Collects viewport-independent coalesced `(px_rect, handle)` quads for testing & rendering.
    pub fn collect_draw_regions(&self, size: [u32; 2]) -> Vec<([u32; 4], &Handle)> {
        let base = self.uniform.get(&self.default_alpha);
        let [width, height] = size;
        if width == 0 || height == 0 {
            return Vec::new();
        }
        if self.tiles.is_empty() {
            return base.map(|b| vec![([0, 0, width, height], b)]).unwrap_or_default();
        }
        let nx = width.div_ceil(self.tile_size);
        let ny = height.div_ceil(self.tile_size);
        // Sparse transparent background (`base.is_none()`): iterate only the populated tiles directly (`O(painted_tiles)`).
        if base.is_none() && self.tiles.len() * 2 <= (nx as usize).saturating_mul(ny as usize) {
            let mut out = Vec::with_capacity(self.tiles.len());
            for (&(tx, ty), handle_opt) in &self.tiles {
                let Some(handle) = handle_opt else { continue };
                if tx < 0 || ty < 0 || tx as u32 >= nx || ty as u32 >= ny {
                    continue;
                }
                let x0 = tx as u32 * self.tile_size;
                let y0 = ty as u32 * self.tile_size;
                let x1 = (x0 + self.tile_size).min(width);
                let y1 = (y0 + self.tile_size).min(height);
                out.push(([x0, y0, x1, y1], handle));
            }
            return out;
        }
        let mut out = Vec::new();
        let mut ty = 0;
        while ty < ny {
            if let Some(base_handle) = base
                && !self.tiles.keys().any(|&(_, y)| y == ty as i32)
            {
                let mut ty_end = ty + 1;
                while ty_end < ny && !self.tiles.keys().any(|&(_, y)| y == ty_end as i32) {
                    ty_end += 1;
                }
                let y0 = ty * self.tile_size;
                let y1 = (ty_end * self.tile_size).min(height);
                out.push(([0, y0, width, y1], base_handle));
                ty = ty_end;
                continue;
            }
            let y0 = ty * self.tile_size;
            let y1 = (y0 + self.tile_size).min(height);
            let mut tx = 0;
            while tx < nx {
                let Some(handle) = self.tile_handle(tx, ty, base) else {
                    tx += 1;
                    continue;
                };
                let mut tx_end = tx + 1;
                if self.is_uniform(handle) {
                    let hid = handle.id();
                    while tx_end < nx && self.tile_handle(tx_end, ty, base).is_some_and(|next| next.id() == hid) {
                        tx_end += 1;
                    }
                }
                let x0 = tx * self.tile_size;
                let x1 = (tx_end * self.tile_size).min(width);
                out.push(([x0, y0, x1, y1], handle));
                tx = tx_end;
            }
            ty += 1;
        }
        out
    }

    pub(super) fn draw<Renderer: ImageRenderer<Handle = Handle>>(
        &self,
        renderer: &mut Renderer,
        map: &UvMap,
        rad: f32,
        clip: Rectangle,
        size: [u32; 2],
    ) {
        let regions = self.collect_draw_regions(size);
        if regions.len() == 1 && regions[0].0 == [0, 0, size[0], size[1]] {
            let bounds = Rectangle::new(
                Point::new(map.cx - map.draw_w * 0.5, map.cy - map.draw_h * 0.5),
                Size::new(map.draw_w, map.draw_h),
            );
            draw_rotated_image(renderer, regions[0].1, rad, bounds, clip);
            return;
        }
        for (px_rect, handle) in regions {
            Self::draw_region(renderer, map, rad, clip, size, px_rect, handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SparseMaskOverlay;
    use iced::widget::image::Handle;

    #[test]
    fn coalesces_4k_background_slabs_and_transparent_sparse_tiles() {
        let mut dense_bg = SparseMaskOverlay::new(256, true);
        dense_bg.tiles.insert((5, 5), Some(Handle::from_rgba(256, 256, vec![0u8; 256 * 256 * 4])));
        let regions = dense_bg.collect_draw_regions([4096, 4096]);
        assert_eq!(regions.len(), 5, "expected top slab, left slab, hole tile, right slab, bottom slab");

        let mut sparse_fg = SparseMaskOverlay::new(256, false);
        sparse_fg.tiles.insert((5, 5), Some(Handle::from_rgba(256, 256, vec![255u8; 256 * 256 * 4])));
        let fg_regions = sparse_fg.collect_draw_regions([4096, 4096]);
        assert_eq!(fg_regions.len(), 1);
        assert_eq!(fg_regions[0].0, [1280, 1280, 1536, 1536]);
    }
}
