//! Non-destructive Layer Effects (`Drop Shadow`, `Stroke`, `Color Overlay`, `Outer Glow`, `L2`).

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::color::BlendMode;

/// Placement of a layer [`StrokeEffect`] relative to layer alpha silhouette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokePosition {
    #[default]
    Outside,
    Inside,
    Center,
}

impl StrokePosition {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Outside => "outside",
            Self::Inside => "inside",
            Self::Center => "center",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "outside" => Some(Self::Outside),
            "inside" => Some(Self::Inside),
            "center" | "centre" => Some(Self::Center),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DropShadowEffect {
    pub enabled: bool,
    pub color: Rgba8,
    pub opacity: f32,
    /// Light direction in degrees (CCW from 3 o'clock, Photoshop convention; default `120°`).
    pub angle_deg: f32,
    pub distance: f32,
    pub blur_radius: f32,
    pub blend: BlendMode,
}

impl Default for DropShadowEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            color: Rgba8::rgb(0, 0, 0),
            opacity: 0.75,
            angle_deg: 120.0,
            distance: 6.0,
            blur_radius: 8.0,
            blend: BlendMode::Multiply,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StrokeEffect {
    pub enabled: bool,
    pub color: Rgba8,
    pub opacity: f32,
    pub size: f32,
    pub position: StrokePosition,
    pub blend: BlendMode,
}

impl Default for StrokeEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            color: Rgba8::rgb(0, 0, 0),
            opacity: 1.0,
            size: 3.0,
            position: StrokePosition::Outside,
            blend: BlendMode::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorOverlayEffect {
    pub enabled: bool,
    pub color: Rgba8,
    pub opacity: f32,
    pub blend: BlendMode,
}

impl Default for ColorOverlayEffect {
    fn default() -> Self {
        Self { enabled: false, color: Rgba8::rgb(220, 48, 48), opacity: 1.0, blend: BlendMode::Normal }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OuterGlowEffect {
    pub enabled: bool,
    pub color: Rgba8,
    pub opacity: f32,
    pub blur_radius: f32,
    pub spread: f32,
    pub blend: BlendMode,
}

impl Default for OuterGlowEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            color: Rgba8::rgb(255, 240, 128),
            opacity: 0.75,
            blur_radius: 10.0,
            spread: 0.0,
            blend: BlendMode::Screen,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct InnerShadowEffect {
    pub enabled: bool,
    pub color: Rgba8,
    pub opacity: f32,
    pub angle_deg: f32,
    pub distance: f32,
    pub blur_radius: f32,
    pub blend: BlendMode,
}

impl Default for InnerShadowEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            color: Rgba8::rgb(0, 0, 0),
            opacity: 0.75,
            angle_deg: 120.0,
            distance: 5.0,
            blur_radius: 6.0,
            blend: BlendMode::Multiply,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct InnerGlowEffect {
    pub enabled: bool,
    pub color: Rgba8,
    pub opacity: f32,
    pub blur_radius: f32,
    pub choke: f32,
    pub blend: BlendMode,
}

impl Default for InnerGlowEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            color: Rgba8::rgb(255, 240, 128),
            opacity: 0.75,
            blur_radius: 8.0,
            choke: 0.0,
            blend: BlendMode::Screen,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientOverlayEffect {
    pub enabled: bool,
    pub start_color: Rgba8,
    pub end_color: Rgba8,
    pub opacity: f32,
    pub angle_deg: f32,
    pub blend: BlendMode,
}

impl Default for GradientOverlayEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            start_color: Rgba8::rgb(0, 0, 0),
            end_color: Rgba8::rgb(255, 255, 255),
            opacity: 1.0,
            angle_deg: 90.0,
            blend: BlendMode::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BevelEmbossEffect {
    pub enabled: bool,
    pub depth: f32,
    pub size: f32,
    pub angle_deg: f32,
    pub altitude_deg: f32,
    pub highlight_color: Rgba8,
    pub highlight_opacity: f32,
    pub shadow_color: Rgba8,
    pub shadow_opacity: f32,
}

impl Default for BevelEmbossEffect {
    fn default() -> Self {
        Self {
            enabled: false,
            depth: 100.0,
            size: 5.0,
            angle_deg: 120.0,
            altitude_deg: 30.0,
            highlight_color: Rgba8::rgb(255, 255, 255),
            highlight_opacity: 0.75,
            shadow_color: Rgba8::rgb(0, 0, 0),
            shadow_opacity: 0.75,
        }
    }
}

/// Photoshop-style `Blend If` luminosity ramps (`This Layer` + `Underlying Layer`) and R/G/B channel exclusions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlendIfRamp {
    pub this_black: [u8; 2],
    pub this_white: [u8; 2],
    pub under_black: [u8; 2],
    pub under_white: [u8; 2],
    pub channel_mask: [bool; 3],
}

impl Default for BlendIfRamp {
    fn default() -> Self {
        Self {
            this_black: [0, 0],
            this_white: [255, 255],
            under_black: [0, 0],
            under_white: [255, 255],
            channel_mask: [true, true, true],
        }
    }
}

impl BlendIfRamp {
    pub const fn is_active(&self) -> bool {
        self.this_black[0] > 0
            || self.this_black[1] > 0
            || self.this_white[0] < 255
            || self.this_white[1] < 255
            || self.under_black[0] > 0
            || self.under_black[1] > 0
            || self.under_white[0] < 255
            || self.under_white[1] < 255
            || !self.channel_mask[0]
            || !self.channel_mask[1]
            || !self.channel_mask[2]
    }

