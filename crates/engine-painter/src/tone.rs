//! Per-channel Levels & Curves math, Auto Tone/Contrast/Color analysis, Eyedropper calibration,
//! and Built-in Curves Presets (`L2`, zero GUI).
//!
//! Ported from PhotoCraft (`crates/compose/src/adjust/tone.rs` & `crates/algo/src/tone/auto_levels.rs`).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::adjustments::map_masked_rgba;
use crate::geom::PixelSize;
use crate::selection::SelectionMask;
use crate::surface::{TILE_SIZE, TiledSurface};

/// Exponent of the shadow toe in [`levels_gamma`] (fitted to Photoshop/PhotoCraft 8-bit Levels).
const LEVELS_TOE_POWER: f32 = 2.2;

/// Single-channel Levels parameters (`in_black..in_white`, `gamma`, `out_black..out_white`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelsChannel {
    pub in_black: f32,
    pub gamma: f32,
    pub in_white: f32,
    pub out_black: f32,
    pub out_white: f32,
}

impl Default for LevelsChannel {
    fn default() -> Self {
        Self { in_black: 0.0, gamma: 1.0, in_white: 255.0, out_black: 0.0, out_white: 255.0 }
    }
}

impl LevelsChannel {
    pub fn clamped(self) -> Self {
        let lo = finite_clamp(self.in_black, 0.0, 253.0);
        let hi = finite_clamp(self.in_white, (lo + 2.0).min(255.0), 255.0);
        Self {
            in_black: lo,
            gamma: finite_clamp(self.gamma, 0.1, 9.99),
            in_white: hi,
            out_black: finite_clamp(self.out_black, 0.0, 255.0),
            out_white: finite_clamp(self.out_white, 0.0, 255.0),
        }
    }

    pub fn is_identity(self) -> bool {
        let c = self.clamped();
        c.in_black <= 0.01
            && (c.gamma - 1.0).abs() <= 1e-4
            && c.in_white >= 254.99
            && c.out_black <= 0.01
            && c.out_white >= 254.99
    }

    pub fn from_json(v: &Value) -> Self {
        let mut out = Self::default();
        if let Some(x) = json_f32(v, "in_black").or_else(|| json_f32(v, "black_in")) {
            out.in_black = x;
        }
        if let Some(x) = json_f32(v, "gamma") {
            out.gamma = x;
        }
        if let Some(x) = json_f32(v, "in_white").or_else(|| json_f32(v, "white_in")) {
            out.in_white = x;
        }
        if let Some(x) = json_f32(v, "out_black").or_else(|| json_f32(v, "black_out")) {
            out.out_black = x;
        }
        if let Some(x) = json_f32(v, "out_white").or_else(|| json_f32(v, "white_out")) {
            out.out_white = x;
        }
        out.clamped()
    }

    pub fn to_json(self) -> Value {
        let c = self.clamped();
        json!({
            "in_black": c.in_black,
            "gamma": c.gamma,
            "in_white": c.in_white,
            "out_black": c.out_black,
            "out_white": c.out_white,
        })
    }
}

/// Per-channel Levels adjustment (`master` composite + independent `red`, `green`, `blue`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelsParams {
    pub master: LevelsChannel,
    pub red: LevelsChannel,
    pub green: LevelsChannel,
    pub blue: LevelsChannel,
}

impl LevelsParams {
    /// Parses either flat legacy (`black_in`, `gamma`, `white_in`, `black_out`, `white_out`)
    /// or per-channel (`master`, `red`/`r`, `green`/`g`, `blue`/`b`) JSON payloads.
    pub fn from_json(v: &Value) -> Self {
        let master = v.get("master").map_or_else(|| LevelsChannel::from_json(v), LevelsChannel::from_json);
        let red = v.get("red").or_else(|| v.get("r")).map_or_else(LevelsChannel::default, LevelsChannel::from_json);
        let green = v.get("green").or_else(|| v.get("g")).map_or_else(LevelsChannel::default, LevelsChannel::from_json);
        let blue = v.get("blue").or_else(|| v.get("b")).map_or_else(LevelsChannel::default, LevelsChannel::from_json);
        Self { master, red, green, blue }
    }

