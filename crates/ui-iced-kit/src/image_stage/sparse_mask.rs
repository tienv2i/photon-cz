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

    pub(super) fn draw<Renderer: ImageRenderer<Handle = Handle>>(
        &self,
        renderer: &mut Renderer,
        map: &UvMap,
        rad: f32,
        clip: Rectangle,
        size: [u32; 2],
    ) {
        let base = self.uniform.get(&self.default_alpha);
        if self.tiles.is_empty() {
            if let Some(base) = base {
                let bounds = Rectangle::new(
                    Point::new(map.cx - map.draw_w * 0.5, map.cy - map.draw_h * 0.5),
                    Size::new(map.draw_w, map.draw_h),
                );
                draw_rotated_image(renderer, base, rad, bounds, clip);
            }
            return;
        }
        let [width, height] = size;
        for ty in 0..height.div_ceil(self.tile_size) {
            for tx in 0..width.div_ceil(self.tile_size) {
                let handle = self.tiles.get(&(tx as i32, ty as i32)).map_or(base, Option::as_ref);
                let Some(handle) = handle else { continue };
                let x = tx * self.tile_size;
                let y = ty * self.tile_size;
                let w = (width - x).min(self.tile_size);
                let h = (height - y).min(self.tile_size);
                let u = (x as f32 + w as f32 * 0.5) / width as f32;
                let v = (y as f32 + h as f32 * 0.5) / height as f32;
                let (cx, cy) = map.map([u, v]);
                let dw = map.draw_w * w as f32 / width as f32;
                let dh = map.draw_h * h as f32 / height as f32;
                let r = dw.hypot(dh) * 0.5;
                if cx + r < clip.x || cy + r < clip.y || cx - r > clip.x + clip.width || cy - r > clip.y + clip.height {
                    continue;
                }
                let bounds = Rectangle::new(Point::new(cx - dw * 0.5, cy - dh * 0.5), Size::new(dw, dh));
                draw_rotated_image(renderer, handle, rad, bounds, clip);
            }
        }
    }
}
