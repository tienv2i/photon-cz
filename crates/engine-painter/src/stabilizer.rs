//! Real-time pointer/stylus stroke stabilizer (`L2`, zero GUI).
//!
//! Supports three Krita-aligned smoothing modes:
//! - [`StabilizerMode::None`]: raw pass-through with zero lag.
//! - [`StabilizerMode::Basic`]: exponential moving average (EMA) controlled by `smoothing` (`0..=100`).
//! - [`StabilizerMode::Weighted`]: Krita-style weighted sample queue (`distance` px) combined with
//!   a deadzone `delay` radius (`0..=100` px) and optional catch-up interpolation on stroke end.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::paint::StrokePoint;

/// Default Krita weighted stabilizer sample distance in document pixels.
pub const DEFAULT_STABILIZER_DISTANCE: f32 = 40.0;
/// Default Krita weighted stabilizer deadzone delay radius in document pixels.
pub const DEFAULT_STABILIZER_DELAY: f32 = 16.0;
/// Minimum allowed weighted stabilizer sample distance.
pub const MIN_STABILIZER_DISTANCE: f32 = 5.0;
/// Maximum allowed weighted stabilizer sample distance.
pub const MAX_STABILIZER_DISTANCE: f32 = 200.0;
/// Maximum allowed weighted stabilizer deadzone delay radius.
pub const MAX_STABILIZER_DELAY: f32 = 100.0;

/// Krita-style stroke smoothing strategy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StabilizerMode {
    /// No smoothing; raw samples pass through untouched.
    None,
    /// Lightweight exponential moving average controlled by `smoothing` (`0..=100%`).
    #[default]
    Basic,
    /// Krita-style weighted moving average with sample distance and deadzone delay circle.
    Weighted,
}

impl StabilizerMode {
    pub const ALL: [Self; 3] = [Self::None, Self::Basic, Self::Weighted];

    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Basic => "basic",
            Self::Weighted => "weighted",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "off" => Some(Self::None),
            "basic" | "ema" => Some(Self::Basic),
            "weighted" | "stabilizer" => Some(Self::Weighted),
            _ => None,
        }
    }
}

/// Real-time stroke smoother integrated into [`crate::paint::ActiveStrokeSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeStabilizer {
    mode: StabilizerMode,
    smoothing: f32,
    distance: f32,
    delay: f32,
    catch_up: bool,
    current: StrokePoint,
    last_raw: StrokePoint,
    queue: VecDeque<StrokePoint>,
    started: bool,
}

impl StrokeStabilizer {
    /// Creates a `Basic` EMA stabilizer with `smoothing` clamped to `0.0..=100.0`.
    pub fn new(smoothing: f32, catch_up: bool) -> Self {
        Self::with_config(
            StabilizerMode::Basic,
            smoothing,
            DEFAULT_STABILIZER_DISTANCE,
            DEFAULT_STABILIZER_DELAY,
            catch_up,
        )
    }

    /// Creates a stabilizer with explicit Krita mode, smoothing, weighted distance, and deadzone delay.
    pub fn with_config(mode: StabilizerMode, smoothing: f32, distance: f32, delay: f32, catch_up: bool) -> Self {
        let clamped_smoothing = if smoothing.is_finite() { smoothing.clamp(0.0, 100.0) } else { 0.0 };
        let clamped_distance = if distance.is_finite() {
            distance.clamp(MIN_STABILIZER_DISTANCE, MAX_STABILIZER_DISTANCE)
        } else {
            DEFAULT_STABILIZER_DISTANCE
        };
        let clamped_delay =
            if delay.is_finite() { delay.clamp(0.0, MAX_STABILIZER_DELAY) } else { DEFAULT_STABILIZER_DELAY };
        Self {
            mode,
            smoothing: clamped_smoothing,
            distance: clamped_distance,
            delay: clamped_delay,
            catch_up,
            current: StrokePoint::default(),
            last_raw: StrokePoint::default(),
            queue: VecDeque::new(),
            started: false,
        }
    }

    pub const fn mode(&self) -> StabilizerMode {
        self.mode
    }

    /// Configured `Basic` smoothing percentage (`0.0..=100.0`).
    pub const fn smoothing(&self) -> f32 {
        self.smoothing
    }