    pub fn to_json(self) -> Value {
        let m = self.master.clamped();
        json!({
            "black_in": m.in_black,
            "gamma": m.gamma,
            "white_in": m.in_white,
            "black_out": m.out_black,
            "white_out": m.out_white,
            "master": m.to_json(),
            "red": self.red.to_json(),
            "green": self.green.to_json(),
            "blue": self.blue.to_json(),
        })
    }

    /// Compiles into 3 composed 8-bit LUTs `[R, G, B]` (channel record first, then master).
    pub fn compile_rgb_luts(self) -> [[u8; 256]; 3] {
        let m_lut = levels_channel_lut(self.master);
        let ch_luts = [levels_channel_lut(self.red), levels_channel_lut(self.green), levels_channel_lut(self.blue)];
        compose_channel_and_master_luts(&ch_luts, &m_lut)
    }
}

/// Levels midtone gamma `g` on `u in 0..=1`, with Photoshop/PhotoCraft shadow toe (`LEVELS_TOE_POWER = 2.2`)
/// for `g > 1.0` where `u^(1/g)` has infinite slope at 0.
pub fn levels_gamma(u: f32, g: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    let g = g.max(0.01);
    let c = 1.0 / g;
    if g <= 1.0 {
        return u.powf(c);
    }
    let (a, q) = (2f32.powf(g), LEVELS_TOE_POWER);
    let u1 = ((1.0 - c / q) / (a * (1.0 - 1.0 / q))).powf(1.0 / (1.0 - c));
    if u >= u1 || u1 <= 0.0 {
        return u.powf(c);
    }
    let b = (a * u1 - u1.powf(c)) / u1.powf(q);
    if !b.is_finite() {
        return u.powf(c);
    }
    (a * u - b * u.powf(q)).clamp(0.0, 1.0)
}

/// Evaluates a single [`LevelsChannel`] into a 256-entry 8-bit LUT using 3-step whole-level rounding
/// (`levels_q` from PhotoCraft `compose/src/adjust/tone.rs`).
pub fn levels_channel_lut(ch: LevelsChannel) -> [u8; 256] {
    let c = ch.clamped();
    let in_b = c.in_black / 255.0;
    let in_w = c.in_white / 255.0;
    let out_b = c.out_black / 255.0;
    let out_w = c.out_white / 255.0;
    let range = (in_w - in_b).max(1e-6);
    let q = 255.0f32;
    let whole = |x: f32| (x * q + 0.5).floor() / q;

    let mut lut = [0u8; 256];
    for (idx, slot) in lut.iter_mut().enumerate() {
        let v = idx as f32 / q;
        let u = (((v - in_b) / range).clamp(0.0, 1.0) * q + 0.5 + 1e-3).floor() / q;
        let t = whole(levels_gamma(u, c.gamma));
        let out = whole(out_b + t * (out_w - out_b));
        *slot = (out * q).round().clamp(0.0, 255.0) as u8;
    }
    lut
}

/// Single-channel Curves specification (`points` in `0..=1`, plus `pencil` freehand mode).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CurvesChannel {
    pub points: Vec<[f32; 2]>,
    pub pencil: bool,
}

impl Default for CurvesChannel {
    fn default() -> Self {
        Self { points: vec![[0.0, 0.0], [1.0, 1.0]], pencil: false }
    }
}

impl CurvesChannel {
    pub fn normalized(&self) -> Self {
        let mut pts: Vec<[f32; 2]> = self
            .points
            .iter()
            .copied()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
            .collect();
        pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
        pts.dedup_by(|b, a| (b[0] - a[0]).abs() < 1e-5);
        if pts.len() < 2 {
            pts = vec![[0.0, 0.0], [1.0, 1.0]];
        }
        Self { points: pts, pencil: self.pencil }
    }

