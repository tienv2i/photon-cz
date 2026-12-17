//! Pure view-models, geometry, and hit-testing for interactive Levels & Curves tone graphs (`L4`, zero GUI).

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

/// Channel target edited in Levels & Curves dialogs and Properties panels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneChannel {
    #[default]
    Rgb,
    Red,
    Green,
    Blue,
}

impl ToneChannel {
    pub const ALL: [Self; 4] = [Self::Rgb, Self::Red, Self::Green, Self::Blue];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Rgb => "master",
            Self::Red => "red",
            Self::Green => "green",
            Self::Blue => "blue",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Rgb => "painter.adjust.channel.rgb",
            Self::Red => "painter.adjust.channel.red",
            Self::Green => "painter.adjust.channel.green",
            Self::Blue => "painter.adjust.channel.blue",
        }
    }

    pub const fn stroke_rgba(self, fallback: Rgba8) -> Rgba8 {
        match self {
            Self::Rgb => fallback,
            Self::Red => Rgba8::rgb(232, 78, 78),
            Self::Green => Rgba8::rgb(78, 206, 108),
            Self::Blue => Rgba8::rgb(82, 148, 245),
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "red" | "r" => Self::Red,
            "green" | "g" => Self::Green,
            "blue" | "b" => Self::Blue,
            _ => Self::Rgb,
        }
    }
}

/// Interactive handle on the Levels graph widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelsHandle {
    InputBlack,
    InputGamma,
    InputWhite,
    OutputBlack,
    OutputWhite,
}

/// Pure view-model for rendering and interacting with the Levels histogram + handles widget.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelsGraphSpec {
    pub channel: ToneChannel,
    pub histogram: Vec<u32>,
    pub in_black: f32,
    pub gamma: f32,
    pub in_white: f32,
    pub out_black: f32,
    pub out_white: f32,
    pub histogram_height: f32,
}

/// Pure view-model for rendering and interacting with the Curves spline/pencil graph widget.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvesGraphSpec {
    pub channel: ToneChannel,
    pub histogram: Vec<u32>,
    pub points: Vec<[f32; 2]>,
    pub lut: [u8; 256],
    pub pencil: bool,
    pub selected_idx: Option<usize>,
    pub grid_divisions: u8,
    pub graph_size: f32,
}

/// Maps midtone `gamma` (`0.1..=9.99`) onto the normalized visual handle position in `[in_black/255, in_white/255]`.
///
/// Mirrors Photoshop/PhotoCraft: `u_mid = 0.5^gamma`, so dragging left (`gamma > 1`) brightens midtones.
pub fn levels_gamma_pos_norm(in_black: f32, gamma: f32, in_white: f32) -> f32 {
    let lo = (in_black / 255.0).clamp(0.0, 253.0 / 255.0);
    let hi = (in_white / 255.0).clamp((lo + 2.0 / 255.0).min(1.0), 1.0);
    let g = gamma.clamp(0.1, 9.99);
    let u = 0.5f32.powf(g).clamp(0.02, 0.98);
    lo + u * (hi - lo)
}

/// Exact inverse of [`levels_gamma_pos_norm`]: converts normalized handle position to `gamma in 0.1..=9.99`.
pub fn levels_gamma_from_pos_norm(pos_norm: f32, in_black: f32, in_white: f32) -> f32 {
    let lo = (in_black / 255.0).clamp(0.0, 253.0 / 255.0);
    let hi = (in_white / 255.0).clamp((lo + 2.0 / 255.0).min(1.0), 1.0);
    let u = ((pos_norm - lo) / (hi - lo).max(1e-4)).clamp(0.001, 0.999);
    (u.ln() / 0.5f32.ln()).clamp(0.1, 9.99)
}

/// Picks the closest Input Levels handle (`InputBlack`, `InputGamma`, `InputWhite`) to `x_norm`.
pub fn hit_test_levels_input_handle(x_norm: f32, in_black: f32, gamma: f32, in_white: f32) -> LevelsHandle {
    let b = in_black / 255.0;
    let g = levels_gamma_pos_norm(in_black, gamma, in_white);
    let w = in_white / 255.0;
    let db = (x_norm - b).abs();
    let dg = (x_norm - g).abs();
    let dw = (x_norm - w).abs();
    if db <= dg && db <= dw {
        LevelsHandle::InputBlack
    } else if dw <= dg {
        LevelsHandle::InputWhite
    } else {
        LevelsHandle::InputGamma
    }
}

