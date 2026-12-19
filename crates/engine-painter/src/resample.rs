//! Image Size resampling filters, Exact / Pad & Fill modes, and premultiplied-alpha resamplers (`L2`, `0%` GUI).

use serde::{Deserialize, Serialize};

use crate::doc::MAX_CANVAS_SIDE;
use crate::geom::{PixelRect, PixelSize};
use crate::mask::LayerMask;
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

/// Resampling kernel selection for Image Size operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResampleFilter {
    Nearest,
    Bilinear,
    Bicubic,
    BicubicSmoother,
    BicubicSharper,
    BicubicAutomatic,
    Gaussian,
    #[default]
    Lanczos,
}

impl ResampleFilter {
    pub const ALL: [Self; 8] = [
        Self::Nearest,
        Self::Bilinear,
        Self::Bicubic,
        Self::BicubicSmoother,
        Self::BicubicSharper,
        Self::BicubicAutomatic,
        Self::Gaussian,
        Self::Lanczos,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Bilinear => "bilinear",
            Self::Bicubic => "bicubic",
            Self::BicubicSmoother => "bicubic_smoother",
            Self::BicubicSharper => "bicubic_sharper",
            Self::BicubicAutomatic => "bicubic_automatic",
            Self::Gaussian => "gaussian",
            Self::Lanczos => "lanczos",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "nearest" | "nearest_neighbor" => Some(Self::Nearest),
            "bilinear" => Some(Self::Bilinear),
            "bicubic" => Some(Self::Bicubic),
            "bicubic_smoother" => Some(Self::BicubicSmoother),
            "bicubic_sharper" => Some(Self::BicubicSharper),
            "bicubic_automatic" | "auto" => Some(Self::BicubicAutomatic),
            "gaussian" => Some(Self::Gaussian),
            "lanczos" | "lanczos3" => Some(Self::Lanczos),
            _ => None,
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Nearest => "painter.resize.filter.nearest",
            Self::Bilinear => "painter.resize.filter.bilinear",
            Self::Bicubic => "painter.resize.filter.bicubic",
            Self::BicubicSmoother => "painter.resize.filter.bicubic_smoother",
            Self::BicubicSharper => "painter.resize.filter.bicubic_sharper",
            Self::BicubicAutomatic => "painter.resize.filter.bicubic_automatic",
            Self::Gaussian => "painter.resize.filter.gaussian",
            Self::Lanczos => "painter.resize.filter.lanczos",
        }
    }

    /// Resolves `BicubicAutomatic` to `BicubicSmoother` (upscale), `BicubicSharper` (downscale), or `Bicubic`.
    pub fn resolve(self, old_size: PixelSize, new_size: PixelSize) -> Self {
        if self != Self::BicubicAutomatic {
            return self;
        }
        let old_area = u64::from(old_size.width) * u64::from(old_size.height);
        let new_area = u64::from(new_size.width) * u64::from(new_size.height);
        if new_area > old_area {
            Self::BicubicSmoother
        } else if new_area < old_area {
            Self::BicubicSharper
        } else {
            Self::Bicubic
        }
    }

    fn support(self) -> f64 {
        match self {
            Self::Nearest => 0.5,
            Self::Bilinear => 1.0,
            Self::Bicubic | Self::BicubicSmoother | Self::BicubicSharper | Self::BicubicAutomatic | Self::Gaussian => {
                2.0
            }
            Self::Lanczos => 3.0,
        }
    }

    fn weight(self, x: f64) -> f64 {
        let ax = x.abs();
        match self {
            Self::Nearest => f64::from(ax < 0.5),
            Self::Bilinear => (1.0 - ax).max(0.0),
            Self::Bicubic | Self::BicubicAutomatic => keys_cubic(ax, -0.5),
            Self::BicubicSharper => keys_cubic(ax, -0.75),
            Self::BicubicSmoother => mitchell_netravali(ax, 1.0 / 3.0, 1.0 / 3.0),
            Self::Gaussian => {
                if ax >= 2.0 {
                    0.0
                } else {
                    (-2.0 * ax * ax).exp()
                }
            }
            Self::Lanczos => lanczos3(ax),
        }
    }
}

fn keys_cubic(x: f64, a: f64) -> f64 {
    if x < 1.0 {
        ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        ((a * x - 5.0 * a) * x + 8.0 * a) * x - 4.0 * a
    } else {
        0.0
    }
}

