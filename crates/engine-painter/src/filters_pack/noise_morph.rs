//! Noise, Morphology & Other filter kernels (`L2`, zero GUI):
//! `Add Noise` (Uniform/Gaussian + Monochromatic), `Median`, `Minimum`/`Maximum` (`r + 0.5` disc), and `Offset`.

use crate::geom::PixelSize;
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

use super::apply_region_filter;

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn rand_unit(state: &mut u64) -> f32 {
    ((splitmix64(state) >> 40) as f32) / ((1u32 << 24) as f32)
}

#[inline]
fn noise_sample(state: &mut u64, gaussian: bool) -> f32 {
    if gaussian {
        let u1 = rand_unit(state).max(1e-6);
        let u2 = rand_unit(state);
        ((-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos()).clamp(-3.0, 3.0) * 0.5
    } else {
        rand_unit(state) * 2.0 - 1.0
    }
}

/// Adds Uniform or Gaussian noise (`amount_pct` `0..=400`, `gaussian`, `monochromatic`, deterministic `seed`).
pub fn add_noise_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    amount_pct: f32,
    gaussian: bool,
    monochromatic: bool,
    seed: u64,
) -> TiledSurface {
    let scale = (amount_pct.clamp(0.0, 400.0) / 100.0) * 255.0;
    if scale <= 1e-3 {
        return base.clone();
    }
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = src.to_vec();
        let mut rng = seed ^ 0xA5A5_5A5A_1234_5678;
        for i in 0..(w * h) {
            let off = i * 4;
            if src[off + 3] == 0 {
                continue;
            }
            if monochromatic {
                let d = noise_sample(&mut rng, gaussian) * scale;
                for ch in 0..3 {
                    dst[off + ch] = (f32::from(src[off + ch]) + d).round().clamp(0.0, 255.0) as u8;
                }
            } else {
                for ch in 0..3 {
                    let d = noise_sample(&mut rng, gaussian) * scale;
                    dst[off + ch] = (f32::from(src[off + ch]) + d).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        dst
    })
}

fn histogram_median(hist: &[u32; 256], half_count: u32) -> u8 {
    let mut acc = 0u32;
    for (v, &c) in hist.iter().enumerate() {
        acc += c;
        if acc > half_count {
            return v as u8;
        }
    }
    255
}

/// Per-channel exact Median filter over a `(2r+1)x(2r+1)` neighborhood (`radius` `1..=16`).
pub fn median_surface(base: &TiledSurface, size: PixelSize, mask: Option<&SelectionMask>, radius: u32) -> TiledSurface {
    let r = radius.clamp(1, 16) as i32;
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for y in 0..h {
            let y0 = (y as i32 - r).max(0) as usize;
            let y1 = (y as i32 + r).min(h as i32 - 1) as usize;
            let mut hists = [[0u32; 256]; 3];
            let mut count = 0u32;

            // Seed initial window at x = 0.
            let init_x1 = (r).min(w as i32 - 1) as usize;
            for ny in y0..=y1 {
                let row = ny * w;
                for nx in 0..=init_x1 {
                    let off = (row + nx) * 4;
                    hists[0][src[off] as usize] += 1;
                    hists[1][src[off + 1] as usize] += 1;
                    hists[2][src[off + 2] as usize] += 1;
                    count += 1;
                }
            }

            for x in 0..w {
                let off = (y * w + x) * 4;
                let half = count / 2;
                dst[off] = histogram_median(&hists[0], half);
                dst[off + 1] = histogram_median(&hists[1], half);
                dst[off + 2] = histogram_median(&hists[2], half);
                dst[off + 3] = src[off + 3];

                let rem_x = x as i32 - r;
                if rem_x >= 0 {
                    let rx = rem_x as usize;
                    for ny in y0..=y1 {
                        let o = (ny * w + rx) * 4;
                        hists[0][src[o] as usize] -= 1;
                        hists[1][src[o + 1] as usize] -= 1;
                        hists[2][src[o + 2] as usize] -= 1;
                        count -= 1;
                    }
                }
                let add_x = x as i32 + r + 1;
                if add_x < w as i32 {
                    let ax = add_x as usize;
                    for ny in y0..=y1 {
                        let o = (ny * w + ax) * 4;
                        hists[0][src[o] as usize] += 1;
                        hists[1][src[o + 1] as usize] += 1;
                        hists[2][src[o + 2] as usize] += 1;
                        count += 1;
                    }
                }
            }
        }
        dst
    })
}

/// Circular disc (`dx^2 + dy^2 <= (r + 0.5)^2`, PhotoCraft parity) Minimum or Maximum filter (`radius` `1..=32`).
pub fn min_max_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    radius: f32,
    is_max: bool,
) -> TiledSurface {
    let r = radius.clamp(0.5, 32.0);
    let ri = r.ceil() as i32;
    let r2 = (r + 0.5) * (r + 0.5);
    let mut offsets: Vec<(i32, i32)> = Vec::new();
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            if (dx * dx + dy * dy) as f32 <= r2 {
                offsets.push((dx, dy));
            }
        }
    }

    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        let wi = w as i32;
        let hi = h as i32;
        for y in 0..h {
            let yi = y as i32;
            for x in 0..w {
                let xi = x as i32;
                let mut acc = if is_max { [0u8; 3] } else { [255u8; 3] };
                for &(dx, dy) in &offsets {
                    let nx = (xi + dx).clamp(0, wi - 1) as usize;
                    let ny = (yi + dy).clamp(0, hi - 1) as usize;
                    let o = (ny * w + nx) * 4;
                    if is_max {
                        acc[0] = acc[0].max(src[o]);
                        acc[1] = acc[1].max(src[o + 1]);
                        acc[2] = acc[2].max(src[o + 2]);
                    } else {
                        acc[0] = acc[0].min(src[o]);
                        acc[1] = acc[1].min(src[o + 1]);
                        acc[2] = acc[2].min(src[o + 2]);
                    }
                }
                let off = (y * w + x) * 4;
                dst[off] = acc[0];
                dst[off + 1] = acc[1];
                dst[off + 2] = acc[2];
                dst[off + 3] = src[off + 3];
            }
        }
        dst
    })
}

/// Shifts pixels by `(dx, dy)` with seamless wrap-around tiling (`wrap = true`) or transparent fill (`wrap = false`).
pub fn offset_surface(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    dx: i32,
    dy: i32,
    wrap: bool,
) -> TiledSurface {
    if dx == 0 && dy == 0 {
        return base.clone();
    }
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        let wi = w as i32;
        let hi = h as i32;
        for y in 0..h {
            let sy = y as i32 - dy;
            let src_y = if wrap {
                Some(sy.rem_euclid(hi) as usize)
            } else if (0..hi).contains(&sy) {
                Some(sy as usize)
            } else {
                None
            };
            let Some(ry) = src_y else {
                continue;
            };
            for x in 0..w {
                let sx = x as i32 - dx;
                let src_x = if wrap {
                    Some(sx.rem_euclid(wi) as usize)
                } else if (0..wi).contains(&sx) {
                    Some(sx as usize)
                } else {
                    None
                };
                if let Some(rx) = src_x {
                    let s_off = (ry * w + rx) * 4;
                    let d_off = (y * w + x) * 4;
                    dst[d_off..d_off + 4].copy_from_slice(&src[s_off..s_off + 4]);
                }
            }
        }
        dst
    })
}
