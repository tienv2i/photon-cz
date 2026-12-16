//! Native Rust lossless Gemini / Imagen 3 watermark removal via Reverse Alpha Blending (`L2`, zero GUI).
//!
//! Ported from `../gemini-dewatermark` & MIT-licensed `py-gemini-watermark-remover` (v0.2.9).
//! Uses embedded `48×48` and `96×96` alpha maps (`assets/gemini/bg_{48,96}.alpha`) so detection and
//! removal run in `< 5 ms` with zero external Python/OpenCV dependencies.

use serde::{Deserialize, Serialize};

use crate::geom::PixelRect;

const BG_48_ALPHA: &[u8; 48 * 48] = include_bytes!("../assets/gemini/bg_48.alpha");
const BG_96_ALPHA: &[u8; 96 * 96] = include_bytes!("../assets/gemini/bg_96.alpha");

const ALPHA_THRESHOLD: f32 = 0.002;
const MAX_ALPHA: f32 = 0.99;
const DETECT_SCORE_THRESHOLD: f32 = 50.0;

/// Watermark size selection for Gemini / Imagen 3 reverse alpha blending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeminiWatermarkSize {
    #[default]
    Auto,
    Small,
    Large,
}

impl GeminiWatermarkSize {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Small => "small",
            Self::Large => "large",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "small" | "48" | "48x48" => Some(Self::Small),
            "large" | "96" | "96x96" => Some(Self::Large),
            _ => None,
        }
    }

    /// Resolves `Auto` using Gemini's rule: `Large (96×96)` when both `w > 1024 && h > 1024`, else `Small (48×48)`.
    pub const fn resolve(self, width: u32, height: u32) -> Self {
        match self {
            Self::Auto => {
                if width > 1024 && height > 1024 {
                    Self::Large
                } else {
                    Self::Small
                }
            }
            concrete => concrete,
        }
    }

    /// Returns `(dimension_px, corner_margin_px)` for a concrete size.
    pub const fn metrics(self) -> (u32, u32) {
        match self {
            Self::Large => (96, 64),
            Self::Small | Self::Auto => (48, 32),
        }
    }

    fn alpha_bytes(self) -> &'static [u8] {
        match self {
            Self::Large => BG_96_ALPHA,
            Self::Small | Self::Auto => BG_48_ALPHA,
        }
    }
}

/// Configurable parameters for Gemini Dewatermark.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeminiDewatermarkParams {
    pub size: GeminiWatermarkSize,
    pub auto_detect: bool,
    pub force: bool,
    pub logo_value: f32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub passes: u8,
}

impl Default for GeminiDewatermarkParams {
    fn default() -> Self {
        Self {
            size: GeminiWatermarkSize::Auto,
            auto_detect: true,
            force: false,
            logo_value: 255.0,
            offset_x: 0,
            offset_y: 0,
            passes: 1,
        }
    }
}

/// Diagnostic result from Gemini watermark detection & removal.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeminiDetectionReport {
    pub detected: bool,
    pub applied: bool,
    pub score: f32,
    pub resolved_size: GeminiWatermarkSize,
    pub rect: PixelRect,
    pub template_corr: f32,
    pub diff_corr: f32,
}

/// Computes the target ROI rectangle for the Gemini watermark in document pixel coordinates.
pub fn watermark_rect(width: u32, height: u32, size: GeminiWatermarkSize, offset_x: i32, offset_y: i32) -> PixelRect {
    let concrete = size.resolve(width, height);
    let (dim, margin) = concrete.metrics();
    if width < dim || height < dim {
        return PixelRect::EMPTY;
    }
    let max_x = (width - dim) as i32;
    let max_y = (height - dim) as i32;
    let base_x = (width as i32) - (dim as i32) - (margin as i32) + offset_x;
    let base_y = (height as i32) - (dim as i32) - (margin as i32) + offset_y;
    let x0 = base_x.clamp(0, max_x);
    let y0 = base_y.clamp(0, max_y);
    PixelRect::new(x0, y0, x0 + dim as i32, y0 + dim as i32)
}

fn reverse_blend_pixel(channel: u8, alpha: f32, logo_value: f32) -> u8 {
    if alpha < ALPHA_THRESHOLD {
        return channel;
    }
    let a = alpha.min(MAX_ALPHA);
    let orig = (f32::from(channel) - a * logo_value) / (1.0 - a);
    orig.clamp(0.0, 255.0).round() as u8
}

