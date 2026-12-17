//! Exact area-coverage scanline polygon rasterizer with per-component boolean ops (`L2`, zero GUI).
//!
//! Ported from `photocraft/crates/vector/src/raster.rs` + stroke polyline offsetter.

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::color::composite_pixel;
use crate::geom::PixelRect;
use crate::surface::TiledSurface;

const COORD_LIMIT: f64 = 1e12;
const RESIDUE: f32 = 1e-6;
const MAX_ROW_CUTS: usize = 256;
const MAX_ROW_EDGE_WORK: usize = 131_072;

/// Winding rule used when scanning a subpath component.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

impl FillRule {
    pub fn from_key(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "even_odd" | "evenodd" => Self::EvenOdd,
            _ => Self::NonZero,
        }
    }
}

/// Boolean combination operator for vector subpaths (`Combine`, `Subtract`, `Intersect`, `Exclude`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathOp {
    #[default]
    Combine,
    Subtract,
    Intersect,
    Exclude,
}

impl PathOp {
    pub const ALL: &'static [Self] = &[Self::Combine, Self::Subtract, Self::Intersect, Self::Exclude];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Combine => "combine",
            Self::Subtract => "subtract",
            Self::Intersect => "intersect",
            Self::Exclude => "exclude",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Combine => "Combine",
            Self::Subtract => "Subtract",
            Self::Intersect => "Intersect",
            Self::Exclude => "Exclude",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "combine" | "union" | "add" => Some(Self::Combine),
            "subtract" | "diff" => Some(Self::Subtract),
            "intersect" => Some(Self::Intersect),
            "exclude" | "xor" => Some(Self::Exclude),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    x0: f64,
    y0: f64,
    y1: f64,
    dir: i32,
    comp: u32,
    dxdy: f64,
}

impl Edge {
    #[inline]
    fn x_at(self, y: f64) -> f64 {
        self.x0 + (y - self.y0) * self.dxdy
    }
}

#[derive(Clone, Copy, Debug)]
struct BandEdge {
    xa: f64,
    xb: f64,
    xm: f64,
    idx: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Component {
    pub op: PathOp,
    pub rule: FillRule,
}

struct RowState {
    active: Vec<usize>,
    sub_active: Vec<usize>,
    cuts: Vec<f64>,
    band: Vec<BandEdge>,
    wind: Vec<i32>,
    acc: Vec<f32>,
    work: usize,
}

impl RowState {
    fn new(comps: usize, width: usize) -> Self {
        Self {
            active: Vec::new(),
            sub_active: Vec::new(),
            cuts: Vec::new(),
            band: Vec::new(),
            wind: vec![0; comps.max(1)],
            acc: vec![0.0; width + 1],
            work: 0,
        }
    }
}

/// Exact area-coverage scanline polygon rasterizer supporting boolean path operations.
#[derive(Clone, Debug, Default)]
pub struct Rasterizer {
    edges: Vec<Edge>,
    comps: Vec<Component>,
    inverted: bool,
    bounds: Option<(f64, f64, f64, f64)>,
    union_only: bool,
}

impl Rasterizer {
    pub fn new(inverted: bool) -> Self {
        Self { inverted, union_only: true, ..Default::default() }
    }

    pub fn is_inverted(&self) -> bool {
        self.inverted
    }

    /// Adds a component made of closed polygons and maintains edge `y0` ordering.
    pub fn add_component(&mut self, polys: &[Vec<(f64, f64)>], op: PathOp, rule: FillRule) {
        self.push_component(polys, op, rule);
        self.sort_edges();
    }

    pub fn push_component(&mut self, polys: &[Vec<(f64, f64)>], op: PathOp, rule: FillRule) {
        let comp = self.comps.len() as u32;
        self.comps.push(Component { op, rule });
        if op != PathOp::Combine && comp != 0 {
            self.union_only = false;
        }
        for poly in polys {
            self.push_poly_edges(poly, comp);
        }
    }

    fn push_poly_edges(&mut self, poly: &[(f64, f64)], comp: u32) {
        let n = poly.len();
        if n < 2 {
            return;
        }
        for i in 0..n {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
                continue;
            }
            let clamp = |p: (f64, f64)| (p.0.clamp(-COORD_LIMIT, COORD_LIMIT), p.1.clamp(-COORD_LIMIT, COORD_LIMIT));
            let (a, b) = (clamp(a), clamp(b));
            self.expand_bounds(a, b);
            if a.1 == b.1 {
                continue;
            }
            let (p, q, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
            let dxdy = (q.0 - p.0) / (q.1 - p.1);
            if dxdy.is_finite() {
                self.edges.push(Edge { x0: p.0, y0: p.1, y1: q.1, dir, comp, dxdy });
            }
        }
    }