    #[inline]
    fn ramp_eval(v: f32, black: [u8; 2], white: [u8; 2]) -> f32 {
        let b0 = f32::from(black[0].min(black[1]));
        let b1 = f32::from(black[0].max(black[1]));
        let low = if v <= b0 {
            if b0 == 0.0 { 1.0 } else { 0.0 }
        } else if v >= b1 || (b1 - b0) < 0.5 {
            1.0
        } else {
            (v - b0) / (b1 - b0)
        };
        let w0 = f32::from(white[0].min(white[1]));
        let w1 = f32::from(white[0].max(white[1]));
        let high = if v >= w1 {
            if w1 == 255.0 { 1.0 } else { 0.0 }
        } else if v <= w0 || (w1 - w0) < 0.5 {
            1.0
        } else {
            (w1 - v) / (w1 - w0)
        };
        (low * high).clamp(0.0, 1.0)
    }

    /// Returns the `0.0..=1.0` opacity multiplier for `(src, dst)` under `This Layer` & `Underlying Layer` ramps.
    #[inline]
    pub fn eval_factor(&self, src: [u8; 4], dst: [u8; 4]) -> f32 {
        let src_luma = 0.299 * f32::from(src[0]) + 0.587 * f32::from(src[1]) + 0.114 * f32::from(src[2]);
        let dst_luma = 0.299 * f32::from(dst[0]) + 0.587 * f32::from(dst[1]) + 0.114 * f32::from(dst[2]);
        let f_this = Self::ramp_eval(src_luma, self.this_black, self.this_white);
        let f_under = Self::ramp_eval(dst_luma, self.under_black, self.under_white);
        (f_this * f_under).clamp(0.0, 1.0)
    }
}

/// Non-destructive layer style stack attached to [`crate::doc::LayerNode`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerEffects {
    pub enabled: bool,
    pub drop_shadow: DropShadowEffect,
    #[serde(default)]
    pub inner_shadow: InnerShadowEffect,
    pub stroke: StrokeEffect,
    pub color_overlay: ColorOverlayEffect,
    #[serde(default)]
    pub gradient_overlay: GradientOverlayEffect,
    pub outer_glow: OuterGlowEffect,
    #[serde(default)]
    pub inner_glow: InnerGlowEffect,
    #[serde(default)]
    pub bevel_emboss: BevelEmbossEffect,
    #[serde(default)]
    pub blend_if: BlendIfRamp,
}

impl Default for LayerEffects {
    fn default() -> Self {
        Self {
            enabled: true,
            drop_shadow: DropShadowEffect::default(),
            inner_shadow: InnerShadowEffect::default(),
            stroke: StrokeEffect::default(),
            color_overlay: ColorOverlayEffect::default(),
            gradient_overlay: GradientOverlayEffect::default(),
            outer_glow: OuterGlowEffect::default(),
            inner_glow: InnerGlowEffect::default(),
            bevel_emboss: BevelEmbossEffect::default(),
            blend_if: BlendIfRamp::default(),
        }
    }
}

impl LayerEffects {
    pub fn has_any_enabled(&self) -> bool {
        self.enabled
            && (self.drop_shadow.enabled
                || self.inner_shadow.enabled
                || self.stroke.enabled
                || self.color_overlay.enabled
                || self.gradient_overlay.enabled
                || self.outer_glow.enabled
                || self.inner_glow.enabled
                || self.bevel_emboss.enabled)
    }

