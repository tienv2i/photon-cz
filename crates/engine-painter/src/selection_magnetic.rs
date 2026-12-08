//! Magnetic Lasso edge tracing: a selection border that snaps to the strongest edges near the
//! pointer.
//!
//! Between two fastening points the border is the cheapest 8-connected pixel path, where pixels on
//! a strong, well-localised edge are cheap and the rest are expensive: the "live wire" of
//! Mortensen & Barrett, *Intelligent Scissors for Image Composition* (SIGGRAPH 1995). A link costs
//! a weighted sum of an edge-strength term, an edge-centre term (non-maximum suppression across the
//! edge, in place of the paper's Laplacian zero crossings) and a gradient-direction term that keeps
//! the border running along the edge. The search stays in a corridor, the pixels within the
//! detection width of the pointer's path, and a small pull towards that path keeps the border on
//! the pointer where there is no edge, so it never jumps to an edge the pointer did not go near.
//! Points on an edge are placed at its sub-pixel centre, so the border lands on the edge rather than
//! half a pixel beside it.
//!
//! Pixels are read lazily in blocks through a caller-supplied fetch (a layer's pixels or the
//! composite), so tracing on a 36 MP image reads only the area around the border.

use std::collections::HashMap;
use std::sync::Arc;

use crate::geom::PixelRect as Rect;

mod command;
mod field;
pub(crate) use command::{Cache, handle_trace, sample_pixel};
mod geometry;
mod search;

use field::Field;
use geometry::{dist, length, simplify, split};
use search::{corridor, search};

/// Side of the cached pixel blocks (px).
const BLOCK: i32 = 128;
/// Maximum working set of cached Sobel blocks before clearing.
const MAX_BLOCKS: usize = 128;
/// Longest stretch of the pointer's path searched at once (px). Longer paths are traced in pieces
/// that meet on an edge, which bounds every search to a small area.
const PIECE: f64 = 256.0;
/// Longest pointer path [`MagneticEdgeMap::trace`] follows (px); a longer one is returned as is.
pub const MAX_GUIDE_LENGTH: f64 = 262_144.0;
/// Detection width limits (px), as in Photoshop's options bar.
pub const WIDTH_RANGE: (f64, f64) = (4.0, 64.0);

/// Detection settings: the Magnetic Lasso options bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Detection width (px): the border follows only edges this close to the pointer's path.
    pub width: f64,
    /// Contrast (0..1): steps weaker than this, in every channel, are not edges.
    pub contrast: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { width: 10.0, contrast: 0.1 }
    }
}

impl Settings {
    /// Settings clamped to their ranges (width 1..256 px, contrast 1..100 %); NaN takes the default.
    pub fn new(width: f64, contrast: f32) -> Self {
        let d = Settings::default();
        let width = if width.is_finite() { width.clamp(WIDTH_RANGE.0, WIDTH_RANGE.1) } else { d.width };
        let contrast = if contrast.is_finite() { contrast.clamp(0.0, 1.0) } else { d.contrast };
        Settings { width, contrast }
    }

    /// The corridor's radius: the detection width plus room for an 8-connected path.
    fn radius(&self) -> f64 {
        self.width + 2.0
    }
}

/// Reads straight-alpha RGBA8 pixels of a rectangle inside the image, row-major. A result of the
/// wrong length reads as transparent.
pub type Fetch<'a> = dyn FnMut(Rect) -> Vec<[u8; 4]> + 'a;

/// Edge tracing over one image, caching the pixels it has read.
#[derive(Clone, Debug, PartialEq)]
pub struct MagneticEdgeMap {
    bounds: Rect,
    blocks: HashMap<(i32, i32), Arc<Field>>,
}

impl MagneticEdgeMap {
    /// A tracer for an image covering `bounds` (document pixels).
    pub fn new(bounds: Rect) -> Self {
        MagneticEdgeMap { bounds, blocks: HashMap::new() }
    }

