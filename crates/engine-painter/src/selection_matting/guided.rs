use crate::selection_segment::RgbImage;

/// Reusable scratch buffers for [`box_mean_into`] to eliminate per-call allocations in guided filtering.
#[derive(Default)]
struct BoxScratch {
    tmp: Vec<f32>,
    pre: Vec<f64>,
    col: Vec<f64>,
}

fn box_mean_into(src: &[f32], w: usize, h: usize, r: usize, scratch: &mut BoxScratch, out: &mut Vec<f32>) {
    let n = w * h;
    scratch.tmp.resize(n, 0.0);
    scratch.pre.resize(w.max(h) + 1, 0.0);
    scratch.pre[0] = 0.0;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for x in 0..w {
            scratch.pre[x + 1] = scratch.pre[x] + row[x] as f64;
        }
        for x in 0..w {
            let (lo, hi) = (x.saturating_sub(r), (x + r + 1).min(w));
            scratch.tmp[y * w + x] = ((scratch.pre[hi] - scratch.pre[lo]) / (hi - lo) as f64) as f32;
        }
    }
    out.resize(n, 0.0);
    scratch.col.resize((h + 1) * w, 0.0);
    for v in &mut scratch.col[..w] {
        *v = 0.0;
    }
    for y in 0..h {
        let prev = y * w;
        let next = (y + 1) * w;
        for x in 0..w {
            scratch.col[next + x] = scratch.col[prev + x] + scratch.tmp[prev + x] as f64;
        }
    }
    for y in 0..h {
        let (lo, hi) = (y.saturating_sub(r), (y + r + 1).min(h));
        let denom = (hi - lo) as f64;
        let lo_row = lo * w;
        let hi_row = hi * w;
        let out_row = y * w;
        for x in 0..w {
            out[out_row + x] = ((scratch.col[hi_row + x] - scratch.col[lo_row + x]) / denom) as f32;
        }
    }
}

/// Box mean with radius `r` (window clipped to the image, divided by the pixel count).
pub fn box_mean(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut scratch = BoxScratch::default();
    let mut out = Vec::new();
    box_mean_into(src, w, h, r, &mut scratch, &mut out);
    out
}

/// Guided filter with a colour guide (He et al., Eq. 19–21: `a_k = (Σ_k + εU)⁻¹ cov_k(I, p)`).
pub fn guided_filter_color(guide: &RgbImage, p: &[f32], r: usize, eps: f32) -> Vec<f32> {
    let (w, h) = (guide.w, guide.h);
    let n = w * h;
    let mut scratch = BoxScratch::default();
    let mut prod = vec![0.0f32; n];
    let ch = |c: usize| -> Vec<f32> { guide.px.iter().map(|q| q[c]).collect() };
    let chans = [ch(0), ch(1), ch(2)];
    let mut m = [Vec::new(), Vec::new(), Vec::new()];
    for c in 0..3 {
        box_mean_into(&chans[c], w, h, r, &mut scratch, &mut m[c]);
    }
    let mut mp = Vec::new();
    box_mean_into(p, w, h, r, &mut scratch, &mut mp);
    let mut mip = [Vec::new(), Vec::new(), Vec::new()];
    for c in 0..3 {
        for i in 0..n {
            prod[i] = chans[c][i] * p[i];
        }
        box_mean_into(&prod, w, h, r, &mut scratch, &mut mip[c]);
    }
    let pairs = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)];
    let mut mii = [Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for (k, &(a, b)) in pairs.iter().enumerate() {
        for i in 0..n {
            prod[i] = chans[a][i] * chans[b][i];
        }
        box_mean_into(&prod, w, h, r, &mut scratch, &mut mii[k]);
    }
    let mut av = [vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]];
    let mut bv = vec![0.0f32; n];
    for i in 0..n {
        let mu = [m[0][i] as f64, m[1][i] as f64, m[2][i] as f64];
        let s = |k: usize, a: usize, b: usize| mii[k][i] as f64 - mu[a] * mu[b];
        let e = eps as f64;
        let (rr, rg, rb, gg, gb, bb) =
            (s(0, 0, 0) + e, s(1, 0, 1), s(2, 0, 2), s(3, 1, 1) + e, s(4, 1, 2), s(5, 2, 2) + e);
        let cov = [
            mip[0][i] as f64 - mu[0] * mp[i] as f64,
            mip[1][i] as f64 - mu[1] * mp[i] as f64,
            mip[2][i] as f64 - mu[2] * mp[i] as f64,
        ];
        // Inverse of the symmetric 3×3 matrix.
        let i00 = gg * bb - gb * gb;
        let i01 = gb * rb - rg * bb;
        let i02 = rg * gb - gg * rb;
        let i11 = rr * bb - rb * rb;
        let i12 = rb * rg - rr * gb;
        let i22 = rr * gg - rg * rg;
        let det = rr * i00 + rg * i01 + rb * i02;
        let (a0, a1, a2) = if det.abs() < 1e-30 {
            (0.0, 0.0, 0.0)
        } else {
            (
                (i00 * cov[0] + i01 * cov[1] + i02 * cov[2]) / det,
                (i01 * cov[0] + i11 * cov[1] + i12 * cov[2]) / det,
                (i02 * cov[0] + i12 * cov[1] + i22 * cov[2]) / det,
            )
        };
        av[0][i] = a0 as f32;
        av[1][i] = a1 as f32;
        av[2][i] = a2 as f32;
        bv[i] = (mp[i] as f64 - a0 * mu[0] - a1 * mu[1] - a2 * mu[2]) as f32;
    }
    let mut ma = [Vec::new(), Vec::new(), Vec::new()];
    for c in 0..3 {
        box_mean_into(&av[c], w, h, r, &mut scratch, &mut ma[c]);
    }
    let mut mb = Vec::new();
    box_mean_into(&bv, w, h, r, &mut scratch, &mut mb);
    (0..n).map(|i| ma[0][i] * chans[0][i] + ma[1][i] * chans[1][i] + ma[2][i] * chans[2][i] + mb[i]).collect()
}

