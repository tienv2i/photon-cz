//! Layer blend modes and W3C / Photoshop pixel compositing math (`L2`, zero GUI).

use serde::{Deserialize, Serialize};

/// Layer blend mode matching W3C Compositing / Photoshop / OpenRaster formulas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Dissolve,
    PassThrough,
    Darken,
    Multiply,
    ColorBurn,
    LinearBurn,
    DarkerColor,
    Lighten,
    Screen,
    ColorDodge,
    LinearDodge,
    LighterColor,
    Overlay,
    SoftLight,
    HardLight,
    VividLight,
    LinearLight,
    PinLight,
    HardMix,
    Difference,
    Exclusion,
    Subtract,
    Divide,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    /// All selectable blend modes exposed cleanly in layer menus and CLI.
    pub fn all() -> &'static [BlendMode] {
        &[
            Self::Normal,
            Self::Dissolve,
            Self::Darken,
            Self::Multiply,
            Self::ColorBurn,
            Self::LinearBurn,
            Self::DarkerColor,
            Self::Lighten,
            Self::Screen,
            Self::ColorDodge,
            Self::LinearDodge,
            Self::LighterColor,
            Self::Overlay,
            Self::SoftLight,
            Self::HardLight,
            Self::VividLight,
            Self::LinearLight,
            Self::PinLight,
            Self::HardMix,
            Self::Difference,
            Self::Exclusion,
            Self::Subtract,
            Self::Divide,
            Self::Hue,
            Self::Saturation,
            Self::Color,
            Self::Luminosity,
        ]
    }

    /// Stable CLI / OpenRaster / JSON identifier key.
    pub fn key(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Dissolve => "dissolve",
            Self::PassThrough => "pass_through",
            Self::Darken => "darken",
            Self::Multiply => "multiply",
            Self::ColorBurn => "color_burn",
            Self::LinearBurn => "linear_burn",
            Self::DarkerColor => "darker_color",
            Self::Lighten => "lighten",
            Self::Screen => "screen",
            Self::ColorDodge => "color_dodge",
            Self::LinearDodge => "linear_dodge",
            Self::LighterColor => "lighter_color",
            Self::Overlay => "overlay",
            Self::SoftLight => "soft_light",
            Self::HardLight => "hard_light",
            Self::VividLight => "vivid_light",
            Self::LinearLight => "linear_light",
            Self::PinLight => "pin_light",
            Self::HardMix => "hard_mix",
            Self::Difference => "difference",
            Self::Exclusion => "exclusion",
            Self::Subtract => "subtract",
            Self::Divide => "divide",
            Self::Hue => "hue",
            Self::Saturation => "saturation",
            Self::Color => "color",
            Self::Luminosity => "luminosity",
        }
    }

    /// Parse blend mode from CLI/OpenRaster/display label case-insensitively.
    pub fn parse(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        match norm.as_str() {
            "normal" | "src_over" => Some(Self::Normal),
            "dissolve" => Some(Self::Dissolve),
            "pass_through" | "passthrough" => Some(Self::PassThrough),
            "darken" => Some(Self::Darken),
            "multiply" => Some(Self::Multiply),
            "color_burn" | "burn" => Some(Self::ColorBurn),
            "linear_burn" => Some(Self::LinearBurn),
            "darker_color" => Some(Self::DarkerColor),
            "lighten" => Some(Self::Lighten),
            "screen" => Some(Self::Screen),
            "color_dodge" | "dodge" => Some(Self::ColorDodge),
            "linear_dodge" | "add" => Some(Self::LinearDodge),
            "lighter_color" => Some(Self::LighterColor),
            "overlay" => Some(Self::Overlay),
            "soft_light" | "soft_light_svg" => Some(Self::SoftLight),
            "hard_light" => Some(Self::HardLight),
            "vivid_light" => Some(Self::VividLight),
            "linear_light" => Some(Self::LinearLight),
            "pin_light" => Some(Self::PinLight),
            "hard_mix" | "hard_mix_photoshop" => Some(Self::HardMix),
            "difference" | "diff" => Some(Self::Difference),
            "exclusion" => Some(Self::Exclusion),
            "subtract" => Some(Self::Subtract),
            "divide" => Some(Self::Divide),
            "hue" => Some(Self::Hue),
            "saturation" => Some(Self::Saturation),
            "color" => Some(Self::Color),
            "luminosity" | "luminize" => Some(Self::Luminosity),
            _ => None,
        }
    }

    /// Human-readable menu/panel label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Dissolve => "Dissolve",
            Self::PassThrough => "Pass Through",
            Self::Darken => "Darken",
            Self::Multiply => "Multiply",
            Self::ColorBurn => "Color Burn",
            Self::LinearBurn => "Linear Burn",
            Self::DarkerColor => "Darker Color",
            Self::Lighten => "Lighten",
            Self::Screen => "Screen",
            Self::ColorDodge => "Color Dodge",
            Self::LinearDodge => "Linear Dodge (Add)",
            Self::LighterColor => "Lighter Color",
            Self::Overlay => "Overlay",
            Self::SoftLight => "Soft Light",
            Self::HardLight => "Hard Light",
            Self::VividLight => "Vivid Light",
            Self::LinearLight => "Linear Light",
            Self::PinLight => "Pin Light",
            Self::HardMix => "Hard Mix",
            Self::Difference => "Difference",
            Self::Exclusion => "Exclusion",
            Self::Subtract => "Subtract",
            Self::Divide => "Divide",
            Self::Hue => "Hue",
            Self::Saturation => "Saturation",
            Self::Color => "Color",
            Self::Luminosity => "Luminosity",
        }
    }

    /// i18n catalog key for localized blend mode labels (`En` / `Vi`).
    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Normal => "painter.blend.normal",
            Self::Dissolve => "painter.blend.dissolve",
            Self::PassThrough => "painter.blend.pass_through",
            Self::Darken => "painter.blend.darken",
            Self::Multiply => "painter.blend.multiply",
            Self::ColorBurn => "painter.blend.color_burn",
            Self::LinearBurn => "painter.blend.linear_burn",
            Self::DarkerColor => "painter.blend.darker_color",
            Self::Lighten => "painter.blend.lighten",
            Self::Screen => "painter.blend.screen",
            Self::ColorDodge => "painter.blend.color_dodge",
            Self::LinearDodge => "painter.blend.linear_dodge",
            Self::LighterColor => "painter.blend.lighter_color",
            Self::Overlay => "painter.blend.overlay",
            Self::SoftLight => "painter.blend.soft_light",
            Self::HardLight => "painter.blend.hard_light",
            Self::VividLight => "painter.blend.vivid_light",
            Self::LinearLight => "painter.blend.linear_light",
            Self::PinLight => "painter.blend.pin_light",
            Self::HardMix => "painter.blend.hard_mix",
            Self::Difference => "painter.blend.difference",
            Self::Exclusion => "painter.blend.exclusion",
            Self::Subtract => "painter.blend.subtract",
            Self::Divide => "painter.blend.divide",
            Self::Hue => "painter.blend.hue",
            Self::Saturation => "painter.blend.saturation",
            Self::Color => "painter.blend.color",
            Self::Luminosity => "painter.blend.luminosity",
        }
    }
}

