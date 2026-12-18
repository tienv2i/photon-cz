//! Magic Wand & Quick Select region growing (`L2`, zero GUI).
//!
//! Ported from `photocraft` v0.24.2 (`algo/src/selection.rs`): tolerance match with 1 px AA fringe.

mod related;
pub use related::{grow_selection_mask, similar_selection_mask};

use crate::compose::flatten_document;
use crate::doc::{LayerKind, PainterDocument};
use crate::geom::{PixelRect, PixelSize};
use crate::selection::{SelectOp, SelectionMask};

/// Straight-alpha RGBA8 sample buffer of the active layer or the flattened document.
pub struct SampleBuffer {
    pub size: PixelSize,
    pub rgba: Vec<u8>,
}

impl SampleBuffer {
    pub fn from_document(doc: &PainterDocument, sample_all_layers: bool) -> Self {
        let size = doc.size;
        let rgba = if sample_all_layers {
            flatten_document(doc)
        } else {
            let mut buf = vec![0u8; (size.width as usize) * (size.height as usize) * 4];
            if let Some(layer) = doc.active_layer() {
                for y in 0..size.height as i32 {
                    for x in 0..size.width as i32 {
                        let px = match &layer.kind {
                            LayerKind::Raster(s) => s.read_pixel(x, y),
                            LayerKind::File(f) => f.surface.read_pixel(x, y),
                            LayerKind::Vector(v) => v.cache.read_pixel(x, y),
                            LayerKind::Blend(b) => b.cache.read_pixel(x, y),
                            LayerKind::Text(t) => t.cache.read_pixel(x, y),
                            LayerKind::GradientFill(g) => g.cache.read_pixel(x, y),
                            LayerKind::SolidFill { color } => [color.r, color.g, color.b, color.a],
                            LayerKind::Group { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {
                                [0, 0, 0, 0]
                            }
                        };
                        let off = (y as usize * size.width as usize + x as usize) * 4;
                        buf[off..off + 4].copy_from_slice(&px);
                    }
                }
            }
            buf
        };
        Self { size, rgba }
    }

    #[inline]
    fn px(&self, x: usize, y: usize) -> [u8; 4] {
        let o = (y * self.size.width as usize + x) * 4;
        [self.rgba[o], self.rgba[o + 1], self.rgba[o + 2], self.rgba[o + 3]]
    }
}

/// Maximum per-channel difference including alpha.
fn max_diff(p: [u8; 4], t: [u8; 4]) -> i32 {
    (0..4).map(|c| (i32::from(p[c]) - i32::from(t[c])).abs()).max().unwrap_or(0)
}

fn matches(p: [u8; 4], t: [u8; 4], tol: i32) -> bool {
    (p[3] == 0 && t[3] == 0) || max_diff(p, t) <= tol
}

/// Flood/threshold selection around `(sx, sy)` → coverage mask.
pub fn magic_wand_mask(
    buf: &SampleBuffer,
    seed: (i32, i32),
    tolerance: u8,
    contiguous: bool,
    anti_alias: bool,
) -> SelectionMask {
    let w = buf.size.width as usize;
    let h = buf.size.height as usize;
    if seed.0 < 0 || seed.1 < 0 || seed.0 as usize >= w || seed.1 as usize >= h {
        return SelectionMask::empty();
    }
    let tol = i32::from(tolerance);
    let target = buf.px(seed.0 as usize, seed.1 as usize);
    let mut sel = vec![false; w * h];
    if contiguous {
        let mut stack = vec![(seed.0 as usize, seed.1 as usize)];
        sel[seed.1 as usize * w + seed.0 as usize] = true;
        while let Some((x, y)) = stack.pop() {
            let mut visit = |nx: usize, ny: usize| {
                let i = ny * w + nx;
                if !sel[i] && matches(buf.px(nx, ny), target, tol) {
                    sel[i] = true;
                    stack.push((nx, ny));
                }
            };
            if x > 0 {
                visit(x - 1, y);
            }
            if x + 1 < w {
                visit(x + 1, y);
            }
            if y > 0 {
                visit(x, y - 1);
            }
            if y + 1 < h {
                visit(x, y + 1);
            }
        }
    } else {
        for y in 0..h {
            for x in 0..w {
                sel[y * w + x] = matches(buf.px(x, y), target, tol);
            }
        }
    }
    let mut cov: Vec<f32> = sel.iter().map(|&b| if b { 1.0 } else { 0.0 }).collect();
    if anti_alias {
        add_fringe(buf, &sel, &mut cov, target, tol);
    }
    SelectionMask::from_coverage(&cov, buf.size)
}

/// 1 px soft outer fringe: `round(clamp(1 - over / 216, 0, 1) * min(a, target_a))`.
fn add_fringe(buf: &SampleBuffer, sel: &[bool], cov: &mut [f32], target: [u8; 4], tol: i32) {
    let w = buf.size.width as usize;
    let h = buf.size.height as usize;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if sel[i] {
                continue;
            }
            let near = (x > 0 && sel[i - 1])
                || (x + 1 < w && sel[i + 1])
                || (y > 0 && sel[i - w])
                || (y + 1 < h && sel[i + w]);
            if !near {
                continue;
            }
            let p = buf.px(x, y);
            let over = (max_diff(p, target) - tol) as f32;
            let alpha = f32::from(p[3].min(target[3])) / 255.0;
            let v = ((1.0 - over / 216.0).clamp(0.0, 1.0) * alpha * 255.0).round() / 255.0;
            cov[i] = v;
        }
    }
}

