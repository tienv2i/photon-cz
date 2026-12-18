//! Shared, document-space paths for GPU outlines and raster commits.
use crate::{PainterState, PainterTool, StrokePoint, paint_handlers};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Geometry {
    #[default]
    Freehand,
    Line,
    Rectangle,
    Ellipse,
    Polyline,
    Bezier,
}
impl Geometry {
    pub const ALL: [Self; 6] =
        [Self::Freehand, Self::Line, Self::Rectangle, Self::Ellipse, Self::Polyline, Self::Bezier];
    pub const fn id(self) -> &'static str {
        match self {
            Self::Freehand => "freehand",
            Self::Line => "line",
            Self::Rectangle => "rectangle",
            Self::Ellipse => "ellipse",
            Self::Polyline => "polyline",
            Self::Bezier => "bezier",
        }
    }
    pub fn drag(self) -> bool {
        matches!(self, Self::Line | Self::Rectangle | Self::Ellipse)
    }
    fn valid(self, n: usize) -> bool {
        match self {
            Self::Freehand => false,
            Self::Polyline => n >= 2,
            Self::Bezier => n == 4,
            _ => n == 2,
        }
    }

    /// The cubic takes start, two handles, then end. Closed shapes repeat the first point.
    pub fn path(self, points: &[[f64; 2]]) -> Vec<[f64; 2]> {
        if !self.valid(points.len()) {
            return points.to_vec();
        }
        let [x, y] = points[0];
        let [u, v] = points[1];
        match self {
            Self::Rectangle => vec![[x, y], [u, y], [u, v], [x, v], [x, y]],
            Self::Ellipse => {
                let (rx, ry) = ((u - x) * 0.5, (v - y) * 0.5);
                let n = ((rx.abs().max(ry.abs()).sqrt() * 6.0).ceil() as usize).clamp(32, 2048);
                (0..=n)
                    .map(|i| {
                        let (s, c) = (std::f64::consts::TAU * i as f64 / n as f64).sin_cos();
                        [x + rx + rx * c, y + ry + ry * s]
                    })
                    .collect()
            }
            Self::Bezier => {
                let length = points.windows(2).map(|w| (w[0][0] - w[1][0]).hypot(w[0][1] - w[1][1])).sum::<f64>();
                let n = ((length.sqrt() * 4.0).ceil() as usize).clamp(16, 2048);
                (0..=n)
                    .map(|i| {
                        let t = i as f64 / n as f64;
                        let a = 1.0 - t;
                        std::array::from_fn(|k| {
                            a * a * a * points[0][k]
                                + 3.0 * a * a * t * points[1][k]
                                + 3.0 * a * t * t * points[2][k]
                                + t * t * t * points[3][k]
                        })
                    })
                    .collect()
            }
            _ => points.to_vec(),
        }
    }
}
fn invalid(cmd: &str) -> EngineError {
    EngineError::InvalidParams { command: cmd.into(), message: "invalid geometry or control points".into() }
}
fn kind(args: &Value, cmd: &str) -> Result<Geometry> {
    args.get("kind")
        .and_then(Value::as_str)
        .and_then(|s| Geometry::ALL.into_iter().find(|g| g.id() == s))
        .ok_or_else(|| invalid(cmd))
}
pub(crate) fn select(session: &mut Session, args: &Value) -> Result<Value> {
    let g = kind(args, "painter.brush.geometry")?;
    if !matches!(session.slot::<PainterState>()?.active_tool, PainterTool::Brush | PainterTool::Eraser) {
        crate::handlers::handle_tool_select(session, &json!({"tool":"brush"}))?;
    }
    session.slot_mut::<PainterState>()?.geometry = g;
    Ok(json!({"kind":g.id()}))
}
pub(crate) fn apply(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.stroke.geometry";
    let g = kind(args, CMD)?;
    let pts = paint_handlers::parse_points_arg(args, CMD)?;
    if !g.valid(pts.len()) || pts.len() > 4096 || pts.iter().any(|p| p.x.abs() > 65536.0 || p.y.abs() > 65536.0) {
        return Err(invalid(CMD));
    }
    let xy: Vec<_> = pts.iter().map(|p| [p.x, p.y]).collect();
    let path = g.path(&xy);
    let mut samples = Vec::with_capacity(path.len());
    for (i, [x, y]) in path.iter().copied().enumerate() {
        let pos = i as f64 * (pts.len() - 1) as f64 / (path.len() - 1) as f64;
        let first = pts[pos.floor() as usize];
        let last = pts[pos.ceil() as usize];
        let t = pos.fract() as f32;
        let mix = |a: f32, b: f32| a + (b - a) * t;
        samples.push(StrokePoint {
            x,
            y,
            pressure: mix(first.pressure, last.pressure),
            pressure_present: first.pressure_present || last.pressure_present,
            tilt_x: mix(first.tilt_x, last.tilt_x),
            tilt_y: mix(first.tilt_y, last.tilt_y),
        });
    }
    let ws = session.slot::<PainterState>()?;
    let erase = ws.active_tool == PainterTool::Eraser || ws.brush_eraser_mode;
    // The control points already describe a smooth path. Pointer smoothing
    // would pull corners inward or stop the line before its endpoint.
    let mut params = json!({"tool":if erase{"eraser"}else{"brush"},"stabilizer_mode":"none"});
    if let Some(seed) = args.get("seed") {
        params["seed"] = json!(seed.as_u64().ok_or_else(|| invalid(CMD))?);
    }
    paint_handlers::apply_points(session, &params, &samples)
}
