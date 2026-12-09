//! Stroke cap, join, alignment, dash pattern, and arrowhead geometry expansion (`L2`, zero GUI).

use serde::{Deserialize, Serialize};

/// Line endpoint cap style for open vector subpaths and dashes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeCap {
    Butt,
    #[default]
    Round,
    Square,
}

impl StrokeCap {
    pub const ALL: &'static [Self] = &[Self::Butt, Self::Round, Self::Square];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Butt => "butt",
            Self::Round => "round",
            Self::Square => "square",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "butt" => Some(Self::Butt),
            "round" => Some(Self::Round),
            "square" => Some(Self::Square),
            _ => None,
        }
    }
}

/// Corner join style between consecutive polyline segments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeJoin {
    Miter,
    #[default]
    Round,
    Bevel,
}

impl StrokeJoin {
    pub const ALL: &'static [Self] = &[Self::Miter, Self::Round, Self::Bevel];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Miter => "miter",
            Self::Round => "round",
            Self::Bevel => "bevel",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "miter" => Some(Self::Miter),
            "round" => Some(Self::Round),
            "bevel" => Some(Self::Bevel),
            _ => None,
        }
    }
}

/// Stroke alignment relative to closed path boundaries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeAlign {
    #[default]
    Center,
    Inside,
    Outside,
}

impl StrokeAlign {
    pub const ALL: &'static [Self] = &[Self::Center, Self::Inside, Self::Outside];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Center => "center",
            Self::Inside => "inside",
            Self::Outside => "outside",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "center" => Some(Self::Center),
            "inside" => Some(Self::Inside),
            "outside" => Some(Self::Outside),
            _ => None,
        }
    }
}

/// Preset dash patterns scaled relative to stroke width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeDash {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

impl StrokeDash {
    pub const ALL: &'static [Self] = &[Self::Solid, Self::Dashed, Self::Dotted, Self::DashDot];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Dashed => "dashed",
            Self::Dotted => "dotted",
            Self::DashDot => "dash_dot",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "solid" => Some(Self::Solid),
            "dashed" | "dash" => Some(Self::Dashed),
            "dotted" | "dot" => Some(Self::Dotted),
            "dash_dot" | "dashdot" => Some(Self::DashDot),
            _ => None,
        }
    }

    /// Returns alternating `(draw_len, gap_len)` multipliers of stroke width.
    pub fn pattern(self, width: f64) -> &'static [f64] {
        let _ = width;
        match self {
            Self::Solid => &[],
            Self::Dashed => &[3.0, 2.0],
            Self::Dotted => &[0.2, 2.0],
            Self::DashDot => &[3.5, 1.6, 0.25, 1.6],
        }
    }
}

/// Arrowhead placement for open lines and paths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrowheadKind {
    #[default]
    None,
    End,
    Both,
}

impl ArrowheadKind {
    pub const ALL: &'static [Self] = &[Self::None, Self::End, Self::Both];

    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::End => "end",
            Self::Both => "both",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "end" => Some(Self::End),
            "both" => Some(Self::Both),
            _ => None,
        }
    }
}

/// Bundled stroke styling parameters passed to the polyline expander.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrokeStyleSpec {
    #[serde(default)]
    pub cap: StrokeCap,
    #[serde(default)]
    pub join: StrokeJoin,
    #[serde(default)]
    pub align: StrokeAlign,
    #[serde(default)]
    pub dash: StrokeDash,
    #[serde(default)]
    pub arrowhead: ArrowheadKind,
}

/// Expands polylines into strictly CW stroke polygons honoring cap, join, dash, and arrowheads.
pub fn stroke_polylines_styled(
    polys: &[(Vec<(f64, f64)>, bool)],
    width: f64,
    style: StrokeStyleSpec,
) -> Vec<Vec<(f64, f64)>> {
    let half = (width * 0.5).max(0.25);
    let mut out = Vec::new();
    for (orig_pts, orig_closed) in polys {
        if orig_pts.len() < 2 {
            continue;
        }
        let dashed_runs: Vec<(Vec<(f64, f64)>, bool)> = if style.dash == StrokeDash::Solid {
            vec![(orig_pts.clone(), *orig_closed)]
        } else {
            dash_polyline(orig_pts, *orig_closed, style.dash.pattern(width), width.max(1.0))
        };
        for (pts, closed) in &dashed_runs {
            expand_run(pts, *closed, half, style.cap, style.join, &mut out);
        }
        if !*orig_closed && style.arrowhead != ArrowheadKind::None {
            push_arrowheads(orig_pts, width.max(2.0), style.arrowhead, &mut out);
        }
    }
    out
}

fn expand_run(
    pts: &[(f64, f64)],
    closed: bool,
    half: f64,
    cap: StrokeCap,
    join: StrokeJoin,
    out: &mut Vec<Vec<(f64, f64)>>,
) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let seg_count = if closed { n } else { n - 1 };
    type SegInfo = ((f64, f64), (f64, f64), (f64, f64));
    let mut segs: Vec<SegInfo> = Vec::with_capacity(seg_count);
    for i in 0..seg_count {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        if len < 1e-6 {
            continue;
        }
        let (tx, ty) = (dx / len, dy / len);
        let (nx, ny) = (-ty * half, tx * half);
        out.push(ensure_cw(vec![
            (a.0 + nx, a.1 + ny),
            (b.0 + nx, b.1 + ny),
            (b.0 - nx, b.1 - ny),
            (a.0 - nx, a.1 - ny),
        ]));
        segs.push((a, b, (tx, ty)));
    }
    if segs.is_empty() {
        return;
    }
    let join_count = if closed { segs.len() } else { segs.len().saturating_sub(1) };
    for i in 0..join_count {
        let (_, v, t0) = segs[i];
        let (_, _, t1) = segs[(i + 1) % segs.len()];
        push_join(v, t0, t1, half, join, out);
    }
    if !closed {
        let (first, _, t_start) = segs[0];
        let (_, last, t_end) = segs[segs.len() - 1];
        push_cap(first, (-t_start.0, -t_start.1), half, cap, out);
        push_cap(last, t_end, half, cap, out);
    }
}

