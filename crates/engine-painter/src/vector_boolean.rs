//! Exact 2D polygon Boolean operations (`Union`, `Subtract`, `Intersect`, `Exclude`)
//! and self-intersection cleanup via planar segment arrangement + winding classification (`L2`, zero GUI).

use std::collections::{HashMap, HashSet};

use crate::shapes::VectorSubpath;
use crate::vector::{FillRule, PathOp};

/// Flattening tolerance (px) for converting cubic Bézier contours to polylines before Boolean clipping.
pub const BOOLEAN_FLATTEN_TOL: f64 = 0.25;

const SNAP_SCALE: f64 = 10_000.0;
const EPS: f64 = 1e-7;

type Pt = (f64, f64);
type VKey = (i64, i64);

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: Pt,
    b: Pt,
}

impl Seg {
    fn aabb(self) -> (f64, f64, f64, f64) {
        (self.a.0.min(self.b.0), self.a.1.min(self.b.1), self.a.0.max(self.b.0), self.a.1.max(self.b.1))
    }
}

fn snap_key(p: Pt) -> VKey {
    ((p.0 * SNAP_SCALE).round() as i64, (p.1 * SNAP_SCALE).round() as i64)
}

fn key_to_pt(k: VKey) -> Pt {
    (k.0 as f64 / SNAP_SCALE, k.1 as f64 / SNAP_SCALE)
}

pub(crate) fn signed_area(pts: &[Pt]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut area = 0.0;
    for i in 0..n {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % n];
        area += x0 * y1 - x1 * y0;
    }
    area * 0.5
}

pub(crate) fn clean_closed_poly(raw: &[Pt]) -> Vec<Pt> {
    let mut pts: Vec<Pt> = Vec::with_capacity(raw.len());
    for &p in raw {
        if !p.0.is_finite() || !p.1.is_finite() {
            continue;
        }
        if let Some(&prev) = pts.last()
            && (p.0 - prev.0).hypot(p.1 - prev.1) < 1e-5
        {
            continue;
        }
        pts.push(p);
    }
    while pts.len() >= 2
        && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
        && (first.0 - last.0).hypot(first.1 - last.1) < 1e-5
    {
        pts.pop();
    }
    if pts.len() < 3 || signed_area(&pts).abs() < 1e-4 {
        return Vec::new();
    }
    pts
}

fn eval_op(in_a: bool, in_b: bool, op: PathOp) -> bool {
    match op {
        PathOp::Combine => in_a || in_b,
        PathOp::Subtract => in_a && !in_b,
        PathOp::Intersect => in_a && in_b,
        PathOp::Exclude => in_a ^ in_b,
    }
}

fn winding_number(p: Pt, poly: &[Pt]) -> i32 {
    let n = poly.len();
    if n < 3 {
        return 0;
    }
    let (px, py) = p;
    let mut winding = 0i32;
    for i in 0..n {
        let (x0, y0) = poly[i];
        let (x1, y1) = poly[(i + 1) % n];
        if y0 <= py {
            if y1 > py && (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0) > 0.0 {
                winding += 1;
            }
        } else if y1 <= py && (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0) < 0.0 {
            winding -= 1;
        }
    }
    winding
}

pub(crate) fn point_in_poly_set(p: Pt, polys: &[Vec<Pt>], rule: FillRule) -> bool {
    let total: i32 = polys.iter().map(|poly| winding_number(p, poly)).sum();
    match rule {
        FillRule::NonZero => total != 0,
        FillRule::EvenOdd => total.abs() % 2 == 1,
    }
}

fn push_split_t(splits: &mut Vec<f64>, t: f64) {
    if t > EPS && t < 1.0 - EPS {
        splits.push(t);
    }
}