fn mitchell_netravali(x: f64, b: f64, c: f64) -> f64 {
    if x < 1.0 {
        ((12.0 - 9.0 * b - 6.0 * c) * x * x * x + (-18.0 + 12.0 * b + 6.0 * c) * x * x + (6.0 - 2.0 * b)) / 6.0
    } else if x < 2.0 {
        ((-b - 6.0 * c) * x * x * x + (6.0 * b + 30.0 * c) * x * x + (-12.0 * b - 48.0 * c) * x + (8.0 * b + 24.0 * c))
            / 6.0
    } else {
        0.0
    }
}

fn lanczos3(x: f64) -> f64 {
    if x < 1e-8 {
        return 1.0;
    }
    if x >= 3.0 {
        return 0.0;
    }
    let px = std::f64::consts::PI * x;
    let p3 = px / 3.0;
    (px.sin() / px) * (p3.sin() / p3)
}

/// How Image Size fits the source document into the target dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageResizeMode {
    #[default]
    Exact,
    PadFill,
}

impl ImageResizeMode {
    pub const ALL: [Self; 2] = [Self::Exact, Self::PadFill];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::PadFill => "pad_fill",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "exact" | "stretch" => Some(Self::Exact),
            "pad_fill" | "pad" | "fit" => Some(Self::PadFill),
            _ => None,
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Exact => "painter.resize.mode.exact",
            Self::PadFill => "painter.resize.mode.pad_fill",
        }
    }
}

/// Exact geometry preview for an Image Size operation, shared by overlays and commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSizePreview {
    pub old_size: PixelSize,
    pub new_size: PixelSize,
    pub content_rect: PixelRect,
    pub mode: ImageResizeMode,
    pub is_upscale: bool,
}

pub fn preview_image_size(old_size: PixelSize, new_w: u32, new_h: u32, mode: ImageResizeMode) -> ImageSizePreview {
    let new_size = PixelSize { width: new_w.clamp(1, MAX_CANVAS_SIDE), height: new_h.clamp(1, MAX_CANVAS_SIDE) };
    let content_rect = match mode {
        ImageResizeMode::Exact => PixelRect::from_size(new_size),
        ImageResizeMode::PadFill => {
            let sw = f64::from(old_size.width.max(1));
            let sh = f64::from(old_size.height.max(1));
            let dw = f64::from(new_size.width);
            let dh = f64::from(new_size.height);
            let scale = (dw / sw).min(dh / sh);
            let fit_w = (sw * scale).round().clamp(1.0, dw) as i32;
            let fit_h = (sh * scale).round().clamp(1.0, dh) as i32;
            let x0 = ((new_size.width as i32) - fit_w) / 2;
            let y0 = ((new_size.height as i32) - fit_h) / 2;
            PixelRect::new(x0, y0, x0 + fit_w, y0 + fit_h)
        }
    };
    let is_upscale = u64::from(content_rect.width()) * u64::from(content_rect.height())
        > u64::from(old_size.width) * u64::from(old_size.height);
    ImageSizePreview { old_size, new_size, content_rect, mode, is_upscale }
}

