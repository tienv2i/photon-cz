//! Krita-style geometric Drawing Assistants (`L2`, zero GUI): Ruler, Parallel Ruler, Ellipse,
//! Concentric Ellipse, Fisheye Point, Vanishing Point, 2-Point Perspective, 4-Point Perspective, and Spline.

use serde::{Deserialize, Serialize};

use crate::paint::StrokePoint;

const fn default_subdivisions() -> u8 {
    4
}

/// Geometric guide type for a [`DrawingAssistant`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AssistantKind {
    /// 2-point straight ruler line passing through `(x0, y0)` and `(x1, y1)`.
    Ruler { x0: f64, y0: f64, x1: f64, y1: f64 },
    /// Parallel ruler: strokes snap to a line parallel to `(x0, y0) -> (x1, y1)` through the stroke start point.
    Parallel { x0: f64, y0: f64, x1: f64, y1: f64 },
    /// Ellipse guide centered at `(cx, cy)` with radii `(rx, ry)` and optional rotation in degrees.
    Ellipse {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        #[serde(default)]
        rotation_deg: f64,
    },
    /// Concentric ellipse guide: strokes snap to the scaled ellipse through the stroke start point.
    ConcentricEllipse {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        #[serde(default)]
        rotation_deg: f64,
    },
    /// Fisheye point guide: strokes snap to the ellipse passing through both poles `(-rx, 0)` and `(+rx, 0)`.
    Fisheye {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
        #[serde(default)]
        rotation_deg: f64,
    },
    /// 1-point perspective vanishing point at `(x, y)`; strokes snap to rays radiating through `(x, y)`.
    VanishingPoint { x: f64, y: f64 },
    /// 2-point perspective helper: strokes snap toward `(x0, y0)`, `(x1, y1)`, or the vertical axis.
    TwoPoint { x0: f64, y0: f64, x1: f64, y1: f64 },
    /// 4-point perspective grid quad with cyclic corners `(x0, y0)..(x3, y3)`.
    Perspective {
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        x3: f64,
        y3: f64,
        #[serde(default = "default_subdivisions")]
        subdivisions: u8,
    },
    /// Cubic Bézier spline guide with endpoints `(x0, y0)`, `(x3, y3)` and handles `(x1, y1)`, `(x2, y2)`.
    Spline { x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64, x3: f64, y3: f64 },
}