    fn expand_bounds(&mut self, a: (f64, f64), b: (f64, f64)) {
        let x0 = a.0.min(b.0);
        let y0 = a.1.min(b.1);
        let x1 = a.0.max(b.0);
        let y1 = a.1.max(b.1);
        self.bounds = Some(match self.bounds {
            None => (x0, y0, x1, y1),
            Some(bb) => (bb.0.min(x0), bb.1.min(y0), bb.2.max(x1), bb.3.max(y1)),
        });
    }

    pub fn sort_edges(&mut self) {
        self.edges.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    }

    /// Bounding pixel rect (excludes inverted infinite plane).
    pub fn pixel_bounds(&self) -> Option<PixelRect> {
        if self.inverted {
            return None;
        }
        let (x0, y0, x1, y1) = self.bounds?;
        let r = PixelRect {
            x0: x0.floor() as i32,
            y0: y0.floor() as i32,
            x1: (x1.ceil() as i32).saturating_add(1),
            y1: (y1.ceil() as i32).saturating_add(1),
        };
        (!r.is_empty()).then_some(r)
    }

    #[inline]
    fn inside(&self, wind: &[i32], union_count: i32) -> bool {
        if self.union_only {
            return (union_count > 0) ^ self.inverted;
        }
        let mut acc = false;
        for (i, c) in self.comps.iter().enumerate() {
            let v = match c.rule {
                FillRule::NonZero => wind[i] != 0,
                FillRule::EvenOdd => (wind[i] & 1) != 0,
            };
            let op = if i == 0 { PathOp::Combine } else { c.op };
            acc = match op {
                PathOp::Combine => acc | v,
                PathOp::Subtract => acc & !v,
                PathOp::Intersect => acc & v,
                PathOp::Exclude => acc ^ v,
            };
        }
        acc ^ self.inverted
    }

    #[inline]
    fn comp_inside(&self, comp: usize, w: i32) -> bool {
        match self.comps[comp].rule {
            FillRule::NonZero => w != 0,
            FillRule::EvenOdd => (w & 1) != 0,
        }
    }

    /// Rasterizes coverage (`0.0..=1.0`, row-major) over `rect`.
    pub fn render(&self, rect: PixelRect) -> Vec<f32> {
        if rect.is_empty() {
            return Vec::new();
        }
        let mut out = vec![0.0f32; rect.width() as usize * rect.height() as usize];
        self.render_into(rect, &mut out);
        out
    }

    pub fn render_into(&self, rect: PixelRect, out: &mut [f32]) {
        if rect.is_empty() {
            return;
        }
        let w = rect.width() as usize;
        let mut st = RowState::new(self.comps.len(), w);
        let top = f64::from(rect.y0);
        let mut next = self.edges.partition_point(|e| e.y0 < top);
        st.active.extend((0..next).filter(|&i| self.edges[i].y1 > top));

        for (row, y) in (rect.y0..rect.y1).enumerate() {
            let (ya, yb) = (f64::from(y), f64::from(y) + 1.0);
            st.active.retain(|&i| self.edges[i].y1 > ya);
            while next < self.edges.len() && self.edges[next].y0 < yb {
                if self.edges[next].y1 > ya {
                    st.active.push(next);
                }
                next += 1;
            }
            let row_out = &mut out[row * w..(row + 1) * w];
            if st.active.is_empty() {
                row_out.fill(if self.inverted { 1.0 } else { 0.0 });
                continue;
            }
            self.scan_row(ya, yb, rect.x0, &mut st);
            flush_row_acc(&st.acc, row_out);
        }
    }

    fn scan_row(&self, ya: f64, yb: f64, x0: i32, st: &mut RowState) {
        st.acc.fill(0.0);
        build_row_cuts(ya, yb, &self.edges, &st.active, &mut st.cuts);
        st.active.sort_unstable_by(|&a, &b| self.edges[a].y0.total_cmp(&self.edges[b].y0));
        st.sub_active.clear();
        st.work = 0;

        let cuts = std::mem::take(&mut st.cuts);
        let mut next_sub = 0usize;
        for c in cuts.windows(2) {
            let (a, b) = (c[0], c[1]);
            while next_sub < st.active.len() && self.edges[st.active[next_sub]].y0 < b {
                let ei = st.active[next_sub];
                if self.edges[ei].y1 > a {
                    st.sub_active.push(ei);
                }
                next_sub += 1;
            }
            st.sub_active.retain(|&ei| self.edges[ei].y1 > a);
            self.band(a, b, x0, st, 0);
        }
        st.cuts = cuts;
    }