/// Picks the closest Output Levels handle (`OutputBlack` or `OutputWhite`) to `x_norm`.
pub fn hit_test_levels_output_handle(x_norm: f32, out_black: f32, out_white: f32) -> LevelsHandle {
    let db = (x_norm - out_black / 255.0).abs();
    let dw = (x_norm - out_white / 255.0).abs();
    if db <= dw { LevelsHandle::OutputBlack } else { LevelsHandle::OutputWhite }
}

/// Updates `(in_black, gamma, in_white)` after dragging `handle` to `x_norm` with safe clamping.
pub fn clamp_levels_input_drag(
    handle: LevelsHandle,
    x_norm: f32,
    in_black: f32,
    gamma: f32,
    in_white: f32,
) -> (f32, f32, f32) {
    let x = x_norm.clamp(0.0, 1.0);
    match handle {
        LevelsHandle::InputBlack => {
            let b = (x * 255.0).round().clamp(0.0, (in_white - 2.0).max(0.0));
            (b, gamma, in_white)
        }
        LevelsHandle::InputWhite => {
            let w = (x * 255.0).round().clamp((in_black + 2.0).min(255.0), 255.0);
            (in_black, gamma, w)
        }
        LevelsHandle::InputGamma => {
            let g = (levels_gamma_from_pos_norm(x, in_black, in_white) * 100.0).round() / 100.0;
            (in_black, g.clamp(0.1, 9.99), in_white)
        }
        LevelsHandle::OutputBlack | LevelsHandle::OutputWhite => (in_black, gamma, in_white),
    }
}

/// Returns the index of the nearest curve control point within `tol_norm` (Euclidean distance in `0..=1`).
pub fn hit_test_curve_point(points: &[[f32; 2]], x_norm: f32, y_norm: f32, tol_norm: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, p) in points.iter().enumerate() {
        let d = (p[0] - x_norm).hypot(p[1] - y_norm);
        if d <= tol_norm && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((i, d));
        }
    }
    best.map(|(i, _)| i)
}

/// Selects an existing control point within `tol_norm` or inserts a new sorted point at `(x_norm, y_norm)`.
pub fn insert_or_select_curve_point(
    points: &[[f32; 2]],
    x_norm: f32,
    y_norm: f32,
    tol_norm: f32,
) -> (Vec<[f32; 2]>, usize) {
    if let Some(idx) = hit_test_curve_point(points, x_norm, y_norm, tol_norm) {
        return (points.to_vec(), idx);
    }
    let x = x_norm.clamp(0.0, 1.0);
    let y = y_norm.clamp(0.0, 1.0);
    let mut out = points.to_vec();
    if let Some(existing) = out.iter().position(|p| (p[0] - x).abs() < 0.008) {
        out[existing][1] = y;
        return (out, existing);
    }
    out.push([x, y]);
    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let idx = out.iter().position(|p| (p[0] - x).abs() < 1e-5 && (p[1] - y).abs() < 1e-5).unwrap_or(0);
    (out, idx)
}

/// Moves control point `idx` to `(x_norm, y_norm)`, clamping between neighboring x-coordinates to stay ordered.
pub fn move_curve_point(points: &[[f32; 2]], idx: usize, x_norm: f32, y_norm: f32) -> (Vec<[f32; 2]>, usize) {
    let mut out = points.to_vec();
    if idx >= out.len() {
        return (out, 0);
    }
    let min_x = if idx == 0 { 0.0 } else { (out[idx - 1][0] + 0.008).min(1.0) };
    let max_x = if idx + 1 >= out.len() { 1.0 } else { (out[idx + 1][0] - 0.008).max(0.0) };
    out[idx] = [x_norm.clamp(min_x, max_x.max(min_x)), y_norm.clamp(0.0, 1.0)];
    (out, idx)
}

/// Removes control point `idx` when at least 2 points will remain; returns `None` if protected.
pub fn remove_curve_point(points: &[[f32; 2]], idx: usize) -> Option<Vec<[f32; 2]>> {
    if points.len() <= 2 || idx >= points.len() {
        return None;
    }
    let mut out = points.to_vec();
    out.remove(idx);
    Some(out)
}