impl AssistantKind {
    pub const fn kind_id(&self) -> &'static str {
        match self {
            Self::Ruler { .. } => "ruler",
            Self::Parallel { .. } => "parallel",
            Self::Ellipse { .. } => "ellipse",
            Self::ConcentricEllipse { .. } => "concentric_ellipse",
            Self::Fisheye { .. } => "fisheye",
            Self::VanishingPoint { .. } => "vanishing_point",
            Self::TwoPoint { .. } => "two_point",
            Self::Perspective { .. } => "perspective",
            Self::Spline { .. } => "spline",
        }
    }

    /// Distance from `(px, py)` to this assistant's guide curve, used to pick the nearest guide on stroke start.
    pub fn distance_to_point(&self, px: f64, py: f64) -> f64 {
        match *self {
            Self::Ruler { x0, y0, x1, y1 } | Self::Parallel { x0, y0, x1, y1 } => {
                let (ux, uy) = unit_dir(x1 - x0, y1 - y0);
                ((px - x0) * -uy + (py - y0) * ux).abs()
            }
            Self::Ellipse { cx, cy, rx, ry, rotation_deg }
            | Self::ConcentricEllipse { cx, cy, rx, ry, rotation_deg } => {
                let (ex, ey) = project_onto_ellipse(px, py, cx, cy, rx.max(1.0), ry.max(1.0), rotation_deg);
                (px - ex).hypot(py - ey)
            }
            Self::Fisheye { cx, cy, rx, ry, rotation_deg } => {
                let (rx, ry) = (rx.max(1.0), ry.max(1.0));
                let (lx, ly) = world_to_local(px, py, cx, cy, rotation_deg);
                let (ex, ey) = project_onto_ellipse(px, py, cx, cy, rx, ry, rotation_deg);
                let d = (px - ex).hypot(py - ey);
                if (lx / rx).hypot(ly / ry) <= 1.0 { d * 0.25 } else { d }
            }
            Self::VanishingPoint { x, y } => (px - x).hypot(py - y) * 0.25,
            Self::TwoPoint { x0, y0, x1, y1 } => {
                let d0 = (px - x0).hypot(py - y0) * 0.25;
                let d1 = (px - x1).hypot(py - y1) * 0.25;
                let (ux, uy) = unit_dir(x1 - x0, y1 - y0);
                let dh = ((px - x0) * -uy + (py - y0) * ux).abs();
                d0.min(d1).min(dh)
            }
            Self::Perspective { x0, y0, x1, y1, x2, y2, x3, y3, .. } => {
                quad_distance(px, py, [(x0, y0), (x1, y1), (x2, y2), (x3, y3)])
            }
            Self::Spline { x0, y0, x1, y1, x2, y2, x3, y3 } => {
                let (sx, sy) = project_onto_cubic(px, py, [(x0, y0), (x1, y1), (x2, y2), (x3, y3)]);
                (px - sx).hypot(py - sy)
            }
        }
    }

    /// Builds normalized UV polylines and handle points for stage overlay rendering.
    pub fn overlay_uv(&self, doc_w: f64, doc_h: f64) -> (Vec<Vec<[f32; 2]>>, Vec<[f32; 2]>) {
        let w = doc_w.max(1.0);
        let h = doc_h.max(1.0);
        let to_uv = |x: f64, y: f64| [(x / w) as f32, (y / h) as f32];
        match *self {
            Self::Ruler { x0, y0, x1, y1 } => {
                let (p0, p1) = (to_uv(x0, y0), to_uv(x1, y1));
                (vec![vec![p0, p1]], vec![p0, p1])
            }
            Self::Parallel { x0, y0, x1, y1 } => {
                let (ux, uy) = unit_dir(x1 - x0, y1 - y0);
                let (nx, ny) = (-uy * 28.0, ux * 28.0);
                let lines = vec![
                    vec![to_uv(x0, y0), to_uv(x1, y1)],
                    vec![to_uv(x0 + nx, y0 + ny), to_uv(x1 + nx, y1 + ny)],
                    vec![to_uv(x0 - nx, y0 - ny), to_uv(x1 - nx, y1 - ny)],
                ];
                (lines, vec![to_uv(x0, y0), to_uv(x1, y1)])
            }
            Self::Ellipse { cx, cy, rx, ry, rotation_deg } => {
                (vec![sample_ellipse_uv(cx, cy, rx.max(1.0), ry.max(1.0), rotation_deg, w, h)], vec![to_uv(cx, cy)])
            }
            Self::ConcentricEllipse { cx, cy, rx, ry, rotation_deg } => {
                let (rx, ry) = (rx.max(1.0), ry.max(1.0));
                let lines = [0.25, 0.5, 0.75, 1.0]
                    .into_iter()
                    .map(|s| sample_ellipse_uv(cx, cy, rx * s, ry * s, rotation_deg, w, h))
                    .collect();
                (lines, vec![to_uv(cx, cy)])
            }
            Self::Fisheye { cx, cy, rx, ry, rotation_deg } => overlay_fisheye(cx, cy, rx, ry, rotation_deg, w, h),
            Self::VanishingPoint { x, y } => (vp_rays_uv(x, y, 8, w, h), vec![to_uv(x, y)]),
            Self::TwoPoint { x0, y0, x1, y1 } => overlay_two_point(x0, y0, x1, y1, w, h),
            Self::Perspective { x0, y0, x1, y1, x2, y2, x3, y3, subdivisions } => {
                overlay_perspective([(x0, y0), (x1, y1), (x2, y2), (x3, y3)], subdivisions, w, h)
            }
            Self::Spline { x0, y0, x1, y1, x2, y2, x3, y3 } => {
                overlay_spline([(x0, y0), (x1, y1), (x2, y2), (x3, y3)], w, h)
            }
        }
    }
}

const fn default_visible() -> bool {
    true
}

/// Persistent drawing assistant stored on a [`crate::doc::PainterDocument`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DrawingAssistant {
    pub id: u64,
    #[serde(flatten)]
    pub kind: AssistantKind,
    #[serde(default = "default_visible")]
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum LockedGuide {
    Line { ax: f64, ay: f64, ux: f64, uy: f64 },
    Ellipse { cx: f64, cy: f64, rx: f64, ry: f64, rotation_deg: f64 },
    Spline { pts: [(f64, f64); 4] },
    PendingRay { vx: f64, vy: f64 },
    PendingAxes { ax: f64, ay: f64, dirs: [(f64, f64); 3], count: usize },
}

