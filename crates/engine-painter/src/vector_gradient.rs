//! Vector gradient fills and strokes (`L2`, zero GUI).
//!
//! Stores resolution-independent linear/radial gradients in `objectBoundingBox` normalized
//! coordinates (`0.0..=1.0`), rasterizes them through scanline coverage into sparse `256×256`
//! `TiledSurface` tiles, and supports SVG `<defs>` round-trip serialization.

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::geom::PixelRect;
use crate::gradient::{GradientAxis, GradientKind, GradientMethod, GradientStop, sample_gradient_stops};
use crate::paint_handlers::parse_rgba;
use crate::surface::{TILE_SIZE, TiledSurface};

const COV_RESIDUE: f32 = 1e-4;

/// Resolution-independent vector fill/stroke gradient in `objectBoundingBox` space (`0.0..=1.0`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VectorGradient {
    pub kind: GradientKind,
    /// Normalized start X (`0.0..=1.0`) for Linear, or center X for Radial.
    pub x0: f32,
    /// Normalized start Y (`0.0..=1.0`) for Linear, or center Y for Radial.
    pub y0: f32,
    /// Normalized end X (`0.0..=1.0`) for Linear, or outer-radius point X for Radial.
    pub x1: f32,
    /// Normalized end Y (`0.0..=1.0`) for Linear, or outer-radius point Y for Radial.
    pub y1: f32,
    pub stops: Vec<GradientStop>,
}

impl VectorGradient {
    /// Horizontal linear gradient from `c0` (left) to `c1` (right).
    #[must_use]
    pub fn linear(c0: Rgba8, c1: Rgba8) -> Self {
        Self {
            kind: GradientKind::Linear,
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 0.0,
            stops: vec![GradientStop::fixed(0.0, c0), GradientStop::fixed(1.0, c1)],
        }
    }

    /// Centered radial gradient from `c0` (center) to `c1` (edge).
    #[must_use]
    pub fn radial(c0: Rgba8, c1: Rgba8) -> Self {
        Self {
            kind: GradientKind::Radial,
            x0: 0.5,
            y0: 0.5,
            x1: 1.0,
            y1: 0.5,
            stops: vec![GradientStop::fixed(0.0, c0), GradientStop::fixed(1.0, c1)],
        }
    }

    /// Evaluates the gradient color at document pixel `(px, py)` given `obj_bounds = [min_x, min_y, max_x, max_y]`.
    #[inline]
    pub fn sample_at(&self, px: f64, py: f64, obj_bounds: [f64; 4]) -> Rgba8 {
        let bw = (obj_bounds[2] - obj_bounds[0]).max(1e-6);
        let bh = (obj_bounds[3] - obj_bounds[1]).max(1e-6);
        let nx = (px - obj_bounds[0]) / bw;
        let ny = (py - obj_bounds[1]) / bh;
        let t = self.eval_t(nx, ny);
        let rgba = sample_gradient_stops(
            &self.stops,
            &[],
            Rgba8::rgb(0, 0, 0),
            Rgba8::rgb(255, 255, 255),
            t,
            GradientMethod::Classic,
            true,
        );
        Rgba8::rgba(
            (rgba[0] * 255.0).round().clamp(0.0, 255.0) as u8,
            (rgba[1] * 255.0).round().clamp(0.0, 255.0) as u8,
            (rgba[2] * 255.0).round().clamp(0.0, 255.0) as u8,
            (rgba[3] * 255.0).round().clamp(0.0, 255.0) as u8,
        )
    }

    #[inline]
    fn eval_t(&self, nx: f64, ny: f64) -> f32 {
        let x0 = f64::from(self.x0);
        let y0 = f64::from(self.y0);
        let x1 = f64::from(self.x1);
        let y1 = f64::from(self.y1);
        let Some(axis) = GradientAxis::from_endpoints(x0, y0, x1, y1) else {
            return 0.0;
        };
        let rx = nx - x0;
        let ry = ny - y0;
        let raw_t = match self.kind {
            GradientKind::Linear => (rx * axis.dx + ry * axis.dy) / axis.len_sq,
            GradientKind::Radial => (rx * rx + ry * ry).sqrt() / axis.len,
            GradientKind::Reflected => ((rx * axis.dx + ry * axis.dy) / axis.len_sq).abs(),
            GradientKind::Angle => {
                (ry.atan2(rx) - axis.base_angle).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU
            }
            GradientKind::Diamond => {
                let ux = axis.dx / axis.len;
                let uy = axis.dy / axis.len;
                ((rx * ux + ry * uy).abs() + (-rx * uy + ry * ux).abs()) / axis.len
            }
        };
        raw_t.clamp(0.0, 1.0) as f32
    }
}