/// Brush-seeded tolerance-adaptive grow along stroke `points` (document px) with brush `radius`.
pub fn quick_select_mask(buf: &SampleBuffer, points: &[[f32; 2]], radius: f32, tolerance: u8) -> SelectionMask {
    quick_select_mask_ex(buf, points, radius, tolerance, false)
}

pub fn quick_select_mask_ex(
    buf: &SampleBuffer,
    points: &[[f32; 2]],
    radius: f32,
    tolerance: u8,
    anti_alias: bool,
) -> SelectionMask {
    let w = buf.size.width as usize;
    let h = buf.size.height as usize;
    let mut cov = vec![0.0f32; w * h];
    let r = radius.clamp(1.0, 500.0);
    let step = (r * 0.5).max(1.0);
    let mut dabs: Vec<[f32; 2]> = Vec::new();
    for (i, p) in points.iter().enumerate() {
        if i == 0 {
            dabs.push(*p);
            continue;
        }
        let q = points[i - 1];
        let len = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        let n = (len / step).ceil().max(1.0) as usize;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            dabs.push([q[0] + (p[0] - q[0]) * t, q[1] + (p[1] - q[1]) * t]);
        }
    }
    for dab in dabs {
        grow_dab(buf, &mut cov, dab, r, tolerance, anti_alias);
    }
    SelectionMask::from_coverage(&cov, buf.size)
}

fn grow_dab(buf: &SampleBuffer, cov: &mut [f32], dab: [f32; 2], r: f32, tolerance: u8, anti_alias: bool) {
    let w = buf.size.width as usize;
    let canvas = PixelRect::from_size(buf.size);
    let cx = dab[0].round() as i32;
    let cy = dab[1].round() as i32;
    if !canvas.contains_point(cx, cy) {
        return;
    }
    // Reference colour: mean of the inner disc; tolerance widened by its spread.
    let inner = (r / 3.0).max(1.0);
    let (mut sum, mut sum_sq, mut n) = ([0.0f32; 4], [0.0f32; 4], 0.0f32);
    for_disc(cx, cy, inner, &canvas, |x, y| {
        let p = buf.px(x, y);
        for c in 0..4 {
            let v = f32::from(p[c]);
            sum[c] += v;
            sum_sq[c] += v * v;
        }
        n += 1.0;
    });
    if n < 1.0 {
        return;
    }
    let mean = sum.map(|s| s / n);
    let spread = (0..4).map(|c| (sum_sq[c] / n - mean[c] * mean[c]).max(0.0).sqrt()).fold(0.0f32, f32::max);
    let reference = mean.map(|v| v.round().clamp(0.0, 255.0) as u8);
    let tol = (f32::from(tolerance) + spread).min(255.0) as i32;
    let win = PixelRect::new(
        cx - (3.0 * r) as i32,
        cy - (3.0 * r) as i32,
        cx + (3.0 * r) as i32 + 1,
        cy + (3.0 * r) as i32 + 1,
    )
    .intersect(&canvas);
    let local_index = |x: usize, y: usize| (y - win.y0 as usize) * win.width() as usize + x - win.x0 as usize;
    let mut seen = vec![false; win.width() as usize * win.height() as usize];
    let mut stack = Vec::new();
    for_disc(cx, cy, r, &canvas, |x, y| {
        if matches(buf.px(x, y), reference, tol) {
            seen[local_index(x, y)] = true;
            stack.push((x, y));
        }
    });
    while let Some((x, y)) = stack.pop() {
        cov[y * w + x] = 1.0;
        let (xi, yi) = (x as i32, y as i32);
        for (nx, ny) in [(xi - 1, yi), (xi + 1, yi), (xi, yi - 1), (xi, yi + 1)] {
            if !win.contains_point(nx, ny) {
                continue;
            }
            let (ux, uy) = (nx as usize, ny as usize);
            let idx = local_index(ux, uy);
            if seen[idx] {
                continue;
            }
            let pixel = buf.px(ux, uy);
            if matches(pixel, reference, tol) {
                seen[idx] = true;
                stack.push((ux, uy));
            } else if anti_alias {
                let over = (max_diff(pixel, reference) - tol) as f32;
                let alpha = f32::from(pixel[3].min(reference[3])) / 255.0;
                let fringe = (1.0 - over / 216.0).clamp(0.0, 1.0) * alpha;
                cov[uy * w + ux] = cov[uy * w + ux].max(fringe);
            }
        }
    }
}

fn for_disc(cx: i32, cy: i32, r: f32, canvas: &PixelRect, mut f: impl FnMut(usize, usize)) {
    let ri = r.ceil() as i32;
    for y in (cy - ri).max(canvas.y0)..(cy + ri + 1).min(canvas.y1) {
        for x in (cx - ri).max(canvas.x0)..(cx + ri + 1).min(canvas.x1) {
            if (((x - cx).pow(2) + (y - cy).pow(2)) as f32) <= r * r {
                f(x as usize, y as usize);
            }
        }
    }
}

/// Combines `incoming` into `prev` with `op`; empty result collapses to `None`.
pub fn combine_selection(
    prev: Option<&SelectionMask>,
    incoming: SelectionMask,
    op: SelectOp,
    size: PixelSize,
) -> Option<SelectionMask> {
    let out = match prev {
        Some(p) => p.combine(&incoming, op, size),
        None if matches!(op, SelectOp::Subtract | SelectOp::Intersect) => SelectionMask::empty(),
        None => incoming,
    };
    (!out.is_empty()).then_some(out)
}
