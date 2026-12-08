use super::grabcut::{BG, FG, PR_BG, PR_FG, grabcut_with, is_fg};
use super::{Interrupt, Region, RgbImage, Sampler};
use crate::geom::PixelRect as Rect;

/// Working-resolution budget (pixels) for [`object_at`]: small enough to run while the pointer
/// hovers.
pub const OBJECT_AT_WORK_PX: usize = 60_000;

const OBJECT_ALPHA_THRESHOLD: f32 = 0.5;

/// Whether the pixel at `(x, y)` in the selected sampler can seed Object Finder.
/// Read at full resolution: a coarse pixel can hide a small transparent gap (#13070).
pub fn can_seed_object(sampler: &dyn Sampler, canvas: Rect, x: i32, y: i32) -> bool {
    canvas.contains_point(x, y)
        && sampler.rgba(Rect::from_xywh(x, y, 1, 1)).first().is_some_and(|pixel| pixel[3] >= OBJECT_ALPHA_THRESHOLD)
}

/// Object Selection's Object Finder (hover / click): the object under document point `(x, y)`.
///
/// A heuristic, not a semantic segmenter (that is #2788): on a working-resolution copy of the
/// canvas the area around the point is grown over pixels of similar colour (CIELAB, bounded both
/// by the distance to the seed's running mean and by the local edge step), so it stops at the
/// object's outline. A region covering most of the canvas boundary is treated as background.
/// Otherwise GrabCut refines it inside its padded bounding box (the grown area probable
/// foreground, the cursor definite foreground, outside the box definite background), the part
/// connected to the cursor is kept and the boundary is re-cut at full resolution, as the
/// rectangle mode does.
///
/// When the whole-canvas pass finds nothing in a large document (an object only a few working
/// pixels wide blurs into its surroundings), the search is repeated at finer steps in windows of
/// the same working size around the point, down to full resolution.
pub fn object_select_point(sampler: &dyn Sampler, canvas: Rect, x: f32, y: f32, work_px: usize) -> Option<Region> {
    object_select_point_with(sampler, canvas, [x, y], work_px, &Interrupt::NONE)
}

pub(super) fn object_select_point_with(
    sampler: &dyn Sampler,
    canvas: Rect,
    [x, y]: [f32; 2],
    work_px: usize,
    ctl: &Interrupt<'_>,
) -> Option<Region> {
    ctl.check().ok()?;
    if canvas.width() < 4 || canvas.height() < 4 || !x.is_finite() || !y.is_finite() {
        return None;
    }
    let (px, py) = (x.floor() as i32, y.floor() as i32);
    if !can_seed_object(sampler, canvas, px, py) {
        return None;
    }
    let work_px = work_px.max(1024);
    let mut step = super::scale_for(canvas, work_px);
    if let Some(r) = object_in(sampler, canvas, px, py, step, ctl) {
        return Some(r);
    }
    // Side (working pixels) of the square windows of the finer passes.
    let side = (work_px as f64).sqrt() as usize;
    while step > 1 {
        ctl.check().ok()?;
        step = (step / 4).max(1);
        let half = (side.saturating_mul(step) / 2).min(i32::MAX as usize / 4) as i32;
        let window = Rect::new(
            px.saturating_sub(half),
            py.saturating_sub(half),
            px.saturating_add(half),
            py.saturating_add(half),
        )
        .intersect(&canvas);
        if window.width() < 4 || window.height() < 4 {
            continue;
        }
        if let Some(r) = object_in(sampler, window, px, py, step, ctl) {
            return Some(r);
        }
    }
    None
}

