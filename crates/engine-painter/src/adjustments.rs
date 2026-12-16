//! Per-pixel color adjustments on sparse [`TiledSurface`] respecting [`SelectionMask`] (`L2`, zero GUI).
//!
//! Covers Brightness / Contrast, Levels, Hue / Saturation / Lightness, Desaturate, and Invert.

use crate::geom::PixelSize;
use crate::selection::SelectionMask;
use crate::surface::{TILE_SIZE, TiledSurface};

/// Runs a pure pixel-mapping adjustment `op` across populated tiles, respecting `size` & `mask`.
///
/// Hoists tile `BTreeMap` lookups outside the inner pixel loop and skips tiles outside `mask.bounds()`.
pub fn map_masked_rgba(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    mut op: impl FnMut([u8; 4]) -> [u8; 4],
) -> TiledSurface {
    if surf.is_empty() || size.width == 0 || size.height == 0 {
        return TiledSurface::empty();
    }
    let mut out = surf.clone();
    let side = TILE_SIZE as i32;
    let w = size.width as i32;
    let h = size.height as i32;
    let mask_bounds = mask.and_then(SelectionMask::bounds);
    let coords: Vec<(i32, i32)> = surf.tiles().keys().copied().collect();

    for (tx, ty) in coords {
        let mut x0 = (tx * side).max(0);
        let mut y0 = (ty * side).max(0);
        let mut x1 = ((tx + 1) * side).min(w);
        let mut y1 = ((ty + 1) * side).min(h);
        if let Some(mb) = mask_bounds {
            x0 = x0.max(mb.x0);
            y0 = y0.max(mb.y0);
            x1 = x1.min(mb.x1);
            y1 = y1.min(mb.y1);
        }
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let Some(src_tile) = surf.tiles().get(&(tx, ty)) else {
            continue;
        };
        let mask_tile = mask.and_then(|m| m.tiles.get(&(tx, ty)));
        if mask.is_some() && mask_tile.is_none() {
            continue;
        }
        let lx0 = (x0 - tx * side) as usize;
        let lx1 = (x1 - tx * side) as usize;
        let ly0 = (y0 - ty * side) as usize;
        let ly1 = (y1 - ty * side) as usize;
        let dst_tile = out.tile_mut(tx, ty);
        let mut changed = false;

        for ly in ly0..ly1 {
            let row_px = ly * TILE_SIZE;
            for lx in lx0..lx1 {
                let cov = mask_tile.map_or(255u8, |mt| mt[row_px + lx]);
                if cov == 0 {
                    continue;
                }
                let off = (row_px + lx) * 4;
                let src = [src_tile[off], src_tile[off + 1], src_tile[off + 2], src_tile[off + 3]];
                if src[3] == 0 {
                    continue;
                }
                let mapped = op(src);
                let final_px = blend_masked_pixel(src, mapped, cov);
                if final_px != src {
                    dst_tile[off..off + 4].copy_from_slice(&final_px);
                    changed = true;
                }
            }
        }
        if changed {
            out.prune_if_empty(tx, ty);
        }
    }
    out
}

fn blend_masked_pixel(src: [u8; 4], mapped: [u8; 4], cov: u8) -> [u8; 4] {
    if cov == 255 {
        return mapped;
    }
    let a = u16::from(cov);
    let inv = 255 - a;
    [
        ((u16::from(mapped[0]) * a + u16::from(src[0]) * inv + 127) / 255) as u8,
        ((u16::from(mapped[1]) * a + u16::from(src[1]) * inv + 127) / 255) as u8,
        ((u16::from(mapped[2]) * a + u16::from(src[2]) * inv + 127) / 255) as u8,
        ((u16::from(mapped[3]) * a + u16::from(src[3]) * inv + 127) / 255) as u8,
    ]
}

fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Applies Brightness (`-100..=100`) and Contrast (`-100..=100`) using a 256-entry LUT while preserving alpha.
pub fn brightness_contrast(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    brightness: f32,
    contrast: f32,
) -> TiledSurface {
    let b = (brightness.clamp(-100.0, 100.0) / 100.0) * 128.0;
    let c_val = contrast.clamp(-100.0, 100.0) * 2.55;
    let factor = (259.0 * (c_val + 255.0)) / (255.0 * (259.0 - c_val)).max(0.001);
    let mut lut = [0u8; 256];
    for (idx, slot) in lut.iter_mut().enumerate() {
        *slot = clamp_u8(factor * (idx as f32 + b - 128.0) + 128.0);
    }
    map_masked_rgba(surf, size, mask, |px| [lut[px[0] as usize], lut[px[1] as usize], lut[px[2] as usize], px[3]])
}

/// Applies input black/white points (`0..=255`) and midtone gamma (`0.1..=5.0`).
pub fn levels(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    black_in: f32,
    gamma: f32,
    white_in: f32,
) -> TiledSurface {
    let lo = black_in.clamp(0.0, 253.0);
    let hi = white_in.clamp(lo + 2.0, 255.0);
    let span = hi - lo;
    let inv_gamma = 1.0 / gamma.clamp(0.1, 5.0);
    let mut lut = [0u8; 256];
    for (idx, slot) in lut.iter_mut().enumerate() {
        let t = ((idx as f32 - lo) / span).clamp(0.0, 1.0);
        *slot = clamp_u8(t.powf(inv_gamma) * 255.0);
    }
    map_masked_rgba(surf, size, mask, |px| [lut[px[0] as usize], lut[px[1] as usize], lut[px[2] as usize], px[3]])
}

/// Adjusts Hue (`-180..=180 deg`), Saturation (`-100..=100%`), and Lightness (`-100..=100%`).
pub fn hue_saturation(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    hue_deg: f32,
    sat_pct: f32,
    light_pct: f32,
) -> TiledSurface {
    let h_shift = hue_deg.clamp(-180.0, 180.0);
    let s_delta = sat_pct.clamp(-100.0, 100.0) / 100.0;
    let l_delta = light_pct.clamp(-100.0, 100.0) / 100.0;

    map_masked_rgba(surf, size, mask, |px| {
        let (mut h, mut s, mut l) = rgb_to_hsl(px[0], px[1], px[2]);
        h = (h + h_shift).rem_euclid(360.0);
        s = if s_delta >= 0.0 {
            (s + (1.0 - s) * s_delta).clamp(0.0, 1.0)
        } else {
            (s * (1.0 + s_delta)).clamp(0.0, 1.0)
        };
        l = if l_delta >= 0.0 {
            (l + (1.0 - l) * l_delta).clamp(0.0, 1.0)
        } else {
            (l * (1.0 + l_delta)).clamp(0.0, 1.0)
        };
        let [r, g, b] = hsl_to_rgb(h, s, l);
        [r, g, b, px[3]]
    })
}

/// Evaluates Vibrance, Saturation, Temperature & Tint on a single RGBA8 pixel.
#[inline]
pub fn vibrance_pixel(px: [u8; 4], vibrance_pct: f32, sat_pct: f32, temp_pct: f32, tint_pct: f32) -> [u8; 4] {
    let vib = vibrance_pct.clamp(-100.0, 100.0) / 100.0;
    let sat = sat_pct.clamp(-100.0, 100.0) / 100.0;
    let temp = temp_pct.clamp(-100.0, 100.0) / 100.0;
    let tint = tint_pct.clamp(-100.0, 100.0) / 100.0;

    let mut r = f32::from(px[0]) / 255.0;
    let mut g = f32::from(px[1]) / 255.0;
    let mut b = f32::from(px[2]) / 255.0;

    r = (r + temp * 0.14 + tint * 0.06).clamp(0.0, 1.0);
    g = (g - tint * 0.12).clamp(0.0, 1.0);
    b = (b - temp * 0.14 + tint * 0.06).clamp(0.0, 1.0);

    let max = r.max(g).max(b);
    let avg = (r + g + b) / 3.0;
    let cur_sat = max - r.min(g).min(b);
    let amt = vib * (1.0 - cur_sat) * 0.85 + sat;
    r = (r + (r - avg) * amt).clamp(0.0, 1.0);
    g = (g + (g - avg) * amt).clamp(0.0, 1.0);
    b = (b + (b - avg) * amt).clamp(0.0, 1.0);
    [clamp_u8(r * 255.0), clamp_u8(g * 255.0), clamp_u8(b * 255.0), px[3]]
}

