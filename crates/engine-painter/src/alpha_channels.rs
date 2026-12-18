//! Document Alpha & Spot Channels (`L2`, zero GUI).
//!
//! Models Photoshop/PhotoCraft `AlphaChannel` (sparse 8-bit grayscale tiles, display
//! rubylith/spot tint, opacity, Masked vs Selected semantics) and document save/load
//! selection operations.

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::geom::PixelSize;
use crate::mask::LayerMask;
use crate::selection::SelectionMask;

/// How an [`AlphaChannel`]'s stored grayscale values relate to rubylith/selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelIndicates {
    /// White (`255`) = unmasked/selected, Black (`0`) = masked/protected (Photoshop default).
    #[default]
    MaskedAreas,
    /// Black (`0`) = selected, White (`255`) = masked.
    SelectedAreas,
}

impl ChannelIndicates {
    pub const fn key(self) -> &'static str {
        match self {
            Self::MaskedAreas => "masked_areas",
            Self::SelectedAreas => "selected_areas",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "masked_areas" | "masked" => Some(Self::MaskedAreas),
            "selected_areas" | "selected" => Some(Self::SelectedAreas),
            _ => None,
        }
    }
}

/// Optional spot-color printing plate parameters on an [`AlphaChannel`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpotInk {
    pub color: Rgba8,
    /// Ink solidity `[0.0, 1.0]` (0 = transparent multiply overprint, 1 = opaque spot ink).
    pub solidity: f32,
}

/// Persistent named 8-bit alpha or spot channel stored on [`crate::doc::PainterDocument`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlphaChannel {
    pub id: u64,
    pub name: String,
    pub surface: LayerMask,
    #[serde(default)]
    pub visible: bool,
    #[serde(default = "AlphaChannel::default_color")]
    pub color: Rgba8,
    #[serde(default = "AlphaChannel::default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub indicates: ChannelIndicates,
    #[serde(default)]
    pub spot: Option<SpotInk>,
}

impl AlphaChannel {
    pub const fn default_color() -> Rgba8 {
        Rgba8::rgb(255, 0, 0)
    }

    pub const fn default_opacity() -> f32 {
        0.5
    }

    /// Creates a new black (all-zero) alpha channel with standard Photoshop Rubylith defaults.
    pub fn new(id: u64, name: impl Into<String>, surface: LayerMask) -> Self {
        Self {
            id,
            name: name.into(),
            surface,
            visible: false,
            color: Self::default_color(),
            opacity: Self::default_opacity(),
            indicates: ChannelIndicates::MaskedAreas,
            spot: None,
        }
    }

    /// Creates an empty all-black (`0`) alpha channel.
    pub fn empty(id: u64, name: impl Into<String>) -> Self {
        Self::new(id, name, LayerMask::hide_all())
    }

    /// Coverage `[0.0, 1.0]` for rubylith/spot tint when composited over a canvas preview.
    #[inline]
    pub const fn saved_overlay_coverage(&self, value_0_1: f32) -> f32 {
        let v = value_0_1.clamp(0.0, 1.0);
        if self.spot.is_some() { v } else { 1.0 - v }
    }

    /// Converts between stored gray byte `[0.0, 1.0]` and selection strength `[0.0, 1.0]`
    /// (self-inverse: black is selected under `SelectedAreas`, white under `MaskedAreas`).
    #[inline]
    pub const fn selection_strength(&self, value_0_1: f32) -> f32 {
        let v = value_0_1.clamp(0.0, 1.0);
        if self.spot.is_none() && matches!(self.indicates, ChannelIndicates::SelectedAreas) { 1.0 - v } else { v }
    }

    /// Builds a [`LayerMask`] snapshot from an optional [`SelectionMask`] honoring `indicates`.
    pub fn mask_from_selection(sel: Option<&SelectionMask>, size: PixelSize, indicates: ChannelIndicates) -> LayerMask {
        let mut mask = match sel {
            Some(s) => LayerMask::from_selection(s),
            None => LayerMask::hide_all(),
        };
        if matches!(indicates, ChannelIndicates::SelectedAreas) {
            let full = crate::geom::PixelRect::from_size(size);
            if sel.is_none() {
                mask.default_value = 255;
            } else {
                // Invert within document bounds so unselected=255 and selected=0.
                let mut out = LayerMask::hide_all();
                out.default_value = 255;
                for y in full.y0..full.y1 {
                    for x in full.x0..full.x1 {
                        let s = sel.map_or(0, |m| m.byte_at(x, y));
                        out.write_raw_byte(x, y, 255 - s);
                    }
                }
                return out;
            }
        }
        mask
    }

    /// Converts this channel into a [`SelectionMask`] of `size`, honoring `indicates` (and optional `invert`).
    pub fn to_selection(&self, size: PixelSize, invert: bool) -> Option<SelectionMask> {
        if size.is_empty() {
            return None;
        }
        let w = size.width as usize;
        let h = size.height as usize;
        let mut cov = vec![0.0f32; w * h];
        let mut any = false;
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let v = f32::from(self.surface.raw_byte_at(x as i32, y as i32)) / 255.0;
                let strength = self.selection_strength(v);
                let final_s = if invert { 1.0 - strength } else { strength };
                if final_s > (0.5 / 255.0) {
                    cov[row + x] = final_s;
                    any = true;
                }
            }
        }
        any.then(|| SelectionMask::from_coverage(&cov, size))
    }
}

