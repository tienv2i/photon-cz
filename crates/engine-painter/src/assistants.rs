//! Krita-style geometric Drawing Assistants (`L2`, zero GUI): Ruler, Parallel Ruler, Ellipse, and Vanishing Point.

use serde::{Deserialize, Serialize};

use crate::paint::StrokePoint;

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
    /// 1-point perspective vanishing point at `(x, y)`; strokes snap to rays radiating through `(x, y)`.
    VanishingPoint { x: f64, y: f64 },
}

impl AssistantKind {
    pub const fn kind_id(&self) -> &'static str {
        match self {
            Self::Ruler { .. } => "ruler",
            Self::Parallel { .. } => "parallel",
            Self::Ellipse { .. } => "ellipse",
            Self::VanishingPoint { .. } => "vanishing_point",
        }
    }

    /// Distance from `(px, py)` to this assistant's guide curve, used to pick the nearest guide on stroke start.
    pub fn distance_to_point(&self, px: f64, py: f64) -> f64 {
        match *self {
            Self::Ruler { x0, y0, x1, y1 } | Self::Parallel { x0, y0, x1, y1 } => {
                let (ux, uy) = unit_dir(x1 - x0, y1 - y0);
                // Perpendicular distance to the line.
                ((px - x0) * -uy + (py - y0) * ux).abs()
            }
            Self::Ellipse { cx, cy, rx, ry, rotation_deg } => {
                let (ex, ey) = project_onto_ellipse(px, py, cx, cy, rx.max(1.0), ry.max(1.0), rotation_deg);
                (px - ex).hypot(py - ey)
            }
            Self::VanishingPoint { x, y } => (px - x).hypot(py - y) * 0.25,
        }
    }

    /// Builds normalized UV polylines and handle points for stage overlay rendering.
    pub fn overlay_uv(&self, doc_w: f64, doc_h: f64) -> (Vec<Vec<[f32; 2]>>, Vec<[f32; 2]>) {
        let w = doc_w.max(1.0);
        let h = doc_h.max(1.0);
        let to_uv = |x: f64, y: f64| [(x / w) as f32, (y / h) as f32];
        match *self {
            Self::Ruler { x0, y0, x1, y1 } => {
                let p0 = to_uv(x0, y0);
                let p1 = to_uv(x1, y1);
                (vec![vec![p0, p1]], vec![p0, p1])
            }
            Self::Parallel { x0, y0, x1, y1 } => {
                let (ux, uy) = unit_dir(x1 - x0, y1 - y0);
                let nx = -uy * 28.0;
                let ny = ux * 28.0;
                let main = vec![to_uv(x0, y0), to_uv(x1, y1)];
                let up = vec![to_uv(x0 + nx, y0 + ny), to_uv(x1 + nx, y1 + ny)];
                let dn = vec![to_uv(x0 - nx, y0 - ny), to_uv(x1 - nx, y1 - ny)];
                (vec![main, up, dn], vec![to_uv(x0, y0), to_uv(x1, y1)])
            }
            Self::Ellipse { cx, cy, rx, ry, rotation_deg } => {
                let rx = rx.max(1.0);
                let ry = ry.max(1.0);
                let rad = rotation_deg.to_radians();
                let (sin_r, cos_r) = rad.sin_cos();
                let steps = 64usize;
                let mut poly = Vec::with_capacity(steps + 1);
                for i in 0..=steps {
                    let theta = (i as f64 / steps as f64) * std::f64::consts::TAU;
                    let lx = rx * theta.cos();
                    let ly = ry * theta.sin();
                    let wx = cx + lx * cos_r - ly * sin_r;
                    let wy = cy + lx * sin_r + ly * cos_r;
                    poly.push(to_uv(wx, wy));
                }
                (vec![poly], vec![to_uv(cx, cy)])
            }
            Self::VanishingPoint { x, y } => {
                let reach = w.hypot(h).max(256.0);
                let mut lines = Vec::with_capacity(8);
                for i in 0..8 {
                    let a = (i as f64) * (std::f64::consts::TAU / 8.0);
                    let ex = x + a.cos() * reach;
                    let ey = y + a.sin() * reach;
                    lines.push(vec![to_uv(x, y), to_uv(ex, ey)]);
                }
                (lines, vec![to_uv(x, y)])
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
    PendingRay { vx: f64, vy: f64 },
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
        }
    }
}

fn unit_dir(dx: f64, dy: f64) -> (f64, f64) {
    let len = dx.hypot(dy);
    if len > 1e-6 { (dx / len, dy / len) } else { (1.0, 0.0) }
}

fn project_onto_ellipse(px: f64, py: f64, cx: f64, cy: f64, rx: f64, ry: f64, rotation_deg: f64) -> (f64, f64) {
    let rad = rotation_deg.to_radians();
    let (sin_r, cos_r) = rad.sin_cos();
    let dx = px - cx;
    let dy = py - cy;
    let lx = dx * cos_r + dy * sin_r;
    let ly = -dx * sin_r + dy * cos_r;
    let theta = (ly / ry).atan2(lx / rx);
    let ex = rx * theta.cos();
    let ey = ry * theta.sin();
    (cx + ex * cos_r - ey * sin_r, cy + ex * sin_r + ey * cos_r)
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
}
