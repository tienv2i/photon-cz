//! Pure end-taper math for brush strokes (`L2`, zero GUI).
//!
//! Both ends share the same smoothstep curve: `taper_tip_size` is the diameter/opacity
//! factor at the very tip, `1.0` is reached at the configured taper length.
//! Returned scales are always finite and inside `[0.0, 1.0]`, so no NaN can leak
//! into coverage or jitter math.

pub(crate) const MAX_TAPER_PX: f32 = 200.0;
pub(crate) const DEFAULT_TIP_SIZE: f32 = 0.05;

pub(crate) fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn scale_from_progress(progress: f64, tip_size: f32) -> f32 {
    if !progress.is_finite() {
        return 1.0;
    }
    let tip = if tip_size.is_finite() { tip_size.clamp(0.0, 1.0) as f64 } else { DEFAULT_TIP_SIZE as f64 };
    (tip + (1.0 - tip) * smoothstep(progress)) as f32
}

/// Scale at `arc_len` measured from the start of the stroke.
pub(crate) fn start_scale(arc_len: f64, taper_start: f32, tip_size: f32) -> f32 {
    if !taper_start.is_finite() || taper_start <= 0.0 {
        return 1.0;
    }
    scale_from_progress(arc_len / f64::from(taper_start.max(f32::MIN_POSITIVE)), tip_size)
}

/// Scale at `remaining` arc length measured back from the stroke end.
pub(crate) fn end_scale(remaining: f64, taper_end: f32, tip_size: f32) -> f32 {
    if !taper_end.is_finite() || taper_end <= 0.0 {
        return 1.0;
    }
    scale_from_progress(remaining.max(0.0) / f64::from(taper_end.max(f32::MIN_POSITIVE)), tip_size)
}

/// Combined scale for a dab: the tighter of the two end curves wins.
///
/// A short stroke shorter than `start + end` is pinched symmetrically at both
/// ends without a discontinuity: every dab is bounded by both curves.
pub(crate) fn combined_scale(arc_len: f64, total_len: f64, start: f32, end: f32, tip_size: f32) -> f32 {
    let total = if total_len.is_finite() { total_len.max(0.0) } else { 0.0 };
    let pos = if arc_len.is_finite() { arc_len.max(0.0) } else { 0.0 };
    start_scale(pos, start, tip_size).min(end_scale(total - pos, end, tip_size))
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_TIP_SIZE, combined_scale, end_scale, smoothstep, start_scale};

    #[test]
    fn smoothstep_is_clamped_and_monotonic() {
        assert_eq!(smoothstep(-1.0), 0.0);
        assert_eq!(smoothstep(0.0), 0.0);
        assert_eq!(smoothstep(0.5), 0.5);
        assert_eq!(smoothstep(1.0), 1.0);
        assert_eq!(smoothstep(2.0), 1.0);
    }

    #[test]
    fn disabled_taper_is_identity_and_tip_is_the_minimum() {
        assert_eq!(start_scale(0.0, 0.0, DEFAULT_TIP_SIZE), 1.0);
        assert_eq!(end_scale(0.0, 0.0, DEFAULT_TIP_SIZE), 1.0);
        assert_eq!(start_scale(0.0, 40.0, DEFAULT_TIP_SIZE), DEFAULT_TIP_SIZE);
        assert_eq!(end_scale(0.0, 40.0, DEFAULT_TIP_SIZE), DEFAULT_TIP_SIZE);
        assert_eq!(start_scale(40.0, 40.0, DEFAULT_TIP_SIZE), 1.0);
        assert_eq!(end_scale(40.0, 40.0, DEFAULT_TIP_SIZE), 1.0);
    }

    #[test]
    fn short_stroke_pinch_is_symmetric_and_finite() {
        let total = 30.0;
        let start = combined_scale(0.0, total, 40.0, 40.0, DEFAULT_TIP_SIZE);
        let end = combined_scale(total, total, 40.0, 40.0, DEFAULT_TIP_SIZE);
        let mid = combined_scale(total * 0.5, total, 40.0, 40.0, DEFAULT_TIP_SIZE);
        assert!((start - end).abs() < 1e-6);
        assert!(mid > start && mid <= 1.0);
        for s in 0..=30 {
            let v = combined_scale(s as f64, total, 40.0, 40.0, DEFAULT_TIP_SIZE);
            assert!(v.is_finite() && (0.0..=1.0).contains(&v));
        }
    }
}
