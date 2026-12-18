use super::{Material, StampImage};
use crate::paint::{BrushParams, StrokePoint, eval_pressure_curve};

fn curve(values: [f32; 5], pressure: f32) -> f32 {
    let t = pressure.clamp(0.0, 1.0) * 4.0;
    let i = (t as usize).min(3);
    (values[i] + (values[i + 1] - values[i]) * (t - i as f32)).clamp(0.0, 1.0)
}

impl StampImage {
    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba.get(i..i + 4).and_then(|p| p.try_into().ok()).unwrap_or_default()
    }
    fn tip_pixel(&self, u: f32, v: f32) -> [u8; 4] {
        let side = self.width.max(self.height) as f32;
        let x = (u * side + self.width as f32) * 0.5;
        let y = (v * side + self.height as f32) * 0.5;
        if x < 0.0 || y < 0.0 {
            return [0; 4];
        }
        self.pixel(x as u32, y as u32)
    }
}

fn ink([r, g, b, a]: [u8; 4]) -> f32 {
    let light = (u32::from(r) * 54 + u32::from(g) * 183 + u32::from(b) * 19) as f32 / (255.0 * 256.0);
    (1.0 - light) * f32::from(a) / 255.0
}

impl Material {
    pub(crate) fn spacing(&self, pt: StrokePoint, base: f64) -> f64 {
        if pt.pressure_present
            && let Some(c) = self.curves[3]
        {
            return (base * f64::from(curve(c, pt.pressure))).max(0.5);
        }
        base
    }
    /// Size, flow and opacity ceiling. Unconfigured attributes preserve legacy gamma behavior.
    pub(crate) fn response(&self, pt: StrokePoint, params: &BrushParams) -> [f32; 3] {
        if !pt.pressure_present {
            return [1.0; 3];
        }
        let p = eval_pressure_curve(pt.pressure, params.pressure_curve_gamma);
        let size = if params.pressure_size { 0.25 + 0.75 * p } else { 1.0 };
        let flow = if params.pressure_opacity && self.curves[1].is_none() { 0.10 + 0.90 * p } else { 1.0 };
        let value = |i: usize, fallback| self.curves[i].map_or(fallback, |c| curve(c, pt.pressure));
        [value(0, size), flow * value(2, 1.0), value(1, 1.0)]
    }
    pub(crate) fn enabled(&self) -> bool {
        self.tip.is_some() || self.texture > 0.0 || self.dual > 0.0 || self.wet > 0.0
    }
    pub(crate) fn colored(&self) -> bool {
        self.tip.as_ref().is_some_and(|im| im.color)
    }
    pub(crate) fn sample(&self, uv: [f32; 2], xy: [i32; 2], base: f32) -> (f32, [u8; 3], f32) {
        let [u, v] = uv;
        let [x, y] = xy;
        let mut rgb = [0; 3];
        let mut alpha = base;
        if let Some(im) = &self.tip {
            let p = im.tip_pixel(u, v);
            alpha = if im.color {
                rgb = [p[0], p[1], p[2]];
                f32::from(p[3]) / 255.0
            } else {
                ink(p)
            };
        }
        if alpha <= 0.0 {
            return (0.0, rgb, 1.0);
        }
        let mut limit = 1.0;
        if self.texture > 0.0 {
            let density = if let Some(im) = &self.pattern {
                ink(im.pixel(x.rem_euclid(im.width.max(1) as i32) as u32, y.rem_euclid(im.height.max(1) as i32) as u32))
            } else {
                // Repeatable 8px crosshatch pinned to document coordinates.
                if (x + y) & 7 == 0 || (x - y) & 7 == 0 { 0.2 } else { 1.0 }
            };
            limit *= 1.0 - self.texture * (1.0 - density);
        }
        if self.dual > 0.0 {
            // A second, offset oval tip with a soft rim.
            let radius = (u - 0.18).powi(2) + 2.25 * v * v;
            alpha *= 1.0 - self.dual * (1.0 - ((0.64 - radius) * 6.0).clamp(0.0, 1.0));
        }
        if self.wet > 0.0 {
            let rim = ((u * u + v * v - 0.45) * 2.5).clamp(0.0, 1.0);
            limit *= 1.0 - self.wet * 0.68 * (1.0 - rim);
            alpha *= 1.0 + self.wet * 0.77 * rim;
        }
        (alpha.clamp(0.0, 1.0), rgb, limit)
    }
}