/// One [`object_at`] pass over `canvas` (the document or a window of it) at working step `step`;
/// `(px, py)` lies inside `canvas`.
fn object_in(
    sampler: &dyn Sampler,
    canvas: Rect,
    px: i32,
    py: i32,
    step: usize,
    ctl: &Interrupt<'_>,
) -> Option<Region> {
    // Alpha is kept, so a transparent pixel is a boundary rather than the mid grey `from_rgba`
    // would composite it to: a mid-grey object on a transparent layer stays an object (#12852).
    let rgba = sampler.rgba_scaled(canvas, step);
    let (w, h) = ((canvas.width() as usize).div_ceil(step), (canvas.height() as usize).div_ceil(step));
    if w < 2 || h < 2 || rgba.len() < w * h {
        return None;
    }
    let opaque: Vec<bool> = rgba.iter().take(w * h).map(|p| p[3] >= OBJECT_ALPHA_THRESHOLD).collect();
    let img = RgbImage::from_rgba(&rgba, w, h);
    // Lightly smoothed, so noise and texture don't stop the growth; edges survive.
    let lab: Vec<[f32; 3]> = box3(&box3(&img.px, w, h), w, h).iter().map(|c| super::slic::rgb_to_lab(*c)).collect();
    let sx = (((px - canvas.x0) as usize) / step).min(w - 1);
    let sy = (((py - canvas.y0) as usize) / step).min(h - 1);
    if !opaque[sy * w + sx] {
        return None;
    }
    let grown = grow_similar(&lab, w, h, sx, sy, &opaque);
    let count = grown.iter().filter(|g| **g).count();
    let boundary = grown
        .iter()
        .enumerate()
        .filter(|(i, on)| **on && (i % w == 0 || i % w + 1 == w || i / w == 0 || i / w + 1 == h))
        .count();
    // shortcut: cropped objects covering most of the frame need a semantic segmenter (#2788).
    if boundary * 2 >= 2 * w + 2 * h - 4 || count < 4 {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for (i, g) in grown.iter().enumerate() {
        if *g {
            let (gx, gy) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(gx), y0.min(gy), x1.max(gx + 1), y1.max(gy + 1));
        }
    }
    let pad = ((x1 - x0).max(y1 - y0) / 6).max(2);
    let (bx0, by0, bx1, by1) = (x0.saturating_sub(pad), y0.saturating_sub(pad), (x1 + pad).min(w), (y1 + pad).min(h));
    let mut trimap = vec![BG; w * h];
    let mut any_bg = false;
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            let inside = xx >= bx0 && xx < bx1 && yy >= by0 && yy < by1;
            trimap[i] = if grown[i] {
                PR_FG
            } else if !opaque[i] {
                // Transparency is background, whatever it was composited to.
                any_bg = true;
                BG
            } else if inside {
                PR_BG
            } else {
                any_bg = true;
                BG
            };
        }
    }
    if !any_bg {
        // The box is the whole canvas: the frame is background.
        for yy in 0..h {
            for xx in 0..w {
                if (xx == 0 || yy == 0 || xx + 1 == w || yy + 1 == h) && !(xx == sx && yy == sy) {
                    trimap[yy * w + xx] = BG;
                }
            }
        }
    }
    trimap[sy * w + sx] = FG;
    let (fg, bg) = grabcut_with(&img, &mut trimap, 5, ctl).ok()??;
    let low: Vec<bool> = trimap.iter().map(|t| is_fg(*t)).collect();
    let mut seeds = vec![false; w * h];
    seeds[sy * w + sx] = true;
    let low = super::keep_seeded(&low, &seeds, w, h);
    let low = super::clean_mask(&low, w, h, 0.1, 0.0);
    // As in the rectangle mode: enclosed holes fill only when they look like the object.
    let low = super::fill_holes_by_model(&low, &img, &fg, &bg, 0.0, 0.05);
    if !low.iter().any(|v| *v) {
        return None;
    }
    super::finish_region_with(
        sampler,
        canvas,
        super::Labels { step, low: &low, width: w, height: h },
        Some((&fg, &bg)),
        ctl,
    )
    .ok()?
}

/// Region growing (4-connected) from `(sx, sy)` over pixels whose CIELAB colour is within a
/// distance of the seed area's running mean and whose step from the neighbour it was reached
/// from is small, so it stops at edges. A pixel that is not `opaque` is never entered, so
/// transparency stops the growth too.
fn grow_similar(lab: &[[f32; 3]], w: usize, h: usize, sx: usize, sy: usize, opaque: &[bool]) -> Vec<bool> {
    const MEAN_DIST: f32 = 32.0;
    const EDGE_STEP: f32 = 10.0;
    let d = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let mut out = vec![false; w * h];
    let Some(&seed) = lab.get(sy * w + sx) else { return out };
    if !opaque.get(sy * w + sx).copied().unwrap_or(false) {
        return out;
    }
    let (mut sum, mut n) = ([seed[0] as f64, seed[1] as f64, seed[2] as f64], 1.0f64);
    let mut stack = vec![(sx, sy)];
    out[sy * w + sx] = true;
    while let Some((x, y)) = stack.pop() {
        let c = lab[y * w + x];
        let mean = [(sum[0] / n) as f32, (sum[1] / n) as f32, (sum[2] / n) as f32];
        let nbrs = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
        for (nx, ny) in nbrs {
            if nx >= w || ny >= h {
                continue;
            }
            let i = ny * w + nx;
            if out[i] || !opaque.get(i).copied().unwrap_or(true) {
                continue;
            }
            let q = lab[i];
            if d(q, c) <= EDGE_STEP && d(q, mean) <= MEAN_DIST {
                out[i] = true;
                sum = [sum[0] + q[0] as f64, sum[1] + q[1] as f64, sum[2] + q[2] as f64];
                n += 1.0;
                stack.push((nx, ny));
            }
        }
    }
    out
}

/// 3×3 box blur (clamped at the edges).
fn box3(px: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0f32; 3]; px.len()];
    for y in 0..h {
        for x in 0..w {
            let (mut acc, mut n) = ([0.0f32; 3], 0.0f32);
            for yy in y.saturating_sub(1)..(y + 2).min(h) {
                for xx in x.saturating_sub(1)..(x + 2).min(w) {
                    if let Some(p) = px.get(yy * w + xx) {
                        acc = [acc[0] + p[0], acc[1] + p[1], acc[2] + p[2]];
                        n += 1.0;
                    }
                }
            }
            if let Some(o) = out.get_mut(y * w + x) {
                *o = acc.map(|v| v / n.max(1.0));
            }
        }
    }
    out
}
