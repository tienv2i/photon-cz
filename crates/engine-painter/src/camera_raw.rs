//! Filter › Camera Raw / Raw Develop color pipeline, local masks, presets, and tiled commit (`L2`, zero GUI).
//!
//! Ported & adapted from PhotoCraft v0.24.6 (`crates/algo/src/camera_raw.rs`):
//! - Non-destructive global parameter stack (`Light`, `Color`, `Tone Curve`, `Detail`, `Effects`).
//! - Local Adjustment Masks (`Brush`, `LinearGradient`, `RadialGradient`) with add/subtract/toggle/invert.
//! - Single color math source of truth shared between interactive preview and `256×256` full-res tiled commit.

use serde::{Deserialize, Serialize};

use crate::dirty_tiles::DIRTY_TILE_SIZE;
use crate::filters::RgbHistogram256;
use crate::geom::PixelRect;
use crate::surface::TiledSurface;

/// Global non-destructive Camera Raw / Raw Develop parameter stack.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraRawParams {
    // Light
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    // Color
    pub temperature: f32,
    pub tint: f32,
    pub vibrance: f32,
    pub saturation: f32,
    // Parametric Tone Curve
    pub curve_highlights: f32,
    pub curve_lights: f32,
    pub curve_darks: f32,
    pub curve_shadows: f32,
    // Detail
    pub clarity: f32,
    pub sharpen: f32,
    pub noise_reduction: f32,
    // Effects
    pub dehaze: f32,
    pub vignette: f32,
    pub vignette_midpoint: f32,
    pub vignette_feather: f32,
}

impl Default for CameraRawParams {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            temperature: 0.0,
            tint: 0.0,
            vibrance: 0.0,
            saturation: 0.0,
            curve_highlights: 0.0,
            curve_lights: 0.0,
            curve_darks: 0.0,
            curve_shadows: 0.0,
            clarity: 0.0,
            sharpen: 0.0,
            noise_reduction: 0.0,
            dehaze: 0.0,
            vignette: 0.0,
            vignette_midpoint: 50.0,
            vignette_feather: 50.0,
        }
    }
}

impl CameraRawParams {
    pub fn is_identity(&self) -> bool {
        [
            self.exposure,
            self.contrast,
            self.highlights,
            self.shadows,
            self.whites,
            self.blacks,
            self.temperature,
            self.tint,
            self.vibrance,
            self.saturation,
            self.curve_highlights,
            self.curve_lights,
            self.curve_darks,
            self.curve_shadows,
            self.clarity,
            self.sharpen,
            self.noise_reduction,
            self.dehaze,
            self.vignette,
        ]
        .iter()
        .all(|v| v.abs() < 1e-4)
    }
}

/// Built-in Camera Raw Develop presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraRawPreset {
    Default,
    Vivid,
    MatteFilm,
    HighContrastBw,
    WarmGolden,
    CoolCinema,
    SoftPortrait,
}

impl CameraRawPreset {
    pub const ALL: &'static [Self] = &[
        Self::Default,
        Self::Vivid,
        Self::MatteFilm,
        Self::HighContrastBw,
        Self::WarmGolden,
        Self::CoolCinema,
        Self::SoftPortrait,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Vivid => "vivid",
            Self::MatteFilm => "matte_film",
            Self::HighContrastBw => "high_contrast_bw",
            Self::WarmGolden => "warm_golden",
            Self::CoolCinema => "cool_cinema",
            Self::SoftPortrait => "soft_portrait",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.id() == raw.trim().to_ascii_lowercase())
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Default => "painter.camera_raw.preset.default",
            Self::Vivid => "painter.camera_raw.preset.vivid",
            Self::MatteFilm => "painter.camera_raw.preset.matte_film",
            Self::HighContrastBw => "painter.camera_raw.preset.high_contrast_bw",
            Self::WarmGolden => "painter.camera_raw.preset.warm_golden",
            Self::CoolCinema => "painter.camera_raw.preset.cool_cinema",
            Self::SoftPortrait => "painter.camera_raw.preset.soft_portrait",
        }
    }

    pub fn params(self) -> CameraRawParams {
        let mut p = CameraRawParams::default();
        match self {
            Self::Default => {}
            Self::Vivid => {
                p.contrast = 18.0;
                p.vibrance = 35.0;
                p.saturation = 12.0;
                p.clarity = 15.0;
                p.dehaze = 10.0;
            }
            Self::MatteFilm => {
                p.contrast = -12.0;
                p.blacks = 28.0;
                p.highlights = -18.0;
                p.temperature = 10.0;
                p.saturation = -14.0;
                p.vignette = -18.0;
            }
            Self::HighContrastBw => {
                p.saturation = -100.0;
                p.contrast = 42.0;
                p.whites = 20.0;
                p.blacks = -22.0;
                p.clarity = 24.0;
            }
            Self::WarmGolden => {
                p.temperature = 26.0;
                p.tint = 6.0;
                p.exposure = 0.25;
                p.shadows = 18.0;
                p.vibrance = 20.0;
                p.vignette = -12.0;
            }
            Self::CoolCinema => {
                p.temperature = -22.0;
                p.tint = -6.0;
                p.contrast = 22.0;
                p.highlights = -20.0;
                p.shadows = 10.0;
                p.vignette = -24.0;
            }
            Self::SoftPortrait => {
                p.exposure = 0.15;
                p.highlights = -15.0;
                p.shadows = 22.0;
                p.clarity = -16.0;
                p.vibrance = 12.0;
            }
        }
        p
    }
}

