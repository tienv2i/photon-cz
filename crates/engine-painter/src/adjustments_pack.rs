//! Remaining Tier 1 Color & Tone Adjustments (`L2`, zero GUI, `unsafe_code = "forbid"`):
//! `Black & White` (6-color weights + tint), `Photo Filter`, `Gradient Map`,
//! `Channel Mixer`, and `Shadows / Highlights`.

use crate::filters_pack::apply_region_filter;
use crate::geom::PixelSize;
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

/// Six-color channel weights (`-200..=300`%) for Photoshop / PhotoCraft `Black & White`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlackWhiteParams {
    pub reds: f32,
    pub yellows: f32,
    pub greens: f32,
    pub cyans: f32,
    pub blues: f32,
    pub magentas: f32,
    pub tint_enabled: bool,
    pub tint_color: [u8; 3],
}

impl Default for BlackWhiteParams {
    fn default() -> Self {
        Self {
            reds: 40.0,
            yellows: 60.0,
            greens: 40.0,
            cyans: 60.0,
            blues: 20.0,
            magentas: 80.0,
            tint_enabled: false,
            tint_color: [225, 200, 160],
        }
    }
}

/// Evaluates Photoshop 6-color `Black & White` on one straight-RGBA8 pixel.
#[inline]
pub fn black_and_white_pixel(px: [u8; 4], p: BlackWhiteParams) -> [u8; 4] {
    if px[3] == 0 {
        return px;
    }
    let r = f32::from(px[0]) / 255.0;
    let g = f32::from(px[1]) / 255.0;
    let b = f32::from(px[2]) / 255.0;

    let wr = p.reds / 100.0;
    let wy = p.yellows / 100.0;
    let wg = p.greens / 100.0;
    let wc = p.cyans / 100.0;
    let wb = p.blues / 100.0;
    let wm = p.magentas / 100.0;

    let (c_max, c_mid, c_min, w_pri, w_sec) = if r >= g && g >= b {
        (r, g, b, wr, wy)
    } else if r >= b && b >= g {
        (r, b, g, wr, wm)
    } else if g >= r && r >= b {
        (g, r, b, wg, wy)
    } else if g >= b && b >= r {
        (g, b, r, wg, wc)
    } else if b >= r && r >= g {
        (b, r, g, wb, wm)
    } else {
        (b, g, r, wb, wc)
    };

    let gray = (c_min + (c_mid - c_min) * w_sec + (c_max - c_mid) * w_pri).clamp(0.0, 1.0);
    if p.tint_enabled {
        let tr = f32::from(p.tint_color[0]) / 255.0;
        let tg = f32::from(p.tint_color[1]) / 255.0;
        let tb = f32::from(p.tint_color[2]) / 255.0;
        // Soft tint blend preserving tonal brightness.
        let blend = 0.35;
        let out_r = (gray * (1.0 - blend) + (gray * tr * 1.15).min(1.0) * blend).clamp(0.0, 1.0);
        let out_g = (gray * (1.0 - blend) + (gray * tg * 1.15).min(1.0) * blend).clamp(0.0, 1.0);
        let out_b = (gray * (1.0 - blend) + (gray * tb * 1.15).min(1.0) * blend).clamp(0.0, 1.0);
        [(out_r * 255.0).round() as u8, (out_g * 255.0).round() as u8, (out_b * 255.0).round() as u8, px[3]]
    } else {
        let g8 = (gray * 255.0).round().clamp(0.0, 255.0) as u8;
        [g8, g8, g8, px[3]]
    }
}

pub fn black_and_white(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    params: BlackWhiteParams,
) -> TiledSurface {
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let off = i * 4;
            let px = black_and_white_pixel([src[off], src[off + 1], src[off + 2], src[off + 3]], params);
            dst[off..off + 4].copy_from_slice(&px);
        }
        dst
    })
}

/// Evaluates `Photo Filter` (color tint + density `0..=100`% + optional luminosity preservation).
#[inline]
pub fn photo_filter_pixel(px: [u8; 4], color: [u8; 3], density_pct: f32, preserve_luma: bool) -> [u8; 4] {
    if px[3] == 0 {
        return px;
    }
    let d = (density_pct / 100.0).clamp(0.0, 1.0);
    let r = f32::from(px[0]) / 255.0;
    let g = f32::from(px[1]) / 255.0;
    let b = f32::from(px[2]) / 255.0;
    let fr = f32::from(color[0]) / 255.0;
    let fg = f32::from(color[1]) / 255.0;
    let fb = f32::from(color[2]) / 255.0;

    let mut nr = r * (1.0 - d) + (r * fr) * d;
    let mut ng = g * (1.0 - d) + (g * fg) * d;
    let mut nb = b * (1.0 - d) + (b * fb) * d;

    if preserve_luma {
        let orig_l = 0.299 * r + 0.587 * g + 0.114 * b;
        let new_l = 0.299 * nr + 0.587 * ng + 0.114 * nb;
        if new_l > 1e-5 {
            let scale = orig_l / new_l;
            nr *= scale;
            ng *= scale;
            nb *= scale;
        }
    }
    [
        (nr * 255.0).round().clamp(0.0, 255.0) as u8,
        (ng * 255.0).round().clamp(0.0, 255.0) as u8,
        (nb * 255.0).round().clamp(0.0, 255.0) as u8,
        px[3],
    ]
}

