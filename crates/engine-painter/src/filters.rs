//! Convolution filters (`Gaussian Blur`, `Sharpen / Unsharp Mask`) and RGB/Luma [`RgbHistogram256`] (`L2`, zero GUI).
//!
//! Gaussian Blur kernel variance calibration follows `photocraft v0.24.2` (`crates/algo/src/blur.rs`).

use serde::{Deserialize, Serialize};

use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

/// 256-bin Luminance + Red/Green/Blue histogram computed over composited document pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RgbHistogram256 {
    pub bins_luma: Vec<u32>,
    pub bins_r: Vec<u32>,
    pub bins_g: Vec<u32>,
    pub bins_b: Vec<u32>,
    pub sample_count: u64,
    pub transparent_count: u64,
    pub mean_luma: f32,
    pub shadow_clip_pct: f32,
    pub highlight_clip_pct: f32,
}

impl RgbHistogram256 {
    /// Aggregates non-transparent RGBA8 pixels into 256 bins across Luma/R/G/B.
    pub fn from_rgba8(rgba: &[u8]) -> Self {
        let mut bins_luma = vec![0u32; 256];
        let mut bins_r = vec![0u32; 256];
        let mut bins_g = vec![0u32; 256];
        let mut bins_b = vec![0u32; 256];
        let mut sample_count = 0u64;
        let mut transparent_count = 0u64;
        let mut luma_sum = 0u64;
        let mut shadow_count = 0u64;
        let mut highlight_count = 0u64;

        for px in rgba.as_chunks::<4>().0 {
            if px[3] == 0 {
                transparent_count = transparent_count.saturating_add(1);
                continue;
            }
            sample_count = sample_count.saturating_add(1);
            let r = px[0];
            let g = px[1];
            let b = px[2];
            let y =
                (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)).round().clamp(0.0, 255.0) as u8;
            bins_luma[y as usize] = bins_luma[y as usize].saturating_add(1);
            bins_r[r as usize] = bins_r[r as usize].saturating_add(1);
            bins_g[g as usize] = bins_g[g as usize].saturating_add(1);
            bins_b[b as usize] = bins_b[b as usize].saturating_add(1);
            luma_sum = luma_sum.saturating_add(u64::from(y));
            if y == 0 {
                shadow_count = shadow_count.saturating_add(1);
            } else if y == 255 {
                highlight_count = highlight_count.saturating_add(1);
            }
        }

        let denom = sample_count.max(1) as f32;
        Self {
            bins_luma,
            bins_r,
            bins_g,
            bins_b,
            sample_count,
            transparent_count,
            mean_luma: if sample_count > 0 { luma_sum as f32 / denom } else { 0.0 },
            shadow_clip_pct: (shadow_count as f32 / denom) * 100.0,
            highlight_clip_pct: (highlight_count as f32 / denom) * 100.0,
        }
    }

    /// Downsamples 256 luma bins into `buckets` normalized heights `0.0..=1.0` for dock Sparklines.
    pub fn normalized_luma_bars(&self, buckets: usize) -> Vec<f32> {
        let n = buckets.clamp(8, 256);
        let step = 256 / n;
        let mut counts = Vec::with_capacity(n);
        let mut peak = 1u32;
        for i in 0..n {
            let start = i * step;
            let end = if i + 1 == n { 256 } else { start + step };
            let sum: u32 = self.bins_luma[start..end].iter().copied().sum();
            peak = peak.max(sum);
            counts.push(sum);
        }
        counts.into_iter().map(|c| c as f32 / peak as f32).collect()
    }
}