/// Geometry kind of a local adjustment mask inside Camera Raw Studio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocalMaskKind {
    Brush,
    LinearGradient { p0_uv: [f32; 2], p1_uv: [f32; 2] },
    RadialGradient { center_uv: [f32; 2], radius_uv: [f32; 2], feather: f32 },
}

/// One local adjustment layer mask with independent tonal/color offsets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraRawMask {
    pub id: u64,
    pub name: String,
    pub kind: LocalMaskKind,
    pub enabled: bool,
    pub inverted: bool,
    pub width: u32,
    pub height: u32,
    /// Per-pixel brush alpha (`0..=255`) for `LocalMaskKind::Brush`.
    #[serde(skip)]
    pub brush_alpha: Vec<u8>,
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub temperature: f32,
    pub saturation: f32,
}

impl CameraRawMask {
    pub fn new(id: u64, name: impl Into<String>, kind: LocalMaskKind, width: u32, height: u32) -> Self {
        let brush_alpha =
            if matches!(kind, LocalMaskKind::Brush) { vec![0u8; width as usize * height as usize] } else { Vec::new() };
        Self {
            id,
            name: name.into(),
            kind,
            enabled: true,
            inverted: false,
            width,
            height,
            brush_alpha,
            exposure: 0.5,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            temperature: 0.0,
            saturation: 0.0,
        }
    }

