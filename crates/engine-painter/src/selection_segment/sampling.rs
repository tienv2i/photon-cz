use crate::geom::PixelRect as Rect;

/// Integer working-resolution step so that `area` holds at most about `max_px` pixels.
pub fn scale_for(area: Rect, max_px: usize) -> usize {
    let n = area.width() as f64 * area.height() as f64;
    ((n / max_px.max(1) as f64).sqrt().ceil() as usize).max(1)
}

/// Deterministic pseudo-random numbers (xorshift) for sampling and tests.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// Uniform in `[0, 1)`.
    pub fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Every `k`-th element so that at most `max` remain.
pub fn subsample<T: Copy>(v: &[T], max: usize) -> Vec<T> {
    if v.len() <= max {
        return v.to_vec();
    }
    let k = v.len().div_ceil(max);
    v.iter().step_by(k).copied().collect()
}