    /// Where a fastening point near `p` goes: the centre of the most prominent edge within the
    /// detection width, or `p` itself (kept inside the image) when no edge there reaches the
    /// contrast. `None` when `p` is not a finite point or the image is empty.
    pub fn snap(&mut self, fetch: &mut Fetch, p: [f64; 2], s: Settings) -> Option<[f64; 2]> {
        let s = Settings::new(s.width, s.contrast);
        let p = self.clamp_point(p)?;
        let r = s.width;
        let (px, py) = self.pixel(p);
        let ri = r.ceil() as i32 + 1;
        let area = Rect::new(
            px.saturating_sub(ri),
            py.saturating_sub(ri),
            px.saturating_add(ri + 1),
            py.saturating_add(ri + 1),
        )
        .intersect(&self.bounds);
        let f = self.field(fetch, area);
        let mut best: Option<(f32, [f64; 2])> = None;
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let Some(i) = f.index(x, y) else { continue };
                let strength = f.strength.get(i).copied().unwrap_or(0.0);
                if strength < s.contrast || !f.ridge.get(i).copied().unwrap_or(false) {
                    continue;
                }
                let d = dist([x as f64 + 0.5, y as f64 + 0.5], p);
                if d > r {
                    continue;
                }
                // The strongest edge, a little in favour of the nearer one.
                let score = strength * (1.0 - 0.25 * (d / r) as f32);
                if best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, f.point(i, x, y, s.contrast)));
                }
            }
        }
        Some(best.map_or(p, |(_, q)| q))
    }

    /// The border from `from` to `to` along the edges near `guide`, the pointer's path between
    /// them (`from` and `to` are its ends whatever it holds). It starts at `from` and ends at `to`
    /// exactly (both kept inside the image). Empty when either is not a finite point or the image
    /// is empty.
    pub fn trace(
        &mut self,
        fetch: &mut Fetch,
        from: [f64; 2],
        to: [f64; 2],
        guide: &[[f64; 2]],
        s: Settings,
    ) -> Vec<[f64; 2]> {
        let s = Settings::new(s.width, s.contrast);
        let (Some(from), Some(to)) = (self.clamp_point(from), self.clamp_point(to)) else { return Vec::new() };
        let mut g = Vec::with_capacity(guide.len().saturating_add(2));
        g.push(from);
        g.extend(guide.iter().filter_map(|q| self.clamp_point(*q)));
        g.push(to);
        // A coarse guide is enough for the corridor, and much cheaper to draw.
        let g = simplify(&g, 0.5);
        if length(&g) > MAX_GUIDE_LENGTH {
            return g;
        }
        let pieces = split(&g, PIECE);
        let mut out = vec![from];
        let mut cur = from;
        let last = pieces.len().saturating_sub(1);
        for (k, piece) in pieces.iter().enumerate() {
            let target = if k == last { to } else { piece.last().and_then(|q| self.snap(fetch, *q, s)).unwrap_or(to) };
            out.extend(self.trace_piece(fetch, cur, target, piece, s).into_iter().skip(1));
            cur = target;
        }
        // Within half a pixel: drops the staircase of pixel steps, keeps the curve of an edge.
        simplify(&out, 0.6)
    }

    /// One piece of [`MagneticEdgeMap::trace`]: the cheapest path from `a` to `b` in the corridor around
    /// `guide`, from `a` to `b` inclusive.
    fn trace_piece(
        &mut self,
        fetch: &mut Fetch,
        a: [f64; 2],
        b: [f64; 2],
        guide: &[[f64; 2]],
        s: Settings,
    ) -> Vec<[f64; 2]> {
        let rad = s.radius();
        let (ax, ay) = self.pixel(a);
        let (bx, by) = self.pixel(b);
        let mut bbox = Rect::new(ax.min(bx), ay.min(by), ax.max(bx) + 1, ay.max(by) + 1);
        for q in guide {
            let (x, y) = self.pixel(*q);
            bbox = bbox.union(&Rect::new(x, y, x + 1, y + 1));
        }
        let area = bbox.inflate(rad.ceil() as i32 + 1).intersect(&self.bounds);
        let f = self.field(fetch, area);
        let mut near = corridor(area, guide, rad);
        let (Some(start), Some(goal)) = (f.index(ax, ay), f.index(bx, by)) else { return vec![a, b] };
        for i in [start, goal] {
            if let Some(v) = near.get_mut(i) {
                *v = 0.0;
            }
        }
        let Some(cells) = search(&f, &near, (rad * rad) as f32, start, goal, s.contrast) else { return vec![a, b] };
        let mut pts: Vec<[f64; 2]> = cells.iter().map(|&i| f.point_at(i, s.contrast)).collect();
        match pts.len() {
            0 | 1 => vec![a, b],
            n => {
                pts[0] = a;
                pts[n - 1] = b;
                pts
            }
        }
    }

    /// `p` kept inside the image, or `None` if it is not a finite point or the image is empty.
    fn clamp_point(&self, p: [f64; 2]) -> Option<[f64; 2]> {
        let b = self.bounds;
        if b.is_empty() || !p[0].is_finite() || !p[1].is_finite() {
            return None;
        }
        Some([p[0].clamp(b.x0 as f64, b.x1 as f64), p[1].clamp(b.y0 as f64, b.y1 as f64)])
    }

    /// The pixel under a point (clamped to the image).
    fn pixel(&self, p: [f64; 2]) -> (i32, i32) {
        let b = self.bounds;
        let c =
            |v: f64, lo: i32, hi: i32| if v.is_finite() { (v.floor() as i32).clamp(lo, (hi - 1).max(lo)) } else { lo };
        (c(p[0], b.x0, b.x1), c(p[1], b.y0, b.y1))
    }

    /// Copies cached Sobel features into the search window.
    fn field(&mut self, fetch: &mut Fetch, region: Rect) -> Field {
        let mut out = Field::empty(region);
        if region.is_empty() {
            return out;
        }
        if self.blocks.len() > MAX_BLOCKS {
            self.blocks.clear();
        }
        let bx0 = region.x0.div_euclid(BLOCK);
        let by0 = region.y0.div_euclid(BLOCK);
        let bx1 = (region.x1 - 1).div_euclid(BLOCK);
        let by1 = (region.y1 - 1).div_euclid(BLOCK);
        for by in by0..=by1 {
            for bx in bx0..=bx1 {
                let bounds =
                    Rect::new(bx * BLOCK, by * BLOCK, (bx + 1) * BLOCK, (by + 1) * BLOCK).intersect(&self.bounds);
                let block = self.blocks.entry((bx, by)).or_insert_with(|| {
                    let extended = bounds.inflate(2).intersect(&self.bounds);
                    Arc::new(Field::new(bounds, extended, &fetch(extended)))
                });
                out.copy_from(block);
            }
        }
        out
    }
}