    pub fn is_identity(&self) -> bool {
        let n = self.normalized();
        !n.pencil
            && n.points.len() == 2
            && (n.points[0][0] - 0.0).abs() <= 1e-4
            && (n.points[0][1] - 0.0).abs() <= 1e-4
            && (n.points[1][0] - 1.0).abs() <= 1e-4
            && (n.points[1][1] - 1.0).abs() <= 1e-4
    }

    pub fn lut(&self) -> [u8; 256] {
        if self.pencil { build_pencil_curve_lut(&self.points) } else { build_natural_curve_lut(&self.points) }
    }

    pub fn from_json(v: &Value) -> Self {
        let mut out = Self::default();
        if let Some(arr) = v.get("points").and_then(Value::as_array) {
            let pts = parse_curve_points(arr);
            if pts.len() >= 2 {
                out.points = pts;
            }
        } else if let Some(arr) = v.as_array() {
            let pts = parse_curve_points(arr);
            if pts.len() >= 2 {
                out.points = pts;
            }
        }
        if let Some(pencil) = v.get("pencil").and_then(Value::as_bool) {
            out.pencil = pencil;
        }
        out.normalized()
    }

    pub fn to_json(&self) -> Value {
        let n = self.normalized();
        json!({ "points": n.points, "pencil": n.pencil })
    }
}

/// Per-channel Curves adjustment (`master` + `red`, `green`, `blue`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CurvesParams {
    pub master: CurvesChannel,
    pub red: CurvesChannel,
    pub green: CurvesChannel,
    pub blue: CurvesChannel,
}

impl CurvesParams {
    pub fn from_json(v: &Value) -> Self {
        let master = v.get("master").map_or_else(|| CurvesChannel::from_json(v), CurvesChannel::from_json);
        let red = v.get("red").or_else(|| v.get("r")).map_or_else(CurvesChannel::default, CurvesChannel::from_json);
        let green = v.get("green").or_else(|| v.get("g")).map_or_else(CurvesChannel::default, CurvesChannel::from_json);
        let blue = v.get("blue").or_else(|| v.get("b")).map_or_else(CurvesChannel::default, CurvesChannel::from_json);
        Self { master, red, green, blue }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "points": self.master.points,
            "pencil": self.master.pencil,
            "master": self.master.to_json(),
            "red": self.red.to_json(),
            "green": self.green.to_json(),
            "blue": self.blue.to_json(),
        })
    }

    /// Compiles into 3 composed 8-bit LUTs `[R, G, B]` (channel record first, then master).
    pub fn compile_rgb_luts(&self) -> [[u8; 256]; 3] {
        let m_lut = self.master.lut();
        let ch_luts = [self.red.lut(), self.green.lut(), self.blue.lut()];
        compose_channel_and_master_luts(&ch_luts, &m_lut)
    }
}

