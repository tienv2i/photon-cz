use crate::geom::PixelRect as Rect;

/// Edge features of the pixels in an area.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Field {
    area: Rect,
    pub(super) w: usize,
    /// Edge strength: the steepest channel's Sobel gradient, scaled so a sharp step of height `h`
    /// reads `h` (capped at 1).
    pub(super) strength: Vec<f32>,
    /// Unit gradient of that channel (zero on flat pixels).
    pub(super) grad: Vec<[f32; 2]>,
    /// The pixel is the strongest across its edge (non-maximum suppression).
    pub(super) ridge: Vec<bool>,
    /// From the pixel centre to the edge's sub-pixel centre, along the gradient.
    pub(super) offset: Vec<[f32; 2]>,
}

impl Field {
    pub(super) fn empty(area: Rect) -> Self {
        let w = area.width() as usize;
        let n = w * area.height() as usize;
        Self {
            area,
            w,
            strength: vec![0.0; n],
            grad: vec![[0.0; 2]; n],
            ridge: vec![false; n],
            offset: vec![[0.0; 2]; n],
        }
    }

    pub(super) fn copy_from(&mut self, src: &Self) {
        let overlap = self.area.intersect(&src.area);
        let len = overlap.width() as usize;
        if overlap.is_empty() {
            return;
        }
        for y in overlap.y0..overlap.y1 {
            let from = (y - src.area.y0) as usize * src.w + (overlap.x0 - src.area.x0) as usize;
            let to = (y - self.area.y0) as usize * self.w + (overlap.x0 - self.area.x0) as usize;
            self.strength[to..to + len].copy_from_slice(&src.strength[from..from + len]);
            self.grad[to..to + len].copy_from_slice(&src.grad[from..from + len]);
            self.ridge[to..to + len].copy_from_slice(&src.ridge[from..from + len]);
            self.offset[to..to + len].copy_from_slice(&src.offset[from..from + len]);
        }
    }

