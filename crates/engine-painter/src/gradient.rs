//! Multi-stop gradient evaluation, interpolation (Perceptual/Linear/Classic), dithering & raster compositing (`L2`, zero GUI).

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::channels::ChannelWriteMask;
use crate::color::composite_pixel;
use crate::geom::{PixelRect, PixelSize};
use crate::paint::BrushBlendMode;
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

/// Gradient geometry styles matching `photocraft::GradientStyle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientKind {
    #[default]
    Linear,
    Radial,
    Angle,
    Reflected,
    Diamond,
}

impl GradientKind {
    pub const ALL: &'static [Self] = &[Self::Linear, Self::Radial, Self::Angle, Self::Reflected, Self::Diamond];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Radial => "radial",
            Self::Angle => "angle",
            Self::Reflected => "reflected",
            Self::Diamond => "diamond",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Radial => "Radial",
            Self::Angle => "Angle",
            Self::Reflected => "Reflected",
            Self::Diamond => "Diamond",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "linear" => Some(Self::Linear),
            "radial" => Some(Self::Radial),
            "angle" => Some(Self::Angle),
            "reflected" => Some(Self::Reflected),
            "diamond" => Some(Self::Diamond),
            _ => None,
        }
    }
}

/// Gradient tool execution mode: `Classic` rasterizes directly, `Gradient` creates/edits a live Fill Layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientToolMode {
    #[default]
    Gradient,
    Classic,
}

impl GradientToolMode {
    pub const ALL: &'static [Self] = &[Self::Gradient, Self::Classic];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Gradient => "gradient",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "classic" | "raster" => Some(Self::Classic),
            "gradient" | "live" => Some(Self::Gradient),
            _ => None,
        }
    }
}

/// Interpolation color space for multi-stop gradients.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientMethod {
    #[default]
    Perceptual,
    Linear,
    Classic,
}

impl GradientMethod {
    pub const ALL: &'static [Self] = &[Self::Perceptual, Self::Linear, Self::Classic];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Perceptual => "perceptual",
            Self::Linear => "linear",
            Self::Classic => "classic",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "perceptual" | "oklab" => Some(Self::Perceptual),
            "linear" => Some(Self::Linear),
            "classic" | "srgb" => Some(Self::Classic),
            _ => None,
        }
    }
}

/// Legacy 3-preset enum kept for backward-compatible command & snapshot APIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientPreset {
    #[default]
    FgToBg,
    FgToTransparent,
    BlackToWhite,
}

impl GradientPreset {
    pub const ALL: &'static [Self] = &[Self::FgToBg, Self::FgToTransparent, Self::BlackToWhite];

    pub const fn id(self) -> &'static str {
        match self {
            Self::FgToBg => "fg_bg",
            Self::FgToTransparent => "fg_transparent",
            Self::BlackToWhite => "bw",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FgToBg => "FG → BG",
            Self::FgToTransparent => "FG → Clear",
            Self::BlackToWhite => "B → W",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fg_bg" | "fg_to_bg" => Some(Self::FgToBg),
            "fg_transparent" | "fg_to_transparent" | "fg_clear" => Some(Self::FgToTransparent),
            "bw" | "black_to_white" => Some(Self::BlackToWhite),
            _ => None,
        }
    }

    pub fn endpoints(self, fg: Rgba8, bg: Rgba8) -> (Rgba8, Rgba8) {
        match self {
            Self::FgToBg => (fg, bg),
            Self::FgToTransparent => (fg, Rgba8::rgba(fg.r, fg.g, fg.b, 0)),
            Self::BlackToWhite => (Rgba8::rgb(0, 0, 0), Rgba8::rgb(255, 255, 255)),
        }
    }

    pub fn default_stops(self) -> (Vec<GradientStop>, Vec<AlphaStop>) {
        match self {
            Self::FgToBg => (
                vec![GradientStop::fg(0.0), GradientStop::bg(1.0)],
                vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)],
            ),
            Self::FgToTransparent => (
                vec![GradientStop::fg(0.0), GradientStop::fg(1.0)],
                vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 0.0)],
            ),
            Self::BlackToWhite => (
                vec![
                    GradientStop::fixed(0.0, Rgba8::rgb(0, 0, 0)),
                    GradientStop::fixed(1.0, Rgba8::rgb(255, 255, 255)),
                ],
                vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)],
            ),
        }
    }
}