/// Adjusts Vibrance (smart saturation protecting skin/already-saturated tones), Saturation,
/// Temperature (cool-blue ↔ warm-amber), and Tint (green ↔ magenta) — PhotoCraft #18836.
pub fn vibrance(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    vibrance_pct: f32,
    sat_pct: f32,
    temp_pct: f32,
    tint_pct: f32,
) -> TiledSurface {
    map_masked_rgba(surf, size, mask, |px| vibrance_pixel(px, vibrance_pct, sat_pct, temp_pct, tint_pct))
}

/// PhotoCraft/Photoshop 8-bit Exposure linear-toe threshold & slope (fitted on Photoshop ramps, #14635).
const EXPOSURE_TOE: f32 = 2.44e-4;
const EXPOSURE_TOE_SLOPE: f32 = 93.4;

/// Builds a 256-entry LUT for Exposure (`-20..=20` EV), Offset (`-0.5..=0.5`), and Gamma (`0.01..=9.99`).
///
/// Ported from PhotoCraft `crates/compose/src/adjust.rs` (pure 2.2 power linearize + linear dark toe).
pub fn exposure_lut(exposure: f32, offset: f32, gamma: f32) -> [u8; 256] {
    let e = exposure.clamp(-20.0, 20.0);
    let off = offset.clamp(-0.5, 0.5);
    let g = gamma.clamp(0.01, 9.99);
    let m = 2.0f32.powf(e);
    let mut lut = [0u8; 256];
    // Preserve identity inputs 1..4 without dark-toe rounding drift.
    if (m - 1.0).abs() < 1e-6 && off.abs() < 1e-6 && (g - 1.0).abs() < 1e-6 {
        for (i, slot) in lut.iter_mut().enumerate() {
            *slot = i as u8;
        }
        return lut;
    }
    let inv_g = 1.0 / g;
    for (i, slot) in lut.iter_mut().enumerate() {
        let v = i as f32 / 255.0;
        let lin = (v.powf(2.2) * m + off).max(0.0);
        let lin = if (g - 1.0).abs() < 1e-6 { lin } else { lin.powf(inv_g) };
        let enc = if lin < EXPOSURE_TOE { lin * EXPOSURE_TOE_SLOPE } else { lin.powf(1.0 / 2.2) };
        *slot = clamp_u8(enc.clamp(0.0, 1.0) * 255.0);
    }
    lut
}

/// Applies Exposure (`-20..=20`), Offset (`-0.5..=0.5`), and Gamma (`0.01..=9.99`) while preserving alpha.
pub fn exposure(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    exposure_ev: f32,
    offset: f32,
    gamma: f32,
) -> TiledSurface {
    let lut = exposure_lut(exposure_ev, offset, gamma);
    map_masked_rgba(surf, size, mask, |px| [lut[px[0] as usize], lut[px[1] as usize], lut[px[2] as usize], px[3]])
}