fn collect_segment_splits(segs: &[Seg]) -> Vec<Vec<f64>> {
    let n = segs.len();
    let aabbs: Vec<(f64, f64, f64, f64)> = segs.iter().map(|s| s.aabb()).collect();
    let mut splits: Vec<Vec<f64>> = vec![Vec::new(); n];

    for i in 0..n {
        let s1 = segs[i];
        let (min_x1, min_y1, max_x1, max_y1) = aabbs[i];
        let dx1 = s1.b.0 - s1.a.0;
        let dy1 = s1.b.1 - s1.a.1;
        let len1_sq = dx1 * dx1 + dy1 * dy1;
        if len1_sq <= 1e-12 {
            continue;
        }
        for j in (i + 1)..n {
            let (min_x2, min_y2, max_x2, max_y2) = aabbs[j];
            if max_x1 + EPS < min_x2 || max_x2 + EPS < min_x1 || max_y1 + EPS < min_y2 || max_y2 + EPS < min_y1 {
                continue;
            }
            let s2 = segs[j];
            let dx2 = s2.b.0 - s2.a.0;
            let dy2 = s2.b.1 - s2.a.1;
            let len2_sq = dx2 * dx2 + dy2 * dy2;
            if len2_sq <= 1e-12 {
                continue;
            }
            let denom = dx1 * dy2 - dy1 * dx2;
            let rx = s2.a.0 - s1.a.0;
            let ry = s2.a.1 - s1.a.1;

            if denom.abs() > 1e-9 * (len1_sq * len2_sq).sqrt() {
                let t = (rx * dy2 - ry * dx2) / denom;
                let u = (rx * dy1 - ry * dx1) / denom;
                if (-EPS..=1.0 + EPS).contains(&t) && (-EPS..=1.0 + EPS).contains(&u) {
                    push_split_t(&mut splits[i], t);
                    push_split_t(&mut splits[j], u);
                }
            } else {
                // Collinear check: distance from s2.a to line s1.
                let cross = (rx * dy1 - ry * dx1).abs();
                if cross <= 1e-5 * len1_sq.sqrt() {
                    let t_a = ((s2.a.0 - s1.a.0) * dx1 + (s2.a.1 - s1.a.1) * dy1) / len1_sq;
                    let t_b = ((s2.b.0 - s1.a.0) * dx1 + (s2.b.1 - s1.a.1) * dy1) / len1_sq;
                    push_split_t(&mut splits[i], t_a);
                    push_split_t(&mut splits[i], t_b);

                    let u_a = ((s1.a.0 - s2.a.0) * dx2 + (s1.a.1 - s2.a.1) * dy2) / len2_sq;
                    let u_b = ((s1.b.0 - s2.a.0) * dx2 + (s1.b.1 - s2.a.1) * dy2) / len2_sq;
                    push_split_t(&mut splits[j], u_a);
                    push_split_t(&mut splits[j], u_b);
                }
            }
        }
    }
    splits
}

fn build_atomic_edges(segs: &[Seg], splits: &[Vec<f64>]) -> Vec<(VKey, VKey)> {
    let mut seen: HashSet<(VKey, VKey)> = HashSet::new();
    let mut out = Vec::new();
    for (idx, &seg) in segs.iter().enumerate() {
        let mut ts = splits[idx].clone();
        ts.push(0.0);
        ts.push(1.0);
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
        for pair in ts.windows(2) {
            let t0 = pair[0];
            let t1 = pair[1];
            if t1 - t0 < 1e-7 {
                continue;
            }
            let p0 = (seg.a.0 + (seg.b.0 - seg.a.0) * t0, seg.a.1 + (seg.b.1 - seg.a.1) * t0);
            let p1 = (seg.a.0 + (seg.b.0 - seg.a.0) * t1, seg.a.1 + (seg.b.1 - seg.a.1) * t1);
            let k0 = snap_key(p0);
            let k1 = snap_key(p1);
            if k0 == k1 {
                continue;
            }
            let canonical = if k0 < k1 { (k0, k1) } else { (k1, k0) };
            if seen.insert(canonical) {
                out.push((k0, k1));
            }
        }
    }
    out
}

fn simplify_collinear_ring(pts: Vec<Pt>) -> Vec<Pt> {
    if pts.len() < 3 {
        return pts;
    }
    let mut cur = pts;
    let mut changed = true;
    while changed && cur.len() >= 3 {
        changed = false;
        let n = cur.len();
        let mut next = Vec::with_capacity(n);
        for i in 0..n {
            let prev = cur[(i + n - 1) % n];
            let p = cur[i];
            let nxt = cur[(i + 1) % n];
            let dx1 = p.0 - prev.0;
            let dy1 = p.1 - prev.1;
            let dx2 = nxt.0 - p.0;
            let dy2 = nxt.1 - p.1;
            let l1 = dx1.hypot(dy1);
            let l2 = dx2.hypot(dy2);
            if l1 < 1e-5 || l2 < 1e-5 {
                changed = true;
                continue;
            }
            let cross = (dx1 * dy2 - dy1 * dx2).abs();
            let dot = dx1 * dx2 + dy1 * dy2;
            if dot > 0.0 && cross <= 1e-4 * l1 * l2 {
                changed = true;
                continue;
            }
            next.push(p);
        }
        cur = next;
    }
    cur
}

