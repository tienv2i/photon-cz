//! Real-time pointer/stylus stroke stabilizer (`L2`, zero GUI).
//!
//! Applies exponential moving average (EMA) smoothing to incoming [`StrokePoint`] samples
//! with configurable strength (`0.0..=100.0`) and optional catch-up interpolation on stroke end.

use crate::paint::StrokePoint;

/// Real-time stroke smoother integrated into [`crate::paint::ActiveStrokeSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStabilizer {
    smoothing: f32,
    catch_up: bool,
    current: StrokePoint,
    last_raw: StrokePoint,
    started: bool,
}

impl StrokeStabilizer {
    /// Creates a stabilizer with `smoothing` clamped to `0.0..=100.0` and `catch_up` behavior.
    pub fn new(smoothing: f32, catch_up: bool) -> Self {
        let clamped = if smoothing.is_finite() { smoothing.clamp(0.0, 100.0) } else { 0.0 };
        Self {
            smoothing: clamped,
            catch_up,
            current: StrokePoint::default(),
            last_raw: StrokePoint::default(),
            started: false,
        }
    }

    /// Configured smoothing percentage (`0.0..=100.0`).
    pub const fn smoothing(&self) -> f32 {
        self.smoothing
    }

    /// Whether [`Self::finish`] catches up to the final raw pointer sample.
    pub const fn catch_up(&self) -> bool {
        self.catch_up
    }

    /// Current smoothed position if at least one sample has been pushed.
    pub const fn current_point(&self) -> Option<StrokePoint> {
        if self.started { Some(self.current) } else { None }
    }

    /// Filters a raw sample and returns the resulting smoothed point(s).
    pub fn push(&mut self, raw: StrokePoint) -> Vec<StrokePoint> {
        if self.smoothing <= 0.0 {
            self.started = true;
            self.current = raw;
            self.last_raw = raw;
            return vec![raw];
        }
        if !self.started {
            self.started = true;
            self.current = raw;
            self.last_raw = raw;
            return vec![raw];
        }
        self.last_raw = raw;
        let s = f64::from(self.smoothing) / 100.0;
        // At smoothing = 0 -> alpha = 1.0 (no lag); at smoothing = 100 -> alpha = 0.06 (heavy smooth).
        let alpha = (1.0 - s * 0.94).clamp(0.06, 1.0);
        let alpha_f32 = alpha as f32;
        self.current = StrokePoint {
            x: self.current.x + (raw.x - self.current.x) * alpha,
            y: self.current.y + (raw.y - self.current.y) * alpha,
            pressure: self.current.pressure + (raw.pressure - self.current.pressure) * alpha_f32,
            pressure_present: self.current.pressure_present || raw.pressure_present,
        };
        vec![self.current]
    }

    /// Completes the stroke, optionally emitting a catch-up point to reach the last raw pointer position.
    pub fn finish(&mut self) -> Vec<StrokePoint> {
        if !self.started || !self.catch_up || self.smoothing <= 0.0 {
            return Vec::new();
        }
        let dx = self.last_raw.x - self.current.x;
        let dy = self.last_raw.y - self.current.y;
        if dx.hypot(dy) < 1e-3 {
            return Vec::new();
        }
        self.current = self.last_raw;
        vec![self.last_raw]
    }
}