    /// Configured `Weighted` sample distance (`5.0..=200.0` px).
    pub const fn distance(&self) -> f32 {
        self.distance
    }

    /// Configured `Weighted` deadzone delay radius (`0.0..=100.0` px).
    pub const fn delay(&self) -> f32 {
        self.delay
    }

    /// Whether [`Self::finish`] catches up to the final raw pointer sample.
    pub const fn catch_up(&self) -> bool {
        self.catch_up
    }

    /// Current smoothed position if at least one sample has been pushed.
    pub const fn current_point(&self) -> Option<StrokePoint> {
        if self.started { Some(self.current) } else { None }
    }

    /// Most recent raw pointer position if at least one sample has been pushed.
    pub const fn last_raw_point(&self) -> Option<StrokePoint> {
        if self.started { Some(self.last_raw) } else { None }
    }

    /// Returns `(smoothed_xy, raw_xy, delay_radius_px)` for live canvas tether visualization.
    pub fn tether_overlay(&self) -> Option<([f64; 2], [f64; 2], f32)> {
        if !self.started {
            return None;
        }
        match self.mode {
            StabilizerMode::None => None,
            StabilizerMode::Basic if self.smoothing <= 0.0 => None,
            StabilizerMode::Basic => Some(([self.current.x, self.current.y], [self.last_raw.x, self.last_raw.y], 0.0)),
            StabilizerMode::Weighted => {
                Some(([self.current.x, self.current.y], [self.last_raw.x, self.last_raw.y], self.delay))
            }
        }
    }

    /// Filters a raw sample and returns the resulting smoothed point(s).
    pub fn push(&mut self, raw: StrokePoint) -> Vec<StrokePoint> {
        match self.mode {
            StabilizerMode::None => self.push_passthrough(raw),
            StabilizerMode::Basic => self.push_basic(raw),
            StabilizerMode::Weighted => self.push_weighted(raw),
        }
    }

    fn push_passthrough(&mut self, raw: StrokePoint) -> Vec<StrokePoint> {
        self.started = true;
        self.current = raw;
        self.last_raw = raw;
        vec![raw]
    }

    fn push_basic(&mut self, raw: StrokePoint) -> Vec<StrokePoint> {
        if self.smoothing <= 0.0 || !self.started {
            return self.push_passthrough(raw);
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
            tilt_x: self.current.tilt_x + (raw.tilt_x - self.current.tilt_x) * alpha_f32,
            tilt_y: self.current.tilt_y + (raw.tilt_y - self.current.tilt_y) * alpha_f32,
        };
        vec![self.current]
    }

    fn push_weighted(&mut self, raw: StrokePoint) -> Vec<StrokePoint> {
        if !self.started {
            self.started = true;
            self.current = raw;
            self.last_raw = raw;
            self.queue.clear();
            self.queue.push_back(raw);
            return vec![raw];
        }
        self.last_raw = raw;
        let dx = raw.x - self.current.x;
        let dy = raw.y - self.current.y;
        let dist = dx.hypot(dy);
        let delay = f64::from(self.delay);
        if delay > 0.0 && dist <= delay {
            return Vec::new();
        }
        // Pull target to the edge of the deadzone circle when delay > 0 (Krita stabilizer string).
        let target = if delay > 0.0 && dist > 1e-6 {
            let pull = (dist - delay) / dist;
            StrokePoint {
                x: self.current.x + dx * pull,
                y: self.current.y + dy * pull,
                pressure: raw.pressure,
                pressure_present: raw.pressure_present,
                tilt_x: raw.tilt_x,
                tilt_y: raw.tilt_y,
            }
        } else {
            raw
        };

        let max_samples = ((f64::from(self.distance) / 4.0).round() as usize).clamp(3, 48);
        self.queue.push_back(target);
        while self.queue.len() > max_samples {
            self.queue.pop_front();
        }

        // Gaussian-like bell/linear ramp weights favoring recent samples while damping jitter.
        let n = self.queue.len() as f64;
        let sigma = (n * 0.45).max(1.0);
        let mut w_sum = 0.0_f64;
        let mut sx = 0.0_f64;
        let mut sy = 0.0_f64;
        let mut sp = 0.0_f64;
        let mut stx = 0.0_f64;
        let mut sty = 0.0_f64;
        let mut any_pressure = self.current.pressure_present;
        for (i, pt) in self.queue.iter().enumerate() {
            let age = (n - 1.0) - (i as f64);
            let w = (-0.5 * (age / sigma).powi(2)).exp();
            w_sum += w;
            sx += pt.x * w;
            sy += pt.y * w;
            sp += f64::from(pt.pressure) * w;
            stx += f64::from(pt.tilt_x) * w;
            sty += f64::from(pt.tilt_y) * w;
            any_pressure |= pt.pressure_present;
        }
        if w_sum > 0.0 {
            self.current = StrokePoint {
                x: sx / w_sum,
                y: sy / w_sum,
                pressure: (sp / w_sum) as f32,
                pressure_present: any_pressure,
                tilt_x: (stx / w_sum) as f32,
                tilt_y: (sty / w_sum) as f32,
            };
        }
        vec![self.current]
    }