/// Stateful per-stroke snapper that locks onto the nearest visible assistant on stroke start.
#[derive(Clone, Debug, PartialEq)]
pub struct AssistantSnapper {
    assistants: Vec<AssistantKind>,
    locked: Option<LockedGuide>,
}

impl AssistantSnapper {
    pub fn new(assistants: &[DrawingAssistant]) -> Option<Self> {
        let active: Vec<AssistantKind> = assistants.iter().filter(|a| a.visible).map(|a| a.kind).collect();
        if active.is_empty() {
            return None;
        }
        Some(Self { assistants: active, locked: None })
    }

    /// Snaps `pt` onto the locked assistant guide (locking on the first point of the stroke).
    pub fn snap(&mut self, pt: StrokePoint) -> StrokePoint {
        let guide = match self.locked {
            Some(g) => g,
            None => {
                let g = self.pick_guide(pt.x, pt.y);
                self.locked = Some(g);
                g
            }
        };
        let (sx, sy) = match guide {
            LockedGuide::Line { ax, ay, ux, uy } => {
                let t = (pt.x - ax) * ux + (pt.y - ay) * uy;
                (ax + ux * t, ay + uy * t)
            }
            LockedGuide::Ellipse { cx, cy, rx, ry, rotation_deg } => {
                project_onto_ellipse(pt.x, pt.y, cx, cy, rx, ry, rotation_deg)
            }
            LockedGuide::Spline { pts } => project_onto_cubic(pt.x, pt.y, pts),
            LockedGuide::PendingRay { vx, vy } => {
                let dx = pt.x - vx;
                let dy = pt.y - vy;
                let len = dx.hypot(dy);
                if len >= 1.0 {
                    let ux = dx / len;
                    let uy = dy / len;
                    self.locked = Some(LockedGuide::Line { ax: vx, ay: vy, ux, uy });
                }
                (pt.x, pt.y)
            }
            LockedGuide::PendingAxes { ax, ay, dirs, count } => {
                let dx = pt.x - ax;
                let dy = pt.y - ay;
                if dx.hypot(dy) >= 2.0 {
                    let (ux, uy) = pick_best_axis(dx, dy, &dirs[..count]);
                    self.locked = Some(LockedGuide::Line { ax, ay, ux, uy });
                    let t = dx * ux + dy * uy;
                    (ax + ux * t, ay + uy * t)
                } else {
                    (pt.x, pt.y)
                }
            }
        };
        StrokePoint { x: sx, y: sy, ..pt }
    }

    fn pick_guide(&self, px: f64, py: f64) -> LockedGuide {
        let mut best = self.assistants[0];
        let mut best_dist = best.distance_to_point(px, py);
        for &kind in &self.assistants[1..] {
            let d = kind.distance_to_point(px, py);
            if d < best_dist {
                best_dist = d;
                best = kind;
            }
        }
        match best {
            AssistantKind::Ruler { x0, y0, x1, y1 } => {
                let (ux, uy) = unit_dir(x1 - x0, y1 - y0);
                LockedGuide::Line { ax: x0, ay: y0, ux, uy }
            }
            AssistantKind::Parallel { x0, y0, x1, y1 } => {
                let (ux, uy) = unit_dir(x1 - x0, y1 - y0);
                LockedGuide::Line { ax: px, ay: py, ux, uy }
            }
            AssistantKind::Ellipse { cx, cy, rx, ry, rotation_deg } => {
                LockedGuide::Ellipse { cx, cy, rx: rx.max(1.0), ry: ry.max(1.0), rotation_deg }
            }
            AssistantKind::ConcentricEllipse { cx, cy, rx, ry, rotation_deg } => {
                let (rx, ry) = (rx.max(1.0), ry.max(1.0));
                let (lx, ly) = world_to_local(px, py, cx, cy, rotation_deg);
                let scale = (lx / rx).hypot(ly / ry).max(1e-3);
                LockedGuide::Ellipse { cx, cy, rx: (rx * scale).max(1.0), ry: (ry * scale).max(1.0), rotation_deg }
            }
            AssistantKind::Fisheye { cx, cy, rx, ry, rotation_deg } => {
                lock_fisheye(px, py, cx, cy, rx.max(1.0), ry.max(1.0), rotation_deg)
            }
            AssistantKind::VanishingPoint { x, y } => {
                let dx = px - x;
                let dy = py - y;
                let len = dx.hypot(dy);
                if len >= 1.0 {
                    LockedGuide::Line { ax: x, ay: y, ux: dx / len, uy: dy / len }
                } else {
                    LockedGuide::PendingRay { vx: x, vy: y }
                }
            }
            AssistantKind::TwoPoint { x0, y0, x1, y1 } => {
                let (hx, hy) = unit_dir(x1 - x0, y1 - y0);
                let d0 = if (px - x0).hypot(py - y0) >= 1.0 { unit_dir(x0 - px, y0 - py) } else { (hx, hy) };
                let d1 = if (px - x1).hypot(py - y1) >= 1.0 { unit_dir(x1 - px, y1 - py) } else { (hx, hy) };
                let vert = (-hy, hx);
                LockedGuide::PendingAxes { ax: px, ay: py, dirs: [d0, d1, vert], count: 3 }
            }
            AssistantKind::Perspective { x0, y0, x1, y1, x2, y2, x3, y3, .. } => {
                lock_perspective(px, py, [(x0, y0), (x1, y1), (x2, y2), (x3, y3)])
            }
            AssistantKind::Spline { x0, y0, x1, y1, x2, y2, x3, y3 } => {
                LockedGuide::Spline { pts: [(x0, y0), (x1, y1), (x2, y2), (x3, y3)] }
            }
        }
    }
}

