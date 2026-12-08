//! Select Subject (classical, heuristic).
//!
//! Photoshop uses a learned model; we approximate it with salient-object detection feeding a
//! GrabCut:
//!
//! 1. SLIC superpixels on a working-resolution copy.
//! 2. Per-superpixel saliency from "Saliency Optimization from Robust Background Detection"
//!    (W. Zhu, S. Liang, Y. Wei and J. Sun, CVPR 2014): boundary connectivity
//!    `BndCon(p) = Len_bnd(p) / sqrt(Area(p))` over geodesic colour distances gives a background
//!    probability; background-weighted contrast gives foreground cues; a least-squares
//!    optimisation with smoothness between neighbours combines them.
//! 3. Blended with frequency-tuned saliency (R. Achanta, S. Hemami, F. Estrada and
//!    S. Süsstrunk, "Frequency-tuned Salient Region Detection", CVPR 2009): distance of the
//!    lightly blurred CIELAB image from its mean colour.
//! 4. Otsu's threshold on the saliency map seeds a GrabCut trimap (low-saliency border pixels
//!    are definite background); the result is cleaned: small islands are dropped unless they lie
//!    next to the main part (a head cut off by a neck too thin for the working resolution).
//! 5. A second GrabCut whose background model only knows the backdrop: a colour model fitted
//!    to the image's frame marks every pixel it explains as probable background, and the rest
//!    (the blob, plus whatever the backdrop cannot account for) starts as probable foreground.
//!    Parts of the subject whose colour is close to the backdrop (a cream shirt on a near-white
//!    wall) have low saliency and in step 4 land in the background model, which then explains
//!    them away; here they start as foreground and the cut keeps them (#2788). Only components
//!    touching the first pass's result survive, but attached clutter can survive with them.
//!    Where the subject runs out of the picture (a torso cut off by the bottom edge), the frame
//!    pixels the rest of the frame cannot explain are left out of the backdrop model and left to
//!    the cut; otherwise they would teach it the shirt's colour and be fixed as background.
//! 6. Holes are filled only when their colour fits the foreground model better than the
//!    background's, so a patch of backdrop enclosed by the subject (between an arm and the
//!    torso) stays open; specks still fill. Then the mask is re-cut at full resolution.
//!
//! Works well for a distinct object on a comparatively plain background; it is not a semantic
//! segmenter. Nearby clutter and detached subject parts with the same geometry cannot be
//! distinguished by the component filter.

use super::{Cancelled, Interrupt};
use crate::geom::PixelRect as Rect;

use super::gmm::Gmm;
use super::grabcut::{self, BG, PR_BG, PR_FG};
use super::saliency::{otsu, saliency};
use super::{Region, Sampler};

/// Working-resolution budget (pixels).
pub const WORK_PX: usize = 110_000;

/// Selects the most salient object on the canvas.
/// [`select_subject`] that stops with `Err(Cancelled)` once `ctl` is cancelled, asked between
/// stages and inside every min cut (the GrabCut iterations and the full-resolution re-cut).
pub fn select_subject_with(sampler: &dyn Sampler, canvas: Rect, ctl: &Interrupt) -> Result<Option<Region>, Cancelled> {
    if canvas.width() < 4 || canvas.height() < 4 {
        return Ok(None);
    }
    let step = super::scale_for(canvas, WORK_PX);
    let img = sampler.rgb_scaled(canvas, step);
    let (w, h) = (img.w, img.h);
    let sal = saliency(&img);
    ctl.check()?;
    let t = otsu(&sal).clamp(0.15, 0.85);
    let mut trimap = vec![PR_BG; w * h];
    let mut any_fg = false;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let border = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            trimap[i] = if sal[i] >= t {
                any_fg = true;
                PR_FG
            } else if border || sal[i] < 0.4 * t {
                BG
            } else {
                PR_BG
            };
        }
    }
    if !any_fg {
        return Ok(None);
    }
    let Some((fg, bg)) = grabcut::grabcut_with(&img, &mut trimap, 6, ctl)? else { return Ok(None) };
    let low: Vec<bool> = trimap.iter().map(|v| *v == PR_FG || *v == grabcut::FG).collect();
    let low = keep_main_and_nearby(&low, w, h);
    if !low.iter().any(|v| *v) {
        return Ok(None);
    }
    let (low, fg, bg) = backdrop_pass(&img, &low, ctl)?.unwrap_or((low, fg, bg));
    ctl.check()?;
    let low = super::fill_holes_by_model(&low, &img, &fg, &bg, 0.002, 0.05);
    super::finish_region_with(
        sampler,
        canvas,
        super::Labels { step, low: &low, width: w, height: h },
        Some((&fg, &bg)),
        ctl,
    )
}

