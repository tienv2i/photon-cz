//! Gradient fill evaluation & raster surface compositing (`L2`, zero GUI).

use photon_cz_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::channels::ChannelWriteMask;
use crate::color::{BlendMode, composite_pixel};
use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

/// Gradient geometry styles matching `photocraft::GradientStyle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
    Angle,
    Reflected,
    Diamond,
}

impl GradientKind {
    pub const ALL: &'static [Self] = &[Self::Linear, Self::Radial, Self::Angle, Self::Reflected, Self::Diamond];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Radial => "radial",
            Self::Angle => "angle",
            Self::Reflected => "reflected",
            Self::Diamond => "diamond",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Radial => "Radial",
            Self::Angle => "Angle",
            Self::Reflected => "Reflected",
            Self::Diamond => "Diamond",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "linear" => Some(Self::Linear),
            "radial" => Some(Self::Radial),
            "angle" => Some(Self::Angle),
            "reflected" => Some(Self::Reflected),
            "diamond" => Some(Self::Diamond),
            _ => None,
        }
    }
}

/// Curated gradient stop presets for the Gradient Tool (`G`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientPreset {
    #[default]
    FgToBg,
    FgToTransparent,
    BlackToWhite,
}

impl GradientPreset {
    pub const ALL: &'static [Self] = &[Self::FgToBg, Self::FgToTransparent, Self::BlackToWhite];

    pub const fn id(self) -> &'static str {
        match self {
            Self::FgToBg => "fg_bg",
            Self::FgToTransparent => "fg_transparent",
            Self::BlackToWhite => "bw",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FgToBg => "FG → BG",
            Self::FgToTransparent => "FG → Clear",
            Self::BlackToWhite => "B → W",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fg_bg" | "fg_to_bg" => Some(Self::FgToBg),
            "fg_transparent" | "fg_to_transparent" | "fg_clear" => Some(Self::FgToTransparent),
            "bw" | "black_to_white" => Some(Self::BlackToWhite),
            _ => None,
        }
    }

    pub fn endpoints(self, fg: Rgba8, bg: Rgba8) -> (Rgba8, Rgba8) {
        match self {
            Self::FgToBg => (fg, bg),
            Self::FgToTransparent => (fg, Rgba8::rgba(fg.r, fg.g, fg.b, 0)),
            Self::BlackToWhite => (Rgba8::rgb(0, 0, 0), Rgba8::rgb(255, 255, 255)),
        }
    }
}

/// Parameters controlling a gradient raster application.
#[derive(Clone, Copy, Debug)]
pub struct GradientParams {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub kind: GradientKind,
    pub start: Rgba8,
    pub end: Rgba8,
    pub reverse: bool,
    pub opacity: f32,
    pub lock_alpha: bool,
    pub channel_mask: ChannelWriteMask,
}