    /// Evaluates mask coverage (`0.0..=1.0`) at document pixel `(x, y)` / normalized `uv`.
    pub fn coverage_at(&self, x: u32, y: u32, uv: [f32; 2]) -> f32 {
        let raw = match &self.kind {
            LocalMaskKind::Brush => {
                let idx = y as usize * self.width as usize + x as usize;
                self.brush_alpha.get(idx).map_or(0.0, |&v| f32::from(v) / 255.0)
            }
            LocalMaskKind::LinearGradient { p0_uv, p1_uv } => {
                let dx = p1_uv[0] - p0_uv[0];
                let dy = p1_uv[1] - p0_uv[1];
                let len2 = (dx * dx + dy * dy).max(1e-6);
                let t = ((uv[0] - p0_uv[0]) * dx + (uv[1] - p0_uv[1]) * dy) / len2;
                let s = 1.0 - t.clamp(0.0, 1.0);
                s * s * (3.0 - 2.0 * s)
            }
            LocalMaskKind::RadialGradient { center_uv, radius_uv, feather } => {
                let rx = radius_uv[0].max(1e-3);
                let ry = radius_uv[1].max(1e-3);
                let nx = (uv[0] - center_uv[0]) / rx;
                let ny = (uv[1] - center_uv[1]) / ry;
                let d = nx.hypot(ny);
                let inner = (1.0 - feather.clamp(0.05, 1.0)).clamp(0.0, 0.99);
                if d <= inner {
                    1.0
                } else if d >= 1.0 {
                    0.0
                } else {
                    let t = (1.0 - (d - inner) / (1.0 - inner)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                }
            }
        };
        if self.inverted { 1.0 - raw } else { raw }
    }

    /// Paints one circular brush dab (`subtract = false` adds, `true` erases) into `brush_alpha`.
    pub fn paint_dab(&mut self, cx: f64, cy: f64, radius: f64, feather: f64, flow: f64, subtract: bool) -> PixelRect {
        if !matches!(self.kind, LocalMaskKind::Brush) || self.width == 0 || self.height == 0 {
            return PixelRect::EMPTY;
        }
        let r = radius.max(1.0);
        let x0 = ((cx - r).floor() as i32).max(0);
        let y0 = ((cy - r).floor() as i32).max(0);
        let x1 = ((cx + r).ceil() as i32).min(self.width as i32);
        let y1 = ((cy + r).ceil() as i32).min(self.height as i32);
        if x1 <= x0 || y1 <= y0 {
            return PixelRect::EMPTY;
        }
        let hardness = (1.0 - feather.clamp(0.0, 1.0)).clamp(0.0, 0.99);
        let strength = flow.clamp(0.01, 1.0);
        let w = self.width as usize;
        for y in y0..y1 {
            let dy = f64::from(y) + 0.5 - cy;
            for x in x0..x1 {
                let dx = f64::from(x) + 0.5 - cx;
                let d = dx.hypot(dy) / r;
                if d >= 1.0 {
                    continue;
                }
                let fall = if d <= hardness {
                    1.0
                } else {
                    let t = (1.0 - (d - hardness) / (1.0 - hardness)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                let idx = y as usize * w + x as usize;
                let cur = f64::from(self.brush_alpha[idx]) / 255.0;
                let delta = fall * strength;
                let next = if subtract { (cur - delta).max(0.0) } else { (cur + delta * (1.0 - cur)).min(1.0) };
                self.brush_alpha[idx] = (next * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
        PixelRect::new(x0, y0, x1, y1)
    }
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

#[inline]
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Evaluates the exact Camera Raw tone + color + vignette pipeline on one sRGB `[0..1]` pixel.
///
/// Mirrors `crates/ui-iced-kit/src/studio_tone.wgsl` identically so GPU preview matches CPU commit.
pub fn eval_camera_raw_pixel(rgb: [f32; 3], uv: [f32; 2], p: &CameraRawParams) -> [f32; 3] {
    // 1. White Balance & Exposure in linear light
    let wb_r = 2.0_f32.powf((p.temperature * 0.006) + (p.tint * 0.002));
    let wb_g = 2.0_f32.powf(-p.tint * 0.004);
    let wb_b = 2.0_f32.powf((-p.temperature * 0.006) + (p.tint * 0.002));
    let exp_gain = 2.0_f32.powf(p.exposure.clamp(-5.0, 5.0));

    let mut r = linear_to_srgb((srgb_to_linear(rgb[0]) * wb_r * exp_gain).clamp(0.0, 1.0));
    let mut g = linear_to_srgb((srgb_to_linear(rgb[1]) * wb_g * exp_gain).clamp(0.0, 1.0));
    let mut b = linear_to_srgb((srgb_to_linear(rgb[2]) * wb_b * exp_gain).clamp(0.0, 1.0));

    // 2. Tonal regions (Shadows, Highlights, Blacks, Whites + Parametric Curve + Dehaze)
    let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
    let shadow_w = (1.0 - lum).powi(2);
    let highlight_w = lum * lum;
    let black_w = (1.0 - (lum * 2.5).min(1.0)).powi(2);
    let white_w = ((lum - 0.6).max(0.0) / 0.4).powi(2);
    let dark_w = (1.0 - ((lum - 0.25).abs() * 4.0).min(1.0)).max(0.0);
    let light_w = (1.0 - ((lum - 0.75).abs() * 4.0).min(1.0)).max(0.0);

    let tone_delta = (p.shadows * 0.0035 + p.curve_shadows * 0.0025) * shadow_w
        + (p.highlights * 0.0035 + p.curve_highlights * 0.0025) * highlight_w
        + (p.blacks * 0.0030) * black_w
        + (p.whites * 0.0030) * white_w
        + (p.curve_darks * 0.0025) * dark_w
        + (p.curve_lights * 0.0025) * light_w
        - (p.dehaze * 0.0020) * (1.0 - lum * 0.5);

    r = (r + tone_delta).clamp(0.0, 1.0);
    g = (g + tone_delta).clamp(0.0, 1.0);
    b = (b + tone_delta).clamp(0.0, 1.0);

    // 3. Contrast & Clarity midtone micro-contrast
    let c_amt = (p.contrast + p.clarity * 0.35 + p.dehaze * 0.30) * 0.01;
    if c_amt.abs() > 1e-4 {
        let factor = (1.0 + c_amt).max(0.05);
        r = ((r - 0.5) * factor + 0.5).clamp(0.0, 1.0);
        g = ((g - 0.5) * factor + 0.5).clamp(0.0, 1.0);
        b = ((b - 0.5) * factor + 0.5).clamp(0.0, 1.0);
    }

    // 4. Vibrance (protects already-saturated colors) & Saturation
    let lum2 = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let cur_sat = max_c - min_c;
    let vib_boost = (p.vibrance * 0.01) * (1.0 - cur_sat);
    let sat_scale = (1.0 + p.saturation * 0.01 + vib_boost).max(0.0);
    r = (lum2 + (r - lum2) * sat_scale).clamp(0.0, 1.0);
    g = (lum2 + (g - lum2) * sat_scale).clamp(0.0, 1.0);
    b = (lum2 + (b - lum2) * sat_scale).clamp(0.0, 1.0);

    // 5. Post-crop Vignette
    if p.vignette.abs() > 1e-4 {
        let dx = (uv[0] - 0.5) * 2.0;
        let dy = (uv[1] - 0.5) * 2.0;
        let dist = dx.hypot(dy);
        let mid = (p.vignette_midpoint * 0.01).clamp(0.05, 0.95);
        let feather = (p.vignette_feather * 0.01).clamp(0.05, 1.0);
        let t = ((dist - mid) / feather.max(0.05)).clamp(0.0, 1.0);
        let smooth = t * t * (3.0 - 2.0 * t);
        let vig = (1.0 + (p.vignette * 0.01) * smooth).clamp(0.0, 2.0);
        r = (r * vig).clamp(0.0, 1.0);
        g = (g * vig).clamp(0.0, 1.0);
        b = (b * vig).clamp(0.0, 1.0);
    }

    [r, g, b]
}

fn eval_pixel_with_masks(
    rgb: [f32; 3],
    x: u32,
    y: u32,
    uv: [f32; 2],
    global: &CameraRawParams,
    masks: &[CameraRawMask],
) -> [f32; 3] {
    let mut eff = *global;
    for mask in masks {
        if !mask.enabled {
            continue;
        }
        let cov = mask.coverage_at(x, y, uv);
        if cov <= 1e-4 {
            continue;
        }
        eff.exposure += mask.exposure * cov;
        eff.contrast += mask.contrast * cov;
        eff.highlights += mask.highlights * cov;
        eff.shadows += mask.shadows * cov;
        eff.temperature += mask.temperature * cov;
        eff.saturation += mask.saturation * cov;
    }
    eval_camera_raw_pixel(rgb, uv, &eff)
}

/// Computes White Balance `(temperature, tint)` adjustments to neutralize a sampled neutral gray pixel.
pub fn compute_white_balance_from_pixel(rgb: [u8; 3]) -> (f32, f32) {
    let r = (f32::from(rgb[0]) / 255.0).max(0.02);
    let g = (f32::from(rgb[1]) / 255.0).max(0.02);
    let b = (f32::from(rgb[2]) / 255.0).max(0.02);
    let temp = ((b / r).log2() / 0.012).clamp(-100.0, 100.0);
    let tint = ((((r * b).sqrt()) / g).log2() / 0.006).clamp(-100.0, 100.0);
    (temp.round(), tint.round())
}

/// Computes a 256-bin R/G/B/Luma histogram directly from an RGBA8 buffer.
pub fn compute_rgba8_histogram(rgba: &[u8]) -> RgbHistogram256 {
    RgbHistogram256::from_rgba8(rgba)
}

/// Renders ONLY `dirty` pixels of a Camera Raw RGBA8 preview buffer (exact match to full-res commit).
pub fn render_camera_raw_region_rgba8(
    src_rgba: &[u8],
    doc_w: u32,
    doc_h: u32,
    params: &CameraRawParams,
    masks: &[CameraRawMask],
    dirty: PixelRect,
    out_rgba: &mut [u8],
) {
    let expected = doc_w as usize * doc_h as usize * 4;
    if doc_w == 0 || doc_h == 0 || src_rgba.len() < expected || out_rgba.len() < expected {
        return;
    }
    let clipped = dirty.intersect(&PixelRect::new(0, 0, doc_w as i32, doc_h as i32));
    if clipped.is_empty() {
        return;
    }
    let inv_w = 1.0 / doc_w.max(1) as f32;
    let inv_h = 1.0 / doc_h.max(1) as f32;
    for y in clipped.y0..clipped.y1 {
        let v = (y as f32 + 0.5) * inv_h;
        let row_off = y as usize * doc_w as usize * 4;
        for x in clipped.x0..clipped.x1 {
            let u = (x as f32 + 0.5) * inv_w;
            let off = row_off + x as usize * 4;
            let a = src_rgba[off + 3];
            if a == 0 {
                out_rgba[off..off + 4].copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let rgb = [
                f32::from(src_rgba[off]) / 255.0,
                f32::from(src_rgba[off + 1]) / 255.0,
                f32::from(src_rgba[off + 2]) / 255.0,
            ];
            let res = eval_pixel_with_masks(rgb, x as u32, y as u32, [u, v], params, masks);
            out_rgba[off] = (res[0] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            out_rgba[off + 1] = (res[1] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            out_rgba[off + 2] = (res[2] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            out_rgba[off + 3] = a;
        }
    }
}

/// Full-resolution `256×256` tile-bounded Camera Raw commit producing exact parity with preview.
pub fn apply_camera_raw_surface(
    src: &TiledSurface,
    w: u32,
    h: u32,
    params: &CameraRawParams,
    masks: &[CameraRawMask],
) -> TiledSurface {
    let any_active_mask = masks.iter().any(|m| m.enabled);
    if (params.is_identity() && !any_active_mask) || w == 0 || h == 0 {
        return src.clone();
    }
    let mut out = TiledSurface::empty();
    let ts = DIRTY_TILE_SIZE as i32;
    let tx_count = (w as i32 + ts - 1) / ts;
    let ty_count = (h as i32 + ts - 1) / ts;
    let inv_w = 1.0 / w.max(1) as f32;
    let inv_h = 1.0 / h.max(1) as f32;

    for ty in 0..ty_count {
        for tx in 0..tx_count {
            if src.tile(tx, ty).is_none() {
                continue;
            }
            let x0 = tx * ts;
            let y0 = ty * ts;
            let x1 = (x0 + ts).min(w as i32);
            let y1 = (y0 + ts).min(h as i32);
            for y in y0..y1 {
                let v = (y as f32 + 0.5) * inv_h;
                for x in x0..x1 {
                    let px = src.read_pixel(x, y);
                    if px[3] == 0 {
                        continue;
                    }
                    let u = (x as f32 + 0.5) * inv_w;
                    let rgb = [f32::from(px[0]) / 255.0, f32::from(px[1]) / 255.0, f32::from(px[2]) / 255.0];
                    let res = eval_pixel_with_masks(rgb, x as u32, y as u32, [u, v], params, masks);
                    out.write_pixel(
                        x,
                        y,
                        [
                            (res[0] * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
                            (res[1] * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
                            (res[2] * 255.0 + 0.5).clamp(0.0, 255.0) as u8,
                            px[3],
                        ],
                    );
                }
            }
        }
    }
    out
}

/// Renders one sparse `tile_size × tile_size` rubylith overlay tile for the active local mask.
pub fn render_local_mask_tile_rgba8(
    mask: &CameraRawMask,
    tx: i32,
    ty: i32,
    tile_size: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let x0 = tx.checked_mul(tile_size as i32)?;
    let y0 = ty.checked_mul(tile_size as i32)?;
    if x0 < 0 || y0 < 0 || x0 >= mask.width as i32 || y0 >= mask.height as i32 {
        return None;
    }
    let tw = tile_size.min(mask.width.saturating_sub(x0 as u32));
    let th = tile_size.min(mask.height.saturating_sub(y0 as u32));
    if tw == 0 || th == 0 {
        return None;
    }
    let inv_w = 1.0 / mask.width.max(1) as f32;
    let inv_h = 1.0 / mask.height.max(1) as f32;
    let mut rgba = vec![0u8; tw as usize * th as usize * 4];
    let mut any_cov = false;
    for row in 0..th {
        let y = y0 as u32 + row;
        let v = (y as f32 + 0.5) * inv_h;
        let row_off = row as usize * tw as usize * 4;
        for col in 0..tw {
            let x = x0 as u32 + col;
            let u = (x as f32 + 0.5) * inv_w;
            let cov = mask.coverage_at(x, y, [u, v]);
            if cov > 0.01 {
                any_cov = true;
                let off = row_off + col as usize * 4;
                rgba[off] = 235;
                rgba[off + 1] = 64;
                rgba[off + 2] = 52;
                rgba[off + 3] = (cov * 190.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
    any_cov.then_some((tw, th, rgba))
}