/// Parses a [`VectorGradient`] from a JSON command payload, falling back to `fg -> bg` stops.
pub fn parse_vector_gradient_json(args: &Value, fg: Rgba8, bg: Rgba8) -> VectorGradient {
    let kind = args.get("kind").and_then(Value::as_str).and_then(GradientKind::from_id).unwrap_or(GradientKind::Linear);
    let (def_x0, def_y0, def_x1, def_y1) =
        if kind == GradientKind::Radial { (0.5, 0.5, 1.0, 0.5) } else { (0.0, 0.0, 1.0, 0.0) };
    let x0 = args.get("x0").and_then(Value::as_f64).map_or(def_x0, |v| v as f32).clamp(-2.0, 3.0);
    let y0 = args.get("y0").and_then(Value::as_f64).map_or(def_y0, |v| v as f32).clamp(-2.0, 3.0);
    let x1 = args.get("x1").and_then(Value::as_f64).map_or(def_x1, |v| v as f32).clamp(-2.0, 3.0);
    let y1 = args.get("y1").and_then(Value::as_f64).map_or(def_y1, |v| v as f32).clamp(-2.0, 3.0);

    let mut stops: Vec<GradientStop> = args
        .get("stops")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let pos = item.get("pos").and_then(Value::as_f64)? as f32;
                    let color = item.get("color").and_then(parse_rgba)?;
                    Some(GradientStop::fixed(pos, color))
                })
                .collect()
        })
        .unwrap_or_default();

    if stops.len() < 2 {
        stops = vec![GradientStop::fixed(0.0, fg), GradientStop::fixed(1.0, bg)];
    } else {
        stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    }

    VectorGradient { kind, x0, y0, x1, y1, stops }
}

