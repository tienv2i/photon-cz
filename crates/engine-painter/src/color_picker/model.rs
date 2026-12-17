//! Color model values, web-safe snapping and gamut warnings for the Color Picker (`L2`).
//!
//! Values are stored in the same units the picker fields display: HSB `H 0..360`, `S/B 0..100`,
//! RGB `0..255`, CMYK inks `0..100` percent, Lab `L 0..100`, `a/b -128..127`, OKLCH `L 0..100`
//! percent, `C 0..1` absolute chroma and `H 0..360`. Conversions are deterministic sRGB (D65)
//! transforms with no ICC profile; document `ColorMode::Cmyk8` only affects command output.

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use super::convert;

/// Maximum number of recently used colors remembered at app level (newest first).
pub const MAX_RECENT_COLORS: usize = 15;

const HSB_BOUNDS: [(f32, f32); 3] = [(0.0, 360.0), (0.0, 100.0), (0.0, 100.0)];
const RGB_BOUNDS: [(f32, f32); 3] = [(0.0, 255.0), (0.0, 255.0), (0.0, 255.0)];
const CMYK_BOUNDS: [(f32, f32); 4] = [(0.0, 100.0), (0.0, 100.0), (0.0, 100.0), (0.0, 100.0)];
const LAB_BOUNDS: [(f32, f32); 3] = [(0.0, 100.0), (-128.0, 127.0), (-128.0, 127.0)];
const OKLCH_BOUNDS: [(f32, f32); 3] = [(0.0, 100.0), (0.0, 1.0), (0.0, 360.0)];

const HSB_KEYS: [&str; 3] = ["painter.colorPicker.hsb.h", "painter.colorPicker.hsb.s", "painter.colorPicker.hsb.b"];
const RGB_KEYS: [&str; 3] = ["painter.colorPicker.rgb.r", "painter.colorPicker.rgb.g", "painter.colorPicker.rgb.b"];
const CMYK_KEYS: [&str; 4] = [
    "painter.colorPicker.cmyk.c",
    "painter.colorPicker.cmyk.m",
    "painter.colorPicker.cmyk.y",
    "painter.colorPicker.cmyk.k",
];
const LAB_KEYS: [&str; 3] = ["painter.colorPicker.lab.l", "painter.colorPicker.lab.a", "painter.colorPicker.lab.b"];
const OKLCH_KEYS: [&str; 3] =
    ["painter.colorPicker.oklch.l", "painter.colorPicker.oklch.c", "painter.colorPicker.oklch.h"];

/// Native model selected in the full Color Picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorModelId {
    Hsb,
    Rgb,
    Cmyk,
    Lab,
    Oklch,
}

impl ColorModelId {
    pub const ALL: [Self; 5] = [Self::Hsb, Self::Rgb, Self::Cmyk, Self::Lab, Self::Oklch];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hsb => "hsb",
            Self::Rgb => "rgb",
            Self::Cmyk => "cmyk",
            Self::Lab => "lab",
            Self::Oklch => "oklch",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == value)
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Hsb => "painter.colorPicker.model.hsb",
            Self::Rgb => "painter.colorPicker.model.rgb",
            Self::Cmyk => "painter.colorPicker.model.cmyk",
            Self::Lab => "painter.colorPicker.model.lab",
            Self::Oklch => "painter.colorPicker.model.oklch",
        }
    }
}

/// Native field values. Preserved through OK so typed CMYK/Lab/OKLCH inks survive reopening.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "model", rename_all = "lowercase")]
pub enum ModelValues {
    Hsb { h: f32, s: f32, b: f32 },
    Rgb { r: f32, g: f32, b: f32 },
    Cmyk { c: f32, m: f32, y: f32, k: f32 },
    Lab { l: f32, a: f32, b: f32 },
    Oklch { l: f32, c: f32, h: f32 },
}

impl ModelValues {
    pub const fn model(self) -> ColorModelId {
        match self {
            Self::Hsb { .. } => ColorModelId::Hsb,
            Self::Rgb { .. } => ColorModelId::Rgb,
            Self::Cmyk { .. } => ColorModelId::Cmyk,
            Self::Lab { .. } => ColorModelId::Lab,
            Self::Oklch { .. } => ColorModelId::Oklch,
        }
    }

    pub const fn channel_count(self) -> usize {
        match self {
            Self::Cmyk { .. } => 4,
            _ => 3,
        }
    }

    pub fn channels(self) -> [f32; 4] {
        match self {
            Self::Hsb { h, s, b } => [h, s, b, 0.0],
            Self::Rgb { r, g, b } => [r, g, b, 0.0],
            Self::Cmyk { c, m, y, k } => [c, m, y, k],
            Self::Lab { l, a, b } => [l, a, b, 0.0],
            Self::Oklch { l, c, h } => [l, c, h, 0.0],
        }
    }