/// Builds 3x256 RGB LUTs for Color Balance (`shadows`, `midtones`, `highlights` in `-100..=100`, `preserve_luminosity`).
///
/// Ported from PhotoCraft `crates/compose/src/adjust/color.rs` (`BalanceCurve` with cubic Hermite knee).
pub fn color_balance_luts(
    shadows: [f32; 3],
    midtones: [f32; 3],
    highlights: [f32; 3],
    preserve_luminosity: bool,
) -> [[u8; 256]; 3] {
    let tones =
        [shadows, midtones, highlights].map(|t| t.map(|s| if s.is_finite() { s.clamp(-100.0, 100.0) } else { 0.0 }));
    let [sh, md, hi] = tones;
    let max3 = |t: [f32; 3]| t[0].max(t[1]).max(t[2]);
    let min3 = |t: [f32; 3]| t[0].min(t[1]).min(t[2]);
    let mut luts = [[0u8; 256]; 3];
    for (ch, lut) in luts.iter_mut().enumerate() {
        let (black, white, m) = if preserve_luminosity {
            (max3(sh) - sh[ch], hi[ch] - min3(hi), md[ch] - (max3(md) + min3(md)) * 0.5)
        } else {
            ((-sh[ch]).max(0.0), hi[ch].max(0.0), md[ch] + (sh[ch] + hi[ch]) * 0.5)
        };
        let b = black / 255.0;
        let w = 1.0 - white / 255.0;
        let gamma = 2.0f32.powf(m / 100.0);
        let e = 1.0 / gamma.max(0.01);
        let knee = if gamma > 1.0 {
            let s0 = 2.0f32.powf(gamma);
            let u0 = (2.0 * s0.powf(1.0 / (e - 1.0))).min(1.0);
            (!u0.is_nan() && u0 > 0.0).then(|| (u0, s0, u0.powf(e), e * u0.powf(e - 1.0)))
        } else {
            None
        };
        for (i, slot) in lut.iter_mut().enumerate() {
            let v = i as f32 / 255.0;
            let out = if v >= w {
                1.0
            } else if v <= b {
                0.0
            } else {
                let u = (v - b) / (w - b);
                match knee {
                    Some((u0, s0, p, d)) if u < u0 => {
                        let t = u / u0;
                        let (t2, t3) = (t * t, t * t * t);
                        ((t3 - 2.0 * t2 + t) * u0 * s0 + (3.0 * t2 - 2.0 * t3) * p + (t3 - t2) * u0 * d).clamp(0.0, 1.0)
                    }
                    _ => u.powf(e),
                }
            };
            *slot = clamp_u8(out * 255.0);
        }
    }
    luts
}

/// Applies Color Balance (`shadows`, `midtones`, `highlights` in `-100..=100`, `preserve_luminosity`).
pub fn color_balance(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    shadows: [f32; 3],
    midtones: [f32; 3],
    highlights: [f32; 3],
    preserve_luminosity: bool,
) -> TiledSurface {
    let luts = color_balance_luts(shadows, midtones, highlights, preserve_luminosity);
    map_masked_rgba(surf, size, mask, |px| {
        [luts[0][px[0] as usize], luts[1][px[1] as usize], luts[2][px[2] as usize], px[3]]
    })
}

/// Builds a 256-entry LUT for Posterize (`levels` in `2..=255`).
///
/// Ported from PhotoCraft `crates/compose/src/adjust/tone.rs` (`posterize`).
pub fn posterize_lut(levels: u32) -> [u8; 256] {
    let n = levels.clamp(2, 255) as f32;
    let mut lut = [0u8; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let bin = (i as f32 * n / 256.0).floor().min(n - 1.0);
        *slot = (bin * 255.0 / (n - 1.0)).floor().clamp(0.0, 255.0) as u8;
    }
    lut
}

/// Applies Posterize (`levels` in `2..=255`) while preserving alpha.
pub fn posterize(surf: &TiledSurface, size: PixelSize, mask: Option<&SelectionMask>, levels: u32) -> TiledSurface {
    let lut = posterize_lut(levels);
    map_masked_rgba(surf, size, mask, |px| [lut[px[0] as usize], lut[px[1] as usize], lut[px[2] as usize], px[3]])
}

/// Evaluates Threshold (`level` in `1..=255`) on a single RGBA8 pixel.
///
/// Ported from PhotoCraft `crates/compose/src/adjust/channels.rs` (`threshold_white`: `30R + 59G + 11B > 100*level - 50`).
#[inline]
pub fn threshold_pixel(px: [u8; 4], level: u8) -> [u8; 4] {
    let lvl = i32::from(level.max(1));
    let sum = 30 * i32::from(px[0]) + 59 * i32::from(px[1]) + 11 * i32::from(px[2]);
    let v = if sum > 100 * lvl - 50 { 255u8 } else { 0u8 };
    [v, v, v, px[3]]
}

