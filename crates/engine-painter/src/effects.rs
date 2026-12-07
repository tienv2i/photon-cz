//! Non-destructive Layer Effects (`Drop Shadow`, `Stroke`, `Color Overlay`, `Outer Glow`, `L2`).

use photon_cz_engine_ui::Rgba8;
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

/// Non-destructive layer style stack attached to [`crate::doc::LayerNode`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerEffects {
    pub enabled: bool,
    pub drop_shadow: DropShadowEffect,
    pub stroke: StrokeEffect,
    pub color_overlay: ColorOverlayEffect,
    pub outer_glow: OuterGlowEffect,
}

impl Default for LayerEffects {
    fn default() -> Self {
        Self {
            enabled: true,
            drop_shadow: DropShadowEffect::default(),
            stroke: StrokeEffect::default(),
            color_overlay: ColorOverlayEffect::default(),
            outer_glow: OuterGlowEffect::default(),
        }
    }
}

impl LayerEffects {
    pub fn has_any_enabled(&self) -> bool {
        self.enabled
            && (self.drop_shadow.enabled
                || self.stroke.enabled
                || self.color_overlay.enabled
                || self.outer_glow.enabled)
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
        if self.outer_glow.enabled {
            let p = (self.outer_glow.blur_radius.abs() * 2.0 + self.outer_glow.spread.abs()).ceil() as i32;
            pad = pad.max(p);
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
