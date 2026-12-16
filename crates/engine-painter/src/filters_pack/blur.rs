//! Blur, Sharpen & High-Pass filter kernels (`L2`, zero GUI).
//!
//! Includes `Box Blur`, `Motion Blur`, `Radial Blur` (Spin/Zoom), `Surface Blur`,
//! `Unsharp Mask` (with Threshold), and `High Pass`.

use crate::filters::gaussian_blur_surface;
use crate::geom::PixelSize;
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

use super::{apply_region_filter, premul_sample_bilinear, premul_to_rgba8};

/// Separable $O(1)$-per-pixel premultiplied Box Blur with integer `radius` (`1..=100`).
pub fn box_blur_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    radius: u32,
) -> TiledSurface {
    let r = radius.min(100) as i32;
    if r == 0 {
        return base.clone();
    }
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut premul = vec![[0.0f32; 4]; w * h];
        for (i, slot) in premul.iter_mut().enumerate() {
            let off = i * 4;
            let a = f32::from(src[off + 3]) / 255.0;
            *slot = [f32::from(src[off]) * a, f32::from(src[off + 1]) * a, f32::from(src[off + 2]) * a, a];
        }
        let inv = 1.0 / (2 * r + 1) as f32;

        // Horizontal sliding window.
        let mut tmp = vec![[0.0f32; 4]; w * h];
        for y in 0..h {
            let row = y * w;
            let mut acc = [0.0f32; 4];
            for dx in -r..=r {
                let sx = dx.clamp(0, w as i32 - 1) as usize;
                let p = premul[row + sx];
                for c in 0..4 {
                    acc[c] += p[c];
                }
            }
            for x in 0..w {
                tmp[row + x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv, acc[3] * inv];
                let out_x = (x as i32 - r).clamp(0, w as i32 - 1) as usize;
                let in_x = (x as i32 + r + 1).clamp(0, w as i32 - 1) as usize;
                let p_out = premul[row + out_x];
                let p_in = premul[row + in_x];
                for c in 0..4 {
                    acc[c] += p_in[c] - p_out[c];
                }
            }
        }

        // Vertical sliding window.
        let mut dst = vec![0u8; w * h * 4];
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for dy in -r..=r {
                let sy = dy.clamp(0, h as i32 - 1) as usize;
                let p = tmp[sy * w + x];
                for c in 0..4 {
                    acc[c] += p[c];
                }
            }
            for y in 0..h {
                let px = premul_to_rgba8([acc[0] * inv, acc[1] * inv, acc[2] * inv, acc[3] * inv]);
                let off = (y * w + x) * 4;
                dst[off..off + 4].copy_from_slice(&px);
                let out_y = (y as i32 - r).clamp(0, h as i32 - 1) as usize;
                let in_y = (y as i32 + r + 1).clamp(0, h as i32 - 1) as usize;
                let p_out = tmp[out_y * w + x];
                let p_in = tmp[in_y * w + x];
                for c in 0..4 {
                    acc[c] += p_in[c] - p_out[c];
                }
            }
        }
        dst
    })
}

/// Directional Motion Blur along `angle_deg` (`-180..=180`) with `distance` (`1..=200` px).
pub fn motion_blur_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    angle_deg: f32,
    distance: f32,
) -> TiledSurface {
    let dist = distance.clamp(0.0, 200.0);
    if dist < 0.5 {
        return base.clone();
    }
    let rad = angle_deg.to_radians();
    let dx = rad.cos();
    let dy = -rad.sin();
    let steps = (dist.ceil() as usize).clamp(1, 128);
    let half = dist * 0.5;
    let step_len = dist / steps as f32;
    let inv = 1.0 / (steps + 1) as f32;

    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for y in 0..h {
            let fy = y as f32;
            for x in 0..w {
                let fx = x as f32;
                let mut acc = [0.0f32; 4];
                for s in 0..=steps {
                    let t = -half + s as f32 * step_len;
                    let p = premul_sample_bilinear(src, w, h, fx + dx * t, fy + dy * t);
                    acc[0] += p[0];
                    acc[1] += p[1];
                    acc[2] += p[2];
                    acc[3] += p[3];
                }
                let px = premul_to_rgba8([acc[0] * inv, acc[1] * inv, acc[2] * inv, acc[3] * inv]);
                let off = (y * w + x) * 4;
                dst[off..off + 4].copy_from_slice(&px);
            }
        }
        dst
    })
}

/// Radial Blur (`spin` or `zoom`) around the region center with `amount` (`1..=100`).
pub fn radial_blur_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    amount: f32,
    is_zoom: bool,
) -> TiledSurface {
    let amt = amount.clamp(0.0, 100.0);
    if amt < 0.5 {
        return base.clone();
    }
    let samples = ((amt * 0.4).ceil() as usize).clamp(5, 41) | 1;
    let half_n = (samples / 2) as i32;
    let inv = 1.0 / samples as f32;

    apply_region_filter(base, size, mask, |w, h, src| {
        let cx = (w as f32 - 1.0) * 0.5;
        let cy = (h as f32 - 1.0) * 0.5;
        let max_angle = (amt * 0.35).to_radians();
        let max_zoom = amt * 0.004;
        let mut dst = vec![0u8; w * h * 4];

        for y in 0..h {
            let ry = y as f32 - cy;
            for x in 0..w {
                let rx = x as f32 - cx;
                let mut acc = [0.0f32; 4];
                for k in -half_n..=half_n {
                    let frac = k as f32 / half_n.max(1) as f32;
                    let (sx, sy) = if is_zoom {
                        let scale = 1.0 + frac * max_zoom;
                        (cx + rx * scale, cy + ry * scale)
                    } else {
                        let a = frac * max_angle;
                        let (sa, ca) = a.sin_cos();
                        (cx + rx * ca - ry * sa, cy + rx * sa + ry * ca)
                    };
                    let p = premul_sample_bilinear(src, w, h, sx, sy);
                    acc[0] += p[0];
                    acc[1] += p[1];
                    acc[2] += p[2];
                    acc[3] += p[3];
                }
                let px = premul_to_rgba8([acc[0] * inv, acc[1] * inv, acc[2] * inv, acc[3] * inv]);
                let off = (y * w + x) * 4;
                dst[off..off + 4].copy_from_slice(&px);
            }
        }
        dst
    })
}