fn unit_dir(dx: f64, dy: f64) -> (f64, f64) {
    let len = dx.hypot(dy);
    if len > 1e-6 { (dx / len, dy / len) } else { (1.0, 0.0) }
}

fn world_to_local(px: f64, py: f64, cx: f64, cy: f64, rotation_deg: f64) -> (f64, f64) {
    let (sin_r, cos_r) = rotation_deg.to_radians().sin_cos();
    let (dx, dy) = (px - cx, py - cy);
    (dx * cos_r + dy * sin_r, -dx * sin_r + dy * cos_r)
}

fn local_to_world(lx: f64, ly: f64, cx: f64, cy: f64, rotation_deg: f64) -> (f64, f64) {
    let (sin_r, cos_r) = rotation_deg.to_radians().sin_cos();
    (cx + lx * cos_r - ly * sin_r, cy + lx * sin_r + ly * cos_r)
}

fn project_onto_ellipse(px: f64, py: f64, cx: f64, cy: f64, rx: f64, ry: f64, rotation_deg: f64) -> (f64, f64) {
    let (lx, ly) = world_to_local(px, py, cx, cy, rotation_deg);
    let theta = (ly / ry).atan2(lx / rx);
    local_to_world(rx * theta.cos(), ry * theta.sin(), cx, cy, rotation_deg)
}

fn sample_ellipse_uv(cx: f64, cy: f64, rx: f64, ry: f64, rotation_deg: f64, w: f64, h: f64) -> Vec<[f32; 2]> {
    let steps = 64usize;
    let mut poly = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let theta = (i as f64 / steps as f64) * std::f64::consts::TAU;
        let (wx, wy) = local_to_world(rx * theta.cos(), ry * theta.sin(), cx, cy, rotation_deg);
        poly.push([(wx / w) as f32, (wy / h) as f32]);
    }
    poly
}

fn vp_rays_uv(x: f64, y: f64, count: usize, w: f64, h: f64) -> Vec<Vec<[f32; 2]>> {
    let reach = w.hypot(h).max(256.0);
    let origin = [(x / w) as f32, (y / h) as f32];
    (0..count)
        .map(|i| {
            let a = (i as f64) * (std::f64::consts::TAU / count as f64);
            vec![origin, [((x + a.cos() * reach) / w) as f32, ((y + a.sin() * reach) / h) as f32]]
        })
        .collect()
}

fn overlay_fisheye(
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    rotation_deg: f64,
    w: f64,
    h: f64,
) -> (Vec<Vec<[f32; 2]>>, Vec<[f32; 2]>) {
    let (rx, ry) = (rx.max(1.0), ry.max(1.0));
    let mut lines: Vec<Vec<[f32; 2]>> =
        [0.25, 0.5, 0.75, 1.0].into_iter().map(|s| sample_ellipse_uv(cx, cy, rx, ry * s, rotation_deg, w, h)).collect();
    let p0 = local_to_world(-rx, 0.0, cx, cy, rotation_deg);
    let p1 = local_to_world(rx, 0.0, cx, cy, rotation_deg);
    let uv0 = [(p0.0 / w) as f32, (p0.1 / h) as f32];
    let uv1 = [(p1.0 / w) as f32, (p1.1 / h) as f32];
    lines.push(vec![uv0, uv1]);
    (lines, vec![uv0, uv1, [(cx / w) as f32, (cy / h) as f32]])
}