fn chain_directed_edges(edges: &[(VKey, VKey)]) -> Vec<Vec<Pt>> {
    let mut adj: HashMap<VKey, Vec<usize>> = HashMap::new();
    for (idx, &(u, _)) in edges.iter().enumerate() {
        adj.entry(u).or_default().push(idx);
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();

    for start_idx in 0..edges.len() {
        if used[start_idx] {
            continue;
        }
        used[start_idx] = true;
        let (start_v, mut cur_v) = edges[start_idx];
        let mut prev_v = start_v;
        let mut ring = vec![key_to_pt(start_v)];

        let max_steps = edges.len() + 2;
        for _ in 0..max_steps {
            if cur_v == start_v {
                break;
            }
            ring.push(key_to_pt(cur_v));
            let Some(candidates) = adj.get(&cur_v) else {
                break;
            };
            let prev_pt = key_to_pt(prev_v);
            let cur_pt = key_to_pt(cur_v);
            let in_angle = (cur_pt.1 - prev_pt.1).atan2(cur_pt.0 - prev_pt.0);

            // Pick unused outgoing edge with sharpest turn toward the interior (left of screen-down edge).
            let mut best_edge: Option<(usize, f64)> = None;
            for &ei in candidates {
                if used[ei] {
                    continue;
                }
                let nxt_pt = key_to_pt(edges[ei].1);
                let out_angle = (nxt_pt.1 - cur_pt.1).atan2(nxt_pt.0 - cur_pt.0);
                // Turn angle in (0, 2*PI] relative to reverse of incoming direction.
                let mut turn = (out_angle - (in_angle + std::f64::consts::PI)).rem_euclid(std::f64::consts::TAU);
                if turn < 1e-9 {
                    turn = std::f64::consts::TAU;
                }
                if best_edge.is_none_or(|(_, best_t)| turn < best_t) {
                    best_edge = Some((ei, turn));
                }
            }
            let Some((next_ei, _)) = best_edge else {
                break;
            };
            used[next_ei] = true;
            prev_v = cur_v;
            cur_v = edges[next_ei].1;
        }

        if cur_v == start_v && ring.len() >= 3 {
            let simplified = simplify_collinear_ring(ring);
            if simplified.len() >= 3 && signed_area(&simplified).abs() >= 1e-3 {
                loops.push(simplified);
            }
        }
    }
    loops
}

/// Evaluates a geometric Boolean operation (`Union`, `Subtract`, `Intersect`, `Exclude`)
/// between two closed polygon sets `a` and `b`, returning clean non-overlapping closed contours
/// oriented with positive signed area for outer rings and negative signed area for holes.
pub fn boolean_polygons(
    polys_a: &[Vec<Pt>],
    rule_a: FillRule,
    polys_b: &[Vec<Pt>],
    rule_b: FillRule,
    op: PathOp,
) -> Vec<Vec<Pt>> {
    let mut segs = Vec::new();
    for poly in polys_a.iter().chain(polys_b.iter()) {
        let n = poly.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            segs.push(Seg { a: poly[i], b: poly[(i + 1) % n] });
        }
    }
    if segs.is_empty() {
        return Vec::new();
    }

    let splits = collect_segment_splits(&segs);
    let atomic = build_atomic_edges(&segs, &splits);

    let mut kept: Vec<(VKey, VKey)> = Vec::new();
    for (k0, k1) in atomic {
        let p0 = key_to_pt(k0);
        let p1 = key_to_pt(k1);
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        let len = dx.hypot(dy);
        if len < 1e-6 {
            continue;
        }
        let mx = (p0.0 + p1.0) * 0.5;
        let my = (p0.1 + p1.1) * 0.5;
        // Screen-down (+x right, +y down): (-dy, dx) points into the interior of a positive-area ring.
        let nx = -dy / len;
        let ny = dx / len;
        let delta = (len * 0.1).clamp(1e-5, 2e-3);
        let left_pt = (mx + nx * delta, my + ny * delta);
        let right_pt = (mx - nx * delta, my - ny * delta);

        let left_in =
            eval_op(point_in_poly_set(left_pt, polys_a, rule_a), point_in_poly_set(left_pt, polys_b, rule_b), op);
        let right_in =
            eval_op(point_in_poly_set(right_pt, polys_a, rule_a), point_in_poly_set(right_pt, polys_b, rule_b), op);

        if left_in && !right_in {
            kept.push((k0, k1));
        } else if right_in && !left_in {
            kept.push((k1, k0));
        }
    }

    chain_directed_edges(&kept)
}

