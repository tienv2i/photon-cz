use photon_painter_engine_ui::Rgba8;

use crate::channels::ChannelWriteMask;
use crate::compose::composite_u8;
use crate::mask::LayerMask;
use crate::paint::{BrushBlendMode, composite_behind_u8};
use crate::surface::TiledSurface;

#[derive(Clone, Copy)]
pub(super) struct Composite {
    pub(super) color: Rgba8,
    pub(super) opacity: f32,
    pub(super) blend: BrushBlendMode,
    pub(super) lock_alpha: bool,
    pub(super) channels: ChannelWriteMask,
}

impl Composite {
    fn pixel(self, dst: [u8; 4], pos: [i32; 2], coverage: f32) -> [u8; 4] {
        if self.lock_alpha && dst[3] == 0 {
            return dst;
        }
        let rgb = [self.color.r, self.color.g, self.color.b, 255];
        let opacity = self.opacity * coverage;
        let k = opacity * f32::from(self.color.a) / 255.0;
        let mut output = match self.blend {
            BrushBlendMode::Clear if self.lock_alpha => return dst,
            BrushBlendMode::Clear => return self.channels.erase_pixel(dst, 1.0 - opacity),
            BrushBlendMode::Behind if self.lock_alpha => return dst,
            BrushBlendMode::Behind => composite_behind_u8(dst, rgb, k),
            mode => composite_u8(mode.to_layer_blend(), dst, rgb, k, pos[0] as u32, pos[1] as u32),
        };
        if self.lock_alpha {
            output[3] = dst[3];
        }
        self.channels.mask_pixel(dst, output)
    }
}

pub(super) enum Target<'a> {
    Raster(&'a mut TiledSurface),
    Mask(&'a mut LayerMask),
}

impl Target<'_> {
    pub(super) fn apply(&mut self, pos: [i32; 2], mut ink: Composite, coverage: f32) -> bool {
        let [x, y] = pos;
        if coverage <= 0.0 {
            return false;
        }
        match self {
            Self::Raster(surface) => {
                let dst = surface.read_pixel(x, y);
                let out = ink.pixel(dst, pos, coverage);
                if out == dst {
                    return false;
                }
                surface.write_pixel(x, y, out);
            }
            Self::Mask(mask) => {
                let dst = mask.raw_byte_at(x, y);
                let gray =
                    ((299 * u32::from(ink.color.r) + 587 * u32::from(ink.color.g) + 114 * u32::from(ink.color.b) + 500)
                        / 1000) as u8;
                ink.color = Rgba8::rgba(gray, gray, gray, ink.color.a);
                ink.channels = ChannelWriteMask::ALL;
                let out = if ink.blend == BrushBlendMode::Clear {
                    if ink.lock_alpha { dst } else { (f32::from(dst) * (1.0 - ink.opacity * coverage)).round() as u8 }
                } else {
                    ink.pixel([dst, dst, dst, 255], pos, coverage)[0]
                };
                if out == dst {
                    return false;
                }
                mask.write_raw_byte(x, y, out);
            }
        }
        true
    }
}
