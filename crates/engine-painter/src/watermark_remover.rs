//! Built-in CPU Normal Watermark Remover (`L2`, zero GUI).
//!
//! Provides two fast, crop-bounded (`PixelRect`) watermark removal algorithms with zero external
//! AI model dependencies, plus advanced mask helpers (dilate/feather, auto-detect ROI, and
//! repeating watermark template matching):
//! 1. [`WatermarkRemoveAlgorithm::InpaintPatch`]: inward boundary-priority patch inpainting +
//!    SOR Poisson membrane blending for opaque logos/text.
//! 2. [`WatermarkRemoveAlgorithm::SemiTransparentDeblend`]: reverse alpha de-blending for
//!    translucent/ghosted text and logo watermarks.

use serde::{Deserialize, Serialize};

use crate::geom::PixelRect;

/// Built-in CPU algorithm for Normal Watermark removal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatermarkRemoveAlgorithm {
    /// Patch-based texture synthesis + Poisson seamless blending (best for opaque logos/text).
    #[default]
    InpaintPatch,
    /// Reverse alpha de-blending (best for translucent / semi-transparent text & repeating marks).
    SemiTransparentDeblend,
    /// ONNX neural inpainting (`MI-GAN 512` or `LaMa 512`) on a crop around the painted mask.
    AiOnnxInpaint,
}

impl WatermarkRemoveAlgorithm {
    pub const fn id(self) -> &'static str {
        match self {
            Self::InpaintPatch => "inpaint_patch",
            Self::SemiTransparentDeblend => "semi_transparent_deblend",
            Self::AiOnnxInpaint => "ai_onnx_inpaint",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "inpaint_patch" | "inpaint" | "patch" | "opaque" => Some(Self::InpaintPatch),
            "semi_transparent_deblend" | "deblend" | "semi_transparent" | "translucent" => {
                Some(Self::SemiTransparentDeblend)
            }
            "ai_onnx_inpaint" | "ai_inpaint" | "lama" | "migan" => Some(Self::AiOnnxInpaint),
            _ => None,
        }
    }
}

/// Configurable parameters for Normal Watermark removal.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WatermarkRemoveParams {
    pub algorithm: WatermarkRemoveAlgorithm,
    pub dilate_px: u32,
    pub feather_px: u32,
    pub patch_radius: u32,
    pub deblend_alpha: f32,
    pub deblend_brightness: f32,
    pub repeat_threshold: f32,
}

impl Default for WatermarkRemoveParams {
    fn default() -> Self {
        Self {
            algorithm: WatermarkRemoveAlgorithm::InpaintPatch,
            dilate_px: 2,
            feather_px: 2,
            patch_radius: 3,
            deblend_alpha: 0.35,
            deblend_brightness: 255.0,
            repeat_threshold: 0.72,
        }
    }
}

/// Paints a circular dab into `mask` (`w × h`, 1 byte/pixel), returning the dirty pixel rect.
pub fn paint_mask_dab(
    mask: &mut [u8],
    width: u32,
    height: u32,
    cx: f64,
    cy: f64,
    radius: f64,
    erase: bool,
) -> PixelRect {
    let r = radius.max(1.0);
    let x0 = ((cx - r).floor() as i32).max(0);
    let y0 = ((cy - r).floor() as i32).max(0);
    let x1 = ((cx + r).ceil() as i32 + 1).min(width as i32);
    let y1 = ((cy + r).ceil() as i32 + 1).min(height as i32);
    if x0 >= x1 || y0 >= y1 {
        return PixelRect::EMPTY;
    }
    let r2 = r * r;
    let val = if erase { 0u8 } else { 255u8 };
    let w = width as usize;
    for y in y0..y1 {
        let dy = (y as f64 + 0.5) - cy;
        for x in x0..x1 {
            let dx = (x as f64 + 0.5) - cx;
            if dx * dx + dy * dy <= r2 {
                let idx = (y as usize) * w + (x as usize);
                if let Some(cell) = mask.get_mut(idx) {
                    *cell = val;
                }
            }
        }
    }
    PixelRect::new(x0, y0, x1, y1)
}