/// Evaluates sorted control points via a Photoshop/PhotoCraft natural cubic spline (`curve_lut`),
/// constant outside the first/last point and clamped to `0..=255`.
pub fn build_natural_curve_lut(points: &[[f32; 2]]) -> [u8; 256] {
    let mut pts: Vec<(f64, f64)> = points
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .map(|p| (f64::from(p[0].clamp(0.0, 1.0)), f64::from(p[1].clamp(0.0, 1.0))))
        .collect();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    pts.dedup_by(|b, a| (b.0 - a.0).abs() < 1e-6);

    let mut lut = [0u8; 256];
    if pts.len() < 2 {
        for (k, slot) in lut.iter_mut().enumerate() {
            *slot = k as u8;
        }
        return lut;
    }

    let n = pts.len();
    let mut m2 = vec![0.0f64; n];
    if n > 2 {
        let mut c = vec![0.0f64; n];
        let mut d = vec![0.0f64; n];
        for i in 1..n - 1 {
            let h0 = (pts[i].0 - pts[i - 1].0).max(1e-6);
            let h1 = (pts[i + 1].0 - pts[i].0).max(1e-6);
            let a = h0 / 6.0;
            let b = (h0 + h1) / 3.0;
            let cc = h1 / 6.0;
            let r = (pts[i + 1].1 - pts[i].1) / h1 - (pts[i].1 - pts[i - 1].1) / h0;
            let denom = (b - a * c[i - 1]).max(1e-12);
            c[i] = cc / denom;
            d[i] = (r - a * d[i - 1]) / denom;
        }
        for i in (1..n - 1).rev() {
            m2[i] = d[i] - c[i] * m2[i + 1];
        }
    }

    for (k, slot) in lut.iter_mut().enumerate() {
        let xv = k as f64 / 255.0;
        let y = if xv <= pts[0].0 {
            pts[0].1
        } else if xv >= pts[n - 1].0 {
            pts[n - 1].1
        } else {
            let seg = pts.partition_point(|p| p.0 <= xv).saturating_sub(1).min(n - 2);
            let (x0, y0) = pts[seg];
            let (x1, y1) = pts[seg + 1];
            let h = (x1 - x0).max(1e-6);
            let a = (x1 - xv) / h;
            let b = (xv - x0) / h;
            a * y0 + b * y1 + ((a * a * a - a) * m2[seg] + (b * b * b - b) * m2[seg + 1]) * h * h / 6.0
        };
        *slot = (y.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    lut
}

/// Evaluates a freehand Pencil curve as piecewise-linear segments between sorted points (`curve_map_lut`).
pub fn build_pencil_curve_lut(points: &[[f32; 2]]) -> [u8; 256] {
    let mut pts: Vec<[f32; 2]> = points
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
        .collect();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    pts.dedup_by(|b, a| (b[0] - a[0]).abs() < 1e-6);

    let mut lut = [0u8; 256];
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else {
        for (k, slot) in lut.iter_mut().enumerate() {
            *slot = k as u8;
        }
        return lut;
    };
    let mut seg = 0usize;
    for (k, slot) in lut.iter_mut().enumerate() {
        let xv = k as f32 / 255.0;
        let y = if xv <= first[0] {
            first[1]
        } else if xv >= last[0] {
            last[1]
        } else {
            while pts.get(seg + 1).is_some_and(|p| p[0] < xv) {
                seg += 1;
            }
            let p0 = pts[seg];
            let p1 = pts.get(seg + 1).copied().unwrap_or(last);
            let t = if p1[0] > p0[0] { (xv - p0[0]) / (p1[0] - p0[0]) } else { 0.0 };
            p0[1] + (p1[1] - p0[1]) * t
        };
        *slot = (y.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    lut
}

/// Smooths a Pencil curve with 3 passes of 3-tap box smoothing on interior points.
pub fn smooth_pencil_curve(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut pts = CurvesChannel { points: points.to_vec(), pencil: true }.normalized().points;
    if pts.len() < 3 {
        return pts;
    }
    for _ in 0..3 {
        let prev = pts.clone();
        for i in 1..pts.len() - 1 {
            pts[i][1] = ((prev[i - 1][1] + prev[i][1] * 2.0 + prev[i + 1][1]) * 0.25).clamp(0.0, 1.0);
        }
    }
    pts
}

/// Mode for automatic Levels / Curves tone analysis (`photocraft/crates/algo/src/tone/auto_levels.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoLevelsKind {
    /// Per-channel independent 0.1% clip stretch (Auto Tone).
    Tone,
    /// Shared luminance-preserving 0.1% clip stretch across R/G/B (Auto Contrast).
    Contrast,
    /// Per-channel 0.1% clip + midtone gamma neutralization (Auto Color).
    Color,
}

/// Computes automatic [`LevelsParams`] by clipping 0.1% at both histogram tails (skipping transparent pixels).
pub fn auto_levels_analyze(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    kind: AutoLevelsKind,
) -> LevelsParams {
    let hist = sample_rgb_histograms(surf, size, mask);
    let (r_lo, r_hi) = clip_points(&hist[0]);
    let (g_lo, g_hi) = clip_points(&hist[1]);
    let (b_lo, b_hi) = clip_points(&hist[2]);
    match kind {
        AutoLevelsKind::Tone => LevelsParams {
            master: LevelsChannel::default(),
            red: LevelsChannel { in_black: r_lo, in_white: r_hi, ..LevelsChannel::default() }.clamped(),
            green: LevelsChannel { in_black: g_lo, in_white: g_hi, ..LevelsChannel::default() }.clamped(),
            blue: LevelsChannel { in_black: b_lo, in_white: b_hi, ..LevelsChannel::default() }.clamped(),
        },
        AutoLevelsKind::Contrast => {
            let mut combined = [0u64; 256];
            for i in 0..256 {
                combined[i] = hist[0][i] + hist[1][i] + hist[2][i];
            }
            let (lo, hi) = clip_points(&combined);
            LevelsParams {
                master: LevelsChannel { in_black: lo, in_white: hi, ..LevelsChannel::default() }.clamped(),
                ..LevelsParams::default()
            }
        }
        AutoLevelsKind::Color => {
            let r_med = median_bin(&hist[0]);
            let g_med = median_bin(&hist[1]);
            let b_med = median_bin(&hist[2]);
            let target = (r_med + g_med + b_med) / 3.0;
            let gamma_for = |lo: f32, hi: f32, med: f32| -> f32 {
                let u = ((med - lo) / (hi - lo).max(2.0)).clamp(0.05, 0.95);
                let tgt = ((target - lo) / (hi - lo).max(2.0)).clamp(0.05, 0.95);
                (u.ln() / tgt.ln()).clamp(0.25, 4.0)
            };
            LevelsParams {
                master: LevelsChannel::default(),
                red: LevelsChannel {
                    in_black: r_lo,
                    gamma: gamma_for(r_lo, r_hi, r_med),
                    in_white: r_hi,
                    ..LevelsChannel::default()
                }
                .clamped(),
                green: LevelsChannel {
                    in_black: g_lo,
                    gamma: gamma_for(g_lo, g_hi, g_med),
                    in_white: g_hi,
                    ..LevelsChannel::default()
                }
                .clamped(),
                blue: LevelsChannel {
                    in_black: b_lo,
                    gamma: gamma_for(b_lo, b_hi, b_med),
                    in_white: b_hi,
                    ..LevelsChannel::default()
                }
                .clamped(),
            }
        }
    }
}

/// Eyedropper role for Levels & Curves dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToneEyedropper {
    Black,
    Gray,
    White,
}

/// Updates [`LevelsParams`] from an eyedropper sample `[r, g, b]` (`0..=255`).
pub fn apply_levels_eyedropper(params: &mut LevelsParams, kind: ToneEyedropper, sample: [u8; 3]) {
    let [r, g, b] = sample.map(f32::from);
    match kind {
        ToneEyedropper::Black => {
            params.red.in_black = r.clamp(0.0, (params.red.in_white - 2.0).max(0.0));
            params.green.in_black = g.clamp(0.0, (params.green.in_white - 2.0).max(0.0));
            params.blue.in_black = b.clamp(0.0, (params.blue.in_white - 2.0).max(0.0));
        }
        ToneEyedropper::White => {
            params.red.in_white = r.clamp((params.red.in_black + 2.0).min(255.0), 255.0);
            params.green.in_white = g.clamp((params.green.in_black + 2.0).min(255.0), 255.0);
            params.blue.in_white = b.clamp((params.blue.in_black + 2.0).min(255.0), 255.0);
        }
        ToneEyedropper::Gray => {
            let avg = ((r + g + b) / 3.0).clamp(1.0, 254.0);
            let target = avg / 255.0;
            for (ch, val) in [(&mut params.red, r), (&mut params.green, g), (&mut params.blue, b)] {
                let u = ((val - ch.in_black) / (ch.in_white - ch.in_black).max(2.0)).clamp(0.02, 0.98);
                ch.gamma = (u.ln() / target.clamp(0.02, 0.98).ln()).clamp(0.1, 9.99);
            }
        }
    }
}

/// Updates [`CurvesParams`] from an eyedropper sample `[r, g, b]` (`0..=255`).
pub fn apply_curves_eyedropper(params: &mut CurvesParams, kind: ToneEyedropper, sample: [u8; 3]) {
    let [r, g, b] = sample.map(|v| f32::from(v) / 255.0);
    let avg = ((r + g + b) / 3.0).clamp(0.02, 0.98);
    for (ch, val) in [(&mut params.red, r), (&mut params.green, g), (&mut params.blue, b)] {
        ch.pencil = false;
        let mut pts = ch.normalized().points;
        match kind {
            ToneEyedropper::Black => {
                if let Some(first) = pts.first_mut() {
                    *first = [val.clamp(0.0, 0.98), 0.0];
                }
            }
            ToneEyedropper::White => {
                if let Some(last) = pts.last_mut() {
                    *last = [val.clamp(0.02, 1.0), 1.0];
                }
            }
            ToneEyedropper::Gray => {
                let x = val.clamp(0.02, 0.98);
                if let Some(existing) = pts.iter_mut().find(|p| (p[0] - x).abs() < 0.02) {
                    existing[1] = avg;
                } else {
                    pts.push([x, avg]);
                }
            }
        }
        ch.points = pts;
        *ch = ch.normalized();
    }
}

/// Built-in Curves preset entry.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltinCurvePreset {
    pub id: &'static str,
    pub label_key: &'static str,
    pub params: CurvesParams,
}

/// Returns the built-in Curves presets (PhotoCraft / Photoshop standard set).
pub fn builtin_curve_presets() -> Vec<BuiltinCurvePreset> {
    let master = |pts: &[[f32; 2]]| CurvesParams {
        master: CurvesChannel { points: pts.to_vec(), pencil: false },
        ..CurvesParams::default()
    };
    vec![
        BuiltinCurvePreset {
            id: "default",
            label_key: "painter.curves.preset.default",
            params: CurvesParams::default(),
        },
        BuiltinCurvePreset {
            id: "darker",
            label_key: "painter.curves.preset.darker",
            params: master(&[[0.0, 0.0], [0.5, 0.42], [1.0, 1.0]]),
        },
        BuiltinCurvePreset {
            id: "lighter",
            label_key: "painter.curves.preset.lighter",
            params: master(&[[0.0, 0.0], [0.5, 0.58], [1.0, 1.0]]),
        },
        BuiltinCurvePreset {
            id: "linear_contrast",
            label_key: "painter.curves.preset.linear_contrast",
            params: master(&[[0.0, 0.0], [0.25, 0.21], [0.75, 0.79], [1.0, 1.0]]),
        },
        BuiltinCurvePreset {
            id: "medium_contrast",
            label_key: "painter.curves.preset.medium_contrast",
            params: master(&[[0.0, 0.0], [0.25, 0.19], [0.75, 0.81], [1.0, 1.0]]),
        },
        BuiltinCurvePreset {
            id: "strong_contrast",
            label_key: "painter.curves.preset.strong_contrast",
            params: master(&[[0.0, 0.0], [0.25, 0.14], [0.75, 0.86], [1.0, 1.0]]),
        },
        BuiltinCurvePreset {
            id: "cross_process",
            label_key: "painter.curves.preset.cross_process",
            params: CurvesParams {
                master: CurvesChannel::default(),
                red: CurvesChannel { points: vec![[0.0, 0.0], [0.25, 0.18], [0.75, 0.85], [1.0, 1.0]], pencil: false },
                green: CurvesChannel {
                    points: vec![[0.0, 0.0], [0.25, 0.28], [0.75, 0.78], [1.0, 1.0]],
                    pencil: false,
                },
                blue: CurvesChannel { points: vec![[0.0, 0.12], [0.5, 0.5], [1.0, 0.88]], pencil: false },
            },
        },
        BuiltinCurvePreset {
            id: "negative",
            label_key: "painter.curves.preset.negative",
            params: master(&[[0.0, 1.0], [1.0, 0.0]]),
        },
    ]
}

/// Applies per-channel `[R, G, B]` LUTs across a [`TiledSurface`] respecting `mask` & alpha.
pub fn apply_rgb_luts_surface(
    surf: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    luts: &[[u8; 256]; 3],
) -> TiledSurface {
    map_masked_rgba(surf, size, mask, |px| {
        [luts[0][px[0] as usize], luts[1][px[1] as usize], luts[2][px[2] as usize], px[3]]
    })
}

fn compose_channel_and_master_luts(ch: &[[u8; 256]; 3], master: &[u8; 256]) -> [[u8; 256]; 3] {
    let mut out = [[0u8; 256]; 3];
    for c in 0..3 {
        for i in 0..256 {
            out[c][i] = master[ch[c][i] as usize];
        }
    }
    out
}

fn sample_rgb_histograms(surf: &TiledSurface, size: PixelSize, mask: Option<&SelectionMask>) -> [[u64; 256]; 3] {
    let mut hist = [[0u64; 256]; 3];
    if surf.is_empty() || size.width == 0 || size.height == 0 {
        return hist;
    }
    let side = TILE_SIZE as i32;
    let w = size.width as i32;
    let h = size.height as i32;
    let mask_bounds = mask.and_then(SelectionMask::bounds);
    for (&(tx, ty), tile) in surf.tiles() {
        let mut x0 = (tx * side).max(0);
        let mut y0 = (ty * side).max(0);
        let mut x1 = ((tx + 1) * side).min(w);
        let mut y1 = ((ty + 1) * side).min(h);
        if let Some(mb) = mask_bounds {
            x0 = x0.max(mb.x0);
            y0 = y0.max(mb.y0);
            x1 = x1.min(mb.x1);
            y1 = y1.min(mb.y1);
        }
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let mask_tile = mask.and_then(|m| m.tiles.get(&(tx, ty)));
        if mask.is_some() && mask_tile.is_none() {
            continue;
        }
        let lx0 = (x0 - tx * side) as usize;
        let lx1 = (x1 - tx * side) as usize;
        let ly0 = (y0 - ty * side) as usize;
        let ly1 = (y1 - ty * side) as usize;
        for ly in ly0..ly1 {
            let row = ly * TILE_SIZE;
            for lx in lx0..lx1 {
                if mask_tile.is_some_and(|mt| mt[row + lx] < 128) {
                    continue;
                }
                let off = (row + lx) * 4;
                if tile[off + 3] == 0 {
                    continue;
                }
                hist[0][tile[off] as usize] += 1;
                hist[1][tile[off + 1] as usize] += 1;
                hist[2][tile[off + 2] as usize] += 1;
            }
        }
    }
    hist
}

fn clip_points(hist: &[u64; 256]) -> (f32, f32) {
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return (0.0, 255.0);
    }
    let cut = (total as f64 * 0.001) as u64;
    let mut acc = 0u64;
    let mut lo = 0usize;
    for (i, &c) in hist.iter().enumerate() {
        acc += c;
        if acc > cut {
            lo = i;
            break;
        }
    }
    let mut acc = 0u64;
    let mut hi = 255usize;
    for (i, &c) in hist.iter().enumerate().rev() {
        acc += c;
        if acc > cut {
            hi = i;
            break;
        }
    }
    if hi <= lo + 1 { (0.0, 255.0) } else { (lo as f32, hi as f32) }
}

fn median_bin(hist: &[u64; 256]) -> f32 {
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return 128.0;
    }
    let half = total / 2;
    let mut acc = 0u64;
    for (i, &c) in hist.iter().enumerate() {
        acc += c;
        if acc >= half {
            return i as f32;
        }
    }
    128.0
}

fn parse_curve_points(arr: &[Value]) -> Vec<[f32; 2]> {
    arr.iter()
        .filter_map(|item| {
            let pair = item.as_array()?;
            let x = pair.first()?.as_f64()? as f32;
            let y = pair.get(1)?.as_f64()? as f32;
            (x.is_finite() && y.is_finite()).then_some([x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)])
        })
        .collect()
}

fn json_f32(v: &Value, key: &str) -> Option<f32> {
    v.get(key)
        .and_then(|val| val.as_f64().or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
        .map(|x| x as f32)
}

fn finite_clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() { lo } else { v.clamp(lo, hi) }
}

#[cfg(test)]
#[path = "tone_tests.rs"]
mod tests;