    /// Maximum pixel padding outside a dirty region needed to accurately evaluate effects.
    pub fn max_pad(&self) -> i32 {
        if !self.enabled {
            return 0;
        }
        let mut pad = 0i32;
        if self.drop_shadow.enabled {
            let p = (self.drop_shadow.distance.abs() + self.drop_shadow.blur_radius.abs() * 2.0).ceil() as i32;
            pad = pad.max(p);
        }
        if self.inner_shadow.enabled {
            let p = (self.inner_shadow.distance.abs() + self.inner_shadow.blur_radius.abs() * 2.0).ceil() as i32;
            pad = pad.max(p);
        }
        if self.outer_glow.enabled {
            let p = (self.outer_glow.blur_radius.abs() * 2.0 + self.outer_glow.spread.abs()).ceil() as i32;
            pad = pad.max(p);
        }
        if self.inner_glow.enabled {
            let p = (self.inner_glow.blur_radius.abs() * 2.0 + self.inner_glow.choke.abs()).ceil() as i32;
            pad = pad.max(p);
        }
        if self.bevel_emboss.enabled {
            pad = pad.max((self.bevel_emboss.size.abs() * 2.0).ceil() as i32 + 2);
        }
        if self.stroke.enabled {
            pad = pad.max(self.stroke.size.abs().ceil() as i32 + 1);
        }
        pad.min(128)
    }
}

/// Fast separable box blur (3-pass Gaussian approximation) on a single-channel `w x h` buffer.
pub(crate) fn blur_alpha_u8(src: &[u8], w: usize, h: usize, radius: f32) -> Vec<u8> {
    let r = (radius.round() as isize).clamp(0, 64);
    if r == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let mut a = src.to_vec();
    let mut b = vec![0u8; w * h];
    let pass_r = ((r as f32 / 1.732).round() as isize).max(1);
    for _ in 0..3 {
        box_blur_h(&a, &mut b, w, h, pass_r);
        box_blur_v(&b, &mut a, w, h, pass_r);
    }
    a
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: isize) {
    let diam = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w;
        let mut sum: u32 = 0;
        for dx in -r..=r {
            let sx = dx.clamp(0, w as isize - 1) as usize;
            sum += u32::from(src[row + sx]);
        }
        for x in 0..w {
            dst[row + x] = ((sum + diam / 2) / diam) as u8;
            let rem_x = (x as isize - r).clamp(0, w as isize - 1) as usize;
            let add_x = (x as isize + r + 1).clamp(0, w as isize - 1) as usize;
            sum = sum + u32::from(src[row + add_x]) - u32::from(src[row + rem_x]);
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: isize) {
    let diam = (2 * r + 1) as u32;
    for x in 0..w {
        let mut sum: u32 = 0;
        for dy in -r..=r {
            let sy = dy.clamp(0, h as isize - 1) as usize;
            sum += u32::from(src[sy * w + x]);
        }
        for y in 0..h {
            dst[y * w + x] = ((sum + diam / 2) / diam) as u8;
            let rem_y = (y as isize - r).clamp(0, h as isize - 1) as usize;
            let add_y = (y as isize + r + 1).clamp(0, h as isize - 1) as usize;
            sum = sum + u32::from(src[add_y * w + x]) - u32::from(src[rem_y * w + x]);
        }
    }
}

/// Circular morphological dilation (`is_max = true`) or erosion (`is_max = false`) of an alpha buffer.
pub(crate) fn morph_alpha_u8(src: &[u8], w: usize, h: usize, radius: f32, dilate: bool) -> Vec<u8> {
    let r = (radius.ceil() as isize).clamp(0, 64);
    if r == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let r_sq = (radius + 0.35) * (radius + 0.35);
    let mut offsets = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            if (dx * dx + dy * dy) as f32 <= r_sq {
                offsets.push((dx, dy));
            }
        }
    }
    let mut out = vec![if dilate { 0 } else { 255 }; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = if dilate { 0u8 } else { 255u8 };
            for &(dx, dy) in &offsets {
                let sx = x as isize + dx;
                let sy = y as isize + dy;
                let v = if sx >= 0 && sy >= 0 && sx < w as isize && sy < h as isize {
                    src[sy as usize * w + sx as usize]
                } else {
                    0
                };
                if dilate {
                    if v > acc {
                        acc = v;
                        if acc == 255 {
                            break;
                        }
                    }
                } else if v < acc {
                    acc = v;
                    if acc == 0 {
                        break;
                    }
                }
            }
            out[y * w + x] = acc;
        }
    }
    out
}