/// Applies Threshold (`level` in `1..=255`) while preserving alpha.
pub fn threshold(surf: &TiledSurface, size: PixelSize, mask: Option<&SelectionMask>, level: u8) -> TiledSurface {
    map_masked_rgba(surf, size, mask, |px| threshold_pixel(px, level))
}

/// Converts RGB channels to Rec. 709 grayscale luminance while preserving alpha.
pub fn desaturate(surf: &TiledSurface, size: PixelSize, mask: Option<&SelectionMask>) -> TiledSurface {
    map_masked_rgba(surf, size, mask, |px| {
        let y = clamp_u8(0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]));
        [y, y, y, px[3]]
    })
}

/// Inverts RGB channels (`255 - c`) while preserving alpha.
pub fn invert(surf: &TiledSurface, size: PixelSize, mask: Option<&SelectionMask>) -> TiledSurface {
    map_masked_rgba(surf, size, mask, |px| [255 - px[0], 255 - px[1], 255 - px[2], px[3]])
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = 0.5 * (max + min);
    let d = max - min;
    if d <= 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if (max - rf).abs() <= 1e-6 {
        ((gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }) * 60.0
    } else if (max - gf).abs() <= 1e-6 {
        ((bf - rf) / d + 2.0) * 60.0
    } else {
        ((rf - gf) / d + 4.0) * 60.0
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    if s <= 1e-6 {
        let y = clamp_u8(l * 255.0);
        return [y, y, y];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hk = h / 360.0;
    let conv = |t_raw: f32| -> u8 {
        let t = t_raw.rem_euclid(1.0);
        let c = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        clamp_u8(c * 255.0)
    };
    [conv(hk + 1.0 / 3.0), conv(hk), conv(hk - 1.0 / 3.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_identity_preserves_all_8bit_levels_and_ev_brightens() {
        let id = exposure_lut(0.0, 0.0, 1.0);
        for (i, &val) in id.iter().enumerate() {
            assert_eq!(val, i as u8, "identity exposure must not drift at {i}");
        }
        let plus1 = exposure_lut(1.0, 0.0, 1.0);
        assert!(plus1[128] > 165 && plus1[128] < 190);
        let minus1 = exposure_lut(-1.0, 0.0, 1.0);
        assert!(minus1[128] > 80 && minus1[128] < 105);
    }

    #[test]
    fn color_balance_identity_and_hermite_knee_behave_smoothly() {
        let id = color_balance_luts([0.0; 3], [0.0; 3], [0.0; 3], true);
        for ch in &id {
            for (i, &val) in ch.iter().enumerate() {
                assert_eq!(val, i as u8);
            }
        }
        let warm = color_balance_luts([0.0; 3], [40.0, 0.0, -40.0], [0.0; 3], true);
        assert!(warm[0][128] > 128);
        assert!(warm[2][128] < 128);
        // Monotonicity across 0..=255.
        for ch in &warm {
            for pair in ch.windows(2) {
                assert!(pair[1] >= pair[0]);
            }
        }
    }

    #[test]
    fn posterize_and_threshold_match_photocraft_boundaries() {
        let p2 = posterize_lut(2);
        assert_eq!(p2[0], 0);
        assert_eq!(p2[127], 0);
        assert_eq!(p2[128], 255);
        assert_eq!(p2[255], 255);

        let p4 = posterize_lut(4);
        assert_eq!(p4[0], 0);
        assert_eq!(p4[64], 85);
        assert_eq!(p4[128], 170);
        assert_eq!(p4[255], 255);

        assert_eq!(threshold_pixel([127, 127, 127, 255], 128), [0, 0, 0, 255]);
        assert_eq!(threshold_pixel([128, 128, 128, 255], 128), [255, 255, 255, 255]);
        // Pure green has higher luma weight (0.59) than pure blue (0.11).
        assert_eq!(threshold_pixel([0, 220, 0, 255], 128), [255, 255, 255, 255]);
        assert_eq!(threshold_pixel([0, 0, 220, 255], 128), [0, 0, 0, 255]);
    }
}