/// Converts 8-bit straight RGBA pixel into normalized `[0.0, 1.0]` floats.
#[inline]
pub fn rgba8_to_f32(px: [u8; 4]) -> [f32; 4] {
    [f32::from(px[0]) / 255.0, f32::from(px[1]) / 255.0, f32::from(px[2]) / 255.0, f32::from(px[3]) / 255.0]
}

/// Converts normalized straight RGBA floats into clamped 8-bit pixels.
#[inline]
pub fn f32_to_rgba8(px: [f32; 4]) -> [u8; 4] {
    [
        (px[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (px[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (px[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (px[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
    ]
}

/// Separable blend channel function `B(cb, cs)` for normalized inputs in `[0.0, 1.0]`.
#[inline]
pub fn blend_channel(mode: BlendMode, cb: f32, cs: f32) -> f32 {
    match mode {
        BlendMode::Normal | BlendMode::Dissolve | BlendMode::PassThrough => cs,
        BlendMode::Darken => cb.min(cs),
        BlendMode::Multiply => cb * cs,
        BlendMode::ColorBurn => color_burn(cb, cs),
        BlendMode::LinearBurn => (cb + cs - 1.0).max(0.0),
        BlendMode::Lighten => cb.max(cs),
        BlendMode::Screen => cb + cs - cb * cs,
        BlendMode::ColorDodge => color_dodge(cb, cs),
        BlendMode::LinearDodge => (cb + cs).min(1.0),
        BlendMode::Overlay => hard_light(cs, cb),
        BlendMode::SoftLight => soft_light_ps(cb, cs),
        BlendMode::HardLight => hard_light(cb, cs),
        BlendMode::VividLight => vivid_light_hard_mix(cb, cs),
        BlendMode::LinearLight => (cb + 2.0 * cs - 1.0).clamp(0.0, 1.0),
        BlendMode::PinLight => {
            if cs <= 0.5 {
                cb.min(2.0 * cs)
            } else {
                cb.max(2.0 * cs - 1.0)
            }
        }
        BlendMode::HardMix => {
            if vivid_light_hard_mix(cb, cs) >= 0.5 - 1e-6 {
                1.0
            } else {
                0.0
            }
        }
        BlendMode::Difference => (cb - cs).abs(),
        BlendMode::Exclusion => cb + cs - 2.0 * cb * cs,
        BlendMode::Subtract => (cb - cs).max(0.0),
        BlendMode::Divide => {
            if cs <= 0.0 {
                if cb <= 0.0 { 0.0 } else { 1.0 }
            } else {
                (cb / cs).min(1.0)
            }
        }
        BlendMode::DarkerColor
        | BlendMode::LighterColor
        | BlendMode::Hue
        | BlendMode::Saturation
        | BlendMode::Color
        | BlendMode::Luminosity => cs,
    }
}

#[inline]
fn color_burn(cb: f32, cs: f32) -> f32 {
    if cb >= 1.0 {
        1.0
    } else if cs <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - cb) / cs).min(1.0)
    }
}

#[inline]
fn color_dodge(cb: f32, cs: f32) -> f32 {
    if cb <= 0.0 {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else {
        (cb / (1.0 - cs)).min(1.0)
    }
}

#[inline]
fn hard_light(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        cb * 2.0 * cs
    } else {
        let s = 2.0 * cs - 1.0;
        cb + s - cb * s
    }
}

#[inline]
fn soft_light_ps(cb: f32, cs: f32) -> f32 {
    if cs <= 0.5 {
        2.0 * cb * cs + cb * cb * (1.0 - 2.0 * cs)
    } else {
        let b = cb.max(0.0);
        let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
        2.0 * cb * (1.0 - cs) + d * (2.0 * cs - 1.0)
    }
}

#[inline]
fn vivid_light_hard_mix(cb: f32, cs: f32) -> f32 {
    const EDGE: f32 = 1e-4;
    if cs <= 0.5 {
        if cb >= 1.0 - EDGE {
            1.0
        } else if cs <= 0.0 {
            0.0
        } else {
            1.0 - ((1.0 - cb) / (2.0 * cs)).min(1.0)
        }
    } else if cb <= EDGE {
        0.0
    } else if cs >= 1.0 {
        1.0
    } else {
        (cb / (2.0 * (1.0 - cs))).min(1.0)
    }
}

#[inline]
fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn clip_color(c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut out = c;
    if n < 0.0 {
        let d = l - n;
        for v in &mut out {
            *v = if l > 0.0 && d > 0.0 { l + (*v - l) * l / d } else { l };
        }
    }
    if x > 1.0 {
        let d = x - l;
        for v in &mut out {
            *v = if l < 1.0 && d > 0.0 { l + (*v - l) * (1.0 - l) / d } else { l };
        }
    }
    out
}

#[inline]
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

#[inline]
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&a, &b| c[a].total_cmp(&c[b]));
    let (imin, imid, imax) = (idx[0], idx[1], idx[2]);
    let mut out = [0.0f32; 3];
    if c[imax] > c[imin] {
        out[imid] = (c[imid] - c[imin]) * s / (c[imax] - c[imin]);
        out[imax] = s;
    }
    out
}

/// The 8-bit pixel nearest `c`.
#[inline]
fn nearest_bytes(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0)
}

/// [`lum`] of `c` rounded to a whole 8-bit level `0..=255`; a half level rounds down
/// (PhotoCraft #17533 / #24420).
#[inline]
fn level_lum(c: [f32; 3]) -> u32 {
    let [r, g, b] = c.map(|v| f64::from(v.clamp(0.0, 1.0)) * 255.0);
    let sixteenths = ((30.0 * r + 59.0 * g + 11.0 * b) * 16.0 + 0.5).floor() as u32;
    (sixteenths + 50 * 16 - 1) / (100 * 16)
}

/// Full RGB blend including W3C non-separable HSL and 8-bit color-comparison modes.
#[inline]
pub fn blend_rgb(mode: BlendMode, cb: [f32; 3], cs: [f32; 3]) -> [f32; 3] {
    match mode {
        BlendMode::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        BlendMode::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        BlendMode::Color => set_lum(cs, lum(cb)),
        BlendMode::Luminosity => set_lum(cb, lum(cs)),
        BlendMode::DarkerColor => {
            if level_lum(nearest_bytes(cs)) < level_lum(cb) {
                cs
            } else {
                cb
            }
        }
        BlendMode::LighterColor => {
            if level_lum(nearest_bytes(cs)) > level_lum(cb) {
                cs
            } else {
                cb
            }
        }
        m => [blend_channel(m, cb[0], cs[0]), blend_channel(m, cb[1], cs[1]), blend_channel(m, cb[2], cs[2])],
    }
}

/// Deterministic pixel threshold coverage for [`BlendMode::Dissolve`].
#[inline]
fn dissolve_keep(x: u32, y: u32, alpha: f32) -> bool {
    if alpha >= 1.0 {
        return true;
    }
    if alpha <= 0.0 {
        return false;
    }
    let mut h = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 16;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    let unit = (h & 0xFFFF) as f32 / 65536.0;
    unit < alpha
}

/// Composites a straight-alpha `source` over straight-alpha `backdrop` using W3C Porter-Duff + blend math.
#[inline]
pub fn composite_pixel(
    mode: BlendMode,
    backdrop: [f32; 4],
    source: [f32; 4],
    opacity: f32,
    x: u32,
    y: u32,
) -> [f32; 4] {
    let as_ = if mode == BlendMode::Dissolve {
        if dissolve_keep(x, y, source[3] * opacity) { 1.0 } else { 0.0 }
    } else {
        (source[3] * opacity).clamp(0.0, 1.0)
    };
    if as_ <= 0.0 {
        return backdrop;
    }
    let ab = backdrop[3].clamp(0.0, 1.0);
    if ab <= 0.0 && as_ >= 1.0 {
        return [source[0], source[1], source[2], 1.0];
    }
    let cb = [backdrop[0], backdrop[1], backdrop[2]];
    let cs = [source[0], source[1], source[2]];
    let b = blend_rgb(mode, cb, cs);
    let ao = as_ + ab * (1.0 - as_);
    if ao <= 0.0 {
        return [0.0; 4];
    }
    let mut out = [0.0f32; 4];
    for i in 0..3 {
        let premul = (1.0 - as_) * ab * cb[i] + (1.0 - ab) * as_ * cs[i] + as_ * ab * b[i];
        out[i] = (premul / ao).clamp(0.0, 1.0);
    }
    out[3] = ao.clamp(0.0, 1.0);
    out
}

#[cfg(test)]
mod tests {
    use super::{BlendMode, blend_rgb, composite_pixel};

    #[test]
    fn multiply_screen_difference_match_w3c() {
        let cb = [0.5, 0.25, 1.0];
        let cs = [0.5, 0.8, 0.2];
        let mul = blend_rgb(BlendMode::Multiply, cb, cs);
        assert!((mul[0] - 0.25).abs() < 1e-5);
        assert!((mul[1] - 0.20).abs() < 1e-5);

        let scr = blend_rgb(BlendMode::Screen, [0.5, 0.5, 0.5], [0.5, 0.5, 0.5]);
        assert!((scr[0] - 0.75).abs() < 1e-5);

        let diff = blend_rgb(BlendMode::Difference, [0.2, 0.8, 0.5], [0.7, 0.3, 0.5]);
        assert!((diff[0] - 0.5).abs() < 1e-5);
        assert!((diff[1] - 0.5).abs() < 1e-5);
        assert!((diff[2] - 0.0).abs() < 1e-5);
    }

    #[test]
    fn nonseparable_luminosity_keeps_hue_of_backdrop() {
        let cb = [0.8, 0.2, 0.2];
        let cs = [0.1, 0.1, 0.1];
        let out = blend_rgb(BlendMode::Luminosity, cb, cs);
        assert!(out[0] > out[1] && out[0] > out[2]);
        let lum = 0.3 * out[0] + 0.59 * out[1] + 0.11 * out[2];
        assert!((lum - 0.1).abs() < 1e-3);
    }

    #[test]
    fn darker_and_lighter_color_keep_base_on_8bit_luminance_ties() {
        // Two distinct colors with the same rounded 8-bit luminance level (128).
        let cb = [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0];
        let cs = [129.0 / 255.0, 127.0 / 255.0, 128.0 / 255.0]; // lum = 127.71 -> rounds to 128
        assert_eq!(blend_rgb(BlendMode::DarkerColor, cb, cs), cb);
        assert_eq!(blend_rgb(BlendMode::LighterColor, cb, cs), cb);

        let darker = [100.0 / 255.0, 100.0 / 255.0, 100.0 / 255.0];
        let lighter = [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0];
        assert_eq!(blend_rgb(BlendMode::DarkerColor, cb, darker), darker);
        assert_eq!(blend_rgb(BlendMode::LighterColor, cb, lighter), lighter);
    }

    #[test]
    fn composite_half_opacity_over_white() {
        let out = composite_pixel(BlendMode::Normal, [1.0, 1.0, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0], 0.5, 0, 0);
        assert!((out[0] - 0.5).abs() < 1e-5);
        assert!((out[3] - 1.0).abs() < 1e-5);
    }
}