    fn band(&self, a: f64, b: f64, x0: i32, st: &mut RowState, depth: u32) {
        if b - a <= 1e-12 {
            return;
        }
        st.band.clear();
        let mid = 0.5 * (a + b);
        for &i in &st.sub_active {
            let e = &self.edges[i];
            if e.y0 <= mid && e.y1 >= mid {
                let (xa, xb) = (e.x_at(a), e.x_at(b));
                st.band.push(BandEdge { xa, xb, xm: 0.5 * (xa + xb), idx: i as u32 });
            }
        }
        st.work = st.work.saturating_add(st.band.len());
        if st.band.is_empty() {
            if self.inverted {
                st.acc[0] += (b - a) as f32;
            }
            return;
        }
        st.band.sort_by(|p, q| p.xm.total_cmp(&q.xm));
        if depth < 24
            && st.work < MAX_ROW_EDGE_WORK
            && let Some(split_y) = find_band_crossing(&st.band, a, b, mid)
        {
            self.band(a, split_y, x0, st, depth + 1);
            self.band(split_y, b, x0, st, depth + 1);
            return;
        }
        self.accumulate_band(a, b, x0, st);
    }

    fn accumulate_band(&self, a: f64, b: f64, x0: i32, st: &mut RowState) {
        st.wind.fill(0);
        let mut union_count = 0i32;
        let mut inside = self.inverted;
        if inside {
            st.acc[0] += (b - a) as f32;
        }
        for k in 0..st.band.len() {
            let be = st.band[k];
            let e = &self.edges[be.idx as usize];
            let c = e.comp as usize;
            if self.union_only {
                let was = self.comp_inside(c, st.wind[c]);
                st.wind[c] += e.dir;
                let now = self.comp_inside(c, st.wind[c]);
                union_count += i32::from(now) - i32::from(was);
            } else {
                st.wind[c] += e.dir;
            }
            let now = self.inside(&st.wind, union_count);
            if now != inside {
                let w = if now { 1.0 } else { -1.0 };
                draw_trapezoid(&mut st.acc, x0, [be.xa, a, be.xb, b], w);
                inside = now;
            }
        }
    }