/// Builds a normalized 1D Gaussian kernel matching `photocraft`'s variance calibration for `radius < 1`.
pub fn gaussian_kernel(radius: f32) -> Vec<f32> {
    let r_clamped = radius.clamp(0.0, 64.0);
    if r_clamped < 0.05 {
        return vec![1.0];
    }
    if r_clamped < 1.0 {
        let half = 3i32;
        let sampled = |width: f32| {
            let k: Vec<f32> = (-half..=half).map(|i| (-(i * i) as f32 / (2.0 * width * width)).exp()).collect();
            let s: f32 = k.iter().sum();
            k.into_iter().map(|v| v / s).collect::<Vec<f32>>()
        };
        let target = r_clamped * r_clamped;
        let (mut lo, mut hi) = (r_clamped, r_clamped + 1.0);
        for _ in 0..32 {
            let mid = 0.5 * (lo + hi);
            let var: f32 = sampled(mid).iter().enumerate().map(|(i, w)| w * ((i as i32 - half) as f32).powi(2)).sum();
            if var < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        return sampled(0.5 * (lo + hi));
    }
    let rad = (r_clamped * 3.0).ceil() as i32;
    let k: Vec<f32> = (-rad..=rad).map(|i| (-(i * i) as f32 / (2.0 * r_clamped * r_clamped)).exp()).collect();
    let s: f32 = k.iter().sum();
    k.into_iter().map(|v| v / s).collect()
}

/// Separable premultiplied Gaussian blur over `surf` respecting `size` bounds and `mask`.
pub fn gaussian_blur_surface(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    radius: f32,
) -> TiledSurface {
    if surf.is_empty() || size.width == 0 || size.height == 0 || radius < 0.05 {
        return surf.clone();
    }
    let kernel = gaussian_kernel(radius);
    let k_half = (kernel.len() / 2) as i32;
    let region = target_region(size, mask);
    if region.is_empty() {
        return surf.clone();
    }
    let pad_x0 = (region.x0 - k_half).max(0);
    let pad_y0 = (region.y0 - k_half).max(0);
    let pad_x1 = (region.x1 + k_half).min(size.width as i32);
    let pad_y1 = (region.y1 + k_half).min(size.height as i32);
    let pad_rect = PixelRect::new(pad_x0, pad_y0, pad_x1, pad_y1);
    let pw = pad_rect.width() as usize;
    let ph = pad_rect.height() as usize;
    let raw = surf.copy_rect_rgba8(pad_rect, None);

    // Horizontal premultiplied pass
    let mut horiz = vec![[0.0f32; 4]; pw * ph];
    for y in 0..ph {
        for x in 0..pw {
            let acc = convolve_1d_horiz(&raw, pw, x, y, &kernel, k_half);
            horiz[y * pw + x] = acc;
        }
    }

    // Vertical pass + unpremultiply onto output surface
    let mut out = surf.clone();
    for wy in region.y0..region.y1 {
        let py = (wy - pad_y0) as usize;
        for wx in region.x0..region.x1 {
            let cov = mask.map_or(255u8, |m| m.byte_at(wx, wy));
            if cov == 0 {
                continue;
            }
            let px_x = (wx - pad_x0) as usize;
            let blurred = unpremul_u8(convolve_1d_vert(&horiz, pw, ph, px_x, py, &kernel, k_half));
            let orig = surf.read_pixel(wx, wy);
            let final_px = blend_rgba_cov(orig, blurred, cov);
            if final_px != orig {
                out.write_pixel(wx, wy, final_px);
            }
        }
    }
    out
}

/// Applies Unsharp Mask sharpening (`orig + amount * (orig - blurred)`) respecting `mask`.
pub fn sharpen_surface(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    amount_pct: f32,
    radius: f32,
) -> TiledSurface {
    let amount = (amount_pct.clamp(0.0, 500.0)) / 100.0;
    if surf.is_empty() || amount <= 0.001 || radius < 0.05 {
        return surf.clone();
    }
    let blurred = gaussian_blur_surface(surf, size, mask, radius);
    let region = target_region(size, mask);
    if region.is_empty() {
        return surf.clone();
    }
    let mut out = surf.clone();
    for wy in region.y0..region.y1 {
        for wx in region.x0..region.x1 {
            let cov = mask.map_or(255u8, |m| m.byte_at(wx, wy));
            if cov == 0 {
                continue;
            }
            let orig = surf.read_pixel(wx, wy);
            if orig[3] == 0 {
                continue;
            }
            let blur_px = blurred.read_pixel(wx, wy);
            let sharp = [
                clamp_diff_u8(orig[0], blur_px[0], amount),
                clamp_diff_u8(orig[1], blur_px[1], amount),
                clamp_diff_u8(orig[2], blur_px[2], amount),
                orig[3],
            ];
            let final_px = blend_rgba_cov(orig, sharp, cov);
            if final_px != orig {
                out.write_pixel(wx, wy, final_px);
            }
        }
    }
    out
}

fn target_region(size: PixelSize, mask: Option<&SelectionMask>) -> PixelRect {
    let canvas = PixelRect::from_size(size);
    match mask.and_then(SelectionMask::bounds) {
        Some(b) => b.intersect(&canvas),
        None => canvas,
    }
}

fn convolve_1d_horiz(raw: &[u8], pw: usize, x: usize, y: usize, kernel: &[f32], k_half: i32) -> [f32; 4] {
    let mut acc = [0.0f32; 4];
    for (ki, &w) in kernel.iter().enumerate() {
        let sx = (x as i32 + ki as i32 - k_half).clamp(0, pw as i32 - 1) as usize;
        let off = (y * pw + sx) * 4;
        let a = f32::from(raw[off + 3]) / 255.0;
        acc[0] += f32::from(raw[off]) * a * w;
        acc[1] += f32::from(raw[off + 1]) * a * w;
        acc[2] += f32::from(raw[off + 2]) * a * w;
        acc[3] += f32::from(raw[off + 3]) * w;
    }
    acc
}

fn convolve_1d_vert(
    horiz: &[[f32; 4]],
    pw: usize,
    ph: usize,
    x: usize,
    y: usize,
    kernel: &[f32],
    k_half: i32,
) -> [f32; 4] {
    let mut acc = [0.0f32; 4];
    for (ki, &w) in kernel.iter().enumerate() {
        let sy = (y as i32 + ki as i32 - k_half).clamp(0, ph as i32 - 1) as usize;
        let px = horiz[sy * pw + x];
        acc[0] += px[0] * w;
        acc[1] += px[1] * w;
        acc[2] += px[2] * w;
        acc[3] += px[3] * w;
    }
    acc
}

fn unpremul_u8(acc: [f32; 4]) -> [u8; 4] {
    let a = acc[3].round().clamp(0.0, 255.0) as u8;
    if a == 0 {
        return [0, 0, 0, 0];
    }
    let inv = 255.0 / acc[3].max(1e-3);
    [
        (acc[0] * inv).round().clamp(0.0, 255.0) as u8,
        (acc[1] * inv).round().clamp(0.0, 255.0) as u8,
        (acc[2] * inv).round().clamp(0.0, 255.0) as u8,
        a,
    ]
}

fn clamp_diff_u8(orig: u8, blur: u8, amount: f32) -> u8 {
    let val = f32::from(orig) + amount * (f32::from(orig) - f32::from(blur));
    val.round().clamp(0.0, 255.0) as u8
}

fn blend_rgba_cov(orig: [u8; 4], next: [u8; 4], cov: u8) -> [u8; 4] {
    if cov == 255 {
        return next;
    }
    let a = u16::from(cov);
    let inv = 255 - a;
    [
        ((u16::from(next[0]) * a + u16::from(orig[0]) * inv + 127) / 255) as u8,
        ((u16::from(next[1]) * a + u16::from(orig[1]) * inv + 127) / 255) as u8,
        ((u16::from(next[2]) * a + u16::from(orig[2]) * inv + 127) / 255) as u8,
        ((u16::from(next[3]) * a + u16::from(orig[3]) * inv + 127) / 255) as u8,
    ]
}