/// Blends an [`AlphaChannel`] rubylith or spot ink over `px` (`straight-alpha RGBA8`) when visible.
#[inline]
pub fn blend_alpha_overlay_pixel(ch: &AlphaChannel, x: i32, y: i32, px: [u8; 4]) -> [u8; 4] {
    let v = f32::from(ch.surface.raw_byte_at(x, y)) / 255.0;
    if let Some(spot) = ch.spot {
        let cov = v.clamp(0.0, 1.0);
        if cov <= 1e-4 {
            return px;
        }
        let s = spot.solidity.clamp(0.0, 1.0);
        let ir = f32::from(spot.color.r) / 255.0;
        let ig = f32::from(spot.color.g) / 255.0;
        let ib = f32::from(spot.color.b) / 255.0;
        let br = f32::from(px[0]) / 255.0;
        let bg = f32::from(px[1]) / 255.0;
        let bb = f32::from(px[2]) / 255.0;
        let mr = br * ir;
        let mg = bg * ig;
        let mb = bb * ib;
        let or = mr * (1.0 - s) + ir * s;
        let og = mg * (1.0 - s) + ig * s;
        let ob = mb * (1.0 - s) + ib * s;
        let r = ((br + (or - br) * cov) * 255.0).round().clamp(0.0, 255.0) as u8;
        let g = ((bg + (og - bg) * cov) * 255.0).round().clamp(0.0, 255.0) as u8;
        let b = ((bb + (ob - bb) * cov) * 255.0).round().clamp(0.0, 255.0) as u8;
        let a = px[3].max((cov * 255.0).round().clamp(0.0, 255.0) as u8);
        return [r, g, b, a];
    }

    let cov = (ch.saved_overlay_coverage(v) * ch.opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    if cov <= 1e-4 {
        return px;
    }
    let ba = f32::from(px[3]) / 255.0;
    let out_a = (cov + ba * (1.0 - cov)).clamp(0.0, 1.0);
    if out_a <= 1e-4 {
        return [0, 0, 0, 0];
    }
    let blend_ch = |bc: u8, oc: u8| -> u8 {
        let premul = (f32::from(oc) / 255.0) * cov + (f32::from(bc) / 255.0) * ba * (1.0 - cov);
        ((premul / out_a) * 255.0).round().clamp(0.0, 255.0) as u8
    };
    [
        blend_ch(px[0], ch.color.r),
        blend_ch(px[1], ch.color.g),
        blend_ch(px[2], ch.color.b),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Computes a single color channel (`r`, `g`, `b`, `c`, `m`, `y`, `k`) [`SelectionMask`]
/// from the document's flattened composite RGBA buffer.
pub fn selection_from_color_channel(
    rgba: &[u8],
    size: PixelSize,
    channel: &str,
    invert: bool,
) -> Option<SelectionMask> {
    if size.is_empty() || rgba.len() < (size.width as usize).saturating_mul(size.height as usize).saturating_mul(4) {
        return None;
    }
    let w = size.width as usize;
    let h = size.height as usize;
    let mut cov = vec![0.0f32; w * h];
    let mut any = false;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let i = (row + x) * 4;
            let a = f32::from(rgba[i + 3]) / 255.0;
            let r = f32::from(rgba[i]) / 255.0;
            let g = f32::from(rgba[i + 1]) / 255.0;
            let b = f32::from(rgba[i + 2]) / 255.0;
            let raw = match channel {
                "r" => r,
                "g" => g,
                "b" => b,
                "c" | "m" | "y" | "k" => {
                    let k = 1.0 - r.max(g).max(b);
                    let denom = (1.0 - k).max(1e-6);
                    match channel {
                        "c" => ((1.0 - r - k) / denom).clamp(0.0, 1.0),
                        "m" => ((1.0 - g - k) / denom).clamp(0.0, 1.0),
                        "y" => ((1.0 - b - k) / denom).clamp(0.0, 1.0),
                        _ => k.clamp(0.0, 1.0),
                    }
                }
                _ => 0.299 * r + 0.587 * g + 0.114 * b,
            };
            let val = raw * a;
            let v = if invert { 1.0 - val } else { val };
            if v > (0.5 / 255.0) {
                cov[row + x] = v;
                any = true;
            }
        }
    }
    any.then(|| SelectionMask::from_coverage(&cov, size))
}

/// Computes a BT.601 luminosity [`SelectionMask`] from the document's flattened composite.
pub fn selection_from_composite_luminosity(rgba: &[u8], size: PixelSize, invert: bool) -> Option<SelectionMask> {
    if size.is_empty() || rgba.len() < (size.width as usize).saturating_mul(size.height as usize).saturating_mul(4) {
        return None;
    }
    let w = size.width as usize;
    let h = size.height as usize;
    let mut cov = vec![0.0f32; w * h];
    let mut any = false;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let i = (row + x) * 4;
            let a = f32::from(rgba[i + 3]) / 255.0;
            let luma = (0.299 * f32::from(rgba[i]) + 0.587 * f32::from(rgba[i + 1]) + 0.114 * f32::from(rgba[i + 2]))
                / 255.0
                * a;
            let v = if invert { 1.0 - luma } else { luma };
            if v > (0.5 / 255.0) {
                cov[row + x] = v;
                any = true;
            }
        }
    }
    any.then(|| SelectionMask::from_coverage(&cov, size))
}