pub fn photo_filter(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    color: [u8; 3],
    density_pct: f32,
    preserve_luma: bool,
) -> TiledSurface {
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let off = i * 4;
            let px = photo_filter_pixel(
                [src[off], src[off + 1], src[off + 2], src[off + 3]],
                color,
                density_pct,
                preserve_luma,
            );
            dst[off..off + 4].copy_from_slice(&px);
        }
        dst
    })
}

/// Evaluates `Gradient Map` mapping pixel luminance linearly from `shadow` to `highlight` (optionally reversed).
#[inline]
pub fn gradient_map_pixel(px: [u8; 4], shadow: [u8; 3], highlight: [u8; 3], reverse: bool) -> [u8; 4] {
    if px[3] == 0 {
        return px;
    }
    let luma = (0.299 * f32::from(px[0]) + 0.587 * f32::from(px[1]) + 0.114 * f32::from(px[2])) / 255.0;
    let t = if reverse { 1.0 - luma } else { luma }.clamp(0.0, 1.0);
    [
        (f32::from(shadow[0]) * (1.0 - t) + f32::from(highlight[0]) * t).round().clamp(0.0, 255.0) as u8,
        (f32::from(shadow[1]) * (1.0 - t) + f32::from(highlight[1]) * t).round().clamp(0.0, 255.0) as u8,
        (f32::from(shadow[2]) * (1.0 - t) + f32::from(highlight[2]) * t).round().clamp(0.0, 255.0) as u8,
        px[3],
    ]
}

pub fn gradient_map(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    shadow: [u8; 3],
    highlight: [u8; 3],
    reverse: bool,
) -> TiledSurface {
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let off = i * 4;
            let px =
                gradient_map_pixel([src[off], src[off + 1], src[off + 2], src[off + 3]], shadow, highlight, reverse);
            dst[off..off + 4].copy_from_slice(&px);
        }
        dst
    })
}

/// 3x3 + constant Channel Mixer parameters (percent `-200..=200`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelMixerParams {
    pub red: [f32; 4],
    pub green: [f32; 4],
    pub blue: [f32; 4],
    pub monochrome: bool,
}

impl Default for ChannelMixerParams {
    fn default() -> Self {
        Self {
            red: [100.0, 0.0, 0.0, 0.0],
            green: [0.0, 100.0, 0.0, 0.0],
            blue: [0.0, 0.0, 100.0, 0.0],
            monochrome: false,
        }
    }
}

#[inline]
pub fn channel_mixer_pixel(px: [u8; 4], p: ChannelMixerParams) -> [u8; 4] {
    if px[3] == 0 {
        return px;
    }
    let r = f32::from(px[0]) / 255.0;
    let g = f32::from(px[1]) / 255.0;
    let b = f32::from(px[2]) / 255.0;
    let eval = |c: [f32; 4]| -> u8 {
        let v = (c[0] * r + c[1] * g + c[2] * b + c[3]) / 100.0;
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    };
    let out_r = eval(p.red);
    if p.monochrome { [out_r, out_r, out_r, px[3]] } else { [out_r, eval(p.green), eval(p.blue), px[3]] }
}

pub fn channel_mixer(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    params: ChannelMixerParams,
) -> TiledSurface {
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let off = i * 4;
            let px = channel_mixer_pixel([src[off], src[off + 1], src[off + 2], src[off + 3]], params);
            dst[off..off + 4].copy_from_slice(&px);
        }
        dst
    })
}

/// Evaluates `Shadows / Highlights` tonal recovery (`shadows_pct` `0..=100`, `highlights_pct` `0..=100`).
#[inline]
pub fn shadows_highlights_pixel(px: [u8; 4], shadows_pct: f32, highlights_pct: f32) -> [u8; 4] {
    if px[3] == 0 {
        return px;
    }
    let sh = (shadows_pct / 100.0).clamp(0.0, 1.0);
    let hi = (highlights_pct / 100.0).clamp(0.0, 1.0);
    let r = f32::from(px[0]) / 255.0;
    let g = f32::from(px[1]) / 255.0;
    let b = f32::from(px[2]) / 255.0;
    let luma = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);

    let shadow_lift = sh * (1.0 - luma) * (1.0 - luma) * 0.55;
    let highlight_pull = hi * luma * luma * 0.55;
    let delta = shadow_lift - highlight_pull;
    [
        ((r + delta) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + delta) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + delta) * 255.0).round().clamp(0.0, 255.0) as u8,
        px[3],
    ]
}

pub fn shadows_highlights(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    shadows_pct: f32,
    highlights_pct: f32,
) -> TiledSurface {
    apply_region_filter(base, size, mask, |w, h, src| {
        let mut dst = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let off = i * 4;
            let px = shadows_highlights_pixel(
                [src[off], src[off + 1], src[off + 2], src[off + 3]],
                shadows_pct,
                highlights_pct,
            );
            dst[off..off + 4].copy_from_slice(&px);
        }
        dst
    })
}