fn overlay_two_point(x0: f64, y0: f64, x1: f64, y1: f64, w: f64, h: f64) -> (Vec<Vec<[f32; 2]>>, Vec<[f32; 2]>) {
    let uv0 = [(x0 / w) as f32, (y0 / h) as f32];
    let uv1 = [(x1 / w) as f32, (y1 / h) as f32];
    let mut lines = vec![vec![uv0, uv1]];
    lines.extend(vp_rays_uv(x0, y0, 6, w, h));
    lines.extend(vp_rays_uv(x1, y1, 6, w, h));
    (lines, vec![uv0, uv1])
}

fn overlay_perspective(q: [(f64, f64); 4], subdivisions: u8, w: f64, h: f64) -> (Vec<Vec<[f32; 2]>>, Vec<[f32; 2]>) {
    let n = usize::from(subdivisions.clamp(1, 16));
    let to_uv = |(x, y): (f64, f64)| [(x / w) as f32, (y / h) as f32];
    let map = |u: f64, v: f64| quad_bilinear(q, u, v);
    let mut lines = Vec::with_capacity((n + 1) * 2);
    for i in 0..=n {
        let t = i as f64 / n as f64;
        lines.push(vec![to_uv(map(t, 0.0)), to_uv(map(t, 1.0))]);
        lines.push(vec![to_uv(map(0.0, t)), to_uv(map(1.0, t))]);
    }
    let handles = q.into_iter().map(to_uv).collect();
    (lines, handles)
}

fn overlay_spline(pts: [(f64, f64); 4], w: f64, h: f64) -> (Vec<Vec<[f32; 2]>>, Vec<[f32; 2]>) {
    let to_uv = |(x, y): (f64, f64)| [(x / w) as f32, (y / h) as f32];
    let steps = 64usize;
    let curve = (0..=steps).map(|i| to_uv(eval_cubic(pts, i as f64 / steps as f64))).collect();
    let lines = vec![curve, vec![to_uv(pts[0]), to_uv(pts[1])], vec![to_uv(pts[2]), to_uv(pts[3])]];
    (lines, pts.into_iter().map(to_uv).collect())
}

fn quad_bilinear(q: [(f64, f64); 4], u: f64, v: f64) -> (f64, f64) {
    let tx = q[0].0 + (q[1].0 - q[0].0) * u;
    let ty = q[0].1 + (q[1].1 - q[0].1) * u;
    let bx = q[3].0 + (q[2].0 - q[3].0) * u;
    let by = q[3].1 + (q[2].1 - q[3].1) * u;
    (tx + (bx - tx) * v, ty + (by - ty) * v)
}

fn point_to_segment_dist(px: f64, py: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 1e-9 { ((px - a.0) * dx + (py - a.1) * dy) / len_sq } else { 0.0 }.clamp(0.0, 1.0);
    (px - (a.0 + dx * t)).hypot(py - (a.1 + dy * t))
}

fn quad_distance(px: f64, py: f64, q: [(f64, f64); 4]) -> f64 {
    let mut min_d = f64::INFINITY;
    let mut inside = false;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        min_d = min_d.min(point_to_segment_dist(px, py, a, b));
        if (a.1 > py) != (b.1 > py) {
            let x_int = a.0 + (py - a.1) * (b.0 - a.0) / (b.1 - a.1);
            if px < x_int {
                inside = !inside;
            }
        }
    }
    if inside { min_d * 0.25 } else { min_d }
}

fn intersect_lines(a0: (f64, f64), a1: (f64, f64), b0: (f64, f64), b1: (f64, f64)) -> Option<(f64, f64)> {
    let (ax, ay) = (a1.0 - a0.0, a1.1 - a0.1);
    let (bx, by) = (b1.0 - b0.0, b1.1 - b0.1);
    let denom = ax * by - ay * bx;
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = ((b0.0 - a0.0) * by - (b0.1 - a0.1) * bx) / denom;
    let (ix, iy) = (a0.0 + ax * t, a0.1 + ay * t);
    if ix.is_finite() && iy.is_finite() { Some((ix, iy)) } else { None }
}