/// Rasterizes a scanline coverage buffer (`target` rect) shaded with `grad` into a sparse `256×256` `TiledSurface`.
pub fn render_coverage_with_gradient(
    cov: &[f32],
    target: PixelRect,
    obj_bounds: [f64; 4],
    grad: &VectorGradient,
) -> TiledSurface {
    let mut surf = TiledSurface::empty();
    if target.is_empty() || cov.is_empty() {
        return surf;
    }
    let tw = target.width() as usize;
    let ts = TILE_SIZE as i32;
    let tx0 = target.x0.div_euclid(ts);
    let tx1 = (target.x1 - 1).div_euclid(ts);
    let ty0 = target.y0.div_euclid(ts);
    let ty1 = (target.y1 - 1).div_euclid(ts);
    for ty in ty0..=ty1 {
        let y_start = target.y0.max(ty * ts);
        let y_end = target.y1.min((ty + 1) * ts);
        for tx in tx0..=tx1 {
            let x_start = target.x0.max(tx * ts);
            let x_end = target.x1.min((tx + 1) * ts);
            let has_cov = (y_start..y_end).any(|wy| {
                let row_start = (wy - target.y0) as usize * tw + (x_start - target.x0) as usize;
                let row_len = (x_end - x_start) as usize;
                cov[row_start..row_start + row_len].iter().any(|&a| a > COV_RESIDUE)
            });
            if !has_cov {
                continue;
            }
            let buf = surf.tile_mut(tx, ty);
            for wy in y_start..y_end {
                let cov_row = (wy - target.y0) as usize * tw;
                let ly = (wy - ty * ts) as usize;
                let tile_row = ly * TILE_SIZE * 4;
                let py = f64::from(wy) + 0.5;
                for wx in x_start..x_end {
                    let a = cov[cov_row + (wx - target.x0) as usize];
                    if a <= COV_RESIDUE {
                        continue;
                    }
                    let c = grad.sample_at(f64::from(wx) + 0.5, py, obj_bounds);
                    if c.a == 0 {
                        continue;
                    }
                    let alpha = if a >= 1.0 - COV_RESIDUE {
                        c.a
                    } else {
                        (f32::from(c.a) * a.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8
                    };
                    if alpha == 0 {
                        continue;
                    }
                    let lx = (wx - tx * ts) as usize;
                    let off = tile_row + lx * 4;
                    buf[off] = c.r;
                    buf[off + 1] = c.g;
                    buf[off + 2] = c.b;
                    buf[off + 3] = alpha;
                }
            }
        }
    }
    surf
}

/// Paints a downscaled proxy coverage buffer with `grad` (used during live vector node drag previews).
#[allow(clippy::too_many_arguments)]
pub fn paint_proxy_coverage_with_gradient(
    rgba: &mut [u8],
    pw: u32,
    bbox: PixelRect,
    scale: f64,
    cov: &[f32],
    obj_bounds: [f64; 4],
    grad: &VectorGradient,
    alpha_over: bool,
) {
    let pw_usize = pw.max(1) as usize;
    for (i, &a) in cov.iter().enumerate() {
        if a <= COV_RESIDUE {
            continue;
        }
        let px_local = (i % pw_usize) as f64 + 0.5;
        let py_local = (i / pw_usize) as f64 + 0.5;
        let doc_x = f64::from(bbox.x0) + px_local * scale;
        let doc_y = f64::from(bbox.y0) + py_local * scale;
        let c = grad.sample_at(doc_x, doc_y, obj_bounds);
        if c.a == 0 {
            continue;
        }
        let off = i * 4;
        if !alpha_over {
            let alpha = if a >= 1.0 - COV_RESIDUE {
                c.a
            } else {
                (f32::from(c.a) * a.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8
            };
            if alpha > 0 {
                rgba[off] = c.r;
                rgba[off + 1] = c.g;
                rgba[off + 2] = c.b;
                rgba[off + 3] = alpha;
            }
        } else {
            let sa = ((f32::from(c.a) / 255.0) * a.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let da = f32::from(rgba[off + 3]) / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a > 1e-5 {
                let inv_a = 1.0 / out_a;
                rgba[off] = ((f32::from(c.r) * sa + f32::from(rgba[off]) * da * (1.0 - sa)) * inv_a).round() as u8;
                rgba[off + 1] =
                    ((f32::from(c.g) * sa + f32::from(rgba[off + 1]) * da * (1.0 - sa)) * inv_a).round() as u8;
                rgba[off + 2] =
                    ((f32::from(c.b) * sa + f32::from(rgba[off + 2]) * da * (1.0 - sa)) * inv_a).round() as u8;
                rgba[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Result, Session};
    use serde_json::json;

    use crate::doc::{LayerKind, PainterDocumentSlot};

    #[test]
    fn vector_gradient_fill_and_stroke_rasterize_and_undo() -> Result<()> {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = Session::from_install(install);

        session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 120, "height": 80 })))?;
        session.execute(CommandInvocation::new(
            "painter.shape.create",
            json!({
                "kind": "rectangle",
                "x0": 10.0, "y0": 10.0, "x1": 110.0, "y1": 70.0,
                "fill_color": [128, 128, 128, 255],
                "stroke_enabled": true,
                "stroke_width": 6.0,
                "stroke_color": [0, 0, 0, 255]
            }),
        ))?;

        // Apply linear red -> blue fill gradient
        session.execute(CommandInvocation::new(
            "painter.shape.setGradient",
            json!({
                "target": "fill",
                "kind": "linear",
                "x0": 0.0, "y0": 0.0, "x1": 1.0, "y1": 0.0,
                "stops": [
                    { "pos": 0.0, "color": [255, 0, 0, 255] },
                    { "pos": 1.0, "color": [0, 0, 255, 255] }
                ]
            }),
        ))?;

        {
            let slot = session.slot::<PainterDocumentSlot>()?;
            let doc =
                slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
            let lid =
                doc.active_layer_id.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no lid".into()))?;
            let layer =
                doc.layer(lid).ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no layer".into()))?;
            let LayerKind::Vector(v) = &layer.kind else {
                return Err(photon_painter_engine_core::EngineError::Failed("expected vector layer".into()));
            };
            assert!(v.fill_gradient.is_some());
            let left_px = v.cache.read_pixel(16, 40);
            let right_px = v.cache.read_pixel(104, 40);
            assert!(left_px[0] > 200 && left_px[2] < 60, "left pixel should be red-ish: {left_px:?}");
            assert!(right_px[2] > 200 && right_px[0] < 60, "right pixel should be blue-ish: {right_px:?}");
        }

        // Undo restores solid fill
        session.undo()?;
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no doc".into()))?;
        let lid =
            doc.active_layer_id.ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no lid".into()))?;
        let layer = doc.layer(lid).ok_or_else(|| photon_painter_engine_core::EngineError::Failed("no layer".into()))?;
        let LayerKind::Vector(v) = &layer.kind else {
            return Err(photon_painter_engine_core::EngineError::Failed("expected vector layer".into()));
        };
        assert!(v.fill_gradient.is_none());
        Ok(())
    }
}