/// Separable Gaussian blur: exact 1D kernel for small `sigma < 2.0`, fast $O(N)$ 3-pass box blur
/// (radius-independent, reusing scratch buffers) for large `sigma >= 2.0` (e.g. `feather = 250`).
pub fn gaussian_blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma < 0.1 || w == 0 || h == 0 {
        return src.to_vec();
    }
    if sigma >= 2.0 {
        let r_box = ((((12.0 * sigma * sigma / 3.0 + 1.0).sqrt() - 1.0).max(1.0).round() as usize) / 2).max(1);
        let mut scratch = BoxScratch::default();
        let mut a = src.to_vec();
        let mut b = Vec::new();
        for _ in 0..3 {
            box_mean_into(&a, w, h, r_box, &mut scratch, &mut b);
            std::mem::swap(&mut a, &mut b);
        }
        return a;
    }
    let r = (sigma * 3.0).ceil() as i64;
    let k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let s: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|v| v / s).collect();
    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let xx = (x as i64 + i as i64 - r).clamp(0, w as i64 - 1) as usize;
                a += src[y * w + xx] * kv;
            }
            tmp[y * w + x] = a;
        }
    }
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut a = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let yy = (y as i64 + i as i64 - r).clamp(0, h as i64 - 1) as usize;
                a += tmp[yy * w + x] * kv;
            }
            out[y * w + x] = a;
        }
    }
    out
}
fn running_extreme(src: &[f32], out: &mut [f32], r: usize, max: bool, g: &mut Vec<f32>, hb: &mut Vec<f32>) {
    let n = src.len();
    let k = 2 * r + 1;
    let f = |a: f32, b: f32| if max { a.max(b) } else { a.min(b) };
    let pad = if max { f32::NEG_INFINITY } else { f32::INFINITY };
    let m = (n + 2 * r).div_ceil(k) * k;
    g.clear();
    g.resize(m, pad);
    hb.clear();
    hb.resize(m, pad);
    let p = |j: usize| if j >= r && j < r + n { src[j - r] } else { pad };
    for j in 0..m {
        g[j] = if j % k == 0 { p(j) } else { f(g[j - 1], p(j)) };
    }
    for j in (0..m).rev() {
        hb[j] = if j % k == k - 1 || j == m - 1 { p(j) } else { f(hb[j + 1], p(j)) };
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = f(hb[i], g[i + 2 * r]);
    }
}

/// Running max (or min) over a square window of radius `r` (edge-clipped), separable.
fn max_square(src: &[f32], w: usize, h: usize, r: usize, max: bool) -> Vec<f32> {
    let (mut g, mut hb) = (Vec::new(), Vec::new());
    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        running_extreme(
            &src[y * w..(y + 1) * w],
            &mut tmp[y * w..(y + 1) * w],
            r.min(w.saturating_sub(1)),
            max,
            &mut g,
            &mut hb,
        );
    }
    let mut out = vec![0.0f32; w * h];
    let (mut col, mut res) = (vec![0.0f32; h], vec![0.0f32; h]);
    for x in 0..w {
        for y in 0..h {
            col[y] = tmp[y * w + x];
        }
        running_extreme(&col, &mut res, r.min(h.saturating_sub(1)), max, &mut g, &mut hb);
        for y in 0..h {
            out[y * w + x] = res[y];
        }
    }
    out
}

/// Per-pixel transition width (pixels) of the guide's luminance: local range / local max
/// gradient over a window of radius `r` (a sharp step gives ~2, a ramp of width L gives ~L).
pub fn edge_width(img: &RgbImage, r: usize) -> Vec<f32> {
    let (w, h) = (img.w, img.h);
    let y: Vec<f32> = img.px.iter().map(|p| 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]).collect();
    let mut g = vec![0.0f32; w * h];
    for yy in 0..h {
        for xx in 0..w {
            let at = |x: usize, y2: usize| y[y2 * w + x];
            let gx = (at((xx + 1).min(w - 1), yy) - at(xx.saturating_sub(1), yy)) / 2.0;
            let gy = (at(xx, (yy + 1).min(h - 1)) - at(xx, yy.saturating_sub(1))) / 2.0;
            g[yy * w + xx] = (gx * gx + gy * gy).sqrt();
        }
    }
    let gm = max_square(&g, w, h, r, true);
    let hi = max_square(&y, w, h, r, true);
    let lo = max_square(&y, w, h, r, false);
    (0..w * h).map(|i| (hi[i] - lo[i]) / gm[i].max(1e-4)).collect()
}