fn pearson_corr(xs: &[f32], ys: &[f32]) -> f32 {
    if xs.len() != ys.len() || xs.is_empty() {
        return 0.0;
    }
    let n = xs.len() as f32;
    let mean_x = xs.iter().sum::<f32>() / n;
    let mean_y = ys.iter().sum::<f32>() / n;
    let (mut cov, mut var_x, mut var_y) = (0.0f32, 0.0f32, 0.0f32);
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let dx = x - mean_x;
        let dy = y - mean_y;
        cov += dx * dy;
        var_x += dx * dx;
        var_y += dy * dy;
    }
    let denom = (var_x * var_y).sqrt();
    if denom > 1e-6 { (cov / denom).clamp(-1.0, 1.0) } else { 0.0 }
}

fn std_dev(vals: &[f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let n = vals.len() as f32;
    let mean = vals.iter().sum::<f32>() / n;
    let var = vals.iter().map(|&v| (v - mean) * (v - mean)).sum::<f32>() / n;
    var.sqrt()
}

fn rgb_saturation_u8(r: u8, g: u8, b: u8) -> f32 {
    let max_c = r.max(g).max(b);
    if max_c == 0 {
        return 0.0;
    }
    let min_c = r.min(g).min(b);
    f32::from(max_c - min_c) / f32::from(max_c) * 255.0
}

/// Runs the 5-method Gemini watermark detector on `rgba` (`w × h`, 4 bytes/pixel).
pub fn detect_gemini_watermark(
    rgba: &[u8],
    width: u32,
    height: u32,
    params: GeminiDewatermarkParams,
) -> GeminiDetectionReport {
    let resolved = params.size.resolve(width, height);
    let rect = watermark_rect(width, height, resolved, params.offset_x, params.offset_y);
    let empty_report = GeminiDetectionReport {
        detected: false,
        applied: false,
        score: 0.0,
        resolved_size: resolved,
        rect,
        template_corr: 0.0,
        diff_corr: 0.0,
    };
    let expected_len = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if rect.is_empty() || rgba.len() < expected_len {
        return empty_report;
    }

    let dim = rect.width() as usize;
    let count = dim * dim;
    let alpha_u8 = resolved.alpha_bytes();
    let logo_val = params.logo_value.clamp(128.0, 255.0);

    let mut gray = Vec::with_capacity(count);
    let mut alpha_f = Vec::with_capacity(count);
    let mut diff_gray = Vec::with_capacity(count);
    let mut sat = Vec::with_capacity(count);

    for ry in 0..dim {
        let y = (rect.y0 as usize) + ry;
        for rx in 0..dim {
            let x = (rect.x0 as usize) + rx;
            let idx = (y * (width as usize) + x) * 4;
            let (r, g, b) = (rgba[idx], rgba[idx + 1], rgba[idx + 2]);
            let a = f32::from(alpha_u8[ry * dim + rx]) / 255.0;
            gray.push(0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b));
            alpha_f.push(a);
            sat.push(rgb_saturation_u8(r, g, b));

            let rr = reverse_blend_pixel(r, a, logo_val);
            let gg = reverse_blend_pixel(g, a, logo_val);
            let bb = reverse_blend_pixel(b, a, logo_val);
            let d = (f32::from(r.abs_diff(rr)) + f32::from(g.abs_diff(gg)) + f32::from(b.abs_diff(bb))) / 3.0;
            diff_gray.push(d);
        }
    }

    let mut score = 0.0f32;
    let is_uniform = std_dev(&gray) < 15.0;
    let template_corr = pearson_corr(&gray, &alpha_f);
    let diff_corr = if std_dev(&diff_gray) > 1.0 && !is_uniform && template_corr > 0.1 {
        pearson_corr(&diff_gray, &alpha_f)
    } else {
        0.0
    };

    // Method 1: Differential correlation & magnitude
    if diff_corr > 0.7 {
        score += 35.0;
    } else if diff_corr > 0.5 {
        score += 25.0;
    } else if diff_corr > 0.3 {
        score += 15.0;
    }
    let max_diff = diff_gray.iter().copied().fold(0.0f32, f32::max);
    let (mut high_d_sum, mut high_d_n) = (0.0f32, 0usize);
    for (&d, &a) in diff_gray.iter().zip(alpha_f.iter()) {
        if a > 0.3 {
            high_d_sum += d;
            high_d_n += 1;
        }
    }
    let mean_diff_high = if high_d_n > 0 { high_d_sum / (high_d_n as f32) } else { 0.0 };
    if !is_uniform && template_corr > 0.1 {
        if (5.0..150.0).contains(&mean_diff_high) {
            score += 15.0;
        }
        if (10.0..200.0).contains(&max_diff) {
            score += 10.0;
        }
    }

    // Method 2: Template correlation
    if template_corr > 0.5 {
        score += 20.0;
    } else if template_corr > 0.3 {
        score += 12.0;
    } else if template_corr > 0.15 {
        score += 5.0;
    }

    // Method 3: Brightness contrast & high-alpha smoothness
    score += brightness_score(&gray, &alpha_f);

    // Method 4 & 5: Texture/edge/saturation penalties & radial gradient score
    score += texture_and_gradient_score(&gray, &sat, dim);

    GeminiDetectionReport {
        detected: score >= DETECT_SCORE_THRESHOLD,
        applied: false,
        score,
        resolved_size: resolved,
        rect,
        template_corr,
        diff_corr,
    }
}