    pub fn bounds(self) -> &'static [(f32, f32)] {
        match self {
            Self::Hsb { .. } => &HSB_BOUNDS,
            Self::Rgb { .. } => &RGB_BOUNDS,
            Self::Cmyk { .. } => &CMYK_BOUNDS,
            Self::Lab { .. } => &LAB_BOUNDS,
            Self::Oklch { .. } => &OKLCH_BOUNDS,
        }
    }

    pub fn label_keys(self) -> &'static [&'static str] {
        match self {
            Self::Hsb { .. } => &HSB_KEYS,
            Self::Rgb { .. } => &RGB_KEYS,
            Self::Cmyk { .. } => &CMYK_KEYS,
            Self::Lab { .. } => &LAB_KEYS,
            Self::Oklch { .. } => &OKLCH_KEYS,
        }
    }

    pub fn from_rgb(model: ColorModelId, color: Rgba8) -> Self {
        match model {
            ColorModelId::Hsb => {
                let [h, s, b] = convert::rgb_to_hsb(color);
                Self::Hsb { h, s: s * 100.0, b: b * 100.0 }
            }
            ColorModelId::Rgb => Self::Rgb { r: f32::from(color.r), g: f32::from(color.g), b: f32::from(color.b) },
            ColorModelId::Cmyk => {
                let [c, m, y, k] = convert::rgb_to_cmyk(color);
                Self::Cmyk { c: c * 100.0, m: m * 100.0, y: y * 100.0, k: k * 100.0 }
            }
            ColorModelId::Lab => {
                let [l, a, b] = convert::rgb_to_lab(color);
                Self::Lab { l, a, b }
            }
            ColorModelId::Oklch => {
                let [l, c, h] = convert::rgb_to_oklch(color);
                Self::Oklch { l: l * 100.0, c, h }
            }
        }
    }

    pub fn to_rgb(self, alpha: u8) -> Rgba8 {
        match self {
            Self::Hsb { h, s, b } => convert::hsb_to_rgb(h, s / 100.0, b / 100.0, alpha),
            Self::Rgb { r, g, b } => Rgba8::rgba(
                r.round().clamp(0.0, 255.0) as u8,
                g.round().clamp(0.0, 255.0) as u8,
                b.round().clamp(0.0, 255.0) as u8,
                alpha,
            ),
            Self::Cmyk { c, m, y, k } => convert::cmyk_to_rgb([c / 100.0, m / 100.0, y / 100.0, k / 100.0], alpha),
            Self::Lab { l, a, b } => convert::lab_to_rgb([l, a, b], alpha),
            Self::Oklch { l, c, h } => convert::oklch_to_rgb([l / 100.0, c, h], alpha),
        }
    }

    pub fn with_channel(self, index: usize, value: f32) -> Self {
        let clamped = if let Some((min, max)) = self.bounds().get(index) {
            value.clamp(*min, *max)
        } else {
            return self;
        };
        let mut channels = self.channels();
        if let Some(ch) = channels.get_mut(index) {
            *ch = clamped;
        }
        Self::from_channels(self.model(), channels)
    }

    fn from_channels(model: ColorModelId, c: [f32; 4]) -> Self {
        match model {
            ColorModelId::Hsb => Self::Hsb { h: c[0], s: c[1], b: c[2] },
            ColorModelId::Rgb => Self::Rgb { r: c[0], g: c[1], b: c[2] },
            ColorModelId::Cmyk => Self::Cmyk { c: c[0], m: c[1], y: c[2], k: c[3] },
            ColorModelId::Lab => Self::Lab { l: c[0], a: c[1], b: c[2] },
            ColorModelId::Oklch => Self::Oklch { l: c[0], c: c[1], h: c[2] },
        }
    }

    /// True when typed model values cannot be represented in sRGB without clamping.
    pub fn is_out_of_gamut(self) -> bool {
        let linear = match self {
            Self::Lab { l, a, b } => convert::lab_linear([l, a, b]),
            Self::Oklch { l, c, h } => convert::oklch_linear([l / 100.0, c, h]),
            _ => return false,
        };
        !convert::linear_in_gamut(linear)
    }
}

const WEB_SAFE_STEP: u16 = 51;

/// Snaps a single channel to the nearest of the 216 web-safe levels `{0, 51, .., 255}`.
pub fn web_safe_channel(value: u8) -> u8 {
    let steps = u16::from(value) + WEB_SAFE_STEP / 2;
    let snapped = (steps / WEB_SAFE_STEP) * WEB_SAFE_STEP;
    snapped.min(255) as u8
}

/// Snaps RGB channels to web-safe levels, preserving alpha.
pub fn web_safe_snap(color: Rgba8) -> Rgba8 {
    Rgba8::rgba(web_safe_channel(color.r), web_safe_channel(color.g), web_safe_channel(color.b), color.a)
}

/// Whether all RGB channels are web-safe levels.
pub fn is_web_safe(color: Rgba8) -> bool {
    web_safe_snap(color) == color
}

/// Remembers a committed color newest-first, deduplicated and capped at [`MAX_RECENT_COLORS`].
pub fn remember_recent(recent: &mut Vec<Rgba8>, color: Rgba8) {
    recent.retain(|c| *c != color);
    recent.insert(0, color);
    recent.truncate(MAX_RECENT_COLORS);
}