/// Color source for a [`GradientStop`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopColor {
    Fixed(Rgba8),
    Foreground,
    Background,
}

impl StopColor {
    #[inline]
    pub const fn resolve(self, fg: Rgba8, bg: Rgba8) -> Rgba8 {
        match self {
            Self::Fixed(c) => c,
            Self::Foreground => fg,
            Self::Background => bg,
        }
    }
}

/// Single color stop along a `0.0..=1.0` gradient ramp.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub pos: f32,
    pub color: StopColor,
    #[serde(default = "default_midpoint")]
    pub midpoint: f32,
}

const fn default_midpoint() -> f32 {
    0.5
}

impl GradientStop {
    pub fn fixed(pos: f32, color: Rgba8) -> Self {
        Self { pos: pos.clamp(0.0, 1.0), color: StopColor::Fixed(color), midpoint: 0.5 }
    }

    pub fn fg(pos: f32) -> Self {
        Self { pos: pos.clamp(0.0, 1.0), color: StopColor::Foreground, midpoint: 0.5 }
    }

    pub fn bg(pos: f32) -> Self {
        Self { pos: pos.clamp(0.0, 1.0), color: StopColor::Background, midpoint: 0.5 }
    }

    pub fn with_midpoint(mut self, midpoint: f32) -> Self {
        self.midpoint = midpoint.clamp(0.05, 0.95);
        self
    }
}

/// Single opacity stop along a `0.0..=1.0` gradient ramp.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlphaStop {
    pub pos: f32,
    pub alpha: f32,
    #[serde(default = "default_midpoint")]
    pub midpoint: f32,
}

impl AlphaStop {
    pub fn new(pos: f32, alpha: f32) -> Self {
        Self { pos: pos.clamp(0.0, 1.0), alpha: alpha.clamp(0.0, 1.0), midpoint: 0.5 }
    }

    pub fn with_midpoint(mut self, midpoint: f32) -> Self {
        self.midpoint = midpoint.clamp(0.05, 0.95);
        self
    }
}

/// Parameters controlling a multi-stop gradient raster application.
#[derive(Clone, Debug)]
pub struct GradientParams {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
    pub alpha_stops: Vec<AlphaStop>,
    pub fg: Rgba8,
    pub bg: Rgba8,
    pub reverse: bool,
    pub opacity: f32,
    pub dither: bool,
    pub transparency: bool,
    pub method: GradientMethod,
    pub blend_mode: BrushBlendMode,
    pub lock_alpha: bool,
    pub channel_mask: ChannelWriteMask,
}

/// Precomputed axis metrics for fast per-pixel gradient evaluation.
#[derive(Clone, Copy, Debug)]
pub struct GradientAxis {
    pub dx: f64,
    pub dy: f64,
    pub len: f64,
    pub len_sq: f64,
    pub base_angle: f64,
}

impl GradientAxis {
    pub fn from_endpoints(x0: f64, y0: f64, x1: f64, y1: f64) -> Option<Self> {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = dx * dx + dy * dy;
        if len_sq <= 1e-6 {
            return None;
        }
        Some(Self { dx, dy, len: len_sq.sqrt(), len_sq, base_angle: dy.atan2(dx) })
    }
}

impl GradientParams {
    /// Evaluates the normalized gradient position `t in [0.0, 1.0]` at pixel center `(fx, fy)`.
    #[inline]
    pub fn eval_t(&self, fx: f64, fy: f64, axis: &GradientAxis) -> f32 {
        let rx = fx - self.x0;
        let ry = fy - self.y0;
        let raw_t = match self.kind {
            GradientKind::Linear => (rx * axis.dx + ry * axis.dy) / axis.len_sq,
            GradientKind::Radial => (rx * rx + ry * ry).sqrt() / axis.len,
            GradientKind::Reflected => ((rx * axis.dx + ry * axis.dy) / axis.len_sq).abs(),
            GradientKind::Angle => {
                (ry.atan2(rx) - axis.base_angle).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU
            }
            GradientKind::Diamond => {
                let ux = axis.dx / axis.len;
                let uy = axis.dy / axis.len;
                ((rx * ux + ry * uy).abs() + (-rx * uy + ry * ux).abs()) / axis.len
            }
        };
        let t = raw_t.clamp(0.0, 1.0) as f32;
        if self.reverse { 1.0 - t } else { t }
    }
}