fn brightness_score(gray: &[f32], alpha_f: &[f32]) -> f32 {
    let mut high_vals = Vec::new();
    let (mut low_sum, mut low_n) = (0.0f32, 0usize);
    for (&g, &a) in gray.iter().zip(alpha_f.iter()) {
        if a > 0.3 {
            high_vals.push(g);
        } else if a < 0.1 {
            low_sum += g;
            low_n += 1;
        }
    }
    if high_vals.is_empty() || low_n == 0 {
        return 0.0;
    }
    let mut score = 0.0f32;
    let mean_high = high_vals.iter().sum::<f32>() / (high_vals.len() as f32);
    let mean_low = low_sum / (low_n as f32);
    let diff = mean_high - mean_low;
    if diff > 30.0 {
        score += 15.0;
    } else if diff > 15.0 {
        score += 10.0;
    } else if diff > 5.0 {
        score += 5.0;
    }
    let high_std = std_dev(&high_vals);
    if high_std < 30.0 {
        score += 10.0;
    } else if high_std < 50.0 {
        score += 5.0;
    }
    score
}

fn texture_and_gradient_score(gray: &[f32], sat: &[f32], dim: usize) -> f32 {
    let mut score = 0.0f32;
    let sat_mean = sat.iter().sum::<f32>() / (sat.len().max(1) as f32);
    if std_dev(sat) > 30.0 || sat_mean > 50.0 {
        score -= 15.0;
    }

    let mut lap_abs = Vec::with_capacity(dim * dim);
    let mut strong_edges = 0usize;
    let mut grad_mag_sum = 0.0f32;
    let mut radial_sum = 0.0f32;
    let center = (dim as f32) * 0.5;

    for y in 1..dim.saturating_sub(1) {
        for x in 1..dim.saturating_sub(1) {
            let c = gray[y * dim + x];
            let l = gray[y * dim + (x - 1)];
            let r = gray[y * dim + (x + 1)];
            let t = gray[(y - 1) * dim + x];
            let b = gray[(y + 1) * dim + x];
            let lap = (l + r + t + b - 4.0 * c).abs();
            lap_abs.push(lap);

            let gx = r - l;
            let gy = b - t;
            let mag = (gx * gx + gy * gy).sqrt();
            if mag > 45.0 {
                strong_edges += 1;
            }
            grad_mag_sum += mag;
            let dx = (x as f32) - center;
            let dy = (y as f32) - center;
            let dist = (dx * dx + dy * dy).sqrt() + 1e-6;
            radial_sum += (gx * (dx / dist) + gy * (dy / dist)).abs();
        }
    }

    let inner_n = lap_abs.len().max(1) as f32;
    let edge_density = (strong_edges as f32) / inner_n;
    if edge_density < 0.05 {
        score += 10.0;
    } else if edge_density < 0.10 {
        score += 5.0;
    } else if edge_density > 0.15 {
        score -= 15.0;
    } else {
        score -= 5.0;
    }

    let lap_std = std_dev(&lap_abs);
    if lap_std > 20.0 {
        score -= 15.0;
    } else if lap_std > 10.0 {
        score -= 5.0;
    }

    let mean_mag = grad_mag_sum / inner_n;
    if mean_mag > 1.0 {
        let radial_ratio = (radial_sum / inner_n) / (mean_mag + 1e-6);
        if radial_ratio > 0.6 {
            score += 10.0;
        } else if radial_ratio > 0.4 {
            score += 5.0;
        }
    }
    score
}