/// Resamples a sparse RGBA8 [`TiledSurface`] using premultiplied alpha so transparent edges stay clean.
pub fn resample_surface(
    src: &TiledSurface,
    old_size: PixelSize,
    new_size: PixelSize,
    filter: ResampleFilter,
) -> TiledSurface {
    if src.is_empty() || old_size.width == 0 || old_size.height == 0 || new_size.width == 0 || new_size.height == 0 {
        return TiledSurface::empty();
    }
    if old_size == new_size {
        return src.clone();
    }
    let resolved = filter.resolve(old_size, new_size);
    let support = resolved.support();
    let sx = f64::from(old_size.width) / f64::from(new_size.width);
    let sy = f64::from(old_size.height) / f64::from(new_size.height);
    let max_x = (old_size.width - 1) as i32;
    let max_y = (old_size.height - 1) as i32;

    if resolved == ResampleFilter::Nearest {
        let mut out = TiledSurface::empty();
        for y in 0..new_size.height {
            let src_y = (((f64::from(y) + 0.5) * sy).floor() as i32).clamp(0, max_y);
            for x in 0..new_size.width {
                let src_x = (((f64::from(x) + 0.5) * sx).floor() as i32).clamp(0, max_x);
                let px = src.read_pixel(src_x, src_y);
                if px[3] != 0 {
                    out.write_pixel(x as i32, y as i32, px);
                }
            }
        }
        return out;
    }

    let kernel_scale_x = sx.max(1.0);
    let kernel_scale_y = sy.max(1.0);
    let rad_x = (support * kernel_scale_x).ceil() as i32;
    let rad_y = (support * kernel_scale_y).ceil() as i32;
    let mut out = TiledSurface::empty();
    let mut x_weights = Vec::with_capacity((rad_x * 2 + 2) as usize);
    let mut y_weights = Vec::with_capacity((rad_y * 2 + 2) as usize);

    for y in 0..new_size.height {
        let cy = (f64::from(y) + 0.5) * sy - 0.5;
        fill_weights(cy, max_y, kernel_scale_y, rad_y, resolved, &mut y_weights);
        for x in 0..new_size.width {
            let cx = (f64::from(x) + 0.5) * sx - 0.5;
            fill_weights(cx, max_x, kernel_scale_x, rad_x, resolved, &mut x_weights);
            let mut sum_r = 0.0f64;
            let mut sum_g = 0.0f64;
            let mut sum_b = 0.0f64;
            let mut sum_a = 0.0f64;
            for &(sy_i, wy) in &y_weights {
                for &(sx_i, wx) in &x_weights {
                    let w = wx * wy;
                    let px = src.read_pixel(sx_i, sy_i);
                    let a = f64::from(px[3]) / 255.0;
                    sum_r += (f64::from(px[0]) / 255.0) * a * w;
                    sum_g += (f64::from(px[1]) / 255.0) * a * w;
                    sum_b += (f64::from(px[2]) / 255.0) * a * w;
                    sum_a += a * w;
                }
            }
            let out_a = sum_a.clamp(0.0, 1.0);
            if out_a > 1e-4 {
                let r = (sum_r / out_a).clamp(0.0, 1.0);
                let g = (sum_g / out_a).clamp(0.0, 1.0);
                let b = (sum_b / out_a).clamp(0.0, 1.0);
                out.write_pixel(
                    x as i32,
                    y as i32,
                    [
                        (r * 255.0).round() as u8,
                        (g * 255.0).round() as u8,
                        (b * 255.0).round() as u8,
                        (out_a * 255.0).round() as u8,
                    ],
                );
            }
        }
    }
    out
}