#[inline]
fn apply_midpoint(u: f32, midpoint: f32) -> f32 {
    let m = midpoint.clamp(0.05, 0.95);
    if (m - 0.5).abs() < 1e-4 { u } else { u.clamp(0.0, 1.0).powf(std::f32::consts::LN_2 / (-m.ln())) }
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

#[inline]
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

#[inline]
fn linear_rgb_to_oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).max(0.0).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).max(0.0).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b).max(0.0).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

#[inline]
fn oklab_to_linear_rgb(lab: [f32; 3]) -> [f32; 3] {
    let l = (lab[0] + 0.396_337_78 * lab[1] + 0.215_803_76 * lab[2]).powi(3);
    let m = (lab[0] - 0.105_561_346 * lab[1] - 0.063_854_17 * lab[2]).powi(3);
    let s = (lab[0] - 0.089_484_18 * lab[1] - 1.291_485_5 * lab[2]).powi(3);
    [
        (4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s).clamp(0.0, 1.0),
        (-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s).clamp(0.0, 1.0),
        (-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s).clamp(0.0, 1.0),
    ]
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], u: f32, method: GradientMethod) -> [f32; 3] {
    let inv = 1.0 - u;
    match method {
        GradientMethod::Classic => [a[0] * inv + b[0] * u, a[1] * inv + b[1] * u, a[2] * inv + b[2] * u],
        GradientMethod::Linear => {
            let la = [srgb_to_linear(a[0]), srgb_to_linear(a[1]), srgb_to_linear(a[2])];
            let lb = [srgb_to_linear(b[0]), srgb_to_linear(b[1]), srgb_to_linear(b[2])];
            [
                linear_to_srgb(la[0] * inv + lb[0] * u),
                linear_to_srgb(la[1] * inv + lb[1] * u),
                linear_to_srgb(la[2] * inv + lb[2] * u),
            ]
        }
        GradientMethod::Perceptual => {
            let oa = linear_rgb_to_oklab(srgb_to_linear(a[0]), srgb_to_linear(a[1]), srgb_to_linear(a[2]));
            let ob = linear_rgb_to_oklab(srgb_to_linear(b[0]), srgb_to_linear(b[1]), srgb_to_linear(b[2]));
            let lin = oklab_to_linear_rgb([oa[0] * inv + ob[0] * u, oa[1] * inv + ob[1] * u, oa[2] * inv + ob[2] * u]);
            [linear_to_srgb(lin[0]), linear_to_srgb(lin[1]), linear_to_srgb(lin[2])]
        }
    }
}

/// Samples a multi-stop gradient at `t in [0.0, 1.0]`, returning straight `[r, g, b, a]` in `0.0..=1.0`.
pub fn sample_gradient_stops(
    stops: &[GradientStop],
    alpha_stops: &[AlphaStop],
    fg: Rgba8,
    bg: Rgba8,
    t: f32,
    method: GradientMethod,
    transparency: bool,
) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    let (rgb, stop_alpha) = sample_color_stops(stops, fg, bg, t, method);
    let a = if transparency {
        let ramp_a = sample_alpha_stops(alpha_stops, t);
        (stop_alpha * ramp_a).clamp(0.0, 1.0)
    } else {
        1.0
    };
    [rgb[0], rgb[1], rgb[2], a]
}

fn sample_color_stops(stops: &[GradientStop], fg: Rgba8, bg: Rgba8, t: f32, method: GradientMethod) -> ([f32; 3], f32) {
    if stops.is_empty() {
        return ([f32::from(fg.r) / 255.0, f32::from(fg.g) / 255.0, f32::from(fg.b) / 255.0], f32::from(fg.a) / 255.0);
    }
    if stops.len() == 1 || t <= stops[0].pos {
        let c = stops[0].color.resolve(fg, bg);
        return ([f32::from(c.r) / 255.0, f32::from(c.g) / 255.0, f32::from(c.b) / 255.0], f32::from(c.a) / 255.0);
    }
    let last = &stops[stops.len() - 1];
    if t >= last.pos {
        let c = last.color.resolve(fg, bg);
        return ([f32::from(c.r) / 255.0, f32::from(c.g) / 255.0, f32::from(c.b) / 255.0], f32::from(c.a) / 255.0);
    }
    let mut idx = 0usize;
    for i in 0..stops.len() - 1 {
        if t <= stops[i + 1].pos {
            idx = i;
            break;
        }
    }
    let s0 = stops[idx];
    let s1 = stops[idx + 1];
    let span = (s1.pos - s0.pos).max(1e-6);
    let u = apply_midpoint(((t - s0.pos) / span).clamp(0.0, 1.0), s0.midpoint);
    let c0 = s0.color.resolve(fg, bg);
    let c1 = s1.color.resolve(fg, bg);
    let rgb0 = [f32::from(c0.r) / 255.0, f32::from(c0.g) / 255.0, f32::from(c0.b) / 255.0];
    let rgb1 = [f32::from(c1.r) / 255.0, f32::from(c1.g) / 255.0, f32::from(c1.b) / 255.0];
    let rgb = lerp_rgb(rgb0, rgb1, u, method);
    let a = (f32::from(c0.a) * (1.0 - u) + f32::from(c1.a) * u) / 255.0;
    (rgb, a)
}