fn axis_toward_vp(px: f64, py: f64, vp: Option<(f64, f64)>, fallback: (f64, f64)) -> (f64, f64) {
    if let Some((vx, vy)) = vp
        && (vx - px).hypot(vy - py) >= 1.0
    {
        return unit_dir(vx - px, vy - py);
    }
    unit_dir(fallback.0, fallback.1)
}

fn lock_perspective(px: f64, py: f64, q: [(f64, f64); 4]) -> LockedGuide {
    let vp_u = intersect_lines(q[0], q[1], q[3], q[2]);
    let vp_v = intersect_lines(q[0], q[3], q[1], q[2]);
    let du = axis_toward_vp(px, py, vp_u, (q[1].0 - q[0].0, q[1].1 - q[0].1));
    let dv = axis_toward_vp(px, py, vp_v, (q[3].0 - q[0].0, q[3].1 - q[0].1));
    LockedGuide::PendingAxes { ax: px, ay: py, dirs: [du, dv, (0.0, 0.0)], count: 2 }
}

fn lock_fisheye(px: f64, py: f64, cx: f64, cy: f64, rx: f64, ry: f64, rotation_deg: f64) -> LockedGuide {
    let (lx, ly) = world_to_local(px, py, cx, cy, rotation_deg);
    let nx = lx / rx;
    if nx.abs() < 0.999 {
        let b = ly.abs() / (1.0 - nx * nx).sqrt();
        if b < 1.0 {
            let (sin_r, cos_r) = rotation_deg.to_radians().sin_cos();
            return LockedGuide::Line { ax: cx, ay: cy, ux: cos_r, uy: sin_r };
        }
        return LockedGuide::Ellipse { cx, cy, rx, ry: b.min(rx * 20.0), rotation_deg };
    }
    LockedGuide::Ellipse { cx, cy, rx, ry, rotation_deg }
}

fn pick_best_axis(dx: f64, dy: f64, dirs: &[(f64, f64)]) -> (f64, f64) {
    let mut best = (1.0, 0.0);
    let mut best_dot = -1.0;
    for &(ux, uy) in dirs {
        let d = (dx * ux + dy * uy).abs();
        if d > best_dot {
            best_dot = d;
            best = (ux, uy);
        }
    }
    best
}

fn eval_cubic(pts: [(f64, f64); 4], t: f64) -> (f64, f64) {
    let mt = 1.0 - t;
    let (mt2, t2) = (mt * mt, t * t);
    let (w0, w1, w2, w3) = (mt2 * mt, 3.0 * mt2 * t, 3.0 * mt * t2, t2 * t);
    (
        w0 * pts[0].0 + w1 * pts[1].0 + w2 * pts[2].0 + w3 * pts[3].0,
        w0 * pts[0].1 + w1 * pts[1].1 + w2 * pts[2].1 + w3 * pts[3].1,
    )
}