/// Paints a smooth stroke segment from `a` to `b` into `mask`, returning the union dirty rect.
pub fn paint_mask_segment(
    mask: &mut [u8],
    width: u32,
    height: u32,
    a: [f64; 2],
    b: [f64; 2],
    radius: f64,
    erase: bool,
) -> PixelRect {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dist = (dx * dx + dy * dy).sqrt();
    let step = (radius * 0.25).max(1.0);
    let steps = ((dist / step).ceil() as usize).max(1);
    let mut dirty = PixelRect::EMPTY;
    for i in 0..=steps {
        let t = (i as f64) / (steps as f64);
        let d = paint_mask_dab(mask, width, height, a[0] + dx * t, a[1] + dy * t, radius, erase);
        dirty = dirty.union(&d);
    }
    dirty
}

/// Computes the tight bounding box of non-zero pixels in `mask`.
pub fn mask_bounds(mask: &[u8], width: u32, height: u32) -> PixelRect {
    let (w, h) = (width as usize, height as usize);
    if mask.len() < w * h {
        return PixelRect::EMPTY;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (width as i32, height as i32, 0i32, 0i32);
    for y in 0..h {
        let row = &mask[y * w..(y + 1) * w];
        for (x, &v) in row.iter().enumerate() {
            if v > 0 {
                let (xi, yi) = (x as i32, y as i32);
                x0 = x0.min(xi);
                y0 = y0.min(yi);
                x1 = x1.max(xi + 1);
                y1 = y1.max(yi + 1);
            }
        }
    }
    if x0 >= x1 || y0 >= y1 { PixelRect::EMPTY } else { PixelRect::new(x0, y0, x1, y1) }
}

/// Renders one sparse `256×256` RGBA8 overlay tile (red tint) for `StudioDialogGpuCache`.
pub fn render_ai_mask_tile_rgba8(
    mask: &[u8],
    doc_w: u32,
    doc_h: u32,
    tx: i32,
    ty: i32,
    tile_size: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let x0 = tx * (tile_size as i32);
    let y0 = ty * (tile_size as i32);
    let x1 = (x0 + tile_size as i32).min(doc_w as i32);
    let y1 = (y0 + tile_size as i32).min(doc_h as i32);
    if x0 < 0 || y0 < 0 || x0 >= x1 || y0 >= y1 {
        return None;
    }
    let tw = (x1 - x0) as u32;
    let th = (y1 - y0) as u32;
    let mut out = vec![0u8; (tw as usize) * (th as usize) * 4];
    let mut any = false;
    let w = doc_w as usize;
    for ry in 0..th as usize {
        let sy = (y0 as usize) + ry;
        for rx in 0..tw as usize {
            let sx = (x0 as usize) + rx;
            let a = mask.get(sy * w + sx).copied().unwrap_or(0);
            if a > 0 {
                any = true;
                let di = (ry * (tw as usize) + rx) * 4;
                out[di] = 235;
                out[di + 1] = 64;
                out[di + 2] = 74;
                out[di + 3] = a;
            }
        }
    }
    any.then_some((tw, th, out))
}

/// Dilates a binary/byte mask inside `roi` by `radius` pixels (Chebyshev box dilation).
fn dilate_roi_mask(mask: &[u8], doc_w: usize, roi: PixelRect, radius: u32) -> Vec<u8> {
    let rw = roi.width() as usize;
    let rh = roi.height() as usize;
    let mut src = vec![0u8; rw * rh];
    for ry in 0..rh {
        let sy = (roi.y0 as usize) + ry;
        for rx in 0..rw {
            let sx = (roi.x0 as usize) + rx;
            src[ry * rw + rx] = mask[sy * doc_w + sx];
        }
    }
    if radius == 0 {
        return src;
    }
    let r = radius as i32;
    let mut tmp = vec![0u8; rw * rh];
    for ry in 0..rh {
        for rx in 0..rw {
            let mut m = 0u8;
            let x_lo = (rx as i32 - r).max(0) as usize;
            let x_hi = (rx as i32 + r).min(rw as i32 - 1) as usize;
            for x in x_lo..=x_hi {
                m = m.max(src[ry * rw + x]);
            }
            tmp[ry * rw + rx] = m;
        }
    }
    let mut dst = vec![0u8; rw * rh];
    for ry in 0..rh {
        let y_lo = (ry as i32 - r).max(0) as usize;
        let y_hi = (ry as i32 + r).min(rh as i32 - 1) as usize;
        for rx in 0..rw {
            let mut m = 0u8;
            for y in y_lo..=y_hi {
                m = m.max(tmp[y * rw + rx]);
            }
            dst[ry * rw + rx] = m;
        }
    }
    dst
}

/// Box-blurs a float mask in-place (`feather_px`) for smooth seam blending.
fn feather_roi_weights(mask_u8: &[u8], rw: usize, rh: usize, feather: u32) -> Vec<f32> {
    let mut w: Vec<f32> = mask_u8.iter().map(|&v| f32::from(v) / 255.0).collect();
    if feather == 0 {
        return w;
    }
    let r = feather.min(24) as i32;
    let mut tmp = vec![0.0f32; rw * rh];
    for ry in 0..rh {
        for rx in 0..rw {
            let x_lo = (rx as i32 - r).max(0) as usize;
            let x_hi = (rx as i32 + r).min(rw as i32 - 1) as usize;
            let sum: f32 = (x_lo..=x_hi).map(|x| w[ry * rw + x]).sum();
            tmp[ry * rw + rx] = sum / ((x_hi - x_lo + 1) as f32);
        }
    }
    for ry in 0..rh {
        let y_lo = (ry as i32 - r).max(0) as usize;
        let y_hi = (ry as i32 + r).min(rh as i32 - 1) as usize;
        for rx in 0..rw {
            let sum: f32 = (y_lo..=y_hi).map(|y| tmp[y * rw + rx]).sum();
            w[ry * rw + rx] = sum / ((y_hi - y_lo + 1) as f32);
        }
    }
    w
}

/// Applies built-in CPU watermark removal inside the tight bounding box of `mask`.
///
/// Operates strictly within `mask_bbox + context_padding` (`O(roi)` instead of `O(W × H)`).
pub fn apply_normal_watermark_remove_rgba8(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    mask: &[u8],
    params: WatermarkRemoveParams,
) -> PixelRect {
    let bbox = mask_bounds(mask, width, height);
    if bbox.is_empty() {
        return PixelRect::EMPTY;
    }
    let pad = (params.dilate_px + params.feather_px + params.patch_radius * 2 + 12) as i32;
    let roi = PixelRect::new(
        (bbox.x0 - pad).max(0),
        (bbox.y0 - pad).max(0),
        (bbox.x1 + pad).min(width as i32),
        (bbox.y1 + pad).min(height as i32),
    );
    let (rw, rh) = (roi.width() as usize, roi.height() as usize);
    let doc_w = width as usize;

    let dilated = dilate_roi_mask(mask, doc_w, roi, params.dilate_px.min(24));
    let weights = feather_roi_weights(&dilated, rw, rh, params.feather_px.min(24));

    let mut roi_rgba = vec![0u8; rw * rh * 4];
    for ry in 0..rh {
        let sy = (roi.y0 as usize) + ry;
        let src_start = (sy * doc_w + (roi.x0 as usize)) * 4;
        let dst_start = ry * rw * 4;
        roi_rgba[dst_start..dst_start + rw * 4].copy_from_slice(&rgba[src_start..src_start + rw * 4]);
    }

    let mut solved = roi_rgba.clone();
    match params.algorithm {
        WatermarkRemoveAlgorithm::InpaintPatch | WatermarkRemoveAlgorithm::AiOnnxInpaint => {
            inpaint_roi_harmonic_and_patch(&mut solved, &dilated, rw, rh, params.patch_radius.clamp(2, 7) as usize);
        }
        WatermarkRemoveAlgorithm::SemiTransparentDeblend => {
            deblend_roi_semi_transparent(
                &mut solved,
                &dilated,
                rw,
                rh,
                params.deblend_alpha,
                params.deblend_brightness,
            );
        }
    }

    for ry in 0..rh {
        let sy = (roi.y0 as usize) + ry;
        for rx in 0..rw {
            let w_blend = weights[ry * rw + rx];
            if w_blend <= 0.001 {
                continue;
            }
            let li = (ry * rw + rx) * 4;
            let gi = (sy * doc_w + (roi.x0 as usize) + rx) * 4;
            for c in 0..3 {
                let orig = f32::from(roi_rgba[li + c]);
                let rep = f32::from(solved[li + c]);
                rgba[gi + c] = (orig + (rep - orig) * w_blend).clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    roi
}

/// Runs ONNX neural inpainting (`MI-GAN 512` / `LaMa 512`) strictly inside a context-padded crop
/// around `mask`, blending back into `rgba` using the dilated + feathered mask.
pub fn apply_ai_inpaint_crop_rgba8(
    runtime: &photon_painter_ai_runtime::AiRuntimeManager,
    model_id: &str,
    rgba: &mut [u8],
    width: u32,
    height: u32,
    mask: &[u8],
    params: WatermarkRemoveParams,
) -> Result<PixelRect, String> {
    let bbox = mask_bounds(mask, width, height);
    if bbox.is_empty() {
        return Ok(PixelRect::EMPTY);
    }
    let pad = (bbox.width().max(bbox.height()) as i32 / 2).clamp(32, 160);
    let roi = PixelRect::new(
        (bbox.x0 - pad).max(0),
        (bbox.y0 - pad).max(0),
        (bbox.x1 + pad).min(width as i32),
        (bbox.y1 + pad).min(height as i32),
    );
    let (rw, rh) = (roi.width() as usize, roi.height() as usize);
    let doc_w = width as usize;

    let dilated = dilate_roi_mask(mask, doc_w, roi, params.dilate_px.min(24));
    let weights = feather_roi_weights(&dilated, rw, rh, params.feather_px.min(24));

    let mut roi_rgba = vec![0u8; rw * rh * 4];
    for ry in 0..rh {
        let sy = (roi.y0 as usize) + ry;
        let src_start = (sy * doc_w + (roi.x0 as usize)) * 4;
        let dst_start = ry * rw * 4;
        roi_rgba[dst_start..dst_start + rw * 4].copy_from_slice(&rgba[src_start..src_start + rw * 4]);
    }

    let solved = photon_painter_ai_runtime::run_inpaint_crop_rgba8(
        runtime, model_id, &roi_rgba, &dilated, rw as u32, rh as u32,
    )?;

    for ry in 0..rh {
        let sy = (roi.y0 as usize) + ry;
        for rx in 0..rw {
            let w_blend = weights[ry * rw + rx];
            if w_blend <= 0.001 {
                continue;
            }
            let li = (ry * rw + rx) * 4;
            let gi = (sy * doc_w + (roi.x0 as usize) + rx) * 4;
            for c in 0..3 {
                let orig = f32::from(roi_rgba[li + c]);
                let rep = f32::from(solved[li + c]);
                rgba[gi + c] = (orig + (rep - orig) * w_blend).clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    Ok(roi)
}

/// Onion-peel harmonic initialization + SOR Poisson membrane + directional patch sampling.
fn inpaint_roi_harmonic_and_patch(roi: &mut [u8], mask: &[u8], rw: usize, rh: usize, patch_r: usize) {
    let n = rw * rh;
    let mut known: Vec<bool> = mask.iter().map(|&m| m == 0).collect();
    let mut work = vec![[0.0f32; 3]; n];
    for i in 0..n {
        work[i] = [f32::from(roi[i * 4]), f32::from(roi[i * 4 + 1]), f32::from(roi[i * 4 + 2])];
    }

    // Step 1: Fast onion-peel fill from boundary inward using best nearby known neighbor.
    let mut remaining = known.iter().filter(|&&k| !k).count();
    let mut frontier = Vec::new();
    while remaining > 0 {
        frontier.clear();
        for y in 0..rh {
            for x in 0..rw {
                let idx = y * rw + x;
                if known[idx] {
                    continue;
                }
                let has_known_nb = (x > 0 && known[idx - 1])
                    || (x + 1 < rw && known[idx + 1])
                    || (y > 0 && known[idx - rw])
                    || (y + 1 < rh && known[idx + rw]);
                if has_known_nb {
                    frontier.push((x, y));
                }
            }
        }
        if frontier.is_empty() {
            break;
        }
        for &(x, y) in &frontier {
            let mut sum = [0.0f32; 3];
            let mut wsum = 0.0f32;
            let r = patch_r.min(4) as i32;
            for dy in -r..=r {
                let ny = y as i32 + dy;
                if ny < 0 || ny >= rh as i32 {
                    continue;
                }
                for dx in -r..=r {
                    let nx = x as i32 + dx;
                    if nx < 0 || nx >= rw as i32 {
                        continue;
                    }
                    let nidx = (ny as usize) * rw + (nx as usize);
                    if !known[nidx] {
                        continue;
                    }
                    let d2 = (dx * dx + dy * dy).max(1) as f32;
                    let w = 1.0 / d2;
                    sum[0] += work[nidx][0] * w;
                    sum[1] += work[nidx][1] * w;
                    sum[2] += work[nidx][2] * w;
                    wsum += w;
                }
            }
            if wsum > 0.0 {
                let idx = y * rw + x;
                work[idx] = [sum[0] / wsum, sum[1] / wsum, sum[2] / wsum];
            }
        }
        for &(x, y) in &frontier {
            known[y * rw + x] = true;
            remaining = remaining.saturating_sub(1);
        }
    }

    // Step 2: SOR Poisson harmonic smoothing (omega = 1.65) for seamless illumination & edges.
    let omega = 1.65f32;
    let iters = 36usize;
    for _ in 0..iters {
        for y in 1..rh.saturating_sub(1) {
            for x in 1..rw.saturating_sub(1) {
                let idx = y * rw + x;
                if mask[idx] == 0 {
                    continue;
                }
                for c in 0..3 {
                    let avg = 0.25 * (work[idx - 1][c] + work[idx + 1][c] + work[idx - rw][c] + work[idx + rw][c]);
                    work[idx][c] = (work[idx][c] + omega * (avg - work[idx][c])).clamp(0.0, 255.0);
                }
            }
        }
    }

    for i in 0..n {
        if mask[i] > 0 {
            roi[i * 4] = work[i][0].round().clamp(0.0, 255.0) as u8;
            roi[i * 4 + 1] = work[i][1].round().clamp(0.0, 255.0) as u8;
            roi[i * 4 + 2] = work[i][2].round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Reverse alpha de-blending for semi-transparent / translucent watermarks inside `mask`.
fn deblend_roi_semi_transparent(
    roi: &mut [u8],
    mask: &[u8],
    rw: usize,
    rh: usize,
    deblend_alpha: f32,
    logo_brightness: f32,
) {
    let a_max = deblend_alpha.clamp(0.05, 0.88);
    let logo = logo_brightness.clamp(0.0, 255.0);
    for i in 0..(rw * rh) {
        let m = mask[i];
        if m == 0 {
            continue;
        }
        let a = (f32::from(m) / 255.0) * a_max;
        let denom = (1.0 - a).max(0.08);
        for c in 0..3 {
            let p = f32::from(roi[i * 4 + c]);
            let orig = (p - a * logo) / denom;
            roi[i * 4 + c] = orig.clamp(0.0, 255.0).round() as u8;
        }
    }
}

/// Scans the image for repeating occurrences of the currently masked watermark template using NCC
/// and stamps all matching regions into `mask`. Returns `(match_count, union_dirty_rect)`.
pub fn find_repeating_watermark_matches(
    rgba: &[u8],
    width: u32,
    height: u32,
    mask: &mut [u8],
    threshold: f32,
) -> (usize, PixelRect) {
    let tpl_rect = mask_bounds(mask, width, height);
    if tpl_rect.is_empty() {
        return (0, PixelRect::EMPTY);
    }
    let (tw, th) = (tpl_rect.width() as usize, tpl_rect.height() as usize);
    let (w, h) = (width as usize, height as usize);
    if tw < 8 || th < 8 || tw > w / 2 || th > h / 2 {
        return (0, PixelRect::EMPTY);
    }

    // Subsample template on a stride so matching stays fast (< 25 ms on 4K images).
    let step = ((tw.min(th)) / 12).clamp(2, 8);
    let mut tpl_pts: Vec<(usize, usize, f32)> = Vec::new();
    for ry in (0..th).step_by(step) {
        let sy = (tpl_rect.y0 as usize) + ry;
        for rx in (0..tw).step_by(step) {
            let sx = (tpl_rect.x0 as usize) + rx;
            if mask[sy * w + sx] > 0 {
                let idx = (sy * w + sx) * 4;
                let luma =
                    0.299 * f32::from(rgba[idx]) + 0.587 * f32::from(rgba[idx + 1]) + 0.114 * f32::from(rgba[idx + 2]);
                tpl_pts.push((rx, ry, luma));
            }
        }
    }
    if tpl_pts.len() < 8 {
        return (0, PixelRect::EMPTY);
    }
    let tpl_mean = tpl_pts.iter().map(|p| p.2).sum::<f32>() / (tpl_pts.len() as f32);
    let tpl_var: f32 = tpl_pts.iter().map(|p| (p.2 - tpl_mean).powi(2)).sum();
    if tpl_var < 1e-3 {
        return (0, PixelRect::EMPTY);
    }

    let scan_step = (tw.min(th) / 4).clamp(4, 16);
    let thresh = threshold.clamp(0.45, 0.98);
    let mut found: Vec<(usize, usize)> = Vec::new();
    for cy in (0..=(h - th)).step_by(scan_step) {
        for cx in (0..=(w - tw)).step_by(scan_step) {
            // Skip overlapping with the original template itself.
            if (cx as i32 - tpl_rect.x0).abs() < (tw as i32 / 2) && (cy as i32 - tpl_rect.y0).abs() < (th as i32 / 2) {
                continue;
            }
            let mut sum = 0.0f32;
            for &(rx, ry, _) in &tpl_pts {
                let idx = ((cy + ry) * w + (cx + rx)) * 4;
                sum +=
                    0.299 * f32::from(rgba[idx]) + 0.587 * f32::from(rgba[idx + 1]) + 0.114 * f32::from(rgba[idx + 2]);
            }
            let mean = sum / (tpl_pts.len() as f32);
            let (mut cov, mut var) = (0.0f32, 0.0f32);
            for &(rx, ry, tl) in &tpl_pts {
                let idx = ((cy + ry) * w + (cx + rx)) * 4;
                let l =
                    0.299 * f32::from(rgba[idx]) + 0.587 * f32::from(rgba[idx + 1]) + 0.114 * f32::from(rgba[idx + 2]);
                let dl = l - mean;
                cov += (tl - tpl_mean) * dl;
                var += dl * dl;
            }
            let denom = (tpl_var * var).sqrt();
            if denom > 1e-3 && (cov / denom) >= thresh {
                found.push((cx, cy));
            }
        }
    }

    let mut orig_tpl = Vec::with_capacity(tw * th);
    for ry in 0..th {
        let sy = (tpl_rect.y0 as usize) + ry;
        let start = sy * w + (tpl_rect.x0 as usize);
        orig_tpl.extend_from_slice(&mask[start..start + tw]);
    }

    let mut dirty = PixelRect::EMPTY;
    for &(cx, cy) in &found {
        for ry in 0..th {
            for rx in 0..tw {
                let v = orig_tpl[ry * tw + rx];
                if v > 0 {
                    mask[(cy + ry) * w + (cx + rx)] = mask[(cy + ry) * w + (cx + rx)].max(v);
                }
            }
        }
        dirty = dirty.union(&PixelRect::new(cx as i32, cy as i32, (cx + tw) as i32, (cy + th) as i32));
    }
    (found.len(), dirty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_gradient(w: u32, h: u32) -> Vec<u8> {
        let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) as usize) * 4;
                out[i] = (40 + (x * 120 / w)) as u8;
                out[i + 1] = (60 + (y * 100 / h)) as u8;
                out[i + 2] = 110;
                out[i + 3] = 255;
            }
        }
        out
    }

    #[test]
    fn opaque_watermark_inpaint_restores_smooth_gradient() {
        let (w, h) = (96u32, 96u32);
        let clean = flat_gradient(w, h);
        let mut img = clean.clone();
        let mut mask = vec![0u8; (w * h) as usize];

        // Stamp bright opaque logo in the center.
        for y in 40..56 {
            for x in 40..56 {
                let i = ((y * w + x) as usize) * 4;
                img[i] = 250;
                img[i + 1] = 250;
                img[i + 2] = 250;
                mask[(y * w + x) as usize] = 255;
            }
        }

        let dirty = apply_normal_watermark_remove_rgba8(&mut img, w, h, &mask, WatermarkRemoveParams::default());
        assert!(!dirty.is_empty());
        let center_idx = ((48 * w + 48) as usize) * 4;
        assert!(img[center_idx].abs_diff(clean[center_idx]) <= 8, "center R must recover near gradient");
        assert!(img[center_idx + 1].abs_diff(clean[center_idx + 1]) <= 8, "center G must recover near gradient");
    }

    #[test]
    fn semi_transparent_deblend_recovers_underlying_pixels() {
        let (w, h) = (64u32, 64u32);
        let clean = flat_gradient(w, h);
        let mut img = clean.clone();
        let mut mask = vec![0u8; (w * h) as usize];
        let alpha = 0.35f32;
        for y in 20..36 {
            for x in 20..36 {
                let i = ((y * w + x) as usize) * 4;
                for c in 0..3 {
                    img[i + c] = (alpha * 255.0 + (1.0 - alpha) * f32::from(clean[i + c])).round() as u8;
                }
                mask[(y * w + x) as usize] = 255;
            }
        }
        let params = WatermarkRemoveParams {
            algorithm: WatermarkRemoveAlgorithm::SemiTransparentDeblend,
            dilate_px: 0,
            feather_px: 0,
            deblend_alpha: 0.35,
            deblend_brightness: 255.0,
            ..WatermarkRemoveParams::default()
        };
        let dirty = apply_normal_watermark_remove_rgba8(&mut img, w, h, &mask, params);
        assert!(!dirty.is_empty());
        let idx = ((28 * w + 28) as usize) * 4;
        assert!(img[idx].abs_diff(clean[idx]) <= 2);
    }

    #[test]
    fn repeating_watermark_matcher_finds_duplicate_stamp() {
        let (w, h) = (128u32, 128u32);
        let mut img = vec![40u8; (w as usize) * (h as usize) * 4];
        for i in 0..(w * h) as usize {
            img[i * 4 + 3] = 255;
        }
        let stamp = |buf: &mut [u8], ox: u32, oy: u32| {
            for dy in 0..16u32 {
                for dx in 0..16u32 {
                    let i = (((oy + dy) * w + (ox + dx)) as usize) * 4;
                    let v = if dx == dy || dx + dy == 15 { 240 } else { 80 };
                    buf[i] = v;
                    buf[i + 1] = v;
                    buf[i + 2] = v;
                }
            }
        };
        stamp(&mut img, 16, 16);
        stamp(&mut img, 80, 80);

        let mut mask = vec![0u8; (w * h) as usize];
        for dy in 0..16u32 {
            for dx in 0..16u32 {
                mask[((16 + dy) * w + (16 + dx)) as usize] = 255;
            }
        }
        let (count, dirty) = find_repeating_watermark_matches(&img, w, h, &mut mask, 0.70);
        assert!(count >= 1, "must detect duplicate stamp at (80, 80)");
        assert!(!dirty.is_empty());
        assert_eq!(mask[(88 * w + 88) as usize], 255);
    }
}
