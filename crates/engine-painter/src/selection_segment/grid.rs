use super::{RgbImage, edge_starts, gmm::Gmm, maxflow::Graph};

#[inline]
pub(super) fn d2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (x, y, z) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    x * x + y * y + z * z
}

/// The 4 forward neighbour offsets of an 8-connected grid and their lengths.
const NB: [(i32, i32, f32); 4] =
    [(1, 0, 1.0), (0, 1, 1.0), (1, 1, std::f32::consts::SQRT_2), (-1, 1, std::f32::consts::SQRT_2)];

/// GrabCut's contrast parameter: `β = 1 / (2 ⟨‖z_m − z_n‖²⟩)` over 8-neighbour pairs.
pub fn contrast_beta(img: &RgbImage) -> f32 {
    let (w, h) = (img.w as i32, img.h as i32);
    let mut sum = 0.0f64;
    let mut n = 0u64;
    for y in 0..h {
        for x in 0..w {
            let a = img.px[(y * w + x) as usize];
            for (dx, dy, _) in NB {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && nx < w && ny < h {
                    sum += d2(a, img.px[(ny * w + nx) as usize]) as f64;
                    n += 1;
                }
            }
        }
    }
    if n == 0 || sum <= 1e-12 { 0.0 } else { (n as f64 / (2.0 * sum)) as f32 }
}

/// Pixel label constraint for [`grid_cut`].
pub const FREE: u8 = 0;
pub const HARD_FG: u8 = 1;
pub const HARD_BG: u8 = 2;

/// Binary labelling of a grid by one min cut (Boykov & Jolly 2001):
/// minimises `Σ D_p(l_p) + Σ_{p~q} [l_p ≠ l_q] γ e^{-β‖z_p−z_q‖²} / dist(p,q)` over the
/// 8-connected grid. `cost_fg[i]` / `cost_bg[i]` are the data costs of labelling pixel `i`
/// foreground / background; `fixed[i]` is [`FREE`], [`HARD_FG`] or [`HARD_BG`]. Only free pixels
/// become graph nodes (links to fixed neighbours fold into terminal capacities). Returns
/// `true` for foreground.
pub fn grid_cut_bk_cancellable(
    img: &RgbImage,
    cost_fg: &[f32],
    cost_bg: &[f32],
    fixed: &[u8],
    weight: impl Fn(f32) -> f32,
    cancel: &dyn Fn() -> bool,
) -> Option<Vec<bool>> {
    let (w, h) = (img.w as i32, img.h as i32);
    let Some(n) = img.w.checked_mul(img.h).filter(|&n| n < u32::MAX as usize - 2) else { return Some(Vec::new()) };
    if img.w > i32::MAX as usize
        || img.h > i32::MAX as usize
        || [img.px.len(), cost_fg.len(), cost_bg.len(), fixed.len()].iter().any(|&len| len < n)
    {
        return Some(Vec::new());
    }
    let mut free = Vec::new();
    let mut idx = vec![u32::MAX; n];
    let mut count = 0u32;
    for i in 0..n {
        if fixed[i] == FREE {
            idx[i] = count;
            count += 1;
        }
    }
    let mut out: Vec<bool> = fixed.iter().map(|f| *f == HARD_FG).collect();
    if count == 0 {
        return Some(out);
    }
    if cancel() {
        return None;
    }
    let mut g = Graph::with_capacity(count as usize, count as usize * 4);
    for i in 0..n {
        if idx[i] != u32::MAX {
            g.add_tweights(idx[i] as usize, cost_bg[i], cost_fg[i]);
        }
    }
    let use_sparse = (count as usize) < n / 8;
    if use_sparse {
        free.extend((0..n).filter(|&i| idx[i] != u32::MAX))
    }
    let mut visit = |i: usize, x: i32, y: i32| {
        let a = img.px[i];
        for (dx, dy, len) in NB {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || nx >= w || ny >= h {
                continue;
            }
            let j = (ny as usize) * img.w + nx as usize;
            if idx[i] == u32::MAX && idx[j] == u32::MAX {
                continue;
            }
            let wt = weight(d2(a, img.px[j])) / len;
            match (idx[i] != u32::MAX, idx[j] != u32::MAX) {
                (true, true) => g.add_edge(idx[i] as usize, idx[j] as usize, wt, wt),
                (true, false) => add_fixed_link(&mut g, idx[i] as usize, fixed[j], wt),
                (false, true) => add_fixed_link(&mut g, idx[j] as usize, fixed[i], wt),
                (false, false) => {}
            }
        }
    };
    if use_sparse {
        for i in edge_starts::Starts::new(&free, img.w) {
            visit(i, (i % img.w) as i32, (i / img.w) as i32);
        }
    } else {
        // Keep the original dense raster traversal, including its arithmetic order.
        for y in 0..h {
            for x in 0..w {
                visit((y as usize) * img.w + x as usize, x, y)
            }
        }
    }
    if cancel() {
        return None;
    }
    g.maxflow_bk_with(cancel)?;
    for i in 0..n {
        if idx[i] != u32::MAX {
            out[i] = g.in_source(idx[i] as usize);
        }
    }
    Some(out)
}

fn add_fixed_link(g: &mut Graph, node: usize, fixed: u8, wt: f32) {
    if fixed == HARD_FG {
        // Labelling `node` background cuts the link.
        g.add_tweights(node, wt, 0.0);
    } else {
        g.add_tweights(node, 0.0, wt);
    }
}

/// Data costs `(−ln p(z|fg), −ln p(z|bg))` for every pixel.
pub fn data_costs(img: &RgbImage, fg: &Gmm, bg: &Gmm) -> (Vec<f32>, Vec<f32>) {
    let eval = |p: &[f32; 3]| (fg.neg_log(*p), bg.neg_log(*p));
    let v: Vec<_> = img.px.iter().map(eval).collect();
    v.into_iter().unzip()
}
