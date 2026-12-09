//! Convolution filters (`Gaussian Blur`, `Sharpen / Unsharp Mask`) and RGB/Luma [`RgbHistogram256`] (`L2`, zero GUI).
//!
//! Gaussian Blur kernel variance calibration follows `photocraft v0.24.2` (`crates/algo/src/blur.rs`).

use serde::{Deserialize, Serialize};

use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;
use crate::surface::{TILE_SIZE, TiledSurface};

/// Maximum longest-edge dimension (in pixels) used for live filter preview proxies.
pub const PREVIEW_PROXY_MAX_EDGE: u32 = 1024;

/// Computes the power-of-two downsample factor (`1`, `2`, `4`, `8`, ...) so the longest edge
/// of `(width × height)` does not exceed [`PREVIEW_PROXY_MAX_EDGE`] (`1024 px`).
pub const fn preview_proxy_scale(width: u32, height: u32) -> u32 {
    let longest = if width > height { width } else { height };
    let mut scale = 1u32;
    while longest > PREVIEW_PROXY_MAX_EDGE.saturating_mul(scale) && scale < 64 {
        scale <<= 1;
    }
    scale
}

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

    // Vertical pass + unpremultiply onto output surface (hoisted per-tile slice writes).
    let mut out = surf.clone();
    write_blurred_region_tiles(&mut out, surf, region, mask, |wx, wy| {
        let px_x = (wx - pad_x0) as usize;
        let py = (wy - pad_y0) as usize;
        unpremul_u8(convolve_1d_vert(&horiz, pw, ph, px_x, py, &kernel, k_half))
    });
    out
}

/// Fast $O(W \cdot H)$ 3-pass separable running-sum premultiplied box blur (radius-independent)
/// used for large-radius live filter previews (`radius >= 4.0`).
pub fn box_blur_3pass_surface(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    radius: f32,
) -> TiledSurface {
    if surf.is_empty() || size.width == 0 || size.height == 0 || radius < 0.05 {
        return surf.clone();
    }
    let region = target_region(size, mask);
    if region.is_empty() {
        return surf.clone();
    }
    // 3 box passes of half-width `r_box` approximate a Gaussian of std-dev `sigma = radius`.
    let r_box = ((((12.0 * radius * radius / 3.0 + 1.0).sqrt() - 1.0).max(1.0).round() as usize) / 2).max(1);
    let pad = (r_box * 3) as i32;
    let pad_x0 = (region.x0 - pad).max(0);
    let pad_y0 = (region.y0 - pad).max(0);
    let pad_x1 = (region.x1 + pad).min(size.width as i32);
    let pad_y1 = (region.y1 + pad).min(size.height as i32);
    let pad_rect = PixelRect::new(pad_x0, pad_y0, pad_x1, pad_y1);
    let pw = pad_rect.width() as usize;
    let ph = pad_rect.height() as usize;
    let raw = surf.copy_rect_rgba8(pad_rect, None);

    let mut cur = vec![[0.0f32; 4]; pw * ph];
    for (dst, px) in cur.iter_mut().zip(raw.as_chunks::<4>().0) {
        let a = f32::from(px[3]) / 255.0;
        *dst = [f32::from(px[0]) * a, f32::from(px[1]) * a, f32::from(px[2]) * a, f32::from(px[3])];
    }
    let mut tmp = vec![[0.0f32; 4]; pw * ph];
    for _ in 0..3 {
        box_blur_horiz_rgba(&cur, &mut tmp, pw, ph, r_box);
        box_blur_vert_rgba(&tmp, &mut cur, pw, ph, r_box);
    }

    let mut out = surf.clone();
    write_blurred_region_tiles(&mut out, surf, region, mask, |wx, wy| {
        let px_x = (wx - pad_x0) as usize;
        let py = (wy - pad_y0) as usize;
        unpremul_u8(cur[py * pw + px_x])
    });
    out
}