/// Cleans self-intersections in a single closed polygon (e.g. after inward Inset offsetting)
/// by keeping only regions with positive winding matching `orig_polys` (and inside `orig_polys` for inset).
pub fn clean_offset_polygon(raw_offset: &[Pt], orig_poly: &[Pt], is_inset: bool) -> Vec<Vec<Pt>> {
    let cleaned = clean_closed_poly(raw_offset);
    if cleaned.is_empty() {
        return Vec::new();
    }
    let orig = clean_closed_poly(orig_poly);
    if orig.is_empty() {
        return vec![cleaned];
    }
    let orig_sign = signed_area(&orig).signum();
    let offset_polys = [cleaned];
    let orig_polys = [orig];

    let mut segs = Vec::new();
    for i in 0..offset_polys[0].len() {
        segs.push(Seg { a: offset_polys[0][i], b: offset_polys[0][(i + 1) % offset_polys[0].len()] });
    }
    let splits = collect_segment_splits(&segs);
    let atomic = build_atomic_edges(&segs, &splits);

    let mut kept = Vec::new();
    for (k0, k1) in atomic {
        let p0 = key_to_pt(k0);
        let p1 = key_to_pt(k1);
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        let len = dx.hypot(dy);
        if len < 1e-6 {
            continue;
        }
        let mx = (p0.0 + p1.0) * 0.5;
        let my = (p0.1 + p1.1) * 0.5;
        let nx = -dy / len;
        let ny = dx / len;
        let delta = (len * 0.1).clamp(1e-5, 2e-3);
        let left_pt = (mx + nx * delta, my + ny * delta);
        let right_pt = (mx - nx * delta, my - ny * delta);

        let classify = |pt: Pt| -> bool {
            let w = winding_number(pt, &offset_polys[0]);
            let same_orient = (f64::from(w) * orig_sign) > 0.0;
            if is_inset {
                same_orient && point_in_poly_set(pt, &orig_polys, FillRule::NonZero)
            } else {
                same_orient || point_in_poly_set(pt, &orig_polys, FillRule::NonZero)
            }
        };

        let left_in = classify(left_pt);
        let right_in = classify(right_pt);
        if left_in && !right_in {
            kept.push((k0, k1));
        } else if right_in && !left_in {
            kept.push((k1, k0));
        }
    }

    chain_directed_edges(&kept)
}

/// Converts a slice of [`VectorSubpath`] into cleaned closed polylines ready for Boolean clipping.
pub fn subpaths_to_polygons(subpaths: &[VectorSubpath], tol: f64) -> Vec<Vec<Pt>> {
    subpaths
        .iter()
        .filter_map(|sub| {
            let (raw, _) = sub.to_polyline(tol);
            let cleaned = clean_closed_poly(&raw);
            (!cleaned.is_empty()).then_some(cleaned)
        })
        .collect()
}

/// Sequentially folds a slice of polygon groups `[G0, G1, ...]` with a geometric Boolean operator `op`,
/// returning clean `VectorSubpath` contours (all `PathOp::Combine`, oriented for `FillRule::NonZero`).
pub fn fold_boolean_groups(groups: &[(Vec<Vec<Pt>>, FillRule)], op: PathOp) -> Vec<VectorSubpath> {
    let Some((first_polys, first_rule)) = groups.first() else {
        return Vec::new();
    };
    let mut acc_polys = first_polys.clone();
    let mut acc_rule = *first_rule;
    for (next_polys, next_rule) in groups.iter().skip(1) {
        acc_polys = boolean_polygons(&acc_polys, acc_rule, next_polys, *next_rule, op);
        acc_rule = FillRule::NonZero;
    }
    acc_polys.into_iter().map(|poly| VectorSubpath::polygon(&poly, PathOp::Combine)).collect()
}