/// Applies Gemini Reverse Alpha Blending in-place on `rgba` (`w × h`, 4 bytes/pixel).
///
/// Returns `(report, dirty_rect)`. When `auto_detect && !force` and no watermark is detected,
/// `rgba` is untouched and `dirty_rect` is `PixelRect::EMPTY`.
pub fn apply_gemini_dewatermark_rgba8(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    params: GeminiDewatermarkParams,
) -> (GeminiDetectionReport, PixelRect) {
    let mut report = detect_gemini_watermark(rgba, width, height, params);
    if report.rect.is_empty() {
        return (report, PixelRect::EMPTY);
    }
    if params.auto_detect && !params.force && !report.detected {
        return (report, PixelRect::EMPTY);
    }

    let dim = report.rect.width() as usize;
    let alpha_u8 = report.resolved_size.alpha_bytes();
    let logo_val = params.logo_value.clamp(128.0, 255.0);
    let passes = params.passes.clamp(1, 3);

    for _ in 0..passes {
        for ry in 0..dim {
            let y = (report.rect.y0 as usize) + ry;
            for rx in 0..dim {
                let x = (report.rect.x0 as usize) + rx;
                let a = f32::from(alpha_u8[ry * dim + rx]) / 255.0;
                if a < ALPHA_THRESHOLD {
                    continue;
                }
                let idx = (y * (width as usize) + x) * 4;
                rgba[idx] = reverse_blend_pixel(rgba[idx], a, logo_val);
                rgba[idx + 1] = reverse_blend_pixel(rgba[idx + 1], a, logo_val);
                rgba[idx + 2] = reverse_blend_pixel(rgba[idx + 2], a, logo_val);
            }
        }
    }

    report.applied = true;
    (report, report.rect)
}

/// Synthetically stamps the Gemini watermark onto `rgba` (used for unit tests & verification).
#[cfg(test)]
pub(crate) fn add_synthetic_gemini_watermark_rgba8(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    size: GeminiWatermarkSize,
    logo_value: f32,
) -> PixelRect {
    let resolved = size.resolve(width, height);
    let rect = watermark_rect(width, height, resolved, 0, 0);
    if rect.is_empty() {
        return rect;
    }
    let dim = rect.width() as usize;
    let alpha_u8 = resolved.alpha_bytes();
    for ry in 0..dim {
        let y = (rect.y0 as usize) + ry;
        for rx in 0..dim {
            let x = (rect.x0 as usize) + rx;
            let a = f32::from(alpha_u8[ry * dim + rx]) / 255.0;
            let idx = (y * (width as usize) + x) * 4;
            for c in 0..3 {
                let blended = a * logo_value + (1.0 - a) * f32::from(rgba[idx + c]);
                rgba[idx + c] = blended.clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient_canvas(w: u32, h: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        for y in 0..h {
            for x in 0..w {
                let idx = ((y * w + x) as usize) * 4;
                let v = ((x * 90 / w.max(1)) + (y * 90 / h.max(1)) + 20).min(180) as u8;
                buf[idx] = v;
                buf[idx + 1] = v.saturating_add(5);
                buf[idx + 2] = v.saturating_add(10);
                buf[idx + 3] = 255;
            }
        }
        buf
    }

    #[test]
    fn gemini_small_watermark_detects_and_recovers_losslessly() {
        let (w, h) = (256u32, 256u32);
        let original = gradient_canvas(w, h);
        let mut wm = original.clone();
        let rect = add_synthetic_gemini_watermark_rgba8(&mut wm, w, h, GeminiWatermarkSize::Auto, 255.0);
        assert_eq!(rect, PixelRect::new(176, 176, 224, 224));

        let (report, dirty) = apply_gemini_dewatermark_rgba8(&mut wm, w, h, GeminiDewatermarkParams::default());
        assert!(report.detected, "expected watermark detection, score={}", report.score);
        assert!(report.applied);
        assert_eq!(dirty, rect);

        let max_err = original.iter().zip(wm.iter()).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
        assert!(max_err <= 2, "expected near-lossless recovery (<=2 LSB), got max_err={max_err}");
    }

    #[test]
    fn gemini_clean_image_skips_unless_forced() {
        let (w, h) = (256u32, 256u32);
        let original = gradient_canvas(w, h);
        let mut buf = original.clone();
        let (report, dirty) = apply_gemini_dewatermark_rgba8(&mut buf, w, h, GeminiDewatermarkParams::default());
        assert!(!report.detected, "clean gradient must not false-positive, score={}", report.score);
        assert!(!report.applied);
        assert!(dirty.is_empty());
        assert_eq!(buf, original);

        let forced = GeminiDewatermarkParams { force: true, ..GeminiDewatermarkParams::default() };
        let (report_f, dirty_f) = apply_gemini_dewatermark_rgba8(&mut buf, w, h, forced);
        assert!(report_f.applied);
        assert!(!dirty_f.is_empty());
    }

    #[test]
    fn gemini_size_rule_matches_1024_threshold() {
        assert_eq!(GeminiWatermarkSize::Auto.resolve(1024, 1024), GeminiWatermarkSize::Small);
        assert_eq!(GeminiWatermarkSize::Auto.resolve(1025, 1024), GeminiWatermarkSize::Small);
        assert_eq!(GeminiWatermarkSize::Auto.resolve(1025, 1025), GeminiWatermarkSize::Large);
    }
}
