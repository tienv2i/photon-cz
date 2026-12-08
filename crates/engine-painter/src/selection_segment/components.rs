use super::{RgbImage, gmm::Gmm};

/// Labels 8-connected components of `mask`; returns (labels with 0 = background, sizes indexed by label).
pub fn components(mask: &[bool], w: usize, h: usize) -> (Vec<u32>, Vec<usize>) {
    let mut lab = vec![0u32; w * h];
    let mut sizes = vec![0usize];
    let mut stack = Vec::new();
    for s in 0..w * h {
        if !mask[s] || lab[s] != 0 {
            continue;
        }
        let l = sizes.len() as u32;
        sizes.push(0);
        lab[s] = l;
        stack.push(s);
        while let Some(i) = stack.pop() {
            sizes[l as usize] += 1;
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if mask[j] && lab[j] == 0 {
                        lab[j] = l;
                        stack.push(j);
                    }
                }
            }
        }
    }
    (lab, sizes)
}

/// Keeps the connected components of `mask` that contain a `seed` pixel.
pub fn keep_seeded(mask: &[bool], seeds: &[bool], w: usize, h: usize) -> Vec<bool> {
    let (lab, sizes) = components(mask, w, h);
    let mut keep = vec![false; sizes.len()];
    for (l, s) in lab.iter().zip(seeds) {
        if *s && *l != 0 {
            keep[*l as usize] = true;
        }
    }
    lab.iter().map(|l| keep[*l as usize] && *l != 0).collect()
}

/// Keeps components at least `frac` of the largest one and fills holes (4-connected background
/// areas not touching the border) smaller than `hole_frac` of the kept area.
pub fn clean_mask(mask: &[bool], w: usize, h: usize, frac: f32, hole_frac: f32) -> Vec<bool> {
    let (lab, sizes) = components(mask, w, h);
    let largest = sizes.iter().skip(1).copied().max().unwrap_or(0);
    if largest == 0 {
        return vec![false; w * h];
    }
    let min = (largest as f32 * frac).ceil() as usize;
    let mut out: Vec<bool> = lab.iter().map(|l| *l != 0 && sizes[*l as usize] >= min).collect();
    let area = out.iter().filter(|v| **v).count();
    let max_hole = (area as f32 * hole_frac) as usize;
    let inv: Vec<bool> = out.iter().map(|v| !v).collect();
    let (hl, hs) = components4(&inv, w, h);
    let mut touches = vec![false; hs.len()];
    for x in 0..w {
        touches[hl[x] as usize] = true;
        touches[hl[(h - 1) * w + x] as usize] = true;
    }
    for y in 0..h {
        touches[hl[y * w] as usize] = true;
        touches[hl[y * w + w - 1] as usize] = true;
    }
    for (o, l) in out.iter_mut().zip(&hl) {
        if *l != 0 && !touches[*l as usize] && hs[*l as usize] <= max_hole {
            *o = true;
        }
    }
    out
}

/// Fills the holes of `mask` (4-connected background areas not touching the border) by what
/// they look like: a hole up to `speck_frac` of the mask's area always fills; a larger one, up
/// to `hole_frac`, only when its pixels fit the foreground model `fg` better than `bg` on
/// average, so an enclosed patch of backdrop stays open.
pub fn fill_holes_by_model(
    mask: &[bool],
    img: &RgbImage,
    fg: &Gmm,
    bg: &Gmm,
    speck_frac: f32,
    hole_frac: f32,
) -> Vec<bool> {
    let (w, h) = (img.w, img.h);
    let mut out = mask.to_vec();
    let area = out.iter().filter(|v| **v).count();
    let max_speck = (area as f32 * speck_frac) as usize;
    let max_hole = (area as f32 * hole_frac) as usize;
    let inv: Vec<bool> = out.iter().map(|v| !v).collect();
    let (hl, hs) = components4(&inv, w, h);
    let mut touches = vec![false; hs.len()];
    for x in 0..w {
        touches[hl[x] as usize] = true;
        touches[hl[(h - 1) * w + x] as usize] = true;
    }
    for y in 0..h {
        touches[hl[y * w] as usize] = true;
        touches[hl[y * w + w - 1] as usize] = true;
    }
    // Summed data costs per hole; only holes small enough to be candidates are evaluated.
    let mut cost = vec![(0.0f64, 0.0f64); hs.len()];
    for (i, l) in hl.iter().enumerate() {
        let l = *l as usize;
        if l == 0 || touches[l] || hs[l] > max_hole || hs[l] <= max_speck {
            continue;
        }
        if let Some(p) = img.px.get(i) {
            cost[l].0 += f64::from(fg.neg_log(*p));
            cost[l].1 += f64::from(bg.neg_log(*p));
        }
    }
    for (o, l) in out.iter_mut().zip(&hl) {
        let l = *l as usize;
        if l == 0 || touches[l] || hs[l] > max_hole {
            continue;
        }
        if hs[l] <= max_speck || cost[l].0 <= cost[l].1 {
            *o = true;
        }
    }
    out
}

fn components4(mask: &[bool], w: usize, h: usize) -> (Vec<u32>, Vec<usize>) {
    let mut lab = vec![0u32; w * h];
    let mut sizes = vec![0usize];
    let mut stack = Vec::new();
    for s in 0..w * h {
        if !mask[s] || lab[s] != 0 {
            continue;
        }
        let l = sizes.len() as u32;
        sizes.push(0);
        lab[s] = l;
        stack.push(s);
        while let Some(i) = stack.pop() {
            sizes[l as usize] += 1;
            let (x, y) = (i % w, i / w);
            let n = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in n.into_iter().flatten() {
                if mask[j] && lab[j] == 0 {
                    lab[j] = l;
                    stack.push(j);
                }
            }
        }
    }
    (lab, sizes)
}