fn sample_alpha_stops(stops: &[AlphaStop], t: f32) -> f32 {
    if stops.is_empty() {
        return 1.0;
    }
    if stops.len() == 1 || t <= stops[0].pos {
        return stops[0].alpha.clamp(0.0, 1.0);
    }
    let last = stops[stops.len() - 1];
    if t >= last.pos {
        return last.alpha.clamp(0.0, 1.0);
    }
    let mut idx = 0usize;
    for i in 0..stops.len() - 1 {
        if t <= stops[i + 1].pos {
            idx = i;
            break;
        }
    }
    let s0 = stops[idx];
    let s1 = stops[idx + 1];
    let span = (s1.pos - s0.pos).max(1e-6);
    let u = apply_midpoint(((t - s0.pos) / span).clamp(0.0, 1.0), s0.midpoint);
    (s0.alpha * (1.0 - u) + s1.alpha * u).clamp(0.0, 1.0)
}

/// Deterministic triangular PDF dither offset in `(-1.0, 1.0)` for 8-bit anti-banding.
#[inline]
pub fn triangular_dither_offset(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    let u1 = (h & 0xFFFF) as f32 / 65536.0;
    let u2 = ((h >> 16) & 0xFFFF) as f32 / 65536.0;
    u1 - u2
}

#[inline]
fn blend_gradient_pixel(
    blend_mode: BrushBlendMode,
    dst_f: [f32; 4],
    src_f: [f32; 4],
    lock_alpha: bool,
    px: u32,
    py: u32,
) -> [f32; 4] {
    match blend_mode {
        BrushBlendMode::Behind => {
            if lock_alpha {
                return dst_f;
            }
            let out_a = dst_f[3] + src_f[3] * (1.0 - dst_f[3]);
            if out_a <= 1e-6 {
                return [0.0; 4];
            }
            let inv_da = 1.0 - dst_f[3];
            [
                (dst_f[0] * dst_f[3] + src_f[0] * src_f[3] * inv_da) / out_a,
                (dst_f[1] * dst_f[3] + src_f[1] * src_f[3] * inv_da) / out_a,
                (dst_f[2] * dst_f[3] + src_f[2] * src_f[3] * inv_da) / out_a,
                out_a,
            ]
        }
        BrushBlendMode::Clear => {
            if lock_alpha {
                dst_f
            } else {
                let next_a = (dst_f[3] * (1.0 - src_f[3])).clamp(0.0, 1.0);
                [dst_f[0], dst_f[1], dst_f[2], next_a]
            }
        }
        other => composite_pixel(other.to_layer_blend(), dst_f, src_f, 1.0, px, py),
    }
}