fn box_blur_horiz_rgba(src: &[[f32; 4]], dst: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let inv = 1.0 / (2 * r + 1) as f32;
    let max_x = w - 1;
    for y in 0..h {
        let row = y * w;
        let mut acc = [0.0f32; 4];
        for dx in -(r as isize)..=(r as isize) {
            let sx = dx.clamp(0, max_x as isize) as usize;
            let p = src[row + sx];
            for c in 0..4 {
                acc[c] += p[c];
            }
        }
        for x in 0..w {
            dst[row + x] = [acc[0] * inv, acc[1] * inv, acc[2] * inv, acc[3] * inv];
            let sub_x = x.saturating_sub(r);
            let add_x = (x + r + 1).min(max_x);
            let ps = src[row + sub_x];
            let pa = src[row + add_x];
            for c in 0..4 {
                acc[c] += pa[c] - ps[c];
            }
        }
    }
}

fn box_blur_vert_rgba(src: &[[f32; 4]], dst: &mut [[f32; 4]], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 {
        return;
    }
    let inv = 1.0 / (2 * r + 1) as f32;
    let max_y = h - 1;
    let mut acc = vec![[0.0f32; 4]; w];
    for dy in -(r as isize)..=(r as isize) {
        let sy = dy.clamp(0, max_y as isize) as usize;
        let row = sy * w;
        for x in 0..w {
            let p = src[row + x];
            for c in 0..4 {
                acc[x][c] += p[c];
            }
        }
    }
    for y in 0..h {
        let dst_row = y * w;
        let sub_row = y.saturating_sub(r) * w;
        let add_row = (y + r + 1).min(max_y) * w;
        for x in 0..w {
            dst[dst_row + x] = [acc[x][0] * inv, acc[x][1] * inv, acc[x][2] * inv, acc[x][3] * inv];
            let ps = src[sub_row + x];
            let pa = src[add_row + x];
            for c in 0..4 {
                acc[x][c] += pa[c] - ps[c];
            }
        }
    }
}