    /// Features over `area` from the straight RGBA8 pixels `px` of `ext` (the area plus up to two
    /// pixels around it, inside the image; beyond it the edge pixels repeat).
    pub(super) fn new(area: Rect, ext: Rect, px: &[[u8; 4]]) -> Field {
        let (ew, eh) = (ext.width() as i32, ext.height() as i32);
        // Premultiplied channels: an opaque shape on transparency has an edge, transparent
        // pixels of different colours do not.
        let ch: Vec<[f32; 4]> = px
            .iter()
            .map(|p| {
                let a = f32::from(p[3]) / 255.0;
                [f32::from(p[0]) / 255.0 * a, f32::from(p[1]) / 255.0 * a, f32::from(p[2]) / 255.0 * a, a]
            })
            .collect();
        let at = |x: i32, y: i32| -> [f32; 4] {
            let (x, y) = ((x - ext.x0).clamp(0, (ew - 1).max(0)), (y - ext.y0).clamp(0, (eh - 1).max(0)));
            ch.get(y as usize * ew.max(0) as usize + x as usize).copied().unwrap_or_default()
        };
        // Gradients over the area plus one ring (non-maximum suppression looks across it).
        let g1 = area.inflate(1).intersect(&ext);
        let gw = g1.width() as usize;
        let mut st = vec![0.0f32; gw * g1.height() as usize];
        let mut gd = vec![[0.0f32; 2]; st.len()];
        for y in g1.y0..g1.y1 {
            for x in g1.x0..g1.x1 {
                let (nw, n, ne) = (at(x - 1, y - 1), at(x, y - 1), at(x + 1, y - 1));
                let (w, e) = (at(x - 1, y), at(x + 1, y));
                let (sw, s, se) = (at(x - 1, y + 1), at(x, y + 1), at(x + 1, y + 1));
                let mut best = (0.0f32, [0.0f32; 2]);
                for c in 0..4 {
                    let gx = (ne[c] + 2.0 * e[c] + se[c]) - (nw[c] + 2.0 * w[c] + sw[c]);
                    let gy = (sw[c] + 2.0 * s[c] + se[c]) - (nw[c] + 2.0 * n[c] + ne[c]);
                    let m2 = gx * gx + gy * gy;
                    if m2 > best.0 {
                        best = (m2, [gx, gy]);
                    }
                }
                let mag = best.0.sqrt();
                let i = (y - g1.y0) as usize * gw + (x - g1.x0) as usize;
                if let (Some(sv), Some(gv)) = (st.get_mut(i), gd.get_mut(i)) {
                    *sv = (mag / 4.0).min(1.0);
                    *gv = if mag > 1e-6 { [best.1[0] / mag, best.1[1] / mag] } else { [0.0; 2] };
                }
            }
        }
        let s_at = |x: i32, y: i32| -> f32 {
            if g1.contains_point(x, y) {
                st.get((y - g1.y0) as usize * gw + (x - g1.x0) as usize).copied().unwrap_or(0.0)
            } else {
                0.0
            }
        };
        let w = area.width() as usize;
        let mut f = Self::empty(area);
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let s0 = s_at(x, y);
                let g = if g1.contains_point(x, y) {
                    gd.get((y - g1.y0) as usize * gw + (x - g1.x0) as usize).copied().unwrap_or_default()
                } else {
                    [0.0; 2]
                };
                let i = (y - area.y0) as usize * w + (x - area.x0) as usize;
                if let Some(v) = f.strength.get_mut(i) {
                    *v = s0;
                }
                if let Some(v) = f.grad.get_mut(i) {
                    *v = g;
                }
                if g == [0.0; 2] {
                    continue;
                }
                // The neighbours across the edge: the gradient rounded to one of 8 directions.
                let q = |v: f32, o: f32| if v.abs() >= 0.4142 * o.abs() { v.signum() as i32 } else { 0 };
                let (dx, dy) = (q(g[0], g[1]), q(g[1], g[0]));
                let (sm, sp) = (s_at(x - dx, y - dy), s_at(x + dx, y + dy));
                if s0 > 0.0 && s0 >= sm && s0 >= sp {
                    if let Some(v) = f.ridge.get_mut(i) {
                        *v = true;
                    }
                    // The peak of the parabola through the three strengths.
                    let denom = sm - 2.0 * s0 + sp;
                    let t = if denom < -1e-6 { (0.5 * (sm - sp) / denom).clamp(-0.5, 0.5) } else { 0.0 };
                    if let Some(v) = f.offset.get_mut(i) {
                        *v = [t * dx as f32, t * dy as f32];
                    }
                }
            }
        }
        f
    }

    pub(super) fn h(&self) -> usize {
        self.strength.len() / self.w.max(1)
    }

    pub(super) fn index(&self, x: i32, y: i32) -> Option<usize> {
        self.area.contains_point(x, y).then(|| (y - self.area.y0) as usize * self.w + (x - self.area.x0) as usize)
    }

    /// Where the border runs through pixel `i` at (`x`, `y`): the edge's sub-pixel centre on an edge
    /// at least `contrast` strong, else the pixel centre.
    pub(super) fn point(&self, i: usize, x: i32, y: i32, contrast: f32) -> [f64; 2] {
        let on_edge =
            self.ridge.get(i).copied().unwrap_or(false) && self.strength.get(i).copied().unwrap_or(0.0) >= contrast;
        let o = if on_edge { self.offset.get(i).copied().unwrap_or_default() } else { [0.0; 2] };
        [x as f64 + 0.5 + f64::from(o[0]), y as f64 + 0.5 + f64::from(o[1])]
    }

    pub(super) fn point_at(&self, i: usize, contrast: f32) -> [f64; 2] {
        let (x, y) = ((i % self.w.max(1)) as i32 + self.area.x0, (i / self.w.max(1)) as i32 + self.area.y0);
        self.point(i, x, y, contrast)
    }
}
