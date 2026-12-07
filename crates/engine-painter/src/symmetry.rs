//! Mirror and radial symmetry painting transformations (`L2`, zero GUI).

use serde::{Deserialize, Serialize};

use crate::geom::PixelSize;

/// Active symmetry painting mode stored per document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SymmetryMode {
    #[default]
    Off,
    Vertical,
    Horizontal,
    DualAxes,
    Radial {
        segments: u8,
    },
}

impl SymmetryMode {
    /// Canonical string identifier for CLI/UI/Menu serialization.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
            Self::DualAxes => "dual_axes",
            Self::Radial { .. } => "radial",
        }
    }

    /// Parses a symmetry mode identifier with an optional radial segment count (`2..=16`).
    pub fn from_id(raw: &str, segments: Option<u8>) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Some(Self::Off),
            "vertical" | "v" => Some(Self::Vertical),
            "horizontal" | "h" => Some(Self::Horizontal),
            "dual_axes" | "dual" | "quad" | "both" => Some(Self::DualAxes),
            "radial" | "mandala" => Some(Self::Radial { segments: segments.unwrap_or(6).clamp(2, 16) }),
            _ => None,
        }
    }

    /// Returns `true` when symmetry transforms dabs beyond the original stroke.
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// Clamps radial segment count into `2..=16`.
    pub const fn normalized(self) -> Self {
        match self {
            Self::Radial { segments } => Self::Radial {
                segments: if segments < 2 {
                    2
                } else if segments > 16 {
                    16
                } else {
                    segments
                },
            },
            other => other,
        }
    }

    /// Cycles through common symmetry modes for quick toolbar toggling.
    pub const fn next_preset(self) -> Self {
        match self {
            Self::Off => Self::Vertical,
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::DualAxes,
            Self::DualAxes => Self::Radial { segments: 6 },
            Self::Radial { segments } if segments < 8 => Self::Radial { segments: 8 },
            Self::Radial { .. } => Self::Off,
        }
    }
}

/// Transformed dab position and brush tip angle in document pixel space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SymmetryDab {
    pub x: f64,
    pub y: f64,
    pub angle_deg: f32,
}

/// Expands a single dab `(x, y, angle_deg)` into all mirrored/radial symmetry instances around `center`.
pub fn transform_dab(mode: SymmetryMode, center: [f64; 2], x: f64, y: f64, angle_deg: f32) -> Vec<SymmetryDab> {
    let [cx, cy] = center;
    match mode.normalized() {
        SymmetryMode::Off => vec![SymmetryDab { x, y, angle_deg }],
        SymmetryMode::Vertical => vec![
            SymmetryDab { x, y, angle_deg },
            SymmetryDab { x: 2.0 * cx - x, y, angle_deg: normalize_angle_deg(180.0 - angle_deg) },
        ],
        SymmetryMode::Horizontal => vec![
            SymmetryDab { x, y, angle_deg },
            SymmetryDab { x, y: 2.0 * cy - y, angle_deg: normalize_angle_deg(-angle_deg) },
        ],
        SymmetryMode::DualAxes => vec![
            SymmetryDab { x, y, angle_deg },
            SymmetryDab { x: 2.0 * cx - x, y, angle_deg: normalize_angle_deg(180.0 - angle_deg) },
            SymmetryDab { x, y: 2.0 * cy - y, angle_deg: normalize_angle_deg(-angle_deg) },
            SymmetryDab { x: 2.0 * cx - x, y: 2.0 * cy - y, angle_deg: normalize_angle_deg(angle_deg + 180.0) },
        ],
        SymmetryMode::Radial { segments } => {
            let n = usize::from(segments.clamp(2, 16));
            let dx = x - cx;
            let dy = y - cy;
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let theta = std::f64::consts::TAU * (i as f64) / (n as f64);
                let (sin, cos) = theta.sin_cos();
                out.push(SymmetryDab {
                    x: cx + dx * cos - dy * sin,
                    y: cy + dx * sin + dy * cos,
                    angle_deg: normalize_angle_deg(angle_deg + theta.to_degrees() as f32),
                });
            }
            out
        }
    }
}

/// Computes normalized image-UV axis segments `([u0, v0], [u1, v1])` for visual overlay rendering.
pub fn symmetry_axis_segments_uv(mode: SymmetryMode, center: [f64; 2], size: PixelSize) -> Vec<([f32; 2], [f32; 2])> {
    let w = f64::from(size.width.max(1));
    let h = f64::from(size.height.max(1));
    let u = (center[0] / w) as f32;
    let v = (center[1] / h) as f32;
    match mode.normalized() {
        SymmetryMode::Off => Vec::new(),
        SymmetryMode::Vertical => vec![([u, 0.0], [u, 1.0])],
        SymmetryMode::Horizontal => vec![([0.0, v], [1.0, v])],
        SymmetryMode::DualAxes => vec![([u, 0.0], [u, 1.0]), ([0.0, v], [1.0, v])],
        SymmetryMode::Radial { segments } => {
            let n = usize::from(segments.clamp(2, 16));
            let reach = w.hypot(h);
            let mut segs = Vec::with_capacity(n);
            for i in 0..n {
                let theta = std::f64::consts::TAU * (i as f64) / (n as f64) - std::f64::consts::FRAC_PI_2;
                let ex = center[0] + reach * theta.cos();
                let ey = center[1] + reach * theta.sin();
                if let Some((p0, p1)) = clip_segment_to_rect(center[0], center[1], ex, ey, w, h) {
                    segs.push(([(p0[0] / w) as f32, (p0[1] / h) as f32], [(p1[0] / w) as f32, (p1[1] / h) as f32]));
                }
            }
            segs
        }
    }
}

fn normalize_angle_deg(deg: f32) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    let mut a = deg % 360.0;
    if a > 180.0 {
        a -= 360.0;
    } else if a <= -180.0 {
        a += 360.0;
    }
    if a.abs() < 1e-6 { 0.0 } else { a }
}

/// Liang-Barsky clip of segment `(x0, y0) -> (x1, y1)` against `[0, w] x [0, h]`.
fn clip_segment_to_rect(x0: f64, y0: f64, x1: f64, y1: f64, w: f64, h: f64) -> Option<([f64; 2], [f64; 2])> {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let checks = [(-dx, x0), (dx, w - x0), (-dy, y0), (dy, h - y0)];
    for (p, q) in checks {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }
    Some(([x0 + t0 * dx, y0 + t0 * dy], [x0 + t1 * dx, y0 + t1 * dy]))
}
