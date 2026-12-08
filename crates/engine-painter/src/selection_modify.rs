//! Selection Modify algorithms: Feather, Expand, Contract, Smooth, Border (`L2`, zero GUI).
//!
//! Ported from `photocraft` v0.24.2 (`algo/src/selection_blur.rs`, `morphology.rs`).

use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;

const INF: f32 = 1.0e12;

/// Working window: selection bounds inflated by `margin`, clipped to the canvas.
fn window(mask: &SelectionMask, margin: i32, size: PixelSize) -> Option<PixelRect> {
    let b = mask.bounds()?;
    let r = PixelRect::new(b.x0 - margin, b.y0 - margin, b.x1 + margin, b.y1 + margin)
        .intersect(&PixelRect::from_size(size));
    (!r.is_empty()).then_some(r)
}

fn finish(cov: &[f32], region: PixelRect) -> SelectionMask {
    SelectionMask::from_region_coverage(cov, region)
}

/// Squared Euclidean distance to nearest `feature` pixel (Felzenszwalb & Huttenlocher), `INF` if none.
pub(crate) fn edt_sq(feature: &[bool], w: usize, h: usize) -> Vec<f32> {
    let mut grid: Vec<f32> = feature.iter().map(|&f| if f { 0.0 } else { INF }).collect();
    let n = w.max(h);
    let mut f1 = vec![0.0f32; n];
    let mut d1 = vec![0.0f32; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    for x in 0..w {
        for y in 0..h {
            f1[y] = grid[y * w + x];
        }
        edt_1d(&f1[..h], &mut d1[..h], &mut v, &mut z);
        for y in 0..h {
            grid[y * w + x] = d1[y];
        }
    }
    for y in 0..h {
        f1[..w].copy_from_slice(&grid[y * w..(y + 1) * w]);
        edt_1d(&f1[..w], &mut d1[..w], &mut v, &mut z);
        grid[y * w..(y + 1) * w].copy_from_slice(&d1[..w]);
    }
    grid
}

fn edt_1d(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -INF;
    z[1] = INF;
    for q in 1..n {
        loop {
            let p = v[k];
            let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * q as f32 - 2.0 * p as f32);
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                v[0] = q;
                z[0] = -INF;
                z[1] = INF;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = INF;
            }
            break;
        }
    }
    k = 0;
    for (q, out) in d.iter_mut().enumerate() {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let p = v[k];
        let diff = q as f32 - p as f32;
        *out = diff * diff + f[p];
    }
}

fn gaussian_kernel(sigma: f32) -> Vec<f32> {
    let radius = (3.0 * sigma).ceil().max(1.0) as i32;
    let mut k: Vec<f32> = (-radius..=radius).map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    for v in &mut k {
        *v /= sum;
    }
    k
}

