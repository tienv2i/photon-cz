use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::f32::consts::{PI, SQRT_2};

use crate::geom::PixelRect as Rect;

use super::field::Field;
use super::geometry::dist2_segment;

// Link cost weights: Mortensen & Barrett's 0.43 (edge centre) / 0.43 (strength) / 0.14
// (direction), a cost per pixel of length so the border never wanders along an edge for free, and
// the pull towards the pointer's path.
const W_CENTRE: f32 = 0.43;
const W_STRENGTH: f32 = 0.43;
const W_DIRECTION: f32 = 0.14;
const W_LENGTH: f32 = 0.02;
const W_GUIDE: f32 = 0.4;
/// The direction term where either pixel has no edge direction (the mean of the term).
const NEUTRAL_DIRECTION: f32 = 2.0 / 3.0;

/// The 8 neighbours, in the order `Search::from` records them.
const DIRS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

/// Squared distance from each pixel centre of `area` to the polyline `guide`, infinite beyond
/// `rad`: the corridor the border may use.
pub(super) fn corridor(area: Rect, guide: &[[f64; 2]], rad: f64) -> Vec<f32> {
    let w = area.width() as usize;
    let mut near = vec![f32::INFINITY; w * area.height() as usize];
    let r2 = rad * rad;
    let single;
    let segs: &[[f64; 2]] = match guide {
        [p] => {
            single = [*p, *p];
            &single
        }
        _ => guide,
    };
    for s in segs.windows(2) {
        let (a, b) = (s[0], s[1]);
        let lo = |u: f64, v: f64| (u.min(v) - rad).floor() as i32;
        let hi = |u: f64, v: f64| (u.max(v) + rad).ceil() as i32 + 1;
        let r = Rect::new(lo(a[0], b[0]), lo(a[1], b[1]), hi(a[0], b[0]), hi(a[1], b[1])).intersect(&area);
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let d2 = dist2_segment([x as f64 + 0.5, y as f64 + 0.5], a, b);
                if d2 <= r2
                    && let Some(v) = near.get_mut((y - area.y0) as usize * w + (x - area.x0) as usize)
                {
                    *v = v.min(d2 as f32);
                }
            }
        }
    }
    near
}

/// The cheapest 8-connected path from `start` to `goal` through the corridor `near` (squared
/// distances to the guide, `rad2` at its rim), as field indices from `start` to `goal`.
pub(super) fn search(
    f: &Field,
    near: &[f32],
    rad2: f32,
    start: usize,
    goal: usize,
    contrast: f32,
) -> Option<Vec<usize>> {
    let (w, h) = (f.w, f.h());
    let n = w * h;
    // Cost of entering each pixel, per pixel of length, and its edge tangent.
    let mut node = vec![f32::INFINITY; n];
    let mut tangent = vec![[0.0f32; 2]; n];
    for i in 0..n {
        let d2 = near.get(i).copied().unwrap_or(f32::INFINITY);
        if !d2.is_finite() {
            continue;
        }
        let s = f.strength.get(i).copied().unwrap_or(0.0);
        let on_edge = s >= contrast && f.ridge.get(i).copied().unwrap_or(false);
        // No pull below the contrast, full pull from twice the contrast, a little more for
        // stronger edges still.
        let good = ((s - contrast) / contrast.max(0.02)).clamp(0.0, 1.0) * (0.6 + 0.4 * s.min(1.0));
        // Grows linearly away from the pointer's path, so the border hugs it where there is no edge.
        let pull = (d2 / rad2.max(1.0)).sqrt().min(1.0);
        let centre = if on_edge { 0.0 } else { 1.0 };
        if let Some(v) = node.get_mut(i) {
            *v = W_CENTRE * centre + W_STRENGTH * (1.0 - good) + W_LENGTH + W_GUIDE * pull;
        }
        if s >= 0.5 * contrast
            && let (Some(t), Some(g)) = (tangent.get_mut(i), f.grad.get(i))
        {
            *t = [g[1], -g[0]];
        }
    }
    let mut dist = vec![f32::INFINITY; n];
    let mut from = vec![u8::MAX; n];
    *dist.get_mut(start)? = 0.0;
    let mut heap = BinaryHeap::new();
    // Costs are finite and non-negative, so their bit patterns sort like the values.
    heap.push(Reverse((0.0f32.to_bits(), start)));
    while let Some(Reverse((bits, i))) = heap.pop() {
        let d = f32::from_bits(bits);
        if d > dist.get(i).copied().unwrap_or(f32::INFINITY) {
            continue;
        }
        if i == goal {
            break;
        }
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        let tp = tangent.get(i).copied().unwrap_or_default();
        for (k, &(dx, dy)) in DIRS.iter().enumerate() {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            let cost = node.get(j).copied().unwrap_or(f32::INFINITY);
            if !cost.is_finite() {
                continue;
            }
            let len = if dx != 0 && dy != 0 { SQRT_2 } else { 1.0 };
            let tq = tangent.get(j).copied().unwrap_or_default();
            let nd = d + cost * len + W_DIRECTION * direction_cost(tp, tq, dx, dy, len);
            if let (Some(dj), Some(fj)) = (dist.get_mut(j), from.get_mut(j))
                && nd < *dj
            {
                *dj = nd;
                *fj = k as u8;
                heap.push(Reverse((nd.to_bits(), j)));
            }
        }
    }
    if !dist.get(goal).is_some_and(|d| d.is_finite()) {
        return None;
    }
    let mut cells = vec![goal];
    let mut cur = goal;
    while cur != start && cells.len() <= n {
        let &(dx, dy) = DIRS.get(usize::from(*from.get(cur)?))?;
        let (x, y) = ((cur % w) as i32 - dx, (cur / w) as i32 - dy);
        if x < 0 || y < 0 {
            return None;
        }
        cur = y as usize * w + x as usize;
        cells.push(cur);
    }
    cells.reverse();
    Some(cells)
}

/// The gradient-direction term of a link from a pixel with edge tangent `tp` to its neighbour at
/// (`dx`, `dy`) with tangent `tq`: 0 running straight along an edge, up to 1 cutting across it or
/// turning sharply (Mortensen & Barrett's f_D).
fn direction_cost(tp: [f32; 2], tq: [f32; 2], dx: i32, dy: i32, len: f32) -> f32 {
    if tp == [0.0; 2] || tq == [0.0; 2] {
        return NEUTRAL_DIRECTION;
    }
    // An edge tangent is an axis, not a directed vector: reversing the strongest channel's
    // gradient must not make an otherwise straight edge expensive to follow.
    let l = [dx as f32 / len, dy as f32 / len];
    let dp = (tp[0] * l[0] + tp[1] * l[1]).abs().clamp(0.0, 1.0);
    let dq = (l[0] * tq[0] + l[1] * tq[1]).abs().clamp(0.0, 1.0);
    2.0 / (3.0 * PI) * (dp.acos() + dq.acos())
}