fn project_onto_cubic(px: f64, py: f64, pts: [(f64, f64); 4]) -> (f64, f64) {
    let steps = 64usize;
    let mut best_t = 0.0;
    let mut best_d2 = f64::INFINITY;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let (cx, cy) = eval_cubic(pts, t);
        let d2 = (px - cx).powi(2) + (py - cy).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = t;
        }
    }
    let mut span = 1.0 / steps as f64;
    for _ in 0..8 {
        for cand in [(best_t - span).max(0.0), (best_t + span).min(1.0)] {
            let (cx, cy) = eval_cubic(pts, cand);
            let d2 = (px - cx).powi(2) + (py - cy).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                best_t = cand;
            }
        }
        span *= 0.5;
    }
    eval_cubic(pts, best_t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f64, y: f64) -> StrokePoint {
        StrokePoint::from_stylus(x, y, 0.75, 0.0, 0.0)
    }

    #[test]
    fn ruler_snaps_points_onto_line() {
        let a = DrawingAssistant {
            id: 1,
            kind: AssistantKind::Ruler { x0: 0.0, y0: 50.0, x1: 100.0, y1: 50.0 },
            visible: true,
        };
        let mut snapper = match AssistantSnapper::new(std::slice::from_ref(&a)) {
            Some(s) => s,
            None => {
                assert!(a.visible);
                return;
            }
        };
        let p = snapper.snap(pt(32.0, 74.0));
        assert!((p.x - 32.0).abs() < 1e-6);
        assert!((p.y - 50.0).abs() < 1e-6);
        assert!((p.pressure - 0.75).abs() < 1e-6);
    }

    #[test]
    fn parallel_snaps_along_start_offset_direction() {
        let a = DrawingAssistant {
            id: 1,
            kind: AssistantKind::Parallel { x0: 0.0, y0: 0.0, x1: 100.0, y1: 0.0 },
            visible: true,
        };
        let mut snapper = match AssistantSnapper::new(std::slice::from_ref(&a)) {
            Some(s) => s,
            None => {
                assert!(a.visible);
                return;
            }
        };
        let p0 = snapper.snap(pt(10.0, 42.0));
        let p1 = snapper.snap(pt(80.0, 67.0));
        assert!((p0.y - 42.0).abs() < 1e-6);
        assert!((p1.x - 80.0).abs() < 1e-6);
        assert!((p1.y - 42.0).abs() < 1e-6);
    }

    #[test]
    fn ellipse_snaps_onto_perimeter() {
        let a = DrawingAssistant {
            id: 1,
            kind: AssistantKind::Ellipse { cx: 100.0, cy: 100.0, rx: 50.0, ry: 30.0, rotation_deg: 0.0 },
            visible: true,
        };
        let mut snapper = match AssistantSnapper::new(std::slice::from_ref(&a)) {
            Some(s) => s,
            None => {
                assert!(a.visible);
                return;
            }
        };
        let p = snapper.snap(pt(200.0, 100.0));
        assert!((p.x - 150.0).abs() < 1e-6);
        assert!((p.y - 100.0).abs() < 1e-6);
        let p2 = snapper.snap(pt(100.0, 180.0));
        assert!((p2.x - 100.0).abs() < 1e-6);
        assert!((p2.y - 130.0).abs() < 1e-6);
    }

    #[test]
    fn vanishing_point_snaps_along_perspective_ray() {
        let a = DrawingAssistant { id: 1, kind: AssistantKind::VanishingPoint { x: 0.0, y: 0.0 }, visible: true };
        let mut snapper = match AssistantSnapper::new(std::slice::from_ref(&a)) {
            Some(s) => s,
            None => {
                assert!(a.visible);
                return;
            }
        };
        let p0 = snapper.snap(pt(20.0, 20.0));
        assert!((p0.x - 20.0).abs() < 1e-6);
        assert!((p0.y - 20.0).abs() < 1e-6);
        let p1 = snapper.snap(pt(40.0, 60.0));
        // Projection of (40, 60) onto 45-degree ray (1/sqrt(2), 1/sqrt(2)) is (50, 50).
        assert!((p1.x - 50.0).abs() < 1e-6);
        assert!((p1.y - 50.0).abs() < 1e-6);
    }

    #[test]
    fn active_stroke_snaps_to_ruler_assistant() {
        use photon_painter_engine_core::{CommandInvocation, Install, Session};
        let mut install = Install::default();
        crate::register(&mut install);
        let mut session = Session::from_install(install);

        let _ = session.execute(CommandInvocation::new(
            "painter.doc.new",
            serde_json::json!({ "width": 128, "height": 128, "background": "transparent" }),
        ));
        let add = session.execute(CommandInvocation::new(
            "painter.assistant.add",
            serde_json::json!({ "kind": "ruler", "x0": 0.0, "y0": 64.0, "x1": 128.0, "y1": 64.0 }),
        ));
        assert!(add.is_ok());

        let _ = session.execute(CommandInvocation::new(
            "painter.stroke.begin",
            serde_json::json!({ "x": 20.0, "y": 100.0, "size": 4.0, "color": "#ff0000" }),
        ));
        let _ = session
            .execute(CommandInvocation::new("painter.stroke.move", serde_json::json!({ "x": 100.0, "y": 110.0 })));
        let _ = session.execute(CommandInvocation::new("painter.stroke.end", serde_json::json!({})));

        let docs = session.slot::<crate::doc::PainterDocumentSlot>();
        assert!(docs.is_ok());
        if let Ok(slot) = docs
            && let Some(doc) = slot.active_doc()
            && let Some(layer) = doc.active_layer()
            && let crate::doc::LayerKind::Raster(surf) = &layer.kind
        {
            // Pixel at y=64 (on ruler) should be painted red; pixel at y=105 (raw cursor) should remain untouched.
            let on_ruler = surf.read_pixel(60, 64);
            let off_ruler = surf.read_pixel(60, 105);
            assert!(on_ruler[0] > 200 && on_ruler[1] < 50 && on_ruler[3] > 128);
            assert_eq!(off_ruler[0], off_ruler[1]);
        }
    }

    #[test]
    fn concentric_ellipse_and_fisheye_snap_through_start() {
        let ce = DrawingAssistant {
            id: 1,
            kind: AssistantKind::ConcentricEllipse { cx: 100.0, cy: 100.0, rx: 80.0, ry: 40.0, rotation_deg: 0.0 },
            visible: true,
        };
        if let Some(mut s) = AssistantSnapper::new(std::slice::from_ref(&ce)) {
            let p0 = s.snap(pt(140.0, 100.0));
            assert!((p0.x - 140.0).abs() < 1e-6);
            let p1 = s.snap(pt(100.0, 160.0));
            assert!((p1.y - 120.0).abs() < 1e-6);
        }
        let fe = DrawingAssistant {
            id: 2,
            kind: AssistantKind::Fisheye { cx: 100.0, cy: 100.0, rx: 100.0, ry: 60.0, rotation_deg: 0.0 },
            visible: true,
        };
        if let Some(mut s) = AssistantSnapper::new(std::slice::from_ref(&fe)) {
            let _ = s.snap(pt(100.0, 130.0));
            let p1 = s.snap(pt(100.0, 190.0));
            assert!((p1.y - 130.0).abs() < 1e-6);
        }
        let (lines, handles) = fe.kind.overlay_uv(200.0, 200.0);
        assert_eq!(lines.len(), 5);
        assert_eq!(handles.len(), 3);
    }

    #[test]
    fn two_point_perspective_and_spline_snap() {
        let tp = DrawingAssistant {
            id: 1,
            kind: AssistantKind::TwoPoint { x0: 0.0, y0: 50.0, x1: 200.0, y1: 50.0 },
            visible: true,
        };
        if let Some(mut s) = AssistantSnapper::new(std::slice::from_ref(&tp)) {
            let _ = s.snap(pt(100.0, 50.0));
            let p1 = s.snap(pt(100.5, 70.0));
            assert!((p1.x - 100.0).abs() < 1e-6);
        }
        let persp = DrawingAssistant {
            id: 2,
            kind: AssistantKind::Perspective {
                x0: 25.0,
                y0: 20.0,
                x1: 75.0,
                y1: 20.0,
                x2: 100.0,
                y2: 80.0,
                x3: 0.0,
                y3: 80.0,
                subdivisions: 4,
            },
            visible: true,
        };
        let (lines, handles) = persp.kind.overlay_uv(100.0, 100.0);
        assert_eq!(lines.len(), 10);
        assert_eq!(handles.len(), 4);
        if let Some(mut s) = AssistantSnapper::new(std::slice::from_ref(&persp)) {
            let _ = s.snap(pt(50.0, 50.0));
            let p1 = s.snap(pt(70.0, 50.5));
            assert!((p1.y - 50.0).abs() < 1e-6);
        }
        let sp = DrawingAssistant {
            id: 3,
            kind: AssistantKind::Spline { x0: 0.0, y0: 0.0, x1: 30.0, y1: 0.0, x2: 70.0, y2: 0.0, x3: 100.0, y3: 0.0 },
            visible: true,
        };
        if let Some(mut s) = AssistantSnapper::new(std::slice::from_ref(&sp)) {
            let p = s.snap(pt(50.0, 40.0));
            assert!((p.x - 50.0).abs() < 0.2);
            assert!(p.y.abs() < 1e-3);
        }
    }

    #[test]
    fn command_adds_all_new_assistant_kinds() {
        use photon_painter_engine_core::{CommandInvocation, Install, Session};
        let mut install = Install::default();
        crate::register(&mut install);
        let mut session = Session::from_install(install);
        let _ = session.execute(CommandInvocation::new("painter.doc.new", serde_json::json!({})));
        for kind in ["concentric_ellipse", "fisheye", "two_point", "perspective", "spline"] {
            let res =
                session.execute(CommandInvocation::new("painter.assistant.add", serde_json::json!({ "kind": kind })));
            assert!(res.is_ok(), "failed to add {kind}: {res:?}");
        }
    }
}