/// Step 5: GrabCut again with a background model that only knows the backdrop. A colour model
/// is fitted to the image's frame (the outer pixels, minus a margin around `blob` in case the
/// subject runs out of the picture, and minus what [`subject_at_edge`] finds of the subject
/// there); the rest of the frame is definite background, every other pixel it
/// explains well is probable background, and the rest (the blob, and anything the backdrop
/// cannot account for, such as a cream shirt on a near-white wall) starts as probable
/// foreground. `Ok(None)` when the frame cannot be modelled or the cut keeps nothing that
/// touches the blob; `Err(Cancelled)` once `ctl` is cancelled, as in the first pass.
fn backdrop_pass(
    img: &super::RgbImage,
    blob: &[bool],
    ctl: &Interrupt,
) -> Result<Option<(Vec<bool>, Gmm, Gmm)>, Cancelled> {
    let (w, h) = (img.w, img.h);
    let Some(near) = margin_box(blob, w, h) else { return Ok(None) };
    let (bx0, by0, bx1, by1) = near;
    let frame = ((w.min(h) as f32 * 0.06).round() as usize).max(2);
    let in_frame = |x: usize, y: usize| x < frame || y < frame || x + frame >= w || y + frame >= h;
    let near_blob = |x: usize, y: usize| (bx0..=bx1).contains(&x) && (by0..=by1).contains(&y);
    let edge = |i: usize| in_frame(i % w, i / w) && !near_blob(i % w, i / w);
    // The subject running out of the picture is neither backdrop to learn nor fixed background.
    let released = subject_at_edge(img, blob, frame, near, &edge);
    let samples: Vec<[f32; 3]> = (0..w * h).filter(|i| edge(*i) && !released[*i]).map(|i| img.px[i]).collect();
    let Some((backdrop, limit)) = fit_backdrop(&samples) else { return Ok(None) };
    let mut trimap: Vec<u8> = (0..w * h)
        .map(|i| {
            if edge(i) && !released[i] {
                BG
            } else if blob[i] || backdrop.neg_log(img.px[i]) > limit {
                PR_FG
            } else {
                PR_BG
            }
        })
        .collect();
    let Some((fg, bg)) = grabcut::grabcut_with(img, &mut trimap, 4, ctl)? else { return Ok(None) };
    let cut: Vec<bool> = trimap.iter().map(|v| *v == PR_FG || *v == grabcut::FG).collect();
    let low = super::keep_seeded(&cut, blob, w, h);
    Ok(low.iter().any(|v| *v).then_some((low, fg, bg)))
}