/// Nudges control point `idx` by `(dx_levels, dy_levels)` in 8-bit level units (`0..=255`).
pub fn nudge_curve_point(points: &[[f32; 2]], idx: usize, dx_levels: i32, dy_levels: i32) -> (Vec<[f32; 2]>, usize) {
    let Some(&[x, y]) = points.get(idx) else {
        return (points.to_vec(), 0);
    };
    move_curve_point(points, idx, x + dx_levels as f32 / 255.0, y + dy_levels as f32 / 255.0)
}

/// Updates a freehand Pencil curve (64 evenly spaced bins) with a brush sample at `(x_norm, y_norm)`.
pub fn paint_pencil_curve(points: &[[f32; 2]], x_norm: f32, y_norm: f32) -> Vec<[f32; 2]> {
    const BINS: usize = 65;
    let mut grid: Vec<[f32; 2]> = if points.len() == BINS {
        points.to_vec()
    } else {
        // Resample existing points linearly onto 65 evenly spaced bins.
        let mut sorted = points.to_vec();
        sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
        (0..BINS)
            .map(|i| {
                let x = i as f32 / (BINS - 1) as f32;
                let y = sample_piecewise_linear(&sorted, x);
                [x, y]
            })
            .collect()
    };
    let bin = ((x_norm.clamp(0.0, 1.0) * (BINS - 1) as f32).round() as usize).min(BINS - 1);
    grid[bin][1] = y_norm.clamp(0.0, 1.0);
    grid
}

fn sample_piecewise_linear(sorted: &[[f32; 2]], x: f32) -> f32 {
    let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) else {
        return x;
    };
    if x <= first[0] {
        return first[1];
    }
    if x >= last[0] {
        return last[1];
    }
    let idx = sorted.partition_point(|p| p[0] <= x).saturating_sub(1).min(sorted.len() - 2);
    let p0 = sorted[idx];
    let p1 = sorted[idx + 1];
    let t = if p1[0] > p0[0] { (x - p0[0]) / (p1[0] - p0[0]) } else { 0.0 };
    (p0[1] + (p1[1] - p0[1]) * t).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_gamma_position_roundtrips_and_clamps_handles() {
        for g in [0.25, 0.7, 1.0, 1.5, 3.0] {
            let pos = levels_gamma_pos_norm(20.0, g, 230.0);
            let back = levels_gamma_from_pos_norm(pos, 20.0, 230.0);
            assert!((back - g).abs() < 1e-2, "roundtrip failed for g={g}: got {back}");
        }
        let (b, _, w) = clamp_levels_input_drag(LevelsHandle::InputBlack, 0.99, 0.0, 1.0, 100.0);
        assert!(b <= 98.0 && w == 100.0);
        let (b2, _, w2) = clamp_levels_input_drag(LevelsHandle::InputWhite, 0.01, 100.0, 1.0, 255.0);
        assert!(b2 == 100.0 && w2 >= 102.0);
    }

    #[test]
    fn curve_point_insert_move_nudge_and_remove_stay_sorted() {
        let base = vec![[0.0, 0.0], [1.0, 1.0]];
        let (pts, idx) = insert_or_select_curve_point(&base, 0.5, 0.7, 0.04);
        assert_eq!(pts.len(), 3);
        assert_eq!(idx, 1);

        let (moved, idx2) = move_curve_point(&pts, idx, 0.6, 0.8);
        assert_eq!(idx2, 1);
        assert!((moved[1][0] - 0.6).abs() < 1e-5 && (moved[1][1] - 0.8).abs() < 1e-5);

        let (nudged, _) = nudge_curve_point(&moved, 1, 10, -10);
        assert!(nudged[1][0] > moved[1][0] && nudged[1][1] < moved[1][1]);

        let removed = remove_curve_point(&nudged, 1);
        assert_eq!(removed.as_ref().map(Vec::len), Some(2));
        // Cannot remove below 2 points
        assert!(remove_curve_point(&base, 0).is_none());
    }

    #[test]
    fn pencil_curve_resamples_and_writes_target_bin() {
        let base = vec![[0.0, 0.0], [1.0, 1.0]];
        let next = paint_pencil_curve(&base, 0.5, 0.9);
        assert_eq!(next.len(), 65);
        assert!((next[32][1] - 0.9).abs() < 1e-5);
    }
}
