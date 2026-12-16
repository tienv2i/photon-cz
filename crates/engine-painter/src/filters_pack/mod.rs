//! Core Filter Pack (`L2`, zero GUI, `unsafe_code = "forbid"`).
//!
//! Ported from PhotoCraft `v0.24.6`:
//! - Blur & Sharpen: `Box Blur`, `Motion Blur`, `Radial Blur` (Spin/Zoom), `Surface Blur`,
//!   `Unsharp Mask` (with Threshold), `High Pass`
//! - Noise, Morphology & Other: `Add Noise` (Uniform/Gaussian + Monochromatic), `Median`,
//!   `Minimum` / `Maximum` (`r + 0.5` circular disc), `Offset` (wrap-around seamless tiling)

pub mod blur;
pub mod noise_morph;

pub use blur::{
    box_blur_surface, high_pass_surface, motion_blur_surface, radial_blur_surface, surface_blur_surface,
    unsharp_mask_surface,
};
pub use noise_morph::{add_noise_surface, median_surface, min_max_surface, offset_surface};

use crate::filters::target_region;
use crate::geom::PixelSize;
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

/// Extracts the target region into a dense straight-RGBA8 buffer, runs `kernel(w, h, src) -> dst`,
/// and composites the result back onto a clone of `base` respecting `mask` coverage.
pub(crate) fn apply_region_filter(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    kernel: impl FnOnce(usize, usize, &[u8]) -> Vec<u8>,
) -> TiledSurface {
    let region = target_region(size, mask);
    if region.is_empty() {
        return base.clone();
    }
    let w = region.width() as usize;
    let h = region.height() as usize;
    let mut src = vec![0u8; w * h * 4];
    for y in 0..h {
        let wy = region.y0 + y as i32;
        for x in 0..w {
            let wx = region.x0 + x as i32;
            let px = base.read_pixel(wx, wy);
            let off = (y * w + x) * 4;
            src[off..off + 4].copy_from_slice(&px);
        }
    }

    let dst = kernel(w, h, &src);
    let mut out = base.clone();
    for y in 0..h {
        let wy = region.y0 + y as i32;
        for x in 0..w {
            let wx = region.x0 + x as i32;
            let cov = mask.map_or(255u8, |m| m.byte_at(wx, wy));
            if cov == 0 {
                continue;
            }
            let off = (y * w + x) * 4;
            let px = if cov == 255 {
                [dst[off], dst[off + 1], dst[off + 2], dst[off + 3]]
            } else {
                let t = f32::from(cov) / 255.0;
                let inv = 1.0 - t;
                [
                    (f32::from(src[off]) * inv + f32::from(dst[off]) * t).round().clamp(0.0, 255.0) as u8,
                    (f32::from(src[off + 1]) * inv + f32::from(dst[off + 1]) * t).round().clamp(0.0, 255.0) as u8,
                    (f32::from(src[off + 2]) * inv + f32::from(dst[off + 2]) * t).round().clamp(0.0, 255.0) as u8,
                    (f32::from(src[off + 3]) * inv + f32::from(dst[off + 3]) * t).round().clamp(0.0, 255.0) as u8,
                ]
            };
            out.write_pixel(wx, wy, px);
        }
    }
    out
}

#[inline]
pub(crate) fn premul_sample_bilinear(src: &[u8], w: usize, h: usize, fx: f32, fy: f32) -> [f32; 4] {
    let x = fx.clamp(0.0, (w - 1) as f32);
    let y = fy.clamp(0.0, (h - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;

    let load = |px: usize, py: usize| -> [f32; 4] {
        let off = (py * w + px) * 4;
        let a = f32::from(src[off + 3]) / 255.0;
        [f32::from(src[off]) * a, f32::from(src[off + 1]) * a, f32::from(src[off + 2]) * a, a]
    };
    let p00 = load(x0, y0);
    let p10 = load(x1, y0);
    let p01 = load(x0, y1);
    let p11 = load(x1, y1);
    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;
    [
        p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11,
        p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11,
        p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11,
        p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11,
    ]
}

#[inline]
pub(crate) fn premul_to_rgba8(p: [f32; 4]) -> [u8; 4] {
    if p[3] <= 1e-5 {
        return [0, 0, 0, 0];
    }
    let inv = 1.0 / p[3];
    [
        (p[0] * inv).round().clamp(0.0, 255.0) as u8,
        (p[1] * inv).round().clamp(0.0, 255.0) as u8,
        (p[2] * inv).round().clamp(0.0, 255.0) as u8,
        (p[3] * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}