/// Separable convolution with zero padding outside the buffer.
fn convolve_separable(data: &[f32], w: usize, h: usize, kernel: &[f32]) -> Vec<f32> {
    let r = (kernel.len() / 2) as i32;
    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (i, kv) in kernel.iter().enumerate() {
                let sx = x as i32 + i as i32 - r;
                if sx >= 0 && (sx as usize) < w {
                    acc += kv * data[y * w + sx as usize];
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (i, kv) in kernel.iter().enumerate() {
                let sy = y as i32 + i as i32 - r;
                if sy >= 0 && (sy as usize) < h {
                    acc += kv * tmp[sy as usize * w + x];
                }
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Edge-replicated sliding box blur of half-width `r` along rows (`horizontal`) or columns.
fn box_blur_pass(data: &[f32], w: usize, h: usize, r: usize, horizontal: bool) -> Vec<f32> {
    let (lines, len) = if horizontal { (h, w) } else { (w, h) };
    let at = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
    let mut out = vec![0.0f32; w * h];
    let norm = (2 * r + 1) as f32;
    for line in 0..lines {
        let sample = |i: i64| data[at(line, i.clamp(0, len as i64 - 1) as usize)];
        let mut acc: f32 = (-(r as i64)..=r as i64).map(sample).sum();
        for i in 0..len {
            out[at(line, i)] = acc / norm;
            acc += sample(i as i64 + r as i64 + 1) - sample(i as i64 - r as i64);
        }
    }
    out
}

impl SelectionMask {
    /// Gaussian feather (`sigma = radius`); `radius` in px.
    pub fn feathered(&self, radius: f32, size: PixelSize) -> Self {
        let sigma = radius.clamp(0.1, 1000.0);
        let Some(region) = window(self, (3.0 * sigma).ceil() as i32 + 1, size) else {
            return Self::empty();
        };
        let (w, h) = (region.width() as usize, region.height() as usize);
        let cov = self.region_coverage(region);
        finish(&convolve_separable(&cov, w, h, &gaussian_kernel(sigma)), region)
    }

    /// Grows the selection by `radius` px using an exact Euclidean distance transform.
    pub fn expanded(&self, radius: u32, size: PixelSize) -> Self {
        let r = radius.clamp(1, 500) as f32;
        let Some(region) = window(self, radius as i32 + 2, size) else {
            return Self::empty();
        };
        let (w, h) = (region.width() as usize, region.height() as usize);
        let cov = self.region_coverage(region);
        let feature: Vec<bool> = cov.iter().map(|&v| v >= 0.5).collect();
        let dist = edt_sq(&feature, w, h);
        let out: Vec<f32> =
            cov.iter().zip(&dist).map(|(&v, &d2)| v.max((r + 1.0 - d2.sqrt()).clamp(0.0, 1.0))).collect();
        finish(&out, region)
    }

    /// Shrinks the selection by `radius` px using an exact Euclidean distance transform.
    pub fn contracted(&self, radius: u32, size: PixelSize) -> Self {
        let r = radius.clamp(1, 500) as f32;
        let Some(region) = window(self, radius as i32 + 2, size) else {
            return Self::empty();
        };
        let (w, h) = (region.width() as usize, region.height() as usize);
        let cov = self.region_coverage(region);
        let feature: Vec<bool> = cov.iter().map(|&v| 1.0 - v >= 0.5).collect();
        let dist = edt_sq(&feature, w, h);
        let out: Vec<f32> =
            cov.iter().zip(&dist).map(|(&v, &d2)| 1.0 - (1.0 - v).max((r + 1.0 - d2.sqrt()).clamp(0.0, 1.0))).collect();
        finish(&out, region)
    }

    /// Smooths jagged edges: separable box blur of `radius` then threshold at `0.5`.
    pub fn smoothed(&self, radius: u32, size: PixelSize) -> Self {
        let r = radius.clamp(1, 500) as usize;
        let Some(region) = window(self, r as i32 + 1, size) else {
            return Self::empty();
        };
        let (w, h) = (region.width() as usize, region.height() as usize);
        let cov = self.region_coverage(region);
        let blurred = box_blur_pass(&box_blur_pass(&cov, w, h, r, true), w, h, r, false);
        let out: Vec<f32> = blurred.iter().map(|&v| if v >= 0.5 { 1.0 } else { 0.0 }).collect();
        finish(&out, region)
    }

    /// Soft border band of total width about `2 * radius` centered on the selection edge.
    pub fn bordered(&self, radius: u32, size: PixelSize) -> Self {
        let r = radius.clamp(1, 200) as f32;
        let Some(region) = window(self, radius as i32 + 2, size) else {
            return Self::empty();
        };
        let (w, h) = (region.width() as usize, region.height() as usize);
        let cov = self.region_coverage(region);
        let inside: Vec<bool> = cov.iter().map(|&v| v >= 0.5).collect();
        let outside: Vec<bool> = inside.iter().map(|&b| !b).collect();
        let d_to_inside = edt_sq(&inside, w, h);
        let d_to_outside = edt_sq(&outside, w, h);
        let out: Vec<f32> = (0..w * h)
            .map(|i| {
                let d2 = if inside[i] { d_to_outside[i] } else { d_to_inside[i] };
                (1.0 - (d2.sqrt() - 1.0) / r).clamp(0.0, 1.0)
            })
            .collect();
        finish(&out, region)
    }
}
