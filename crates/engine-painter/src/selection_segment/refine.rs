use crate::geom::PixelRect as Rect;

use super::gmm::Gmm;
use super::mask::{antialias_u8, trim_region};
use super::{Cancelled, FREE, HARD_BG, HARD_FG, Interrupt, Region, Sampler, contrast_beta, grid_cut_bk_cancellable};

#[derive(Clone, Copy)]
pub(super) struct Labels<'a> {
    pub step: usize,
    pub width: usize,
    pub height: usize,
    pub low: &'a [bool],
}

/// Turns a working-resolution labelling over `window` (sampled with `step`) into a full-resolution
/// region. With `step > 1` the boundary is re-cut at full resolution in a band about `step`
/// pixels wide around the upsampled boundary, using the given colour models, tile by tile.
/// The result is anti-aliased by one pixel.
pub fn finish_region(
    sampler: &dyn Sampler,
    window: Rect,
    labels: Labels<'_>,
    models: Option<(&Gmm, &Gmm)>,
) -> Option<Region> {
    finish_region_with(sampler, window, labels, models, &Interrupt::NONE).unwrap_or_default()
}

/// [`finish_region`] that stops with `Err(Cancelled)` once `ctl` is cancelled, asked before each
/// band tile and inside its min cut.
pub fn finish_region_with(
    sampler: &dyn Sampler,
    window: Rect,
    labels: Labels<'_>,
    models: Option<(&Gmm, &Gmm)>,
    ctl: &Interrupt,
) -> Result<Option<Region>, Cancelled> {
    let Labels { step, low, width: lw, height: lh } = labels;
    let (w, h) = (window.width() as usize, window.height() as usize);
    let mut mask = vec![0u8; w * h];
    if step <= 1 {
        for (m, l) in mask.iter_mut().zip(low) {
            *m = if *l { 255 } else { 0 };
        }
    } else {
        // Band blocks: working pixels with a differently labelled pixel within one block.
        let mut band = vec![false; lw * lh];
        for y in 0..lh {
            for x in 0..lw {
                let v = low[y * lw + x];
                'n: for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx >= 0
                            && ny >= 0
                            && (nx as usize) < lw
                            && (ny as usize) < lh
                            && low[ny as usize * lw + nx as usize] != v
                        {
                            band[y * lw + x] = true;
                            break 'n;
                        }
                    }
                }
            }
        }
        let fill = |y: usize, row: &mut [u8]| {
            let ly = (y / step).min(lh - 1);
            for (x, o) in row.iter_mut().enumerate() {
                *o = if low[ly * lw + (x / step).min(lw - 1)] { 255 } else { 0 };
            }
        };
        mask.chunks_mut(w).enumerate().for_each(|(y, r)| fill(y, r));
        if let Some((fg, bg)) = models {
            refine_band(sampler, window, labels, &band, (fg, bg), &mut mask, ctl)?;
        }
    }
    antialias_u8(&mut mask, w, h);
    Ok(trim_region(Region { bbox: window, mask }))
}

/// Full-resolution graph cut restricted to the band blocks (see [`finish_region`]).
fn refine_band(
    sampler: &dyn Sampler,
    window: Rect,
    labels: Labels<'_>,
    band: &[bool],
    (fg, bg): (&Gmm, &Gmm),
    mask: &mut [u8],
    ctl: &Interrupt,
) -> Result<(), Cancelled> {
    let Labels { step, low, width: lw, height: lh } = labels;
    const T: i32 = 192;
    const HALO: i32 = 12;
    let w = window.width() as usize;
    let block = |x: i32, y: i32| -> usize {
        ((y - window.y0) as usize / step).min(lh - 1) * lw + ((x - window.x0) as usize / step).min(lw - 1)
    };
    let mut tiles = Vec::new();
    let mut ty = window.y0;
    while ty < window.y1 {
        let mut tx = window.x0;
        while tx < window.x1 {
            let t = Rect::new(tx, ty, (tx + T).min(window.x1), (ty + T).min(window.y1));
            // Any band block overlapping the tile?
            let (bx0, by0) = ((t.x0 - window.x0) as usize / step, (t.y0 - window.y0) as usize / step);
            let (bx1, by1) = (
                ((t.x1 - 1 - window.x0) as usize / step).min(lw - 1),
                ((t.y1 - 1 - window.y0) as usize / step).min(lh - 1),
            );
            if (by0..=by1).any(|by| (bx0..=bx1).any(|bx| band[by * lw + bx])) {
                tiles.push(t);
            }
            tx += T;
        }
        ty += T;
    }
    let cancel = || ctl.cancelled();
    let run = |t: &Rect| -> Result<(Rect, Vec<bool>), Cancelled> {
        ctl.check()?;
        let r = t.inflate(HALO).intersect(&window);
        let img = sampler.rgb(r);
        let (rw, rh) = (r.width() as usize, r.height() as usize);
        let mut fixed = vec![FREE; rw * rh];
        let mut cfg = vec![0.0f32; rw * rh];
        let mut cbg = vec![0.0f32; rw * rh];
        for yy in 0..rh {
            for xx in 0..rw {
                let i = yy * rw + xx;
                let b = block(r.x0 + xx as i32, r.y0 + yy as i32);
                let lab = low[b];
                if !band[b] {
                    fixed[i] = if lab { HARD_FG } else { HARD_BG };
                    continue;
                }
                let p = img.px[i];
                // Colour likelihoods plus a weak prior towards the working-resolution label.
                cfg[i] = fg.neg_log(p) + if lab { 0.0 } else { 0.4 };
                cbg[i] = bg.neg_log(p) + if lab { 0.4 } else { 0.0 };
            }
        }
        let beta = contrast_beta(&img);
        // `grid_cut`'s weight, with the cut stopping on cancel.
        let cut = grid_cut_bk_cancellable(&img, &cfg, &cbg, &fixed, |d2| 50.0 * (-beta * d2).exp(), &cancel)
            .ok_or(Cancelled)?;
        let (cw, ch) = (t.width() as usize, t.height() as usize);
        let mut core = Vec::with_capacity(cw * ch);
        for yy in 0..ch {
            let sy = (t.y0 - r.y0) as usize + yy;
            let sx = (t.x0 - r.x0) as usize;
            core.extend_from_slice(&cut[sy * rw + sx..sy * rw + sx + cw]);
        }
        Ok((*t, core))
    };
    // A cancelled tile ends the collect; tiles not yet started see `ctl` and return at once.
    let results: Vec<(Rect, Vec<bool>)> = tiles.iter().map(run).collect::<Result<_, _>>()?;
    for (t, core) in results {
        let cw = t.width() as usize;
        for (yy, row) in core.chunks_exact(cw).enumerate() {
            let o = (t.y0 - window.y0) as usize * w + yy * w + (t.x0 - window.x0) as usize;
            for (m, v) in mask[o..o + cw].iter_mut().zip(row) {
                *m = if *v { 255 } else { 0 };
            }
        }
    }
    Ok(())
}