    /// Completes the stroke, optionally emitting a catch-up point to reach the last raw pointer position.
    pub fn finish(&mut self) -> Vec<StrokePoint> {
        let active = match self.mode {
            StabilizerMode::None => false,
            StabilizerMode::Basic => self.smoothing > 0.0,
            StabilizerMode::Weighted => true,
        };
        if !self.started || !self.catch_up || !active {
            return Vec::new();
        }
        let dx = self.last_raw.x - self.current.x;
        let dy = self.last_raw.y - self.current.y;
        if dx.hypot(dy) < 1e-3 {
            return Vec::new();
        }
        self.current = self.last_raw;
        self.queue.clear();
        vec![self.last_raw]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_mode_passes_through_without_lag() {
        let mut st = StrokeStabilizer::with_config(StabilizerMode::None, 90.0, 80.0, 30.0, true);
        let p0 = StrokePoint::from_mouse(10.0, 10.0);
        let p1 = StrokePoint::from_mouse(15.0, 12.0);
        assert_eq!(st.push(p0), vec![p0]);
        assert_eq!(st.push(p1), vec![p1]);
        assert!(st.tether_overlay().is_none());
        assert!(st.finish().is_empty());
    }

    #[test]
    fn weighted_mode_respects_delay_deadzone_and_smooths_jitter() {
        let mut st = StrokeStabilizer::with_config(StabilizerMode::Weighted, 0.0, 48.0, 20.0, true);
        let p0 = StrokePoint::from_mouse(100.0, 100.0);
        assert_eq!(st.push(p0), vec![p0]);

        // Movement strictly inside 20 px deadzone emits nothing.
        assert!(st.push(StrokePoint::from_mouse(110.0, 105.0)).is_empty());
        assert!(st.push(StrokePoint::from_mouse(115.0, 100.0)).is_empty());
        let (tip, raw, delay) = st.tether_overlay().unwrap_or(([0.0; 2], [0.0; 2], 0.0));
        assert_eq!(tip, [100.0, 100.0]);
        assert_eq!(raw, [115.0, 100.0]);
        assert!((delay - 20.0).abs() < 1e-4);

        // Once outside deadzone, tip moves smoothly and lags behind raw pointer.
        let mut last_out = p0;
        for step in 1..=12 {
            let x = 100.0 + f64::from(step) * 8.0;
            let y = 100.0 + if step % 2 == 0 { 6.0 } else { -6.0 };
            let pts = st.push(StrokePoint::from_mouse(x, y));
            if let Some(&p) = pts.last() {
                last_out = p;
            }
        }
        assert!(last_out.x > 100.0 && last_out.x < 196.0);
        // Alternating +/-6 px jitter is damped significantly.
        assert!((last_out.y - 100.0).abs() < 4.5, "jitter not damped: y={}", last_out.y);

        // Catch-up finish reaches the final raw sample.
        let tail = st.finish();
        assert_eq!(tail.len(), 1);
        assert!((tail[0].x - 196.0).abs() < 1e-6);
    }

    #[test]
    fn mode_roundtrips_ids() {
        for mode in StabilizerMode::ALL {
            assert_eq!(StabilizerMode::from_id(mode.id()), Some(mode));
        }
        assert_eq!(StabilizerMode::from_id("off"), Some(StabilizerMode::None));
    }
}