    /// Rasterizes coverage over `bounds` (intersected with geometry bounds if non-inverted) into a sparse `TiledSurface`.
    pub fn render_to_surface(&self, doc_bounds: PixelRect, color: Rgba8) -> TiledSurface {
        let mut surf = TiledSurface::empty();
        if color.a == 0 {
            return surf;
        }
        let target = match self.pixel_bounds() {
            Some(bb) => bb.intersect(&doc_bounds),
            None => doc_bounds,
        };
        if target.is_empty() {
            return surf;
        }
        let cov = self.render(target);
        let tw = target.width() as usize;
        let ts = crate::surface::TILE_SIZE as i32;
        let tx0 = target.x0.div_euclid(ts);
        let tx1 = (target.x1 - 1).div_euclid(ts);
        let ty0 = target.y0.div_euclid(ts);
        let ty1 = (target.y1 - 1).div_euclid(ts);
        let color_a = f32::from(color.a);
        for ty in ty0..=ty1 {
            let y_start = target.y0.max(ty * ts);
            let y_end = target.y1.min((ty + 1) * ts);
            for tx in tx0..=tx1 {
                let x_start = target.x0.max(tx * ts);
                let x_end = target.x1.min((tx + 1) * ts);
                let has_cov = (y_start..y_end).any(|wy| {
                    let row_start = (wy - target.y0) as usize * tw + (x_start - target.x0) as usize;
                    let row_len = (x_end - x_start) as usize;
                    cov[row_start..row_start + row_len].iter().any(|&a| a > RESIDUE)
                });
                if !has_cov {
                    continue;
                }
                let buf = surf.tile_mut(tx, ty);
                for wy in y_start..y_end {
                    let cov_row = (wy - target.y0) as usize * tw;
                    let ly = (wy - ty * ts) as usize;
                    let tile_row = ly * crate::surface::TILE_SIZE * 4;
                    for wx in x_start..x_end {
                        let a = cov[cov_row + (wx - target.x0) as usize];
                        if a <= RESIDUE {
                            continue;
                        }
                        let alpha = if a >= 1.0 - RESIDUE {
                            color.a
                        } else {
                            (color_a * a.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8
                        };
                        if alpha == 0 {
                            continue;
                        }
                        let lx = (wx - tx * ts) as usize;
                        let off = tile_row + lx * 4;
                        buf[off] = color.r;
                        buf[off + 1] = color.g;
                        buf[off + 2] = color.b;
                        buf[off + 3] = alpha;
                    }
                }
            }
        }
        surf
    }
}

/// Composites `overlay` over `base` (in place) across `bounds`.
pub fn overlay_surface(base: &mut TiledSurface, overlay: &TiledSurface, bounds: PixelRect) {
    for (&(tx, ty), tile) in overlay.tiles() {
        let tx0 = tx * crate::surface::TILE_SIZE as i32;
        let ty0 = ty * crate::surface::TILE_SIZE as i32;
        let sub = PixelRect {
            x0: tx0,
            y0: ty0,
            x1: tx0 + crate::surface::TILE_SIZE as i32,
            y1: ty0 + crate::surface::TILE_SIZE as i32,
        }
        .intersect(&bounds);
        for wy in sub.y0..sub.y1 {
            let ly = (wy - ty0) as usize;
            for wx in sub.x0..sub.x1 {
                let lx = (wx - tx0) as usize;
                let i = (ly * crate::surface::TILE_SIZE + lx) * 4;
                let src = [tile[i], tile[i + 1], tile[i + 2], tile[i + 3]];
                if src[3] == 0 {
                    continue;
                }
                let dst = base.read_pixel(wx, wy);
                let out = alpha_over(dst, src, wx as u32, wy as u32);
                base.write_pixel(wx, wy, out);
            }
        }
    }
}

fn alpha_over(dst: [u8; 4], src: [u8; 4], x: u32, y: u32) -> [u8; 4] {
    if src[3] == 255 || dst[3] == 0 {
        return src;
    }
    let d =
        [f32::from(dst[0]) / 255.0, f32::from(dst[1]) / 255.0, f32::from(dst[2]) / 255.0, f32::from(dst[3]) / 255.0];
    let s =
        [f32::from(src[0]) / 255.0, f32::from(src[1]) / 255.0, f32::from(src[2]) / 255.0, f32::from(src[3]) / 255.0];
    let out = composite_pixel(crate::color::BlendMode::Normal, d, s, 1.0, x, y);
    [
        (out[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (out[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (out[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (out[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn find_band_crossing(band: &[BandEdge], a: f64, b: f64, mid: f64) -> Option<f64> {
    for k in 1..band.len() {
        let (p, q) = (band[k - 1], band[k]);
        let top = p.xa - q.xa;
        let bot = p.xb - q.xb;
        if top > 1e-9 || bot > 1e-9 {
            let t = if (top - bot).abs() > 1e-15 { top / (top - bot) } else { 0.5 };
            let y = a + (b - a) * t.clamp(0.0, 1.0);
            return Some(if y <= a + 1e-9 || y >= b - 1e-9 { mid } else { y });
        }
    }
    None
}

fn build_row_cuts(ya: f64, yb: f64, edges: &[Edge], active: &[usize], cuts: &mut Vec<f64>) {
    cuts.clear();
    cuts.push(ya);
    cuts.push(yb);
    for &i in active {
        let e = &edges[i];
        if e.y0 > ya && e.y0 < yb {
            cuts.push(e.y0);
        }
        if e.y1 > ya && e.y1 < yb {
            cuts.push(e.y1);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    if cuts.len() > MAX_ROW_CUTS {
        let step = (cuts.len() - 1).div_ceil(MAX_ROW_CUTS - 1);
        let last = cuts[cuts.len() - 1];
        let mut thinned: Vec<f64> = cuts.iter().copied().step_by(step).collect();
        if thinned.last().copied() != Some(last) {
            thinned.push(last);
        }
        *cuts = thinned;
    }
}

fn flush_row_acc(acc: &[f32], row_out: &mut [f32]) {
    let mut sum = 0.0f32;
    for (o, a) in row_out.iter_mut().zip(acc.iter()) {
        sum += *a;
        *o = if sum >= RESIDUE { sum.min(1.0) } else { 0.0 };
    }
}

/// Accumulates signed trapezoid area right of segment `[xa, ya, xb, yb]` (`ya < yb`).
fn draw_trapezoid(acc: &mut [f32], x0: i32, seg: [f64; 4], w: f64) {
    let width = (acc.len() - 1) as f64;
    let left = f64::from(x0);
    let [mut ua, ya, mut ub, yb] = [seg[0] - left, seg[1], seg[2] - left, seg[3]];
    let dy = yb - ya;
    if dy <= 0.0 {
        return;
    }
    if ua > ub {
        std::mem::swap(&mut ua, &mut ub);
    }
    let dx = ub - ua;
    let h_of = |u0: f64, u1: f64| if dx > 1e-12 { dy * (u1 - u0) / dx } else { dy };
    if ua < 0.0 {
        acc[0] += (w * h_of(ua, ub.min(0.0))) as f32;
        if ub <= 0.0 {
            return;
        }
        ua = 0.0;
    }
    if ua >= width {
        return;
    }
    let end = ub.min(width);
    if dx <= 1e-12 {
        let c = ua.floor();
        let f = ua - c;
        let ci = c as usize;
        acc[ci] += (w * dy * (1.0 - f)) as f32;
        acc[ci + 1] += (w * dy * f) as f32;
        return;
    }
    let mut u = ua;
    while u < end {
        let c = u.floor();
        let v = (c + 1.0).min(end);
        let h = h_of(u, v);
        let m = 0.5 * (u + v) - c;
        let ci = c as usize;
        acc[ci] += (w * h * (1.0 - m)) as f32;
        acc[ci + 1] += (w * h * m) as f32;
        if v <= u {
            break;
        }
        u = v;
    }
}

/// Flattens a single cubic Bézier segment using Wang's chord bound into polyline points.
pub fn flatten_cubic(seg: [[f64; 2]; 4], tol: f64, out: &mut Vec<(f64, f64)>) {
    let [p0, c1, c2, p1] = seg;
    let d1 = ((p0[0] - 2.0 * c1[0] + c2[0]).powi(2) + (p0[1] - 2.0 * c1[1] + c2[1]).powi(2)).sqrt();
    let d2 = ((c1[0] - 2.0 * c2[0] + p1[0]).powi(2) + (c1[1] - 2.0 * c2[1] + p1[1]).powi(2)).sqrt();
    let max_dd = d1.max(d2);
    let chord = (c1[0] - p0[0]).hypot(c1[1] - p0[1])
        + (c2[0] - c1[0]).hypot(c2[1] - c1[1])
        + (p1[0] - c2[0]).hypot(p1[1] - c2[1]);
    let eff_tol = tol.min(chord * 1e-3).max(1e-4);
    let steps_f = (0.75 * max_dd / eff_tol).sqrt().ceil();
    let n = if steps_f.is_finite() { (steps_f as usize).clamp(1, 512) } else { 1 };
    for i in 1..=n {
        let t = (i as f64) / (n as f64);
        let mt = 1.0 - t;
        let a = mt * mt * mt;
        let b = 3.0 * mt * mt * t;
        let c = 3.0 * mt * t * t;
        let d = t * t * t;
        out.push((a * p0[0] + b * c1[0] + c * c2[0] + d * p1[0], a * p0[1] + b * c1[1] + c * c2[1] + d * p1[1]));
    }
}

/// Expands polyline segments into thick stroke polygons with strictly clockwise (`+1`) winding
/// so `FillRule::NonZero` unions adjacent segments and round caps with zero self-cancellation holes.
pub fn stroke_polylines(polys: &[(Vec<(f64, f64)>, bool)], width: f64) -> Vec<Vec<(f64, f64)>> {
    let half = (width * 0.5).max(0.25);
    let mut out = Vec::new();
    for (pts, closed) in polys {
        if pts.len() < 2 {
            continue;
        }
        let seg_count = if *closed { pts.len() } else { pts.len() - 1 };
        for i in 0..seg_count {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy);
            if len < 1e-6 {
                continue;
            }
            let (nx, ny) = (-dy / len * half, dx / len * half);
            out.push(ensure_cw(vec![
                (a.0 + nx, a.1 + ny),
                (b.0 + nx, b.1 + ny),
                (b.0 - nx, b.1 - ny),
                (a.0 - nx, a.1 - ny),
            ]));
            if i > 0 || *closed {
                out.push(ensure_cw(circle_cap_poly(a, half, 12)));
            }
        }
        if !*closed && let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
            out.push(ensure_cw(circle_cap_poly(first, half, 12)));
            out.push(ensure_cw(circle_cap_poly(last, half, 12)));
        }
    }
    out
}

fn ensure_cw(mut poly: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let n = poly.len();
    if n < 3 {
        return poly;
    }
    let mut doubled_area = 0.0f64;
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        doubled_area += (q.0 - p.0) * (q.1 + p.1);
    }
    if doubled_area > 0.0 {
        poly.reverse();
    }
    poly
}

fn circle_cap_poly(center: (f64, f64), r: f64, steps: usize) -> Vec<(f64, f64)> {
    (0..steps)
        .map(|i| {
            let a = std::f64::consts::TAU * (i as f64) / (steps as f64);
            (center.0 + r * a.cos(), center.1 + r * a.sin())
        })
        .collect()
}