fn write_blurred_region_tiles(
    out: &mut TiledSurface,
    orig_surf: &TiledSurface,
    region: PixelRect,
    mask: Option<&SelectionMask>,
    mut sample_fn: impl FnMut(i32, i32) -> [u8; 4],
) {
    let side = TILE_SIZE as i32;
    let tx0 = region.x0.div_euclid(side);
    let ty0 = region.y0.div_euclid(side);
    let tx1 = (region.x1 - 1).div_euclid(side);
    let ty1 = (region.y1 - 1).div_euclid(side);

    for ty in ty0..=ty1 {
        let tile_top = ty * side;
        let iy0 = region.y0.max(tile_top);
        let iy1 = region.y1.min(tile_top + side);
        for tx in tx0..=tx1 {
            let mask_tile = mask.and_then(|m| m.tiles.get(&(tx, ty)));
            if mask.is_some() && mask_tile.is_none() {
                continue;
            }
            let tile_left = tx * side;
            let ix0 = region.x0.max(tile_left);
            let ix1 = region.x1.min(tile_left + side);
            let orig_tile = orig_surf.tiles().get(&(tx, ty));
            let dst_tile = out.tile_mut(tx, ty);
            let mut changed = false;

            for wy in iy0..iy1 {
                let row_px = (wy - tile_top) as usize * TILE_SIZE;
                for wx in ix0..ix1 {
                    let lx = (wx - tile_left) as usize;
                    let cov = mask_tile.map_or(255u8, |mt| mt[row_px + lx]);
                    if cov == 0 {
                        continue;
                    }
                    let off = (row_px + lx) * 4;
                    let orig = orig_tile.map_or([0; 4], |t| [t[off], t[off + 1], t[off + 2], t[off + 3]]);
                    let blurred = sample_fn(wx, wy);
                    let final_px = blend_rgba_cov(orig, blurred, cov);
                    if final_px != orig {
                        dst_tile[off..off + 4].copy_from_slice(&final_px);
                        changed = true;
                    }
                }
            }
            if changed {
                out.prune_if_empty(tx, ty);
            }
        }
    }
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
    let side = TILE_SIZE as i32;
    let tx0 = region.x0.div_euclid(side);
    let ty0 = region.y0.div_euclid(side);
    let tx1 = (region.x1 - 1).div_euclid(side);
    let ty1 = (region.y1 - 1).div_euclid(side);

    for ty in ty0..=ty1 {
        let tile_top = ty * side;
        let iy0 = region.y0.max(tile_top);
        let iy1 = region.y1.min(tile_top + side);
        for tx in tx0..=tx1 {
            let Some(orig_tile) = surf.tiles().get(&(tx, ty)) else {
                continue;
            };
            let mask_tile = mask.and_then(|m| m.tiles.get(&(tx, ty)));
            if mask.is_some() && mask_tile.is_none() {
                continue;
            }
            let blur_tile = blurred.tiles().get(&(tx, ty));
            let tile_left = tx * side;
            let ix0 = region.x0.max(tile_left);
            let ix1 = region.x1.min(tile_left + side);
            let dst_tile = out.tile_mut(tx, ty);

            for wy in iy0..iy1 {
                let row_px = (wy - tile_top) as usize * TILE_SIZE;
                for wx in ix0..ix1 {
                    let lx = (wx - tile_left) as usize;
                    let cov = mask_tile.map_or(255u8, |mt| mt[row_px + lx]);
                    if cov == 0 {
                        continue;
                    }
                    let off = (row_px + lx) * 4;
                    let orig = [orig_tile[off], orig_tile[off + 1], orig_tile[off + 2], orig_tile[off + 3]];
                    if orig[3] == 0 {
                        continue;
                    }
                    let blur_px = blur_tile.map_or([0; 4], |t| [t[off], t[off + 1], t[off + 2], t[off + 3]]);
                    let sharp = [
                        clamp_diff_u8(orig[0], blur_px[0], amount),
                        clamp_diff_u8(orig[1], blur_px[1], amount),
                        clamp_diff_u8(orig[2], blur_px[2], amount),
                        orig[3],
                    ];
                    let final_px = blend_rgba_cov(orig, sharp, cov);
                    if final_px != orig {
                        dst_tile[off..off + 4].copy_from_slice(&final_px);
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn target_region(size: PixelSize, mask: Option<&SelectionMask>) -> PixelRect {
    let canvas = PixelRect::from_size(size);
    match mask.and_then(SelectionMask::bounds) {
        Some(b) => b.intersect(&canvas),
        None => canvas,
    }
}

/// Downsamples `region` of `surf` by integer `scale` (`>= 2`) via premultiplied box-area averaging
/// into a compact `(proxy_w × proxy_h)` surface rooted at `(0, 0)`.
pub fn downsample_region_box(surf: &TiledSurface, region: PixelRect, scale: u32) -> (TiledSurface, PixelSize) {
    if region.is_empty() || scale == 0 {
        return (TiledSurface::empty(), PixelSize::new(0, 0));
    }
    let rw = region.width();
    let rh = region.height();
    let proxy_w = rw.div_ceil(scale).max(1);
    let proxy_h = rh.div_ceil(scale).max(1);
    let proxy_size = PixelSize::new(proxy_w, proxy_h);
    if surf.is_empty() {
        return (TiledSurface::empty(), proxy_size);
    }

    let pw = proxy_w as usize;
    let ph = proxy_h as usize;
    let scale_us = scale as usize;
    let tile_side = TILE_SIZE as i32;
    let mut acc = vec![[0u32; 4]; pw.saturating_mul(ph)];

    for (&(tx, ty), tile) in surf.tiles() {
        let tile_left = tx * tile_side;
        let tile_top = ty * tile_side;
        let ix0 = region.x0.max(tile_left);
        let iy0 = region.y0.max(tile_top);
        let ix1 = region.x1.min(tile_left + tile_side);
        let iy1 = region.y1.min(tile_top + tile_side);
        if ix0 >= ix1 || iy0 >= iy1 {
            continue;
        }
        for wy in iy0..iy1 {
            let ly = (wy - tile_top) as usize;
            let py = (wy - region.y0) as usize / scale_us;
            let row_base = ly * TILE_SIZE;
            let acc_row = py * pw;
            for wx in ix0..ix1 {
                let lx = (wx - tile_left) as usize;
                let off = (row_base + lx) * 4;
                let a = u32::from(tile[off + 3]);
                if a == 0 {
                    continue;
                }
                let px = (wx - region.x0) as usize / scale_us;
                let slot = &mut acc[acc_row + px];
                slot[0] += u32::from(tile[off]) * a;
                slot[1] += u32::from(tile[off + 1]) * a;
                slot[2] += u32::from(tile[off + 2]) * a;
                slot[3] += a;
            }
        }
    }

    let mut proxy_rgba = vec![0u8; pw.saturating_mul(ph).saturating_mul(4)];
    for py in 0..ph {
        let cell_h = scale.min(rh - (py as u32) * scale);
        for px in 0..pw {
            let slot = acc[py * pw + px];
            if slot[3] == 0 {
                continue;
            }
            let cell_w = scale.min(rw - (px as u32) * scale);
            let area = cell_w.saturating_mul(cell_h).max(1);
            let out_a = ((slot[3] + area / 2) / area).min(255) as u8;
            if out_a == 0 {
                continue;
            }
            let a_sum = slot[3];
            let off = (py * pw + px) * 4;
            proxy_rgba[off] = ((slot[0] + a_sum / 2) / a_sum).min(255) as u8;
            proxy_rgba[off + 1] = ((slot[1] + a_sum / 2) / a_sum).min(255) as u8;
            proxy_rgba[off + 2] = ((slot[2] + a_sum / 2) / a_sum).min(255) as u8;
            proxy_rgba[off + 3] = out_a;
        }
    }

    (TiledSurface::from_rgba8(proxy_w, proxy_h, &proxy_rgba), proxy_size)
}

/// Upsamples `proxy` (`proxy_size`) back into `base` over `region` (respecting `mask`)
/// using premultiplied bilinear interpolation, mutating only tiles overlapping `region`.
pub fn upsample_region_into_surface(
    base: &TiledSurface,
    proxy: &TiledSurface,
    proxy_size: PixelSize,
    region: PixelRect,
    mask: Option<&SelectionMask>,
) -> TiledSurface {
    if region.is_empty() || proxy_size.is_empty() {
        return base.clone();
    }
    let proxy_rgba = proxy.to_rgba8(proxy_size.width, proxy_size.height);
    let side = TILE_SIZE as i32;
    let tx0 = region.x0.div_euclid(side);
    let ty0 = region.y0.div_euclid(side);
    let tx1 = (region.x1 - 1).div_euclid(side);
    let ty1 = (region.y1 - 1).div_euclid(side);
    let mut out = base.clone();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            upsample_tile(&mut out, &proxy_rgba, proxy_size, region, mask, tx, ty);
        }
    }
    out
}

fn upsample_tile(
    out: &mut TiledSurface,
    proxy_rgba: &[u8],
    proxy_size: PixelSize,
    region: PixelRect,
    mask: Option<&SelectionMask>,
    tx: i32,
    ty: i32,
) {
    let side = TILE_SIZE as i32;
    let tile_left = tx * side;
    let tile_top = ty * side;
    let ix0 = region.x0.max(tile_left);
    let iy0 = region.y0.max(tile_top);
    let ix1 = region.x1.min(tile_left + side);
    let iy1 = region.y1.min(tile_top + side);
    if ix0 >= ix1 || iy0 >= iy1 {
        return;
    }
    let pw = proxy_size.width as usize;
    let ph = proxy_size.height as usize;
    let max_px = (pw - 1) as f32;
    let max_py = (ph - 1) as f32;
    let sx_scale = proxy_size.width as f32 / region.width() as f32;
    let sy_scale = proxy_size.height as f32 / region.height() as f32;
    let mask_tile = mask.and_then(|m| m.tiles.get(&(tx, ty)));
    if mask.is_some() && mask_tile.is_none() {
        return;
    }
    let tile_buf = out.tile_mut(tx, ty);

    for wy in iy0..iy1 {
        let fy = (((wy - region.y0) as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, max_py);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(ph - 1);
        let wy_i = ((fy - y0 as f32) * 256.0).round().clamp(0.0, 256.0) as u32;
        let ly = (wy - tile_top) as usize;
        let row_base = ly * TILE_SIZE;

        for wx in ix0..ix1 {
            let lx = (wx - tile_left) as usize;
            let cov = mask_tile.map_or(255u8, |mt| mt[row_base + lx]);
            if cov == 0 {
                continue;
            }
            let fx = (((wx - region.x0) as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, max_px);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(pw - 1);
            let wx_i = ((fx - x0 as f32) * 256.0).round().clamp(0.0, 256.0) as u32;
            let sampled = sample_bilinear_rgba8(proxy_rgba, pw, (x0, y0, x1, y1), (wx_i, wy_i));
            let off = (row_base + (wx - tile_left) as usize) * 4;
            if cov == 255 {
                tile_buf[off..off + 4].copy_from_slice(&sampled);
            } else {
                let orig = [tile_buf[off], tile_buf[off + 1], tile_buf[off + 2], tile_buf[off + 3]];
                tile_buf[off..off + 4].copy_from_slice(&blend_rgba_cov(orig, sampled, cov));
            }
        }
    }
    out.prune_if_empty(tx, ty);
}

fn sample_bilinear_rgba8(
    rgba: &[u8],
    stride_px: usize,
    coords: (usize, usize, usize, usize),
    frac: (u32, u32),
) -> [u8; 4] {
    let (x0, y0, x1, y1) = coords;
    let (wx, wy) = frac;
    let o00 = (y0 * stride_px + x0) * 4;
    let o10 = (y0 * stride_px + x1) * 4;
    let o01 = (y1 * stride_px + x0) * 4;
    let o11 = (y1 * stride_px + x1) * 4;
    let w00 = (256 - wx) * (256 - wy);
    let w10 = wx * (256 - wy);
    let w01 = (256 - wx) * wy;
    let w11 = wx * wy;
    let a00 = u32::from(rgba[o00 + 3]);
    let a10 = u32::from(rgba[o10 + 3]);
    let a01 = u32::from(rgba[o01 + 3]);
    let a11 = u32::from(rgba[o11 + 3]);
    if a00 == 255 && a10 == 255 && a01 == 255 && a11 == 255 {
        return [
            ((u32::from(rgba[o00]) * w00
                + u32::from(rgba[o10]) * w10
                + u32::from(rgba[o01]) * w01
                + u32::from(rgba[o11]) * w11
                + 32768)
                >> 16) as u8,
            ((u32::from(rgba[o00 + 1]) * w00
                + u32::from(rgba[o10 + 1]) * w10
                + u32::from(rgba[o01 + 1]) * w01
                + u32::from(rgba[o11 + 1]) * w11
                + 32768)
                >> 16) as u8,
            ((u32::from(rgba[o00 + 2]) * w00
                + u32::from(rgba[o10 + 2]) * w10
                + u32::from(rgba[o01 + 2]) * w01
                + u32::from(rgba[o11 + 2]) * w11
                + 32768)
                >> 16) as u8,
            255,
        ];
    }
    let wa00 = u64::from(w00 * a00);
    let wa10 = u64::from(w10 * a10);
    let wa01 = u64::from(w01 * a01);
    let wa11 = u64::from(w11 * a11);
    let sum_wa = wa00 + wa10 + wa01 + wa11;
    let out_a = ((sum_wa + 32768) >> 16).min(255) as u8;
    if out_a == 0 || sum_wa == 0 {
        return [0, 0, 0, 0];
    }
    let half = sum_wa / 2;
    let r = ((u64::from(rgba[o00]) * wa00
        + u64::from(rgba[o10]) * wa10
        + u64::from(rgba[o01]) * wa01
        + u64::from(rgba[o11]) * wa11
        + half)
        / sum_wa)
        .min(255) as u8;
    let g = ((u64::from(rgba[o00 + 1]) * wa00
        + u64::from(rgba[o10 + 1]) * wa10
        + u64::from(rgba[o01 + 1]) * wa01
        + u64::from(rgba[o11 + 1]) * wa11
        + half)
        / sum_wa)
        .min(255) as u8;
    let b = ((u64::from(rgba[o00 + 2]) * wa00
        + u64::from(rgba[o10 + 2]) * wa10
        + u64::from(rgba[o01 + 2]) * wa01
        + u64::from(rgba[o11 + 2]) * wa11
        + half)
        / sum_wa)
        .min(255) as u8;
    [r, g, b, out_a]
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