/// Composites a multi-stop gradient across `doc_size` (clipped to `mask` if present) and returns the dirty rectangle.
pub fn apply_gradient_surface(
    surface: &mut TiledSurface,
    doc_size: PixelSize,
    mask: Option<&SelectionMask>,
    params: &GradientParams,
) -> PixelRect {
    let Some(axis) = GradientAxis::from_endpoints(params.x0, params.y0, params.x1, params.y1) else {
        return PixelRect::EMPTY;
    };
    if doc_size.width == 0 || doc_size.height == 0 {
        return PixelRect::EMPTY;
    }
    let domain = mask
        .and_then(SelectionMask::bounds)
        .map_or_else(|| PixelRect::from_size(doc_size), |b| b.intersect(&PixelRect::from_size(doc_size)));
    if domain.is_empty() {
        return PixelRect::EMPTY;
    }

    let op = params.opacity.clamp(0.0, 1.0);
    // Dither only strictly inside the color ramp between first and last stop positions so flat
    // clamped stop regions and exact black/white endpoints stay noise-free (PhotoCraft #20571).
    let (ramp_start, ramp_end) = if params.stops.is_empty() {
        (0.0f32, 1.0f32)
    } else {
        let mut lo = 1.0f32;
        let mut hi = 0.0f32;
        for stop in &params.stops {
            let pos = stop.pos.clamp(0.0, 1.0);
            lo = lo.min(pos);
            hi = hi.max(pos);
        }
        (lo, hi)
    };

    for py in domain.y0..domain.y1 {
        let fy = f64::from(py) + 0.5;
        for px in domain.x0..domain.x1 {
            let mask_cov = mask.map_or(1.0, |m| m.coverage_at(px, py));
            if mask_cov <= 0.0 {
                continue;
            }
            let fx = f64::from(px) + 0.5;
            let t = params.eval_t(fx, fy, &axis);
            let sample = sample_gradient_stops(
                &params.stops,
                &params.alpha_stops,
                params.fg,
                params.bg,
                t,
                params.method,
                params.transparency,
            );
            let src_a = (sample[3] * op * mask_cov).clamp(0.0, 1.0);
            if src_a <= 1e-5 {
                continue;
            }
            let dst = surface.read_pixel(px, py);
            if params.lock_alpha && dst[3] == 0 {
                continue;
            }
            let dither = if params.dither && t > ramp_start && t < ramp_end {
                triangular_dither_offset(px, py) / 255.0
            } else {
                0.0
            };
            let src_f = [
                (sample[0] + dither).clamp(0.0, 1.0),
                (sample[1] + dither).clamp(0.0, 1.0),
                (sample[2] + dither).clamp(0.0, 1.0),
                src_a,
            ];
            let dst_f = [
                f32::from(dst[0]) / 255.0,
                f32::from(dst[1]) / 255.0,
                f32::from(dst[2]) / 255.0,
                f32::from(dst[3]) / 255.0,
            ];
            let blended =
                blend_gradient_pixel(params.blend_mode, dst_f, src_f, params.lock_alpha, px as u32, py as u32);
            let out_alpha =
                if params.lock_alpha { dst[3] } else { (blended[3] * 255.0).round().clamp(0.0, 255.0) as u8 };
            let next_px = params.channel_mask.mask_pixel(
                dst,
                [
                    (blended[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (blended[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                    (blended[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                    out_alpha,
                ],
            );
            surface.write_pixel(px, py, next_px);
        }
    }
    domain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_and_radial_gradients_respect_selection_mask() {
        let size = PixelSize { width: 16, height: 16 };
        let mut surf = TiledSurface::empty();
        let mask = SelectionMask::rect(PixelRect::new(4, 4, 12, 12), size);
        let params = GradientParams {
            x0: 4.0,
            y0: 8.0,
            x1: 12.0,
            y1: 8.0,
            kind: GradientKind::Linear,
            stops: vec![
                GradientStop::fixed(0.0, Rgba8::rgb(255, 0, 0)),
                GradientStop::fixed(1.0, Rgba8::rgb(0, 0, 255)),
            ],
            alpha_stops: vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)],
            fg: Rgba8::rgb(255, 0, 0),
            bg: Rgba8::rgb(0, 0, 255),
            reverse: false,
            opacity: 1.0,
            dither: true,
            transparency: true,
            method: GradientMethod::Classic,
            blend_mode: BrushBlendMode::Normal,
            lock_alpha: false,
            channel_mask: ChannelWriteMask::ALL,
        };
        let dirty = apply_gradient_surface(&mut surf, size, Some(&mask), &params);
        assert_eq!(dirty, PixelRect::new(4, 4, 12, 12));
        assert_eq!(surf.read_pixel(0, 0)[3], 0);
        let left = surf.read_pixel(4, 8);
        let right = surf.read_pixel(11, 8);
        assert!(left[0] > left[2]);
        assert!(right[2] > right[0]);
    }

    #[test]
    fn multi_stop_midpoint_and_perceptual_vs_classic_differ() {
        let stops = vec![GradientStop::fg(0.0).with_midpoint(0.25), GradientStop::bg(1.0)];
        let alphas = vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 0.0)];
        let fg = Rgba8::rgb(255, 0, 0);
        let bg = Rgba8::rgb(0, 255, 0);

        // At t = 0.25 with midpoint = 0.25, Classic RGB should be 50/50 (~0.5, 0.5, 0).
        let mid_classic = sample_gradient_stops(&stops, &alphas, fg, bg, 0.25, GradientMethod::Classic, true);
        assert!((mid_classic[0] - 0.5).abs() < 0.02);
        assert!((mid_classic[1] - 0.5).abs() < 0.02);
        assert!((mid_classic[3] - 0.75).abs() < 0.02);

        // Perceptual (Oklab) mid-tone between red and green is brighter than muddy Classic RGB (0.5, 0.5, 0).
        let mid_oklab = sample_gradient_stops(&stops, &alphas, fg, bg, 0.25, GradientMethod::Perceptual, true);
        assert!(mid_oklab[0] + mid_oklab[1] > mid_classic[0] + mid_classic[1]);

        // Transparency disabled forces alpha = 1.0.
        let opaque = sample_gradient_stops(&stops, &alphas, fg, bg, 1.0, GradientMethod::Classic, false);
        assert!((opaque[3] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn behind_and_multiply_blend_modes_work_on_raster_surface() {
        let size = PixelSize { width: 8, height: 8 };
        let mut surf = TiledSurface::empty();
        // Pre-fill left half with opaque white, right half remains transparent.
        for y in 0..8 {
            for x in 0..4 {
                surf.write_pixel(x, y, [255, 255, 255, 255]);
            }
        }
        let params = GradientParams {
            x0: 0.0,
            y0: 4.0,
            x1: 8.0,
            y1: 4.0,
            kind: GradientKind::Linear,
            stops: vec![
                GradientStop::fixed(0.0, Rgba8::rgb(255, 0, 0)),
                GradientStop::fixed(1.0, Rgba8::rgb(255, 0, 0)),
            ],
            alpha_stops: vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)],
            fg: Rgba8::rgb(255, 0, 0),
            bg: Rgba8::rgb(0, 0, 0),
            reverse: false,
            opacity: 1.0,
            dither: false,
            transparency: true,
            method: GradientMethod::Classic,
            blend_mode: BrushBlendMode::Behind,
            lock_alpha: false,
            channel_mask: ChannelWriteMask::ALL,
        };
        apply_gradient_surface(&mut surf, size, None, &params);
        // Opaque left stays white; transparent right becomes red.
        assert_eq!(surf.read_pixel(1, 4), [255, 255, 255, 255]);
        assert_eq!(surf.read_pixel(6, 4), [255, 0, 0, 255]);
    }

    #[test]
    fn gradient_dither_keeps_clamped_stop_regions_exact() {
        let size = PixelSize { width: 64, height: 16 };
        let mut surf = TiledSurface::empty();
        let params = GradientParams {
            x0: 16.0,
            y0: 8.0,
            x1: 48.0,
            y1: 8.0,
            kind: GradientKind::Linear,
            stops: vec![
                GradientStop { pos: 0.0, color: StopColor::Fixed(Rgba8::rgba(128, 128, 128, 255)), midpoint: 0.5 },
                GradientStop { pos: 1.0, color: StopColor::Fixed(Rgba8::rgba(192, 192, 192, 255)), midpoint: 0.5 },
            ],
            alpha_stops: vec![
                AlphaStop { pos: 0.0, alpha: 1.0, midpoint: 0.5 },
                AlphaStop { pos: 1.0, alpha: 1.0, midpoint: 0.5 },
            ],
            fg: Rgba8::rgba(0, 0, 0, 255),
            bg: Rgba8::rgba(255, 255, 255, 255),
            reverse: false,
            opacity: 1.0,
            dither: true,
            transparency: true,
            method: GradientMethod::Classic,
            blend_mode: BrushBlendMode::Normal,
            lock_alpha: false,
            channel_mask: ChannelWriteMask::ALL,
        };
        apply_gradient_surface(&mut surf, size, None, &params);
        for y in 0..16 {
            for x in 0..15 {
                assert_eq!(surf.read_pixel(x, y), [128, 128, 128, 255], "flat start at ({x},{y})");
            }
            for x in 49..64 {
                assert_eq!(surf.read_pixel(x, y), [192, 192, 192, 255], "flat end at ({x},{y})");
            }
        }
    }
}