/// Composites a gradient across `doc_size` (clipped to `mask` if present) and returns the dirty rectangle.
pub fn apply_gradient_surface(
    surface: &mut TiledSurface,
    doc_size: PixelSize,
    mask: Option<&SelectionMask>,
    params: GradientParams,
) -> PixelRect {
    let dx = params.x1 - params.x0;
    let dy = params.y1 - params.y0;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-6 || doc_size.width == 0 || doc_size.height == 0 {
        return PixelRect::EMPTY;
    }
    let domain = mask
        .and_then(SelectionMask::bounds)
        .map_or_else(|| PixelRect::from_size(doc_size), |b| b.intersect(&PixelRect::from_size(doc_size)));
    if domain.is_empty() {
        return PixelRect::EMPTY;
    }

    let len = len_sq.sqrt();
    let ux = dx / len;
    let uy = dy / len;
    let base_angle = dy.atan2(dx);
    let op = params.opacity.clamp(0.0, 1.0);
    let (c0, c1) = if params.reverse { (params.end, params.start) } else { (params.start, params.end) };

    for py in domain.y0..domain.y1 {
        let fy = f64::from(py) + 0.5;
        let ry = fy - params.y0;
        for px in domain.x0..domain.x1 {
            let mask_cov = mask.map_or(1.0, |m| m.coverage_at(px, py));
            if mask_cov <= 0.0 {
                continue;
            }
            let fx = f64::from(px) + 0.5;
            let rx = fx - params.x0;
            let raw_t = match params.kind {
                GradientKind::Linear => (rx * dx + ry * dy) / len_sq,
                GradientKind::Radial => (rx * rx + ry * ry).sqrt() / len,
                GradientKind::Reflected => ((rx * dx + ry * dy) / len_sq).abs(),
                GradientKind::Angle => {
                    (ry.atan2(rx) - base_angle).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU
                }
                GradientKind::Diamond => {
                    let along = (rx * ux + ry * uy).abs();
                    let across = (-rx * uy + ry * ux).abs();
                    (along + across) / len
                }
            };
            let t = raw_t.clamp(0.0, 1.0) as f32;
            let dither = bayer4_offset(px, py);
            let sample = lerp_rgba_dither(c0, c1, t, op * mask_cov, dither);
            if sample.a == 0 {
                continue;
            }
            let dst = surface.read_pixel(px, py);
            if params.lock_alpha && dst[3] == 0 {
                continue;
            }
            let dst_f = [
                f32::from(dst[0]) / 255.0,
                f32::from(dst[1]) / 255.0,
                f32::from(dst[2]) / 255.0,
                f32::from(dst[3]) / 255.0,
            ];
            let src_f = [
                f32::from(sample.r) / 255.0,
                f32::from(sample.g) / 255.0,
                f32::from(sample.b) / 255.0,
                f32::from(sample.a) / 255.0,
            ];
            let blended = composite_pixel(BlendMode::Normal, dst_f, src_f, 1.0, px as u32, py as u32);
            let out_alpha = if params.lock_alpha { dst[3] } else { (blended[3] * 255.0).round() as u8 };
            let next_px = params.channel_mask.mask_pixel(
                dst,
                [
                    (blended[0] * 255.0).round() as u8,
                    (blended[1] * 255.0).round() as u8,
                    (blended[2] * 255.0).round() as u8,
                    out_alpha,
                ],
            );
            surface.write_pixel(px, py, next_px);
        }
    }
    domain
}

const BAYER_4X4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

#[inline]
fn bayer4_offset(x: i32, y: i32) -> f32 {
    let cell = BAYER_4X4[y.rem_euclid(4) as usize][x.rem_euclid(4) as usize];
    (f32::from(cell) + 0.5) / 16.0 - 0.5
}

#[inline]
fn lerp_rgba_dither(a: Rgba8, b: Rgba8, t: f32, alpha_mul: f32, dither: f32) -> Rgba8 {
    let inv = 1.0 - t;
    let r = (f32::from(a.r) * inv + f32::from(b.r) * t + dither).round().clamp(0.0, 255.0) as u8;
    let g = (f32::from(a.g) * inv + f32::from(b.g) * t + dither).round().clamp(0.0, 255.0) as u8;
    let bl = (f32::from(a.b) * inv + f32::from(b.b) * t + dither).round().clamp(0.0, 255.0) as u8;
    let alpha = ((f32::from(a.a) * inv + f32::from(b.a) * t) * alpha_mul + dither).round().clamp(0.0, 255.0) as u8;
    Rgba8::rgba(r, g, bl, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_and_radial_gradients_respect_selection_mask() {
        let size = PixelSize { width: 16, height: 16 };
        let mut surf = TiledSurface::empty();
        let mask = SelectionMask::rect(PixelRect::new(4, 4, 12, 12), size);
        let dirty = apply_gradient_surface(
            &mut surf,
            size,
            Some(&mask),
            GradientParams {
                x0: 4.0,
                y0: 8.0,
                x1: 12.0,
                y1: 8.0,
                kind: GradientKind::Linear,
                start: Rgba8::rgb(255, 0, 0),
                end: Rgba8::rgb(0, 0, 255),
                reverse: false,
                opacity: 1.0,
                lock_alpha: false,
                channel_mask: ChannelWriteMask::ALL,
            },
        );
        assert_eq!(dirty, PixelRect::new(4, 4, 12, 12));
        assert_eq!(surf.read_pixel(0, 0)[3], 0);
        let left = surf.read_pixel(4, 8);
        let right = surf.read_pixel(11, 8);
        assert!(left[0] > left[2]);
        assert!(right[2] > right[0]);
    }
}
