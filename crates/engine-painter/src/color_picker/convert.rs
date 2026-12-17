//! Color model conversions for the Color Picker (`L2`, zero GUI).
//!
//! All conversions are deterministic sRGB conversions (D65 white). No ICC profile is involved: a
//! document's `ColorMode::Cmyk8` only affects how a command outputs the color, not these values.

use photon_painter_engine_ui::Rgba8;

/// Converts sRGB `Rgba8` to HSB `[hue_deg (0..360), saturation (0..=1), brightness (0..=1)]`.
pub fn rgb_to_hsb(color: Rgba8) -> [f32; 3] {
    let r = f32::from(color.r) / 255.0;
    let g = f32::from(color.g) / 255.0;
    let b = f32::from(color.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let sat = if max > 1e-6 { delta / max } else { 0.0 };
    let hue = if delta <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    [hue.rem_euclid(360.0), sat.clamp(0.0, 1.0), max.clamp(0.0, 1.0)]
}

/// Converts HSB (`hue_deg`, `saturation`, `brightness`) + `alpha` back to sRGB.
pub fn hsb_to_rgb(hue_deg: f32, saturation: f32, brightness: f32, alpha: u8) -> Rgba8 {
    let h = hue_deg.rem_euclid(360.0) / 60.0;
    let s = saturation.clamp(0.0, 1.0);
    let v = brightness.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_u8 = |ch: f32| ((ch + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba8::rgba(to_u8(r1), to_u8(g1), to_u8(b1), alpha)
}

/// Converts sRGB `Rgba8` to naive CMYK inks `[c, m, y, k]`, each in `0..=1`.
pub fn rgb_to_cmyk(color: Rgba8) -> [f32; 4] {
    let r = f32::from(color.r) / 255.0;
    let g = f32::from(color.g) / 255.0;
    let b = f32::from(color.b) / 255.0;
    let k = 1.0 - r.max(g).max(b);
    if k >= 1.0 - 1e-6 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let inv = 1.0 - k;
    [(1.0 - r - k) / inv, (1.0 - g - k) / inv, (1.0 - b - k) / inv, k]
}

/// Converts CMYK inks `[c, m, y, k]` (`0..=1`) + `alpha` back to sRGB.
pub fn cmyk_to_rgb(cmyk: [f32; 4], alpha: u8) -> Rgba8 {
    let c = cmyk[0].clamp(0.0, 1.0);
    let m = cmyk[1].clamp(0.0, 1.0);
    let y = cmyk[2].clamp(0.0, 1.0);
    let k = cmyk[3].clamp(0.0, 1.0);
    let to_u8 = |ch: f32| ((1.0 - ch) * (1.0 - k) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba8::rgba(to_u8(c), to_u8(m), to_u8(y), alpha)
}

fn srgb_to_linear(ch: f64) -> f64 {
    if ch <= 0.040_45 { ch / 12.92 } else { ((ch + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(ch: f64) -> f64 {
    if ch <= 0.003_130_8 { 12.92 * ch } else { 1.055 * ch.powf(1.0 / 2.4) - 0.055 }
}

fn linear_srgb(color: Rgba8) -> [f64; 3] {
    [
        srgb_to_linear(f64::from(color.r) / 255.0),
        srgb_to_linear(f64::from(color.g) / 255.0),
        srgb_to_linear(f64::from(color.b) / 255.0),
    ]
}

fn rgba_from_linear(linear: [f64; 3], alpha: u8) -> Rgba8 {
    let to_u8 = |ch: f64| (linear_to_srgb(ch).clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgba8::rgba(to_u8(linear[0]), to_u8(linear[1]), to_u8(linear[2]), alpha)
}

fn xyz_f(t: f64) -> f64 {
    const DELTA: f64 = 6.0 / 29.0;
    if t > DELTA * DELTA * DELTA { t.cbrt() } else { t / (3.0 * DELTA * DELTA) + 4.0 / 29.0 }
}

fn xyz_f_inv(t: f64) -> f64 {
    const DELTA: f64 = 6.0 / 29.0;
    if t > DELTA { t * t * t } else { 3.0 * DELTA * DELTA * (t - 4.0 / 29.0) }
}

fn linear_to_xyz(linear: [f64; 3]) -> [f64; 3] {
    [
        0.412_456_4 * linear[0] + 0.357_576_1 * linear[1] + 0.180_437_5 * linear[2],
        0.212_672_9 * linear[0] + 0.715_152_2 * linear[1] + 0.072_175_0 * linear[2],
        0.019_333_9 * linear[0] + 0.119_192_0 * linear[1] + 0.950_304_1 * linear[2],
    ]
}

fn xyz_to_linear(xyz: [f64; 3]) -> [f64; 3] {
    [
        3.240_454_2 * xyz[0] - 1.537_138_5 * xyz[1] - 0.498_531_4 * xyz[2],
        -0.969_266_0 * xyz[0] + 1.876_010_8 * xyz[1] + 0.041_556_0 * xyz[2],
        0.055_643_4 * xyz[0] - 0.204_025_9 * xyz[1] + 1.057_225_2 * xyz[2],
    ]
}

/// Converts sRGB `Rgba8` to CIE Lab `[L (0..100), a, b]`.
pub fn rgb_to_lab(color: Rgba8) -> [f32; 3] {
    const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];
    let xyz = linear_to_xyz(linear_srgb(color));
    let fx = xyz_f(xyz[0] / WHITE[0]);
    let fy = xyz_f(xyz[1] / WHITE[1]);
    let fz = xyz_f(xyz[2] / WHITE[2]);
    [(116.0 * fy - 16.0) as f32, (500.0 * (fx - fy)) as f32, (200.0 * (fy - fz)) as f32]
}

/// Converts CIE Lab `[L, a, b]` + `alpha` back to sRGB (clamped).
pub fn lab_to_rgb(lab: [f32; 3], alpha: u8) -> Rgba8 {
    const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];
    let fy = (f64::from(lab[0]) + 16.0) / 116.0;
    let fx = fy + f64::from(lab[1]) / 500.0;
    let fz = fy - f64::from(lab[2]) / 200.0;
    let xyz = [WHITE[0] * xyz_f_inv(fx), WHITE[1] * xyz_f_inv(fy), WHITE[2] * xyz_f_inv(fz)];
    rgba_from_linear(xyz_to_linear(xyz), alpha)
}

fn linear_to_oklab(linear: [f64; 3]) -> [f64; 3] {
    let l = 0.412_221_470_8 * linear[0] + 0.536_332_536_3 * linear[1] + 0.051_445_992_9 * linear[2];
    let m = 0.211_903_498_2 * linear[0] + 0.680_699_545_1 * linear[1] + 0.107_396_956_6 * linear[2];
    let s = 0.088_302_461_9 * linear[0] + 0.281_718_837_6 * linear[1] + 0.629_978_700_5 * linear[2];
    let (l_, m_, s_) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_,
        1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_,
        0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_,
    ]
}

fn oklab_to_linear(lab: [f64; 3]) -> [f64; 3] {
    let l_ = lab[0] + 0.396_337_777_4 * lab[1] + 0.215_803_757_3 * lab[2];
    let m_ = lab[0] - 0.105_561_345_8 * lab[1] - 0.063_854_172_8 * lab[2];
    let s_ = lab[0] - 0.089_484_177_5 * lab[1] - 1.291_485_548_0 * lab[2];
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s,
    ]
}

/// Converts sRGB `Rgba8` to OKLCH `[L (0..1), C, hue_deg (0..360)]`.
pub fn rgb_to_oklch(color: Rgba8) -> [f32; 3] {
    let lab = linear_to_oklab(linear_srgb(color));
    let chroma = lab[1].hypot(lab[2]);
    let hue = lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0);
    [lab[0] as f32, chroma as f32, hue as f32]
}

/// Converts OKLCH `[L, C, hue_deg]` + `alpha` back to sRGB (clamped).
pub fn oklch_to_rgb(lch: [f32; 3], alpha: u8) -> Rgba8 {
    let hue = f64::from(lch[2]).to_radians();
    let chroma = f64::from(lch[1]);
    let lab = [f64::from(lch[0]), chroma * hue.cos(), chroma * hue.sin()];
    rgba_from_linear(oklab_to_linear(lab), alpha)
}

/// Whether `linear` lies inside the sRGB gamut before clamping.
pub(crate) fn linear_in_gamut(linear: [f64; 3]) -> bool {
    const EPS: f64 = 1e-4;
    linear.iter().all(|ch| (-EPS..=1.0 + EPS).contains(ch))
}

/// Linear sRGB of OKLCH values without clamping (used for gamut warnings).
pub(crate) fn oklch_linear(lch: [f32; 3]) -> [f64; 3] {
    let hue = f64::from(lch[2]).to_radians();
    let chroma = f64::from(lch[1]);
    oklab_to_linear([f64::from(lch[0]), chroma * hue.cos(), chroma * hue.sin()])
}

/// Linear sRGB of Lab values without clamping (used for gamut warnings).
pub(crate) fn lab_linear(lab: [f32; 3]) -> [f64; 3] {
    const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];
    let fy = (f64::from(lab[0]) + 16.0) / 116.0;
    let fx = fy + f64::from(lab[1]) / 500.0;
    let fz = fy - f64::from(lab[2]) / 200.0;
    let xyz = [WHITE[0] * xyz_f_inv(fx), WHITE[1] * xyz_f_inv(fy), WHITE[2] * xyz_f_inv(fz)];
    xyz_to_linear(xyz)
}
