use super::Material;
use crate::{
    BrushParams, PainterState, PainterTool, PixelSize, StrokePoint, TiledSurface,
    paint::ActiveStrokeSession,
    paint_handlers,
    scratchpad::{HEIGHT, WIDTH},
};

/// Cheap, immutable render inputs. Rendering runs after releasing the session lock.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushPreview {
    material: Material,
    params: BrushParams,
}

impl BrushPreview {
    pub fn new(ws: &PainterState) -> Self {
        let mut params = paint_handlers::brush_params(ws, &serde_json::Value::Null, crate::DEFAULT_BRUSH_SEED);
        params.erase = false;
        params.blend_mode = crate::BrushBlendMode::Normal;
        params.size = params.size.clamp(3.0, 36.0);
        params.scatter_count = params.scatter_count.min(3);
        params.stabilizer_mode = crate::stabilizer::StabilizerMode::None;
        Self { material: ws.material.clone(), params }
    }
    pub fn render(&self) -> Vec<u8> {
        let mut stroke =
            ActiveStrokeSession::begin(0, 0, PainterTool::Brush, self.params, PixelSize::new(WIDTH, HEIGHT), None);
        stroke.material = self.material.clone();
        let mut surface = TiledSurface::empty();
        let points: Vec<_> = (0..=80)
            .map(|i| {
                let t = i as f64 / 80.0;
                let x = 20.0 + 392.0 * t;
                let y = 32.0 + 12.0 * (t * std::f64::consts::TAU).sin();
                // A pressure sweep is appropriate only for an explicit pressure curve.
                // Otherwise it manufactures a start taper, even with Start set to zero.
                if self.material.curves.iter().any(Option::is_some) {
                    StrokePoint::from_stylus(x, y, t as f32, 0.0, 0.0)
                } else {
                    StrokePoint::from_mouse(x, y)
                }
            })
            .collect();
        stroke.push_points(&points, &mut surface);
        stroke.finish(&mut surface);
        surface.to_rgba8(WIDTH, HEIGHT)
    }
}