fn push_cap(pt: (f64, f64), dir: (f64, f64), half: f64, cap: StrokeCap, out: &mut Vec<Vec<(f64, f64)>>) {
    match cap {
        StrokeCap::Butt => {}
        StrokeCap::Round => out.push(ensure_cw(circle_cap_poly(pt, half, 12))),
        StrokeCap::Square => {
            let (nx, ny) = (-dir.1 * half, dir.0 * half);
            let ext = (pt.0 + dir.0 * half, pt.1 + dir.1 * half);
            out.push(ensure_cw(vec![
                (pt.0 + nx, pt.1 + ny),
                (ext.0 + nx, ext.1 + ny),
                (ext.0 - nx, ext.1 - ny),
                (pt.0 - nx, pt.1 - ny),
            ]));
        }
    }
}

fn push_join(
    v: (f64, f64),
    t0: (f64, f64),
    t1: (f64, f64),
    half: f64,
    join: StrokeJoin,
    out: &mut Vec<Vec<(f64, f64)>>,
) {
    match join {
        StrokeJoin::Round => out.push(ensure_cw(circle_cap_poly(v, half, 12))),
        StrokeJoin::Bevel | StrokeJoin::Miter => {
            let cross = t0.0 * t1.1 - t0.1 * t1.0;
            if cross.abs() < 1e-4 {
                return;
            }
            let sign = if cross > 0.0 { -1.0 } else { 1.0 };
            let n0 = (-t0.1 * half * sign, t0.0 * half * sign);
            let n1 = (-t1.1 * half * sign, t1.0 * half * sign);
            let p0 = (v.0 + n0.0, v.1 + n0.1);
            let p1 = (v.0 + n1.0, v.1 + n1.1);
            if join == StrokeJoin::Miter {
                let denom = t0.0 * t1.1 - t0.1 * t1.0;
                if denom.abs() > 1e-5 {
                    let s = ((p1.0 - p0.0) * t1.1 - (p1.1 - p0.1) * t1.0) / denom;
                    let miter = (p0.0 + t0.0 * s, p0.1 + t0.1 * s);
                    if (miter.0 - v.0).hypot(miter.1 - v.1) <= half * 4.0 {
                        out.push(ensure_cw(vec![v, p0, miter, p1]));
                        return;
                    }
                }
            }
            out.push(ensure_cw(vec![v, p0, p1]));
        }
    }
}

fn push_arrowheads(pts: &[(f64, f64)], width: f64, kind: ArrowheadKind, out: &mut Vec<Vec<(f64, f64)>>) {
    let head_len = (width * 3.2).max(8.0);
    let head_half_w = (width * 1.8).max(5.0);
    if matches!(kind, ArrowheadKind::End | ArrowheadKind::Both)
        && let (Some(&prev), Some(&tip)) = (pts.get(pts.len().saturating_sub(2)), pts.last())
    {
        push_arrow_triangle(prev, tip, head_len, head_half_w, out);
    }
    if kind == ArrowheadKind::Both
        && let (Some(&tip), Some(&next)) = (pts.first(), pts.get(1))
    {
        push_arrow_triangle(next, tip, head_len, head_half_w, out);
    }
}

fn push_arrow_triangle(
    from: (f64, f64),
    tip: (f64, f64),
    head_len: f64,
    head_half_w: f64,
    out: &mut Vec<Vec<(f64, f64)>>,
) {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let len = dx.hypot(dy);
    if len < 1e-6 {
        return;
    }
    let (tx, ty) = (dx / len, dy / len);
    let (nx, ny) = (-ty * head_half_w, tx * head_half_w);
    let base = (tip.0 - tx * head_len, tip.1 - ty * head_len);
    out.push(ensure_cw(vec![tip, (base.0 + nx, base.1 + ny), (base.0 - nx, base.1 - ny)]));
}

fn dash_polyline(pts: &[(f64, f64)], closed: bool, pattern: &[f64], width: f64) -> Vec<(Vec<(f64, f64)>, bool)> {
    if pattern.is_empty() || pts.len() < 2 {
        return vec![(pts.to_vec(), closed)];
    }
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };
    let mut runs: Vec<(Vec<(f64, f64)>, bool)> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut pat_idx = 0usize;
    let mut drawing = true;
    let mut rem = (pattern[0] * width).max(0.5);

    for i in 0..seg_count {
        let mut a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let mut seg_rem = (b.0 - a.0).hypot(b.1 - a.1);
        if seg_rem < 1e-6 {
            continue;
        }
        let (tx, ty) = ((b.0 - a.0) / seg_rem, (b.1 - a.1) / seg_rem);
        while seg_rem > 1e-6 {
            let step = seg_rem.min(rem);
            let next = (a.0 + tx * step, a.1 + ty * step);
            if drawing {
                if cur.is_empty() {
                    cur.push(a);
                }
                cur.push(next);
            }
            a = next;
            seg_rem -= step;
            rem -= step;
            if rem <= 1e-6 {
                if drawing && cur.len() >= 2 {
                    runs.push((std::mem::take(&mut cur), false));
                } else {
                    cur.clear();
                }
                pat_idx = (pat_idx + 1) % pattern.len();
                drawing = pat_idx.is_multiple_of(2);
                rem = (pattern[pat_idx] * width).max(0.5);
            }
        }
    }
    if cur.len() >= 2 {
        runs.push((cur, false));
    }
    runs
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