/// The box around the pixels `blob` marks in a `w` × `h` image, grown on every side by 15% of
/// its longer side (at least four pixels) and clipped to the image, as (x0, y0, x1, y1)
/// inclusive. `None` when `blob` marks nothing.
fn margin_box(blob: &[bool], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for (i, on) in blob.iter().enumerate() {
        if *on {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    if x1 < x0 || y1 < y0 {
        return None;
    }
    let margin = (((x1 - x0 + 1).max(y1 - y0 + 1) as f32 * 0.15).ceil() as usize).max(4);
    Some((x0.saturating_sub(margin), y0.saturating_sub(margin), (x1 + margin).min(w - 1), (y1 + margin).min(h - 1)))
}

/// The connected parts of `mask` that make up the subject: those at least a fifth the size of
/// the largest, and smaller ones (not specks) with pixels close to it. A part of the subject the
/// cut separated from the rest, such as a head whose thin neck the working resolution lost, a
/// tail or something held, would otherwise go missing; clutter further away is still dropped.
fn keep_main_and_nearby(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let (lab, sizes) = super::components(mask, w, h);
    let Some((main, largest)) = sizes.iter().copied().enumerate().skip(1).max_by_key(|(_, n)| *n) else {
        return vec![false; w * h];
    };
    // Bounding boxes per component: (x0, y0, x1, y1).
    let mut bbox = vec![(usize::MAX, usize::MAX, 0usize, 0usize); sizes.len()];
    for (i, l) in lab.iter().enumerate() {
        if let Some(b) = bbox.get_mut(*l as usize) {
            let (x, y) = (i % w, i / w);
            *b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
    }
    let Some(&(mx0, my0, mx1, my1)) = bbox.get(main) else { return vec![false; w * h] };
    let margin = ((mx1 - mx0 + 1).max(my1 - my0 + 1) as f32 * 0.15).ceil() as usize;
    let (nx0, ny0, nx1, ny1) = (mx0.saturating_sub(margin), my0.saturating_sub(margin), mx1 + margin, my1 + margin);
    // A part is near when some of its pixels lie within the margin, not merely its box: a thin
    // diagonal streak from a corner (a cable, a rail) can have a box that reaches the margin.
    let mut near = vec![false; sizes.len()];
    for y in ny0..=ny1.min(h - 1) {
        for x in nx0..=nx1.min(w - 1) {
            let label = lab.get(y * w + x).copied().unwrap_or(0) as usize;
            if let Some(n) = near.get_mut(label) {
                *n = true;
            }
        }
    }
    let (big, speck) = ((largest as f32 * 0.2).ceil() as usize, ((largest as f32 * 0.005).ceil() as usize).max(4));
    // Only small, nearby components can be vetoed as edge clutter. A strip must be
    // narrow relative to the canvas and at least twice as long as it is wide.
    let keep: Vec<bool> = sizes
        .iter()
        .zip(&bbox)
        .enumerate()
        .map(|(label, (&size, &(x0, y0, x1, y1)))| {
            if label == 0 {
                return false;
            }
            if label == main || size >= big {
                return true;
            }
            let (width, height) = (x1 - x0 + 1, y1 - y0 + 1);
            let nearby = near.get(label).copied().unwrap_or(false);
            let horizontal_strip = (x0 == 0 || x1 + 1 == w) && height < h * 12 / 100 && width >= height * 2;
            let vertical_strip = (y0 == 0 || y1 + 1 == h) && width < w * 12 / 100 && height >= width * 2;
            let thin_edge = horizontal_strip || vertical_strip;
            size >= speck && nearby && !thin_edge
        })
        .collect();
    lab.iter().map(|l| keep.get(*l as usize).copied().unwrap_or(false)).collect()
}

/// A colour model of `samples` and the cost above which a pixel is not explained by it: what
/// the samples themselves cost under it (99th percentile), plus a margin. `None` without samples.
fn fit_backdrop(samples: &[[f32; 3]]) -> Option<(Gmm, f32)> {
    let model = Gmm::fit(&super::subsample(samples, 40_000), grabcut::K, super::gmm::DEFAULT_REG)?;
    let mut costs: Vec<f32> = samples.iter().map(|p| model.neg_log(*p)).collect();
    costs.sort_by(|a, b| a.total_cmp(b));
    let limit = costs.get(costs.len() * 99 / 100)? + 4.0;
    Some((model, limit))
}

/// The pixels of the frame (those `edge` accepts, `frame` wide) that belong to the subject
/// running out of the picture, such as a torso cut off by the bottom edge: pixels of a side
/// (its corners included) that the colours of the frame off that side cannot explain. Without
/// this, such a part trains the backdrop model and is fixed as background, so a cream shirt on a
/// near-white wall is lost. A floor or a table runs up the sides too, so the frame off the
/// bottom knows its colour and it stays backdrop; only a band confined to one side's strip is
/// released (and is then left to the cut). Small patches stay backdrop. Narrow patches are
/// released only if their colour is also explained by the retained subject; wide ones whatever
/// their colour, but only where they run alongside `near` (the blob's box with its margin, as
/// [`margin_box`] gives it): a pole or a door frame along a side next to the subject's shoulder
/// stays backdrop, while a torso the first pass lost still lies below the head.
fn subject_at_edge(
    img: &super::RgbImage,
    blob: &[bool],
    frame: usize,
    near: (usize, usize, usize, usize),
    edge: &dyn Fn(usize) -> bool,
) -> Vec<bool> {
    let (w, h) = (img.w, img.h);
    // Top, bottom, left, right.
    let on = |i: usize, s: usize| {
        let (x, y) = (i % w, i / w);
        [y < frame, y + frame >= h, x < frame, x + frame >= w].get(s).copied().unwrap_or(false)
    };
    let subject_samples: Vec<[f32; 3]> =
        img.px.iter().zip(blob).filter_map(|(pixel, on)| on.then_some(*pixel)).collect();
    let subject_model = fit_backdrop(&subject_samples);
    let mut odd = vec![false; w * h];
    for s in 0..4 {
        let others: Vec<[f32; 3]> = (0..w * h).filter(|i| edge(*i) && !on(*i, s)).map(|i| img.px[i]).collect();
        let Some((model, limit)) = fit_backdrop(&others) else { continue };
        for (i, o) in odd.iter_mut().enumerate() {
            if !*o && edge(i) && on(i, s) && model.neg_log(img.px[i]) > limit {
                *o = true;
            }
        }
    }
    // A stray pixel (noise, a dead pixel) is not a subject: only patches of some size count.
    let (lab, sizes) = super::components(&odd, w, h);
    let min = (frame * frame / 2).max(4);
    let mut bounds = vec![(w, h, 0usize, 0usize); sizes.len()];
    for (i, &label) in lab.iter().enumerate() {
        if label != 0
            && let Some(b) = bounds.get_mut(label as usize)
        {
            let (x, y) = (i % w, i / w);
            *b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
    }
    // Count matching pixels per component so a single coincidental pixel cannot release it.
    let mut matching = vec![0usize; sizes.len()];
    if let Some((model, limit)) = subject_model {
        for (i, &label) in lab.iter().enumerate() {
            if label != 0
                && model.neg_log(img.px[i]) <= limit
                && let Some(count) = matching.get_mut(label as usize)
            {
                *count += 1;
            }
        }
    }
    lab.iter()
        .map(|l| {
            let i = *l as usize;
            let Some((&size, &(x0, y0, x1, y1))) = sizes.get(i).zip(bounds.get(i)) else { return false };
            if *l == 0 || size < min {
                return false;
            }
            // Along the edge, a wide patch must overlap the blob's box: beside the subject, `edge`
            // leaves out that box, so a pole along a side shows up only above or below it.
            let (nx0, ny0, nx1, ny1) = near;
            let wide_on_horizontal_edge =
                (y0 == 0 || y1 + 1 == h) && x1 - x0 + 1 >= 2 * frame && x0 <= nx1 && x1 >= nx0;
            let wide_on_vertical_edge = (x0 == 0 || x1 + 1 == w) && y1 - y0 + 1 >= 2 * frame && y0 <= ny1 && y1 >= ny0;
            let matches_subject = matching.get(i).is_some_and(|count| *count >= size.div_ceil(2));
            wide_on_horizontal_edge || wide_on_vertical_edge || matches_subject
        })
        .collect()
}