/// Resamples a single-channel 8-bit [`LayerMask`] using `filter`.
pub fn resample_mask(src: &LayerMask, old_size: PixelSize, new_size: PixelSize, filter: ResampleFilter) -> LayerMask {
    if old_size.width == 0 || old_size.height == 0 || new_size.width == 0 || new_size.height == 0 {
        return src.clone();
    }
    if old_size == new_size {
        return src.clone();
    }
    let resolved = filter.resolve(old_size, new_size);
    if resolved == ResampleFilter::Bilinear {
        return src.resized_bilinear(old_size, new_size);
    }
    let mut out = if src.default_value == 0 { LayerMask::hide_all() } else { LayerMask::reveal_all() };
    out.default_value = src.default_value;
    out.enabled = src.enabled;
    out.inverted = src.inverted;
    out.density = src.density;
    out.linked = src.linked;
    let sx = f64::from(old_size.width) / f64::from(new_size.width);
    let sy = f64::from(old_size.height) / f64::from(new_size.height);
    let max_x = (old_size.width - 1) as i32;
    let max_y = (old_size.height - 1) as i32;

    if resolved == ResampleFilter::Nearest {
        for y in 0..new_size.height {
            let src_y = (((f64::from(y) + 0.5) * sy).floor() as i32).clamp(0, max_y);
            for x in 0..new_size.width {
                let src_x = (((f64::from(x) + 0.5) * sx).floor() as i32).clamp(0, max_x);
                out.write_raw_byte(x as i32, y as i32, src.raw_byte_at(src_x, src_y));
            }
        }
        return out;
    }

    let support = resolved.support();
    let kernel_scale_x = sx.max(1.0);
    let kernel_scale_y = sy.max(1.0);
    let rad_x = (support * kernel_scale_x).ceil() as i32;
    let rad_y = (support * kernel_scale_y).ceil() as i32;
    let mut x_weights = Vec::with_capacity((rad_x * 2 + 2) as usize);
    let mut y_weights = Vec::with_capacity((rad_y * 2 + 2) as usize);
    for y in 0..new_size.height {
        let cy = (f64::from(y) + 0.5) * sy - 0.5;
        fill_weights(cy, max_y, kernel_scale_y, rad_y, resolved, &mut y_weights);
        for x in 0..new_size.width {
            let cx = (f64::from(x) + 0.5) * sx - 0.5;
            fill_weights(cx, max_x, kernel_scale_x, rad_x, resolved, &mut x_weights);
            let mut sum = 0.0f64;
            for &(sy_i, wy) in &y_weights {
                for &(sx_i, wx) in &x_weights {
                    sum += f64::from(src.raw_byte_at(sx_i, sy_i)) * wx * wy;
                }
            }
            out.write_raw_byte(x as i32, y as i32, sum.round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

/// Resamples a [`SelectionMask`] cleanly from `old_size` to `new_size` using `filter`.
pub fn resample_selection(
    src: &SelectionMask,
    old_size: PixelSize,
    new_size: PixelSize,
    filter: ResampleFilter,
) -> SelectionMask {
    if src.is_empty() || old_size.width == 0 || old_size.height == 0 || new_size.width == 0 || new_size.height == 0 {
        return SelectionMask::empty();
    }
    if old_size == new_size {
        return src.clone();
    }
    let resolved = filter.resolve(old_size, new_size);
    let sx = f64::from(old_size.width) / f64::from(new_size.width);
    let sy = f64::from(old_size.height) / f64::from(new_size.height);
    let max_x = (old_size.width - 1) as i32;
    let max_y = (old_size.height - 1) as i32;
    let mut cov = vec![0.0f32; (new_size.width as usize) * (new_size.height as usize)];

    if resolved == ResampleFilter::Nearest {
        for y in 0..new_size.height {
            let src_y = (((f64::from(y) + 0.5) * sy).floor() as i32).clamp(0, max_y);
            let row = (y as usize) * (new_size.width as usize);
            for x in 0..new_size.width {
                let src_x = (((f64::from(x) + 0.5) * sx).floor() as i32).clamp(0, max_x);
                cov[row + x as usize] = f32::from(src.byte_at(src_x, src_y)) / 255.0;
            }
        }
        return SelectionMask::from_coverage(&cov, new_size);
    }

    let support = resolved.support();
    let kernel_scale_x = sx.max(1.0);
    let kernel_scale_y = sy.max(1.0);
    let rad_x = (support * kernel_scale_x).ceil() as i32;
    let rad_y = (support * kernel_scale_y).ceil() as i32;
    let mut x_weights = Vec::with_capacity((rad_x * 2 + 2) as usize);
    let mut y_weights = Vec::with_capacity((rad_y * 2 + 2) as usize);
    for y in 0..new_size.height {
        let cy = (f64::from(y) + 0.5) * sy - 0.5;
        fill_weights(cy, max_y, kernel_scale_y, rad_y, resolved, &mut y_weights);
        let row = (y as usize) * (new_size.width as usize);
        for x in 0..new_size.width {
            let cx = (f64::from(x) + 0.5) * sx - 0.5;
            fill_weights(cx, max_x, kernel_scale_x, rad_x, resolved, &mut x_weights);
            let mut sum = 0.0f64;
            for &(sy_i, wy) in &y_weights {
                for &(sx_i, wx) in &x_weights {
                    sum += (f64::from(src.byte_at(sx_i, sy_i)) / 255.0) * wx * wy;
                }
            }
            cov[row + x as usize] = sum.clamp(0.0, 1.0) as f32;
        }
    }
    SelectionMask::from_coverage(&cov, new_size)
}

fn fill_weights(center: f64, max_idx: i32, scale: f64, radius: i32, filter: ResampleFilter, out: &mut Vec<(i32, f64)>) {
    out.clear();
    let start = center.floor() as i32 - radius;
    let end = center.floor() as i32 + radius + 1;
    let mut total = 0.0f64;
    for i in start..=end {
        let w = filter.weight((f64::from(i) - center) / scale);
        if w.abs() > 1e-8 {
            out.push((i.clamp(0, max_idx), w));
            total += w;
        }
    }
    if total.abs() > 1e-12 {
        let inv = 1.0 / total;
        for (_, w) in out.iter_mut() {
            *w *= inv;
        }
    } else {
        out.push((center.round().clamp(0.0, f64::from(max_idx)) as i32, 1.0));
    }
}
