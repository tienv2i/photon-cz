//! Pure-data brush cursor preview specification (`L4`, zero GUI).

/// Real-time brush/eraser tip preview outline rendered over `InteractiveImageStage`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrushCursorSpec {
    /// Brush tip diameter in document pixels.
    pub diameter_px: f32,
    /// Brush tip angle in degrees.
    pub angle_deg: f32,
    /// Elliptical roundness (`0.1..=1.0`, where `1.0` is circular).
    pub roundness: f32,
    /// `true` when the active tip is a rotated rectangle (`BrushTipShape::Square`).
    pub is_square: bool,
}

impl BrushCursorSpec {
    /// Returns screen-space `(rx, ry)` radii scaled by `px_per_doc_px`, clamped to a visible minimum.
    pub fn screen_radii(self, px_per_doc_px: f32) -> (f32, f32) {
        let scale = if px_per_doc_px.is_finite() { px_per_doc_px.max(0.01) } else { 1.0 };
        let diam = if self.diameter_px.is_finite() { self.diameter_px.clamp(1.0, 1000.0) } else { 24.0 };
        let round = if self.roundness.is_finite() { self.roundness.clamp(0.1, 1.0) } else { 1.0 };
        let rx = (diam * 0.5 * scale).max(1.5);
        let ry = (rx * round).max(1.0);
        (rx, ry)
    }
}

#[cfg(test)]
mod tests {
    use super::BrushCursorSpec;

    #[test]
    fn screen_radii_scale_with_zoom_and_roundness() {
        let spec = BrushCursorSpec { diameter_px: 40.0, angle_deg: 30.0, roundness: 0.5, is_square: false };
        let (rx, ry) = spec.screen_radii(2.0);
        assert!((rx - 40.0).abs() < 1e-4);
        assert!((ry - 20.0).abs() < 1e-4);
    }
}