/// Edge-preserving Surface Blur (`radius` `1..=32`, `threshold` `1..=255`).
pub fn surface_blur_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    radius: u32,
    threshold: u8,
) -> TiledSurface {
    let r = radius.clamp(1, 32) as i32;
    let thr = f32::from(threshold.max(1));
    let inv_thr = 1.0 / (2.5 * thr);

    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for y in 0..h {
            let y0 = (y as i32 - r).max(0) as usize;
            let y1 = (y as i32 + r).min(h as i32 - 1) as usize;
            for x in 0..w {
                let x0 = (x as i32 - r).max(0) as usize;
                let x1 = (x as i32 + r).min(w as i32 - 1) as usize;
                let coff = (y * w + x) * 4;
                let c0 = [f32::from(src[coff]), f32::from(src[coff + 1]), f32::from(src[coff + 2])];
                let mut num = [0.0f32; 3];
                let mut den = [0.0f32; 3];
                for ny in y0..=y1 {
                    let row = ny * w;
                    for nx in x0..=x1 {
                        let off = (row + nx) * 4;
                        for ch in 0..3 {
                            let v = f32::from(src[off + ch]);
                            let wgt = (1.0 - (v - c0[ch]).abs() * inv_thr).max(0.0);
                            num[ch] += v * wgt;
                            den[ch] += wgt;
                        }
                    }
                }
                dst[coff] = if den[0] > 1e-5 { (num[0] / den[0]).round().clamp(0.0, 255.0) as u8 } else { src[coff] };
                dst[coff + 1] =
                    if den[1] > 1e-5 { (num[1] / den[1]).round().clamp(0.0, 255.0) as u8 } else { src[coff + 1] };
                dst[coff + 2] =
                    if den[2] > 1e-5 { (num[2] / den[2]).round().clamp(0.0, 255.0) as u8 } else { src[coff + 2] };
                dst[coff + 3] = src[coff + 3];
            }
        }
        dst
    })
}

/// Unsharp Mask sharpening with `amount_pct` (`0..=500`), `radius` (`0.1..=64.0`), and `threshold` (`0..=255`).
pub fn unsharp_mask_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    amount_pct: f32,
    radius: f32,
    threshold: u8,
) -> TiledSurface {
    let amt = (amount_pct.clamp(0.0, 500.0)) / 100.0;
    if amt <= 1e-4 {
        return base.clone();
    }
    let blurred = gaussian_blur_surface(base, size, None, radius.clamp(0.1, 64.0));
    let thr = f32::from(threshold);
    let region = crate::filters::target_region(size, mask);
    let mut out = base.clone();
    for wy in region.y0..region.y1 {
        for wx in region.x0..region.x1 {
            let cov = mask.map_or(255u8, |m| m.byte_at(wx, wy));
            if cov == 0 {
                continue;
            }
            let s = base.read_pixel(wx, wy);
            if s[3] == 0 {
                continue;
            }
            let b = blurred.read_pixel(wx, wy);
            let t = f32::from(cov) / 255.0;
            let mut px = s;
            for ch in 0..3 {
                let diff = f32::from(s[ch]) - f32::from(b[ch]);
                if diff.abs() >= thr {
                    let sharp = (f32::from(s[ch]) + amt * diff).clamp(0.0, 255.0);
                    px[ch] = (f32::from(s[ch]) * (1.0 - t) + sharp * t).round().clamp(0.0, 255.0) as u8;
                }
            }
            out.write_pixel(wx, wy, px);
        }
    }
    out
}

/// High Pass filter (`128 + (src - gaussian_blur(src, radius))`), preserving original alpha.
pub fn high_pass_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    radius: f32,
) -> TiledSurface {
    let blurred = gaussian_blur_surface(base, size, None, radius.clamp(0.1, 64.0));
    let region = crate::filters::target_region(size, mask);
    let mut out = base.clone();
    for wy in region.y0..region.y1 {
        for wx in region.x0..region.x1 {
            let cov = mask.map_or(255u8, |m| m.byte_at(wx, wy));
            if cov == 0 {
                continue;
            }
            let s = base.read_pixel(wx, wy);
            if s[3] == 0 {
                continue;
            }
            let b = blurred.read_pixel(wx, wy);
            let t = f32::from(cov) / 255.0;
            let mut px = s;
            for ch in 0..3 {
                let hp = (128.0 + (f32::from(s[ch]) - f32::from(b[ch]))).clamp(0.0, 255.0);
                px[ch] = (f32::from(s[ch]) * (1.0 - t) + hp * t).round().clamp(0.0, 255.0) as u8;
            }
            out.write_pixel(wx, wy, px);
        }
    }
    out
}
