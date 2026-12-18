//! Interactive CPU brush, eraser, flood-fill, and eyedropper engine (`L2`, zero GUI).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::brush_material::Material;
use crate::channels::ChannelWriteMask;
use crate::color::BlendMode;
use crate::compose::{composite_u8, sample_document_pixel};
use crate::doc::PainterDocument;
use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;
use crate::stabilizer::{
    DEFAULT_STABILIZER_DELAY, DEFAULT_STABILIZER_DISTANCE, MAX_STABILIZER_DELAY, MAX_STABILIZER_DISTANCE,
    MIN_STABILIZER_DISTANCE, StabilizerMode, StrokeStabilizer,
};
use crate::surface::{TILE_BYTES, TILE_SIZE, TiledSurface};
use crate::symmetry::{SymmetryMode, transform_dab};
use crate::tools::PainterTool;

pub(crate) const COV_TILE: i32 = 64;
const COV_LEN: usize = (COV_TILE * COV_TILE) as usize;
const SUBPIXEL: [f32; 4] = [-0.375, -0.125, 0.125, 0.375];
pub const DEFAULT_BRUSH_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Single pointer/stylus input sample in document pixel coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StrokePoint {
    pub x: f64,
    pub y: f64,
    #[serde(default = "default_pressure")]
    pub pressure: f32,
    #[serde(default)]
    pub pressure_present: bool,
    /// Normalized stylus X tilt in `-1.0..=1.0` (`0.0` = upright).
    #[serde(default)]
    pub tilt_x: f32,
    /// Normalized stylus Y tilt in `-1.0..=1.0` (`0.0` = upright).
    #[serde(default)]
    pub tilt_y: f32,
}

fn default_pressure() -> f32 {
    1.0
}

impl StrokePoint {
    pub fn from_mouse(x: f64, y: f64) -> Self {
        Self { x, y, pressure: 1.0, pressure_present: false, tilt_x: 0.0, tilt_y: 0.0 }
    }

    pub fn from_stylus(x: f64, y: f64, pressure: f32, tilt_x: f32, tilt_y: f32) -> Self {
        Self {
            x,
            y,
            pressure: pressure.clamp(0.0, 1.0),
            pressure_present: true,
            tilt_x: tilt_x.clamp(-1.0, 1.0),
            tilt_y: tilt_y.clamp(-1.0, 1.0),
        }
    }
}

/// Evaluates the Krita-style stylus pressure response curve (`gamma < 1` = Soft, `1` = Linear, `> 1` = Firm).
pub fn eval_pressure_curve(raw_pressure: f32, gamma: f32) -> f32 {
    let p = if raw_pressure.is_finite() { raw_pressure.clamp(0.0, 1.0) } else { 1.0 };
    let g = if gamma.is_finite() { gamma.clamp(0.25, 4.0) } else { 1.0 };
    p.powf(g).clamp(0.0, 1.0)
}

/// Procedural brush tip geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrushTipShape {
    #[default]
    Round,
    Square,
    SoftStar,
    Chalk,
}

impl BrushTipShape {
    pub const ALL: [Self; 4] = [Self::Round, Self::Square, Self::SoftStar, Self::Chalk];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Square => "square",
            Self::SoftStar => "soft_star",
            Self::Chalk => "chalk",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "round" => Some(Self::Round),
            "square" => Some(Self::Square),
            "soft_star" | "star" => Some(Self::SoftStar),
            "chalk" => Some(Self::Chalk),
            _ => None,
        }
    }
}

/// Brush stroke blend mode (includes `Behind` and `Clear` painting modes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrushBlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    SoftLight,
    Behind,
    Clear,
}

impl BrushBlendMode {
    pub const ALL: [Self; 9] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::SoftLight,
        Self::Behind,
        Self::Clear,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
            Self::Overlay => "overlay",
            Self::Darken => "darken",
            Self::Lighten => "lighten",
            Self::SoftLight => "soft_light",
            Self::Behind => "behind",
            Self::Clear => "clear",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "multiply" => Some(Self::Multiply),
            "screen" => Some(Self::Screen),
            "overlay" => Some(Self::Overlay),
            "darken" => Some(Self::Darken),
            "lighten" => Some(Self::Lighten),
            "soft_light" | "softlight" => Some(Self::SoftLight),
            "behind" => Some(Self::Behind),
            "clear" => Some(Self::Clear),
            _ => None,
        }
    }

    pub(crate) const fn to_layer_blend(self) -> BlendMode {
        match self {
            Self::Normal | Self::Behind | Self::Clear => BlendMode::Normal,
            Self::Multiply => BlendMode::Multiply,
            Self::Screen => BlendMode::Screen,
            Self::Overlay => BlendMode::Overlay,
            Self::Darken => BlendMode::Darken,
            Self::Lighten => BlendMode::Lighten,
            Self::SoftLight => BlendMode::SoftLight,
        }
    }
}

/// Normalized brush/eraser configuration (`opacity`/`flow`/`hardness` in `0.0..=1.0`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushParams {
    pub size: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub flow: f32,
    pub spacing: f32,
    pub color: Rgba8,
    pub erase: bool,
    #[serde(default)]
    pub tip_shape: BrushTipShape,
    #[serde(default)]
    pub blend_mode: BrushBlendMode,
    #[serde(default)]
    pub angle_deg: f32,
    #[serde(default = "default_roundness")]
    pub roundness: f32,
    #[serde(default)]
    pub scatter: f32,
    #[serde(default = "default_scatter_count")]
    pub scatter_count: u8,
    #[serde(default)]
    pub size_jitter: f32,
    #[serde(default)]
    pub opacity_jitter: f32,
    #[serde(default)]
    pub angle_jitter: f32,
    #[serde(default)]
    pub roundness_jitter: f32,
    #[serde(default)]
    pub follow_direction: bool,
    #[serde(default)]
    pub hue_jitter: f32,
    #[serde(default)]
    pub fg_bg_jitter: f32,
    #[serde(default = "default_bg_color")]
    pub bg_color: Rgba8,
    #[serde(default)]
    pub stabilizer_mode: StabilizerMode,
    #[serde(default)]
    pub smoothing: f32,
    #[serde(default = "default_stabilizer_distance")]
    pub stabilizer_distance: f32,
    #[serde(default = "default_stabilizer_delay")]
    pub stabilizer_delay: f32,
    #[serde(default = "default_catch_up")]
    pub catch_up: bool,
    #[serde(default)]
    pub taper_start: f32,
    #[serde(default)]
    pub taper_end: f32,
    #[serde(default = "default_taper_tip_size")]
    pub taper_tip_size: f32,
    #[serde(default)]
    pub taper_opacity: bool,
    #[serde(default = "default_pressure_gamma")]
    pub pressure_curve_gamma: f32,
    #[serde(default = "default_true_flag")]
    pub pressure_size: bool,
    #[serde(default)]
    pub pressure_opacity: bool,
    #[serde(default = "default_true_flag")]
    pub tilt_angle: bool,
    /// Krita-style Color Smudge / Wet Mixing length (`0.0..=100.0`; `0.0` disables smudge).
    #[serde(default)]
    pub smudge_length: f32,
    /// Krita-style foreground color mix rate during smudge (`0.0..=100.0`; `0.0` = pure blender).
    #[serde(default = "default_smudge_color_rate")]
    pub smudge_color_rate: f32,
    #[serde(default = "default_seed")]
    pub seed: u64,
}

fn default_roundness() -> f32 {
    1.0
}

fn default_scatter_count() -> u8 {
    1
}

fn default_bg_color() -> Rgba8 {
    Rgba8::rgb(255, 255, 255)
}

fn default_catch_up() -> bool {
    true
}

fn default_true_flag() -> bool {
    true
}

fn default_pressure_gamma() -> f32 {
    1.0
}

fn default_smudge_color_rate() -> f32 {
    50.0
}

fn default_stabilizer_distance() -> f32 {
    DEFAULT_STABILIZER_DISTANCE
}

fn default_stabilizer_delay() -> f32 {
    DEFAULT_STABILIZER_DELAY
}

fn default_taper_tip_size() -> f32 {
    crate::taper::DEFAULT_TIP_SIZE
}

fn clamp_taper(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, crate::taper::MAX_TAPER_PX) } else { fallback }
}

fn default_seed() -> u64 {
    DEFAULT_BRUSH_SEED
}

impl Default for BrushParams {
    fn default() -> Self {
        Self {
            size: 24.0,
            hardness: 0.8,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.05,
            color: Rgba8::rgb(0, 0, 0),
            erase: false,
            tip_shape: BrushTipShape::Round,
            blend_mode: BrushBlendMode::Normal,
            angle_deg: 0.0,
            roundness: 1.0,
            scatter: 0.0,
            scatter_count: 1,
            size_jitter: 0.0,
            opacity_jitter: 0.0,
            angle_jitter: 0.0,
            roundness_jitter: 0.0,
            follow_direction: false,
            hue_jitter: 0.0,
            fg_bg_jitter: 0.0,
            bg_color: Rgba8::rgb(255, 255, 255),
            stabilizer_mode: StabilizerMode::Basic,
            smoothing: 0.0,
            stabilizer_distance: DEFAULT_STABILIZER_DISTANCE,
            stabilizer_delay: DEFAULT_STABILIZER_DELAY,
            catch_up: true,
            taper_start: 0.0,
            taper_end: 0.0,
            taper_tip_size: crate::taper::DEFAULT_TIP_SIZE,
            taper_opacity: false,
            pressure_curve_gamma: 1.0,
            pressure_size: true,
            pressure_opacity: false,
            tilt_angle: true,
            smudge_length: 0.0,
            smudge_color_rate: 50.0,
            seed: DEFAULT_BRUSH_SEED,
        }
    }
}

impl BrushParams {
    pub fn clamped(self) -> Self {
        Self {
            size: if self.size.is_finite() { self.size.clamp(1.0, 1000.0) } else { 24.0 },
            hardness: if self.hardness.is_finite() { self.hardness.clamp(0.0, 1.0) } else { 0.8 },
            opacity: if self.opacity.is_finite() { self.opacity.clamp(0.0, 1.0) } else { 1.0 },
            flow: if self.flow.is_finite() { self.flow.clamp(0.01, 1.0) } else { 1.0 },
            spacing: if self.spacing.is_finite() { self.spacing.clamp(0.01, 5.0) } else { 0.05 },
            color: self.color,
            erase: self.erase,
            tip_shape: self.tip_shape,
            blend_mode: self.blend_mode,
            angle_deg: if self.angle_deg.is_finite() { crate::doc::normalize_deg(self.angle_deg) } else { 0.0 },
            roundness: if self.roundness.is_finite() { self.roundness.clamp(0.1, 1.0) } else { 1.0 },
            scatter: if self.scatter.is_finite() { self.scatter.clamp(0.0, 100.0) } else { 0.0 },
            scatter_count: self.scatter_count.clamp(1, 16),
            size_jitter: if self.size_jitter.is_finite() { self.size_jitter.clamp(0.0, 100.0) } else { 0.0 },
            opacity_jitter: if self.opacity_jitter.is_finite() { self.opacity_jitter.clamp(0.0, 100.0) } else { 0.0 },
            angle_jitter: if self.angle_jitter.is_finite() { self.angle_jitter.clamp(0.0, 100.0) } else { 0.0 },
            roundness_jitter: if self.roundness_jitter.is_finite() {
                self.roundness_jitter.clamp(0.0, 100.0)
            } else {
                0.0
            },
            follow_direction: self.follow_direction,
            hue_jitter: if self.hue_jitter.is_finite() { self.hue_jitter.clamp(0.0, 100.0) } else { 0.0 },
            fg_bg_jitter: if self.fg_bg_jitter.is_finite() { self.fg_bg_jitter.clamp(0.0, 100.0) } else { 0.0 },
            bg_color: self.bg_color,
            stabilizer_mode: self.stabilizer_mode,
            smoothing: if self.smoothing.is_finite() { self.smoothing.clamp(0.0, 100.0) } else { 0.0 },
            stabilizer_distance: if self.stabilizer_distance.is_finite() {
                self.stabilizer_distance.clamp(MIN_STABILIZER_DISTANCE, MAX_STABILIZER_DISTANCE)
            } else {
                DEFAULT_STABILIZER_DISTANCE
            },
            stabilizer_delay: if self.stabilizer_delay.is_finite() {
                self.stabilizer_delay.clamp(0.0, MAX_STABILIZER_DELAY)
            } else {
                DEFAULT_STABILIZER_DELAY
            },
            catch_up: self.catch_up,
            taper_start: clamp_taper(self.taper_start, 0.0),
            taper_end: clamp_taper(self.taper_end, 0.0),
            taper_tip_size: clamp_taper(self.taper_tip_size, crate::taper::DEFAULT_TIP_SIZE).min(1.0),
            taper_opacity: self.taper_opacity,
            pressure_curve_gamma: if self.pressure_curve_gamma.is_finite() {
                self.pressure_curve_gamma.clamp(0.25, 4.0)
            } else {
                1.0
            },
            pressure_size: self.pressure_size,
            pressure_opacity: self.pressure_opacity,
            tilt_angle: self.tilt_angle,
            smudge_length: if self.smudge_length.is_finite() { self.smudge_length.clamp(0.0, 100.0) } else { 0.0 },
            smudge_color_rate: if self.smudge_color_rate.is_finite() {
                self.smudge_color_rate.clamp(0.0, 100.0)
            } else {
                50.0
            },
            seed: self.seed,
        }
    }
}

/// Normalized brush configuration DTO shared by stroke handlers and the command schema
/// (`painter.brush.set`). Backwards-compatible `serde(default)` fields preserve old JSON.
pub type BrushSpec = BrushParams;

/// Deterministic SplitMix64 PRNG for reproducible brush dynamics jitter & scatter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BrushRng {
    state: u64,
}

impl BrushRng {
    const fn new(seed: u64) -> Self {
        Self { state: if seed == 0 { DEFAULT_BRUSH_SEED } else { seed } }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a deterministic uniform float in `[0.0, 1.0)`.
    fn next_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) / ((1u32 << 24) as f32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DabStamp {
    x: f64,
    y: f64,
    radius: f32,
    roundness: f32,
    angle_rad: f32,
    hardness: f32,
    flow: f32,
    ceiling: f32,
    tip_shape: BrushTipShape,
}

/// One dab kept inside the end-taper window. Stamps are stored *before* taper
/// scaling, so re-stamping is deterministic: scatter/jitter positions and RNG
/// draws are frozen at the original sample and never re-rolled at stroke end.
#[derive(Clone, Debug, PartialEq)]
struct RecordedDab {
    arc_len: f64,
    stamps: Vec<DabStamp>,
}

fn tapered_stamp(base: DabStamp, scale: f32, fade_opacity: bool) -> DabStamp {
    DabStamp {
        radius: (base.radius * scale).max(0.5),
        flow: (base.flow * if fade_opacity { scale } else { 1.0 }).clamp(0.0, 1.0),
        ..base
    }
}

fn stamp_reach(stamp: DabStamp, material: &Material) -> f32 {
    let (sin, cos) = stamp.angle_rad.sin_cos();
    let extent = if material.tip.is_some() { sin.abs() + cos.abs() } else { 1.0 };
    stamp.radius.max(0.5) * extent + 1.0
}
fn stamp_cov_tiles(stamp: DabStamp, material: &Material) -> impl Iterator<Item = (i32, i32)> {
    let reach = stamp_reach(stamp, material);
    let x0 = ((stamp.x - f64::from(reach)).floor() as i32).div_euclid(COV_TILE);
    let y0 = ((stamp.y - f64::from(reach)).floor() as i32).div_euclid(COV_TILE);
    let x1 = ((stamp.x + f64::from(reach)).ceil() as i32).div_euclid(COV_TILE);
    let y1 = ((stamp.y + f64::from(reach)).ceil() as i32).div_euclid(COV_TILE);
    (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| (x, y)))
}

fn coverage_tile_rect((tx, ty): (i32, i32)) -> PixelRect {
    PixelRect::new(tx * COV_TILE, ty * COV_TILE, (tx + 1) * COV_TILE, (ty + 1) * COV_TILE)
}

/// Incremental distance walker emitting evenly spaced dabs along input segments.
#[derive(Clone, Debug, PartialEq)]
struct DabWalker {
    last: StrokePoint,
    residual: f64,
    step_px: f64,
    next_step: f64,
    started: bool,
}

impl DabWalker {
    fn new(step_px: f64) -> Self {
        Self {
            last: StrokePoint::default(),
            residual: 0.0,
            step_px: step_px.max(0.5),
            next_step: step_px.max(0.5),
            started: false,
        }
    }

    fn push(&mut self, pt: StrokePoint, material: &Material) -> Vec<StrokePoint> {
        if !self.started {
            self.started = true;
            self.next_step = material.spacing(pt, self.step_px);
            self.last = pt;
            self.residual = 0.0;
            return vec![pt];
        }
        let dx = pt.x - self.last.x;
        let dy = pt.y - self.last.y;
        let seg_len = (dx * dx + dy * dy).sqrt();
        if seg_len < 1e-6 {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut step = self.next_step;
        let mut d = (step - self.residual).max(0.0);
        while d <= seg_len && out.len() < 4096 {
            let t = (d / seg_len).clamp(0.0, 1.0);
            let dab = lerp_point(&self.last, &pt, t);
            out.push(dab);
            step = material.spacing(dab, self.step_px);
            d += step;
        }
        self.next_step = step;
        let consumed = d - step;
        self.residual = (seg_len - consumed).max(0.0);
        self.last = pt;
        out
    }
}

fn lerp_point(a: &StrokePoint, b: &StrokePoint, t: f64) -> StrokePoint {
    let tf = t as f32;
    StrokePoint {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        pressure: a.pressure + (b.pressure - a.pressure) * tf,
        pressure_present: a.pressure_present || b.pressure_present,
        tilt_x: a.tilt_x + (b.tilt_x - a.tilt_x) * tf,
        tilt_y: a.tilt_y + (b.tilt_y - a.tilt_y) * tf,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct CoverageBuffer {
    tiles: BTreeMap<(i32, i32), Vec<f32>>,
    colors: BTreeMap<(i32, i32), Vec<[u8; 3]>>,
    // Keep the innermost wash under overlapping dabs so the rim follows the stroke.
    wash: BTreeMap<(i32, i32), Vec<u8>>,
}

impl CoverageBuffer {
    fn get(&self, x: i32, y: i32) -> f32 {
        let tx = x.div_euclid(COV_TILE);
        let ty = y.div_euclid(COV_TILE);
        let Some(tile) = self.tiles.get(&(tx, ty)) else {
            return 0.0;
        };
        let lx = x.rem_euclid(COV_TILE) as usize;
        let ly = y.rem_euclid(COV_TILE) as usize;
        tile[ly * COV_TILE as usize + lx]
    }

    fn accumulate_stamp(&mut self, stamp: DabStamp, bounds: PixelSize, material: &Material) -> PixelRect {
        let radius = stamp.radius.max(0.5);
        let reach = stamp_reach(stamp, material);
        let x0 = ((stamp.x - f64::from(reach)).floor() as i32).max(0);
        let y0 = ((stamp.y - f64::from(reach)).floor() as i32).max(0);
        let x1 = ((stamp.x + f64::from(reach)).ceil() as i32 + 1).min(bounds.width as i32);
        let y1 = ((stamp.y + f64::from(reach)).ceil() as i32 + 1).min(bounds.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return PixelRect::EMPTY;
        }

        let flow = stamp.flow.clamp(0.0, 1.0);
        if flow <= 1e-4 {
            return PixelRect::EMPTY;
        }
        let roundness = stamp.roundness.clamp(0.1, 1.0);
        let small = radius * roundness < 3.0;
        let (cx, cy) = (stamp.x as f32, stamp.y as f32);
        let (sin_a, cos_a) = stamp.angle_rad.sin_cos();
        let inv_roundness = 1.0 / roundness;
        let shape = EllipticalDab {
            radius,
            inv_roundness,
            cos_a,
            sin_a,
            hardness: stamp.hardness,
            small,
            tip_shape: stamp.tip_shape,
        };

        // Hoist BTreeMap tile lookup outside inner pixel loop (`O(tiles)` instead of `O(pixels)`).
        let tx0 = x0.div_euclid(COV_TILE);
        let ty0 = y0.div_euclid(COV_TILE);
        let tx1 = (x1 - 1).div_euclid(COV_TILE);
        let ty1 = (y1 - 1).div_euclid(COV_TILE);
        for ty in ty0..=ty1 {
            let tile_y0 = (ty * COV_TILE).max(y0);
            let tile_y1 = ((ty + 1) * COV_TILE).min(y1);
            for tx in tx0..=tx1 {
                let tile_x0 = (tx * COV_TILE).max(x0);
                let tile_x1 = ((tx + 1) * COV_TILE).min(x1);
                let tile = self.tiles.entry((tx, ty)).or_insert_with(|| vec![0.0; COV_LEN]);
                let mut colors =
                    material.colored().then(|| self.colors.entry((tx, ty)).or_insert_with(|| vec![[0; 3]; COV_LEN]));
                let mut wash =
                    (material.wet > 0.0).then(|| self.wash.entry((tx, ty)).or_insert_with(|| vec![255; COV_LEN]));
                let effects = material.enabled();
                for wy in tile_y0..tile_y1 {
                    let py = wy as f32 + 0.5;
                    let dy = py - cy;
                    let row_off = (wy - ty * COV_TILE) as usize * COV_TILE as usize;
                    for wx in tile_x0..tile_x1 {
                        let px = wx as f32 + 0.5;
                        let dx = px - cx;
                        let base = if material.tip.is_none() { shape.alpha_at(dx, dy, wx, wy) } else { 1.0 };
                        let (alpha, rgb, mut limit) = if effects {
                            let u = (dx * cos_a + dy * sin_a) / radius;
                            let v = (-dx * sin_a + dy * cos_a) * inv_roundness / radius;
                            material.sample([u, v], [wx, wy], base)
                        } else {
                            (base, [0; 3], 1.0)
                        };
                        if alpha <= 1e-4 {
                            continue;
                        }
                        let lx = (wx - tx * COV_TILE) as usize;
                        let cell = &mut tile[row_off + lx];
                        let dab_val = alpha * flow;
                        if let Some(buf) = wash.as_mut() {
                            let previous = &mut buf[row_off + lx];
                            *previous = (*previous).min((limit * 255.0).round() as u8);
                            limit = *previous as f32 / 255.0;
                            *cell = cell.min(limit);
                        }
                        let add = dab_val * (stamp.ceiling * limit - *cell).max(0.0);
                        if let Some(buf) = colors.as_mut()
                            && add > 0.0
                        {
                            let old = buf[row_off + lx];
                            buf[row_off + lx] = std::array::from_fn(|i| {
                                ((old[i] as f32 * *cell + rgb[i] as f32 * add) / (*cell + add)).round() as u8
                            });
                        }
                        *cell = (*cell + add).min(1.0);
                    }
                }
            }
        }
        PixelRect { x0, y0, x1, y1 }
    }
}

#[derive(Clone, Copy)]
struct EllipticalDab {
    radius: f32,
    inv_roundness: f32,
    cos_a: f32,
    sin_a: f32,
    hardness: f32,
    small: bool,
    tip_shape: BrushTipShape,
}

impl EllipticalDab {
    fn sample_one(self, dx: f32, dy: f32) -> f32 {
        let rx = dx * self.cos_a + dy * self.sin_a;
        let ry = -dx * self.sin_a + dy * self.cos_a;
        let ry_scaled = ry * self.inv_roundness;
        match self.tip_shape {
            BrushTipShape::Round | BrushTipShape::Chalk => {
                let dist = (rx * rx + ry_scaled * ry_scaled).sqrt();
                let aa_scale = if dist > 1e-4 {
                    let nx = rx / dist;
                    let ny = (ry_scaled / dist) * self.inv_roundness;
                    (nx * nx + ny * ny).sqrt().max(1.0)
                } else {
                    1.0
                };
                radial_profile_aa(dist, self.radius, self.hardness, aa_scale)
            }
            BrushTipShape::Square => {
                let ax = rx.abs();
                let ay = ry_scaled.abs();
                let (dist, aa_scale) = if ax >= ay { (ax, 1.0) } else { (ay, self.inv_roundness) };
                radial_profile_aa(dist, self.radius, self.hardness, aa_scale)
            }
            BrushTipShape::SoftStar => {
                let dist = (rx * rx + ry_scaled * ry_scaled).sqrt();
                let angle = ry_scaled.atan2(rx);
                let star_r = self.radius * (0.58 + 0.42 * (5.0 * angle).cos());
                radial_profile_aa(dist, star_r.max(0.5), self.hardness, 1.0)
            }
        }
    }

    fn alpha_at(self, dx: f32, dy: f32, wx: i32, wy: i32) -> f32 {
        let base = if !self.small {
            self.sample_one(dx, dy)
        } else {
            let mut sum = 0.0f32;
            for oy in SUBPIXEL {
                let sdy = dy + oy;
                for ox in SUBPIXEL {
                    sum += self.sample_one(dx + ox, sdy);
                }
            }
            sum * (1.0 / 16.0)
        };
        if self.tip_shape == BrushTipShape::Chalk && base > 1e-4 { base * chalk_grain(wx, wy) } else { base }
    }
}

/// Deterministic organic chalk grain in `[0.35, 1.0]` keyed by pixel coordinate.
fn chalk_grain(wx: i32, wy: i32) -> f32 {
    let mut h = (wx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (wy as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 30)).wrapping_mul(0x94D0_49BB_1331_11EB);
    let u = ((h >> 40) as u32 as f32) / ((1u32 << 24) as f32);
    0.35 + 0.65 * u
}

/// Continuous radial falloff with centered 1px pixel-space AA across all hardness values `[0.0, 1.0]`.
fn radial_profile_aa(dist: f32, radius: f32, hardness: f32, aa_scale: f32) -> f32 {
    let r = radius.max(0.5);
    let h = hardness.clamp(0.0, 1.0);
    let aa_width = aa_scale.max(1.0);
    let half_aa = 0.5 * aa_width;
    let edge_out = r + half_aa;
    if dist >= edge_out {
        return 0.0;
    }
    let inner = (r * h).min((r - half_aa).max(0.0));
    if dist <= inner {
        return 1.0;
    }
    let span = (edge_out - inner).max(aa_width);
    let t = ((dist - inner) / span).clamp(0.0, 1.0);
    0.5 * (1.0 + (t * std::f32::consts::PI).cos())
}

/// Live in-progress stroke stored outside undoable `PainterDocumentSlot` until `stroke.end`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveStrokeSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub tool: PainterTool,
    pub params: BrushParams,
    pub(crate) material: Material,
    pub doc_size: PixelSize,
    pub lock_alpha: bool,
    pub channel_mask: ChannelWriteMask,
    pub symmetry_mode: SymmetryMode,
    pub symmetry_center: [f64; 2],
    pub wrap_around: bool,
    selection: Option<SelectionMask>,
    assistant_snapper: Option<crate::assistants::AssistantSnapper>,
    stabilizer: StrokeStabilizer,
    walker: DabWalker,
    rng: BrushRng,
    last_dab_pos: Option<[f64; 2]>,
    arc_len: f64,
    tail_dabs: VecDeque<RecordedDab>,
    committed_coverage: CoverageBuffer,
    coverage: CoverageBuffer,
    smudge_carry: Option<[f32; 4]>,
    pre_tiles: BTreeMap<(i32, i32), Option<Arc<Vec<u8>>>>,
    pub dab_count: u64,
    pub dirty_bounds: PixelRect,
}

impl ActiveStrokeSession {
    pub fn begin(
        doc_id: u64,
        layer_id: u64,
        tool: PainterTool,
        params: BrushParams,
        doc_size: PixelSize,
        selection: Option<SelectionMask>,
    ) -> Self {
        let mut params = params.clamped();
        let mut rng = BrushRng::new(params.seed);
        if !params.erase && (params.fg_bg_jitter > 0.0 || params.hue_jitter > 0.0) {
            params.color = apply_stroke_color_dynamics(
                params.color,
                params.bg_color,
                params.fg_bg_jitter,
                params.hue_jitter,
                &mut rng,
            );
        }
        let step = (f64::from(params.size) * f64::from(params.spacing)).max(0.5);
        Self {
            doc_id,
            layer_id,
            tool,
            params,
            material: Material::default(),
            doc_size,
            lock_alpha: false,
            channel_mask: ChannelWriteMask::ALL,
            symmetry_mode: SymmetryMode::Off,
            symmetry_center: [f64::from(doc_size.width) * 0.5, f64::from(doc_size.height) * 0.5],
            wrap_around: false,
            selection,
            assistant_snapper: None,
            stabilizer: StrokeStabilizer::with_config(
                params.stabilizer_mode,
                params.smoothing,
                params.stabilizer_distance,
                params.stabilizer_delay,
                params.catch_up,
            ),
            walker: DabWalker::new(step),
            rng,
            last_dab_pos: None,
            arc_len: 0.0,
            tail_dabs: VecDeque::new(),
            committed_coverage: CoverageBuffer::default(),
            coverage: CoverageBuffer::default(),
            smudge_carry: None,
            pre_tiles: BTreeMap::new(),
            dab_count: 0,
            dirty_bounds: PixelRect::EMPTY,
        }
    }

    /// Updates brush size and hardness mid-stroke, recalculating dab spacing immediately.
    pub fn update_live_size_hardness(&mut self, size: f32, hardness: f32) {
        self.params.size = size.clamp(1.0, 1000.0);
        self.params.hardness = hardness.clamp(0.0, 100.0);
        self.walker.step_px = (f64::from(self.params.size) * f64::from(self.params.spacing)).max(0.5);
        self.walker.next_step = self.material.spacing(self.walker.last, self.walker.step_px);
    }

    /// Returns live stabilizer tether `(tip_doc_xy, raw_doc_xy, delay_radius_px)` for canvas overlay.
    pub fn stabilizer_tether(&self) -> Option<([f64; 2], [f64; 2], f32)> {
        self.stabilizer.tether_overlay()
    }

    /// Configures symmetry mode and center axis for this stroke session.
    pub fn with_symmetry(mut self, mode: SymmetryMode, center: [f64; 2]) -> Self {
        self.symmetry_mode = mode.normalized();
        self.symmetry_center = center;
        self
    }

    /// Restricts raster writes to targeted color channels (`ChannelTarget::write_mask()`).
    pub const fn with_channel_mask(mut self, mask: ChannelWriteMask) -> Self {
        self.channel_mask = mask;
        self
    }

    /// Enables Krita-style stroke snapping against visible document drawing assistants.
    pub fn with_assistants(mut self, assistants: &[crate::assistants::DrawingAssistant], snap: bool) -> Self {
        self.assistant_snapper = if snap { crate::assistants::AssistantSnapper::new(assistants) } else { None };
        self
    }

    /// Enables Krita-style Wrap-Around Mode so dabs wrap seamlessly across opposite canvas edges.
    pub const fn with_wrap_around(mut self, enabled: bool) -> Self {
        self.wrap_around = enabled;
        self
    }

    fn apply_assistant_snap(&mut self, raw: StrokePoint) -> StrokePoint {
        match self.assistant_snapper.as_mut() {
            Some(snapper) => snapper.snap(raw),
            None => raw,
        }
    }

    /// Stamps `points` into coverage buffer without compositing onto a raster surface (used by masks).
    pub fn push_points_to_coverage(&mut self, points: &[StrokePoint]) -> PixelRect {
        let mut step_dirty = PixelRect::EMPTY;
        for &raw in points {
            let snapped = self.apply_assistant_snap(raw);
            let smoothed = self.stabilizer.push(snapped);
            step_dirty = step_dirty.union(&self.push_stabilized(&smoothed));
        }
        if !step_dirty.is_empty() {
            self.dirty_bounds = self.dirty_bounds.union(&step_dirty);
        }
        step_dirty
    }

    /// Flushes remaining stabilizer catch-up segment into coverage buffer, then
    /// re-stamps the end-taper tail with the final known stroke length.
    pub fn finish_coverage(&mut self) -> PixelRect {
        let tail = self.stabilizer.finish();
        let step_dirty = self.push_stabilized(&tail);
        let taper_dirty = self.terminate_taper_tail();
        let dirty = step_dirty.union(&taper_dirty);
        if !dirty.is_empty() {
            self.dirty_bounds = self.dirty_bounds.union(&dirty);
        }
        dirty
    }

    /// Reads accumulated stroke coverage `[0.0, 1.0]` at document pixel `(x, y)`.
    pub fn coverage_at(&self, x: i32, y: i32) -> f32 {
        self.coverage.get(x, y)
    }

    pub(crate) fn coverage_tile(&self, coord: (i32, i32)) -> Option<&[f32]> {
        self.coverage.tiles.get(&coord).map(Vec::as_slice)
    }

    /// Stamps `points` (filtered by [`StrokeStabilizer`]) into coverage buffer and composites only touched tiles onto `target`.
    pub fn push_points(&mut self, points: &[StrokePoint], target: &mut TiledSurface) -> PixelRect {
        if self.params.smudge_length > 0.0 && !self.params.erase {
            let mut step_dirty = PixelRect::EMPTY;
            for &raw in points {
                let snapped = self.apply_assistant_snap(raw);
                let smoothed = self.stabilizer.push(snapped);
                step_dirty = step_dirty.union(&self.push_smudge_stabilized(&smoothed, target));
            }
            if !step_dirty.is_empty() {
                self.dirty_bounds = self.dirty_bounds.union(&step_dirty);
            }
            return step_dirty;
        }
        let step_dirty = self.push_points_to_coverage(points);
        if !step_dirty.is_empty() {
            self.composite_rect(target, step_dirty);
        }
        step_dirty
    }

    /// Flushes any remaining stabilizer catch-up segment at stroke end and composites touched tiles.
    pub fn finish(&mut self, target: &mut TiledSurface) -> PixelRect {
        if self.params.smudge_length > 0.0 && !self.params.erase {
            let tail = self.stabilizer.finish();
            let step_dirty = self.push_smudge_stabilized(&tail, target);
            if !step_dirty.is_empty() {
                self.dirty_bounds = self.dirty_bounds.union(&step_dirty);
            }
            return step_dirty;
        }
        let step_dirty = self.finish_coverage();
        if !step_dirty.is_empty() {
            self.composite_rect(target, step_dirty);
        }
        step_dirty
    }

    fn push_smudge_stabilized(&mut self, points: &[StrokePoint], target: &mut TiledSurface) -> PixelRect {
        let mut step_dirty = PixelRect::EMPTY;
        for &pt in points {
            for dab in self.walker.push(pt, &self.material) {
                step_dirty = step_dirty.union(&self.stamp_smudge_dab(dab, target));
            }
        }
        step_dirty
    }

    fn stamp_smudge_dab(&mut self, pt: StrokePoint, target: &mut TiledSurface) -> PixelRect {
        let [press_scale, press_op, ceiling] = self.material.response(pt, &self.params);
        if press_scale <= 0.0 || press_op <= 0.0 || ceiling <= 0.0 {
            return PixelRect::EMPTY;
        }
        let radius = (self.params.size * 0.5 * press_scale).max(1.0);
        let sampled = sample_dab_average_rgba(target, pt.x, pt.y, radius * 0.55, self.doc_size);
        let fg = [
            f32::from(self.params.color.r),
            f32::from(self.params.color.g),
            f32::from(self.params.color.b),
            f32::from(self.params.color.a),
        ];
        let smudge_keep = (self.params.smudge_length / 100.0).clamp(0.05, 0.98);
        let carry = match self.smudge_carry {
            None => {
                if sampled[3] > 1.0 {
                    sampled
                } else {
                    fg
                }
            }
            Some(prev) => {
                if sampled[3] > 1.0 {
                    [
                        prev[0] * smudge_keep + sampled[0] * (1.0 - smudge_keep),
                        prev[1] * smudge_keep + sampled[1] * (1.0 - smudge_keep),
                        prev[2] * smudge_keep + sampled[2] * (1.0 - smudge_keep),
                        prev[3] * smudge_keep + sampled[3] * (1.0 - smudge_keep),
                    ]
                } else {
                    prev
                }
            }
        };
        self.smudge_carry = Some(carry);
        let rate = (self.params.smudge_color_rate / 100.0).clamp(0.0, 1.0);
        let mixed = Rgba8::rgba(
            (carry[0] * (1.0 - rate) + fg[0] * rate).round().clamp(0.0, 255.0) as u8,
            (carry[1] * (1.0 - rate) + fg[1] * rate).round().clamp(0.0, 255.0) as u8,
            (carry[2] * (1.0 - rate) + fg[2] * rate).round().clamp(0.0, 255.0) as u8,
            (carry[3] * (1.0 - rate) + fg[3] * rate).round().clamp(0.0, 255.0) as u8,
        );
        let strength = (self.params.opacity * self.params.flow * press_op * ceiling).clamp(0.0, 1.0);
        let instances = transform_dab(self.symmetry_mode, self.symmetry_center, pt.x, pt.y, self.params.angle_deg);
        let mut rect = PixelRect::EMPTY;
        for inst in instances {
            for [wx, wy] in wrapped_dab_positions(inst.x, inst.y, radius, self.doc_size, self.wrap_around) {
                self.dab_count = self.dab_count.saturating_add(1);
                let dab_rect = self.blend_smudge_instance(target, wx, wy, radius, mixed, strength);
                rect = rect.union(&dab_rect);
            }
        }
        rect
    }

    fn blend_smudge_instance(
        &mut self,
        target: &mut TiledSurface,
        cx: f64,
        cy: f64,
        radius: f32,
        color: Rgba8,
        strength: f32,
    ) -> PixelRect {
        let r = f64::from(radius);
        let x0 = (cx - r).floor().max(0.0) as i32;
        let y0 = (cy - r).floor().max(0.0) as i32;
        let x1 = (cx + r).ceil().min(f64::from(self.doc_size.width)) as i32;
        let y1 = (cy + r).ceil().min(f64::from(self.doc_size.height)) as i32;
        if x0 >= x1 || y0 >= y1 {
            return PixelRect::EMPTY;
        }
        let dirty = PixelRect::new(x0, y0, x1, y1);
        let side = TILE_SIZE as i32;
        let tx0 = x0.div_euclid(side);
        let ty0 = y0.div_euclid(side);
        let tx1 = (x1 - 1).div_euclid(side);
        let ty1 = (y1 - 1).div_euclid(side);
        let hardness = self.params.hardness.clamp(0.0, 1.0);
        let src_px = [color.r, color.g, color.b, color.a];
        let blend = self.params.blend_mode.to_layer_blend();

        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                self.pre_tiles.entry((tx, ty)).or_insert_with(|| target.tile(tx, ty).cloned());
                let tile_left = tx * side;
                let tile_top = ty * side;
                let ix0 = x0.max(tile_left);
                let iy0 = y0.max(tile_top);
                let ix1 = x1.min(tile_left + side);
                let iy1 = y1.min(tile_top + side);
                let buf = target.tile_mut(tx, ty);
                for py in iy0..iy1 {
                    let dy = (f64::from(py) + 0.5 - cy) / r;
                    for px in ix0..ix1 {
                        let dx = (f64::from(px) + 0.5 - cx) / r;
                        let d = (dx * dx + dy * dy).sqrt() as f32;
                        if d >= 1.0 {
                            continue;
                        }
                        let falloff = if hardness >= 0.999 || d <= hardness {
                            1.0
                        } else {
                            let t = ((d - hardness) / (1.0 - hardness)).clamp(0.0, 1.0);
                            (1.0 - t * t) * (1.0 - t * t)
                        };
                        let sel = self.selection.as_ref().map_or(1.0, |s| s.coverage_at(px, py));
                        let (falloff, rgb, limit) = self.material.sample([dx as f32, dy as f32], [px, py], falloff);
                        let src_px = if self.material.colored() { [rgb[0], rgb[1], rgb[2], src_px[3]] } else { src_px };
                        let alpha = (falloff * strength * sel * limit).clamp(0.0, 1.0);
                        if alpha <= 0.001 {
                            continue;
                        }
                        let off = (((py - tile_top) * side + (px - tile_left)) as usize) * 4;
                        let dst = [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
                        let mut out = composite_u8(blend, dst, src_px, alpha, px as u32, py as u32);
                        if self.lock_alpha {
                            out[3] = dst[3];
                        }
                        if !self.channel_mask.r {
                            out[0] = dst[0];
                        }
                        if !self.channel_mask.g {
                            out[1] = dst[1];
                        }
                        if !self.channel_mask.b {
                            out[2] = dst[2];
                        }
                        buf[off..off + 4].copy_from_slice(&out);
                    }
                }
            }
        }
        dirty
    }

    fn push_stabilized(&mut self, points: &[StrokePoint]) -> PixelRect {
        let mut step_dirty = PixelRect::EMPTY;
        for &pt in points {
            for dab in self.walker.push(pt, &self.material) {
                let step = self.last_dab_pos.map_or(0.0, |[px, py]| (dab.x - px).hypot(dab.y - py));
                self.arc_len += step;
                let arc_len = self.arc_len;
                step_dirty = step_dirty.union(&self.stamp_with_dynamics_and_symmetry(dab, arc_len));
            }
        }
        step_dirty
    }

    fn flush_committed_tail(&mut self, current_arc_len: f64) {
        let window = f64::from(self.params.taper_end);
        loop {
            let should_flush = self.tail_dabs.front().is_some_and(|d| d.arc_len + window < current_arc_len);
            if !should_flush {
                break;
            }
            let Some(dab) = self.tail_dabs.pop_front() else {
                break;
            };
            let start = crate::taper::start_scale(dab.arc_len, self.params.taper_start, self.params.taper_tip_size);
            for base in dab.stamps {
                let stamp = tapered_stamp(base, start, self.params.taper_opacity);
                let _ = self.committed_coverage.accumulate_stamp(stamp, self.doc_size, &self.material);
            }
        }
    }

    fn stamp_with_dynamics_and_symmetry(&mut self, pt: StrokePoint, arc_len: f64) -> PixelRect {
        let dir_deg = if self.params.follow_direction
            && let Some([px, py]) = self.last_dab_pos
        {
            let dx = pt.x - px;
            let dy = pt.y - py;
            if dx * dx + dy * dy > 1e-4 { (dy.atan2(dx) as f32).to_degrees() } else { 0.0 }
        } else {
            0.0
        };
        self.last_dab_pos = Some([pt.x, pt.y]);

        let [press_scale, press_opacity, ceiling] = self.material.response(pt, &self.params);
        if press_scale <= 0.0 || press_opacity <= 0.0 || ceiling <= 0.0 {
            return PixelRect::EMPTY;
        }
        let tilt_mag = pt.tilt_x.hypot(pt.tilt_y).clamp(0.0, 1.0);
        let (tilt_deg, tilt_round_mul) = if self.params.tilt_angle && tilt_mag > 0.05 {
            (pt.tilt_y.atan2(pt.tilt_x).to_degrees(), (1.0 - 0.55 * tilt_mag).clamp(0.25, 1.0))
        } else {
            (0.0, 1.0)
        };
        let count = self.params.scatter_count.clamp(1, 16);
        let start_scale = crate::taper::start_scale(arc_len, self.params.taper_start, self.params.taper_tip_size);
        let track_tail = self.params.taper_end > 0.0;
        let mut rect = PixelRect::EMPTY;
        let mut recorded = Vec::new();

        for _ in 0..count {
            let size_jit = if self.params.size_jitter > 0.0 {
                1.0 - (self.params.size_jitter / 100.0) * self.rng.next_f32()
            } else {
                1.0
            };
            let op_jit = if self.params.opacity_jitter > 0.0 {
                1.0 - (self.params.opacity_jitter / 100.0) * self.rng.next_f32()
            } else {
                1.0
            };
            let round_jit = if self.params.roundness_jitter > 0.0 {
                (1.0 - (self.params.roundness_jitter / 100.0) * self.rng.next_f32()).max(0.1)
            } else {
                1.0
            };
            let base_angle = self.params.angle_deg + dir_deg + tilt_deg;
            let angle_deg = if self.params.angle_jitter > 0.0 {
                base_angle + (self.params.angle_jitter / 100.0) * (self.rng.next_f32() * 360.0 - 180.0)
            } else {
                base_angle
            };
            let (sx, sy) = if self.params.scatter > 0.0 {
                let max_r = f64::from(self.params.size) * f64::from(self.params.scatter / 100.0);
                let theta = f64::from(self.rng.next_f32()) * std::f64::consts::TAU;
                let dist = f64::from(self.rng.next_f32()) * max_r;
                (pt.x + dist * theta.cos(), pt.y + dist * theta.sin())
            } else {
                (pt.x, pt.y)
            };

            let radius = (self.params.size * 0.5 * press_scale * size_jit).max(0.5);
            let roundness = (self.params.roundness * round_jit * tilt_round_mul).clamp(0.1, 1.0);
            let flow = (self.params.flow * op_jit * press_opacity).clamp(0.0, 1.0);
            let instances = transform_dab(self.symmetry_mode, self.symmetry_center, sx, sy, angle_deg);
            for inst in instances {
                for [wx, wy] in wrapped_dab_positions(inst.x, inst.y, radius, self.doc_size, self.wrap_around) {
                    self.dab_count = self.dab_count.saturating_add(1);
                    let base = DabStamp {
                        x: wx,
                        y: wy,
                        radius,
                        roundness,
                        angle_rad: inst.angle_deg.to_radians(),
                        hardness: self.params.hardness,
                        flow,
                        ceiling,
                        tip_shape: self.params.tip_shape,
                    };
                    let stamp = tapered_stamp(base, start_scale, self.params.taper_opacity);
                    rect = rect.union(&self.coverage.accumulate_stamp(stamp, self.doc_size, &self.material));
                    if track_tail {
                        recorded.push(base);
                    }
                }
            }
        }

        if track_tail && !recorded.is_empty() {
            self.tail_dabs.push_back(RecordedDab { arc_len, stamps: recorded });
            self.flush_committed_tail(arc_len);
        }
        rect
    }

    /// Re-stamps only the final `taper_end` window after the total length is known.
    ///
    /// Restores the coverage tiles touched by the tail from `committed_coverage`,
    /// re-stamps the recorded dabs with `min(start_scale, end_scale)`, and returns
    /// the union of those tiles so only the tail re-composites onto the target.
    fn terminate_taper_tail(&mut self) -> PixelRect {
        if self.params.taper_end <= 0.0 || !self.params.taper_end.is_finite() || self.tail_dabs.is_empty() {
            return PixelRect::EMPTY;
        }
        self.flush_committed_tail(self.arc_len);
        let total = self.arc_len;
        let tail = std::mem::take(&mut self.tail_dabs);

        let mut tiles = BTreeSet::new();
        for dab in &tail {
            for &base in &dab.stamps {
                for coord in stamp_cov_tiles(base, &self.material) {
                    tiles.insert(coord);
                }
            }
        }
        if tiles.is_empty() {
            return PixelRect::EMPTY;
        }

        let mut dirty = PixelRect::EMPTY;
        for &coord in &tiles {
            if let Some(wash) = self.committed_coverage.wash.get(&coord) {
                self.coverage.wash.insert(coord, wash.clone());
            } else {
                self.coverage.wash.remove(&coord);
            }
            if let Some(colors) = self.committed_coverage.colors.get(&coord) {
                self.coverage.colors.insert(coord, colors.clone());
            } else {
                self.coverage.colors.remove(&coord);
            }
            match self.committed_coverage.tiles.get(&coord) {
                Some(tile) => {
                    self.coverage.tiles.insert(coord, tile.clone());
                }
                None => {
                    self.coverage.tiles.remove(&coord);
                }
            }
            dirty = dirty.union(&coverage_tile_rect(coord));
        }

        let (start, end) = (self.params.taper_start, self.params.taper_end);
        let tip = self.params.taper_tip_size;
        let fade = self.params.taper_opacity;
        for dab in &tail {
            let scale = crate::taper::combined_scale(dab.arc_len, total, start, end, tip);
            for &base in &dab.stamps {
                let stamp = tapered_stamp(base, scale, fade);
                dirty = dirty.union(&self.coverage.accumulate_stamp(stamp, self.doc_size, &self.material));
            }
        }
        dirty
    }

    /// Restores pre-stroke `Arc` tile snapshots in `O(touched tiles)` (for stroke cancel).
    pub fn restore_pre_tiles(&self, target: &mut TiledSurface) {
        for (&(tx, ty), snap) in &self.pre_tiles {
            target.set_tile(tx, ty, snap.clone());
        }
    }

    fn composite_rect(&mut self, target: &mut TiledSurface, rect: PixelRect) {
        let side = TILE_SIZE as i32;
        let tx0 = rect.x0.div_euclid(side);
        let ty0 = rect.y0.div_euclid(side);
        let tx1 = (rect.x1 - 1).div_euclid(side);
        let ty1 = (rect.y1 - 1).div_euclid(side);

        let src_ref = StrokeCompositeRef {
            params: self.params,
            selection: self.selection.as_ref(),
            lock_alpha: self.lock_alpha,
            channel_mask: self.channel_mask,
        };
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                // A geometry stroke can span a large empty interior. Resolve the
                // 64px coverage blocks once, before touching the 256px raster tile.
                let blocks: CoverageBlocks<'_> = std::array::from_fn(|i| {
                    let bx = tx * BLOCKS as i32 + (i % BLOCKS) as i32;
                    let by = ty * BLOCKS as i32 + (i / BLOCKS) as i32;
                    self.coverage.tiles.get(&(bx, by)).map(Vec::as_slice)
                });
                // Previously touched blocks may need to be restored after tapering.
                if blocks.iter().all(Option::is_none) && !self.pre_tiles.contains_key(&(tx, ty)) {
                    continue;
                }
                let pre = self.pre_tiles.entry((tx, ty)).or_insert_with(|| target.tile(tx, ty).cloned()).clone();
                let colors = self.material.colored().then(|| {
                    std::array::from_fn(|i| {
                        let bx = tx * BLOCKS as i32 + (i % BLOCKS) as i32;
                        let by = ty * BLOCKS as i32 + (i / BLOCKS) as i32;
                        self.coverage.colors.get(&(bx, by)).map(Vec::as_slice)
                    })
                });
                composite_single_tile((tx, ty), rect, src_ref, &blocks, colors.as_ref(), pre.as_ref(), target);
            }
        }
    }
}

/// Samples average RGBA under a circular dab (`9`-point tile-bounded probe, O(1) cost).
fn sample_dab_average_rgba(target: &TiledSurface, cx: f64, cy: f64, radius: f32, doc_size: PixelSize) -> [f32; 4] {
    const OFFSETS: [[f64; 2]; 9] = [
        [0.0, 0.0],
        [1.0, 0.0],
        [-1.0, 0.0],
        [0.0, 1.0],
        [0.0, -1.0],
        [0.707, 0.707],
        [-0.707, 0.707],
        [0.707, -0.707],
        [-0.707, -0.707],
    ];
    let r = f64::from(radius.max(0.5));
    let side = TILE_SIZE as i32;
    let max_x = doc_size.width as i32 - 1;
    let max_y = doc_size.height as i32 - 1;
    if max_x < 0 || max_y < 0 {
        return [0.0; 4];
    }
    let mut sum = [0.0_f32; 4];
    let mut count = 0.0_f32;
    for [ox, oy] in OFFSETS {
        let px = (cx + ox * r).round().clamp(0.0, f64::from(max_x)) as i32;
        let py = (cy + oy * r).round().clamp(0.0, f64::from(max_y)) as i32;
        let tx = px.div_euclid(side);
        let ty = py.div_euclid(side);
        let lx = px.rem_euclid(side);
        let ly = py.rem_euclid(side);
        if let Some(tile) = target.tile(tx, ty) {
            let off = ((ly * side + lx) as usize) * 4;
            sum[0] += f32::from(tile[off]);
            sum[1] += f32::from(tile[off + 1]);
            sum[2] += f32::from(tile[off + 2]);
            sum[3] += f32::from(tile[off + 3]);
        }
        count += 1.0;
    }
    if count > 0.0 { [sum[0] / count, sum[1] / count, sum[2] / count, sum[3] / count] } else { [0.0; 4] }
}

const BLOCKS: usize = TILE_SIZE / COV_TILE as usize;
type ColorBlocks<'a> = [Option<&'a [[u8; 3]]>; BLOCKS * BLOCKS];
type CoverageBlocks<'a> = [Option<&'a [f32]>; BLOCKS * BLOCKS];

#[derive(Clone, Copy)]
struct StrokeCompositeRef<'a> {
    params: BrushParams,
    selection: Option<&'a SelectionMask>,
    lock_alpha: bool,
    channel_mask: ChannelWriteMask,
}

fn composite_single_tile(
    coord: (i32, i32),
    dirty: PixelRect,
    src: StrokeCompositeRef<'_>,
    blocks: &CoverageBlocks<'_>,
    colors: Option<&ColorBlocks<'_>>,
    pre_tile: Option<&Arc<Vec<u8>>>,
    target: &mut TiledSurface,
) {
    let (tx, ty) = coord;
    let params = src.params;
    let side = TILE_SIZE as i32;
    let tile_left = tx * side;
    let tile_top = ty * side;
    let ix0 = dirty.x0.max(tile_left);
    let iy0 = dirty.y0.max(tile_top);
    let ix1 = dirty.x1.min(tile_left + side);
    let iy1 = dirty.y1.min(tile_top + side);
    if ix0 >= ix1 || iy0 >= iy1 {
        return;
    }

    let is_clear = params.erase || params.blend_mode == BrushBlendMode::Clear;
    if is_clear && pre_tile.is_none() {
        return;
    }

    let opacity = params.opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return;
    }

    // Tile-safe snapshot compositor: preserve earlier dabs in `(tx, ty)` outside `dirty` by cloning
    // `target.tile(tx, ty)`, while reading base pixels inside `dirty` strictly from `pre_tile`.
    let mut tile_buf = target
        .tile(tx, ty)
        .map(|s| s.as_ref().clone())
        .unwrap_or_else(|| pre_tile.map_or_else(|| vec![0u8; TILE_BYTES], |s| s.as_ref().clone()));
    let mut any_written = false;
    let src_rgb = [params.color.r, params.color.g, params.color.b, 255];
    let src_alpha = f32::from(params.color.a) / 255.0;
    let layer_blend = params.blend_mode.to_layer_blend();

    for wy in iy0..iy1 {
        let ly = (wy - tile_top) as usize;
        for wx in ix0..ix1 {
            let sel_cov = src.selection.map_or(1.0, |m| m.coverage_at(wx, wy));
            if sel_cov <= 1e-4 {
                continue;
            }
            let lx = (wx - tile_left) as usize;
            let block = COV_TILE as usize;
            let cov =
                blocks[ly / block * BLOCKS + lx / block].map_or(0.0, |b| b[ly % block * block + lx % block]) * sel_cov;
            let off = (ly * TILE_SIZE + lx) * 4;
            let dst = pre_tile.map_or([0, 0, 0, 0], |p| [p[off], p[off + 1], p[off + 2], p[off + 3]]);
            if cov <= 1e-4 {
                // Re-stamping the end taper can *shrink* coverage inside `dirty`; reset those
                // pixels to their pre-stroke base so no stale thick-tail pixels survive.
                tile_buf[off..off + 4].copy_from_slice(&dst);
                any_written = true;
                continue;
            }
            let src_rgb = colors.and_then(|tiles| tiles[ly / block * BLOCKS + lx / block]).map_or(src_rgb, |buf| {
                let [r, g, b] = buf[ly % block * block + lx % block];
                [r, g, b, 255]
            });
            if is_clear {
                if src.lock_alpha || dst[3] == 0 {
                    continue;
                }
                let keep = (1.0 - cov * opacity).clamp(0.0, 1.0);
                tile_buf[off..off + 4].copy_from_slice(&src.channel_mask.erase_pixel(dst, keep));
                any_written = true;
            } else if params.blend_mode == BrushBlendMode::Behind {
                if src.lock_alpha || dst[3] == 255 {
                    continue;
                }
                let k = (cov * opacity * src_alpha).clamp(0.0, 1.0);
                let blended = src.channel_mask.mask_pixel(dst, composite_behind_u8(dst, src_rgb, k));
                tile_buf[off..off + 4].copy_from_slice(&blended);
                any_written = true;
            } else {
                if src.lock_alpha && dst[3] == 0 {
                    continue;
                }
                let k = (cov * opacity * src_alpha).clamp(0.0, 1.0);
                let mut blended = composite_u8(layer_blend, dst, src_rgb, k, wx as u32, wy as u32);
                if src.lock_alpha {
                    blended[3] = dst[3];
                }
                blended = src.channel_mask.mask_pixel(dst, blended);
                tile_buf[off..off + 4].copy_from_slice(&blended);
                any_written = true;
            }
        }
    }

    if any_written {
        target.set_tile(tx, ty, Some(Arc::new(tile_buf)));
        target.prune_if_empty(tx, ty);
    }
}

/// Mixes `fg` toward `bg` by `fg_bg_jitter` and applies a random hue shift by `hue_jitter`.
fn apply_stroke_color_dynamics(fg: Rgba8, bg: Rgba8, fg_bg_jitter: f32, hue_jitter: f32, rng: &mut BrushRng) -> Rgba8 {
    let mut r = f32::from(fg.r) / 255.0;
    let mut g = f32::from(fg.g) / 255.0;
    let mut b = f32::from(fg.b) / 255.0;
    if fg_bg_jitter > 0.0 {
        let t = (fg_bg_jitter / 100.0) * rng.next_f32();
        r += (f32::from(bg.r) / 255.0 - r) * t;
        g += (f32::from(bg.g) / 255.0 - g) * t;
        b += (f32::from(bg.b) / 255.0 - b) * t;
    }
    if hue_jitter > 0.0 {
        let shift_deg = (hue_jitter / 100.0) * (rng.next_f32() * 360.0 - 180.0);
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let d = max_c - min_c;
        if d > 1e-4 {
            let mut h = if (max_c - r).abs() < 1e-5 {
                60.0 * (((g - b) / d) % 6.0)
            } else if (max_c - g).abs() < 1e-5 {
                60.0 * (((b - r) / d) + 2.0)
            } else {
                60.0 * (((r - g) / d) + 4.0)
            };
            h = (h + shift_deg).rem_euclid(360.0);
            let s = d / max_c;
            let v = max_c;
            let c = v * s;
            let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
            let m = v - c;
            let (rr, gg, bb) = match (h / 60.0) as i32 {
                0 => (c, x, 0.0),
                1 => (x, c, 0.0),
                2 => (0.0, c, x),
                3 => (0.0, x, c),
                4 => (x, 0.0, c),
                _ => (c, 0.0, x),
            };
            r = rr + m;
            g = gg + m;
            b = bb + m;
        }
    }
    Rgba8::rgba(
        (r * 255.0).round().clamp(0.0, 255.0) as u8,
        (g * 255.0).round().clamp(0.0, 255.0) as u8,
        (b * 255.0).round().clamp(0.0, 255.0) as u8,
        fg.a,
    )
}

/// Porter-Duff Destination-Over (`Behind` brush mode): paints source strictly behind existing alpha.
pub(crate) fn composite_behind_u8(dst: [u8; 4], src: [u8; 4], src_k: f32) -> [u8; 4] {
    let da = f32::from(dst[3]) / 255.0;
    let sa = src_k.clamp(0.0, 1.0);
    let out_a = da + sa * (1.0 - da);
    if out_a <= 1e-5 {
        return [0, 0, 0, 0];
    }
    let w_src = sa * (1.0 - da);
    let blend_ch = |d: u8, s: u8| -> u8 {
        let v = (f32::from(d) * da + f32::from(s) * w_src) / out_a;
        v.round().clamp(0.0, 255.0) as u8
    };
    [
        blend_ch(dst[0], src[0]),
        blend_ch(dst[1], src[1]),
        blend_ch(dst[2], src[2]),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    fn new(bits: usize) -> Self {
        Self { words: vec![0u64; bits.div_ceil(64)] }
    }

    fn is_set(&self, idx: usize) -> bool {
        (self.words[idx >> 6] & (1u64 << (idx & 63))) != 0
    }

    fn set(&mut self, idx: usize) {
        self.words[idx >> 6] |= 1u64 << (idx & 63);
    }
}

pub(crate) fn color_within_tolerance(a: [u8; 4], b: [u8; 4], tol: u8) -> bool {
    a[0].abs_diff(b[0]) <= tol && a[1].abs_diff(b[1]) <= tol && a[2].abs_diff(b[2]) <= tol && a[3].abs_diff(b[3]) <= tol
}

fn can_fill_at(
    surface: &TiledSurface,
    x: i32,
    y: i32,
    target_px: [u8; 4],
    tolerance: u8,
    selection: Option<&SelectionMask>,
) -> bool {
    selection.is_none_or(|m| m.byte_at(x, y) > 0)
        && color_within_tolerance(surface.read_pixel(x, y), target_px, tolerance)
}

/// Configuration for [`flood_fill_surface`].
#[derive(Clone, Copy, Debug)]
pub struct FillConfig {
    pub color: Rgba8,
    pub opacity: f32,
    pub tolerance: u8,
    pub lock_alpha: bool,
    pub channel_mask: ChannelWriteMask,
}

/// Iterative flood fill on `surface` bounded to `size` (and optional `selection`), returning `(filled_px, dirty_rect)`.
pub fn flood_fill_surface(
    surface: &mut TiledSurface,
    size: PixelSize,
    seed: (i32, i32),
    cfg: FillConfig,
    selection: Option<&SelectionMask>,
) -> (u64, PixelRect) {
    flood_fill_surface_with_options(surface, None, size, seed, cfg, true, selection)
}

/// Flood fill (or non-contiguous global color-key fill) on `surface`, optionally sampling from a
/// composite `sample_source` when "All Layers" is enabled.
pub fn flood_fill_surface_with_options(
    surface: &mut TiledSurface,
    sample_source: Option<&TiledSurface>,
    size: PixelSize,
    seed: (i32, i32),
    cfg: FillConfig,
    contiguous: bool,
    selection: Option<&SelectionMask>,
) -> (u64, PixelRect) {
    let (seed_x, seed_y) = seed;
    let w = size.width as i32;
    let h = size.height as i32;
    if seed_x < 0
        || seed_y < 0
        || seed_x >= w
        || seed_y >= h
        || cfg.opacity <= 0.0
        || selection.is_some_and(|m| m.byte_at(seed_x, seed_y) == 0)
    {
        return (0, PixelRect::EMPTY);
    }
    let target_px = sample_source.map_or_else(|| surface.read_pixel(seed_x, seed_y), |s| s.read_pixel(seed_x, seed_y));
    let fill_px = cfg.channel_mask.mask_pixel(target_px, [cfg.color.r, cfg.color.g, cfg.color.b, cfg.color.a]);
    if sample_source.is_none() && cfg.tolerance == 0 && (cfg.opacity - 1.0).abs() < 1e-4 && target_px == fill_px {
        return (0, PixelRect::EMPTY);
    }

    let base_alpha = (cfg.opacity.clamp(0.0, 1.0) * (f32::from(cfg.color.a) / 255.0)).clamp(0.0, 1.0);
    let src_opaque = [cfg.color.r, cfg.color.g, cfg.color.b, 255];

    if !contiguous {
        let mut filled = 0u64;
        let mut dirty = PixelRect::EMPTY;
        for sy in 0..h {
            for px in 0..w {
                let sample_px = sample_source.map_or_else(|| surface.read_pixel(px, sy), |s| s.read_pixel(px, sy));
                if selection.is_some_and(|m| m.byte_at(px, sy) == 0)
                    || !color_within_tolerance(sample_px, target_px, cfg.tolerance)
                {
                    continue;
                }
                let sel_cov = selection.map_or(1.0, |m| m.coverage_at(px, sy));
                let cur = surface.read_pixel(px, sy);
                if !(cfg.lock_alpha && cur[3] == 0) {
                    let mut out = composite_u8(
                        BlendMode::Normal,
                        cur,
                        src_opaque,
                        (base_alpha * sel_cov).clamp(0.0, 1.0),
                        px as u32,
                        sy as u32,
                    );
                    if cfg.lock_alpha {
                        out[3] = cur[3];
                    }
                    out = cfg.channel_mask.mask_pixel(cur, out);
                    surface.write_pixel(px, sy, out);
                    filled = filled.saturating_add(1);
                    dirty = dirty.union(&PixelRect { x0: px, y0: sy, x1: px + 1, y1: sy + 1 });
                }
            }
        }
        return (filled, dirty);
    }

    let total = (w as usize).saturating_mul(h as usize);
    let mut visited = BitSet::new(total);
    let mut stack = vec![(seed_x, seed_y)];
    let mut filled = 0u64;
    let mut dirty = PixelRect::EMPTY;

    let check_match = |surf: &TiledSurface, x: i32, y: i32| -> bool {
        let ref_surf = sample_source.unwrap_or(surf);
        can_fill_at(ref_surf, x, y, target_px, cfg.tolerance, selection)
    };

    while let Some((sx, sy)) = stack.pop() {
        let row_off = sy as usize * w as usize;
        if visited.is_set(row_off + sx as usize) || !check_match(surface, sx, sy) {
            continue;
        }
        let mut lx = sx;
        while lx > 0 && !visited.is_set(row_off + (lx - 1) as usize) && check_match(surface, lx - 1, sy) {
            lx -= 1;
        }
        let mut rx = sx;
        while rx + 1 < w && !visited.is_set(row_off + (rx + 1) as usize) && check_match(surface, rx + 1, sy) {
            rx += 1;
        }

        let mut up_span = false;
        let mut down_span = false;
        for px in lx..=rx {
            visited.set(row_off + px as usize);
            let sel_cov = selection.map_or(1.0, |m| m.coverage_at(px, sy));
            let cur = surface.read_pixel(px, sy);
            if !(cfg.lock_alpha && cur[3] == 0) {
                let mut out = composite_u8(
                    BlendMode::Normal,
                    cur,
                    src_opaque,
                    (base_alpha * sel_cov).clamp(0.0, 1.0),
                    px as u32,
                    sy as u32,
                );
                if cfg.lock_alpha {
                    out[3] = cur[3];
                }
                out = cfg.channel_mask.mask_pixel(cur, out);
                surface.write_pixel(px, sy, out);
                filled = filled.saturating_add(1);
            }

            if sy > 0 {
                let can_up =
                    !visited.is_set((sy - 1) as usize * w as usize + px as usize) && check_match(surface, px, sy - 1);
                if can_up && !up_span {
                    stack.push((px, sy - 1));
                }
                up_span = can_up;
            }
            if sy + 1 < h {
                let can_down =
                    !visited.is_set((sy + 1) as usize * w as usize + px as usize) && check_match(surface, px, sy + 1);
                if can_down && !down_span {
                    stack.push((px, sy + 1));
                }
                down_span = can_down;
            }
        }
        dirty = dirty.union(&PixelRect { x0: lx, y0: sy, x1: rx + 1, y1: sy + 1 });
    }

    (filled, dirty)
}

/// Samples an `N×N` averaged pixel color from `doc` (`sample_size` = 1, 3, or 5).
pub fn eyedrop_document_area(
    doc: &PainterDocument,
    x: i32,
    y: i32,
    sample_all_layers: bool,
    sample_size: u8,
) -> Option<Rgba8> {
    if sample_size <= 1 {
        return eyedrop_document_pixel(doc, x, y, sample_all_layers);
    }
    let radius = i32::from(sample_size / 2);
    let (mut sr, mut sg, mut sb, mut sa, mut count) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if let Some(c) = eyedrop_document_pixel(doc, x + dx, y + dy, sample_all_layers) {
                sr += u64::from(c.r);
                sg += u64::from(c.g);
                sb += u64::from(c.b);
                sa += u64::from(c.a);
                count += 1;
            }
        }
    }
    if count == 0 {
        return None;
    }
    Some(Rgba8::rgba(
        ((sr + count / 2) / count) as u8,
        ((sg + count / 2) / count) as u8,
        ((sb + count / 2) / count) as u8,
        ((sa + count / 2) / count) as u8,
    ))
}

/// Samples a pixel color from `doc` either globally (composited) or from the active raster layer.
pub fn eyedrop_document_pixel(doc: &PainterDocument, x: i32, y: i32, sample_all_layers: bool) -> Option<Rgba8> {
    if x < 0 || y < 0 || x >= doc.size.width as i32 || y >= doc.size.height as i32 {
        return None;
    }
    let px = if sample_all_layers {
        sample_document_pixel(doc, x, y)
    } else {
        match doc.active_layer() {
            Some(layer) => match &layer.kind {
                crate::doc::LayerKind::Raster(surf) => surf.read_pixel(x, y),
                crate::doc::LayerKind::File(f) => f.surface.read_pixel(x, y),
                crate::doc::LayerKind::Vector(v) => v.cache.read_pixel(x, y),
                crate::doc::LayerKind::Blend(b) => b.cache.read_pixel(x, y),
                crate::doc::LayerKind::Text(t) => t.cache.read_pixel(x, y),
                crate::doc::LayerKind::GradientFill(g) => g.cache.read_pixel(x, y),
                crate::doc::LayerKind::SolidFill { color } => [color.r, color.g, color.b, color.a],
                crate::doc::LayerKind::Group { .. }
                | crate::doc::LayerKind::Adjustment(_)
                | crate::doc::LayerKind::Clone { .. } => [0, 0, 0, 0],
            },
            None => [0, 0, 0, 0],
        }
    };
    Some(Rgba8::rgba(px[0], px[1], px[2], px[3]))
}

/// Computes wrapped dab positions when Krita Wrap-Around Mode is enabled, keeping edits tile-bounded.
fn wrapped_dab_positions(x: f64, y: f64, radius: f32, doc_size: PixelSize, wrap_around: bool) -> Vec<[f64; 2]> {
    if !wrap_around {
        return vec![[x, y]];
    }
    let w = f64::from(doc_size.width.max(1));
    let h = f64::from(doc_size.height.max(1));
    let r = f64::from(radius.max(0.5)) + 2.0;
    let wx = x.rem_euclid(w);
    let wy = y.rem_euclid(h);
    let mut xs = [wx, 0.0, 0.0];
    let mut xn = 1usize;
    if wx - r < 0.0 {
        xs[xn] = wx + w;
        xn += 1;
    }
    if wx + r > w {
        xs[xn] = wx - w;
        xn += 1;
    }
    let mut ys = [wy, 0.0, 0.0];
    let mut yn = 1usize;
    if wy - r < 0.0 {
        ys[yn] = wy + h;
        yn += 1;
    }
    if wy + r > h {
        ys[yn] = wy - h;
        yn += 1;
    }
    let mut out = Vec::with_capacity(xn * yn);
    for &cy in &ys[..yn] {
        for &cx in &xs[..xn] {
            out.push([cx, cy]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_ui::Rgba8;

    use crate::doc::PainterDocument;
    use crate::geom::{PixelRect, PixelSize};
    use crate::paint::{BrushParams, FillConfig, StrokePoint, eyedrop_document_pixel, flood_fill_surface};
    use crate::selection::SelectionMask;
    use crate::surface::TiledSurface;
    use crate::tools::PainterTool;

    use super::ActiveStrokeSession;

    #[test]
    fn sparse_geometry_skips_interior_tiles_and_crosses_coverage_blocks() {
        let mut surf = TiledSurface::empty();
        let params = BrushParams { size: 8.0, spacing: 0.05, smoothing: 0.0, ..BrushParams::default() };
        let mut stroke = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, PixelSize::new(1024, 1024), None);
        let corners = [[16.0, 16.0], [1000.0, 16.0], [1000.0, 1000.0], [16.0, 1000.0], [16.0, 16.0]];
        stroke.push_points(&corners.map(|[x, y]| StrokePoint::from_mouse(x, y)), &mut surf);
        stroke.finish(&mut surf);
        assert!(!stroke.pre_tiles.contains_key(&(1, 1)));
        for x in [63, 64, 65, 255, 256, 257, 511, 512] {
            assert!(surf.read_pixel(x, 16)[3] > 0);
        }
    }

    #[test]
    fn brush_stroke_paints_pixels_and_cancel_restores_cleanly() {
        let mut surf = TiledSurface::empty();
        let params = BrushParams {
            size: 16.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.25,
            color: Rgba8::rgb(220, 40, 20),
            erase: false,
            ..BrushParams::default()
        };
        let mut session =
            ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, PixelSize { width: 128, height: 128 }, None);
        let dirty =
            session.push_points(&[StrokePoint::from_mouse(32.0, 32.0), StrokePoint::from_mouse(64.0, 32.0)], &mut surf);
        assert!(!dirty.is_empty());
        assert_eq!(surf.read_pixel(48, 32), [220, 40, 20, 255]);

        session.restore_pre_tiles(&mut surf);
        assert_eq!(surf.read_pixel(48, 32), [0, 0, 0, 0]);
        assert_eq!(surf.tile_count(), 0);
    }

    #[test]
    fn brush_stroke_respects_selection_mask_bounds() {
        let mut surf = TiledSurface::empty();
        let size = PixelSize { width: 64, height: 64 };
        let sel = SelectionMask::rect(PixelRect::new(20, 20, 40, 40), size);
        let params = BrushParams {
            size: 32.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.25,
            color: Rgba8::rgb(30, 180, 90),
            erase: false,
            ..BrushParams::default()
        };
        let mut session = ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, size, Some(sel));
        let _ = session.push_points(&[StrokePoint::from_mouse(20.0, 30.0)], &mut surf);
        assert_eq!(surf.read_pixel(25, 30), [30, 180, 90, 255]);
        assert_eq!(surf.read_pixel(15, 30), [0, 0, 0, 0]);
    }

    #[test]
    fn eraser_stroke_removes_alpha_without_touching_outside() {
        let mut doc =
            PainterDocument::new(1, "E", PixelSize { width: 128, height: 128 }, 72, Rgba8::rgb(255, 255, 255));
        let crate::doc::LayerKind::Raster(mut surf) = doc.layers[0].kind.clone() else {
            return;
        };
        let params = BrushParams {
            size: 12.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.25,
            color: Rgba8::rgb(0, 0, 0),
            erase: true,
            ..BrushParams::default()
        };
        let mut session = ActiveStrokeSession::begin(1, 1, PainterTool::Eraser, params, doc.size, None);
        let _ = session.push_points(&[StrokePoint::from_mouse(40.0, 40.0)], &mut surf);
        assert_eq!(surf.read_pixel(40, 40)[3], 0);
        assert_eq!(surf.read_pixel(10, 10), [255, 255, 255, 255]);
        doc.layers[0].kind = crate::doc::LayerKind::Raster(surf);
    }

    #[test]
    fn flood_fill_respects_boundaries_and_eyedrop_samples_composite() {
        let mut doc = PainterDocument::new(1, "F", PixelSize { width: 64, height: 64 }, 72, Rgba8::rgb(255, 255, 255));
        if let Some(crate::doc::LayerKind::Raster(surf)) = doc.layers.get_mut(0).map(|l| &mut l.kind) {
            for x in 0..64 {
                surf.write_pixel(x, 32, [0, 0, 0, 255]);
            }
            let cfg = FillConfig {
                color: Rgba8::rgb(25, 140, 240),
                opacity: 1.0,
                tolerance: 0,
                lock_alpha: false,
                channel_mask: crate::channels::ChannelWriteMask::ALL,
            };
            let (filled, dirty) = flood_fill_surface(surf, doc.size, (10, 10), cfg, None);
            assert_eq!(filled, 64 * 32);
            assert_eq!(dirty.y1, 32);
            assert_eq!(surf.read_pixel(10, 10), [25, 140, 240, 255]);
            assert_eq!(surf.read_pixel(10, 40), [255, 255, 255, 255]);
        }
        assert_eq!(eyedrop_document_pixel(&doc, 10, 10, true), Some(Rgba8::rgb(25, 140, 240)));
        assert_eq!(eyedrop_document_pixel(&doc, 10, 40, true), Some(Rgba8::rgb(255, 255, 255)));
    }

    #[test]
    fn wrap_around_stroke_wraps_across_opposite_edge() {
        let mut doc =
            PainterDocument::new(1, "Wrap", PixelSize { width: 128, height: 128 }, 72, Rgba8::rgb(255, 255, 255));
        let crate::doc::LayerKind::Raster(mut surf) = doc.layers[0].kind.clone() else {
            return;
        };
        let params = BrushParams {
            size: 16.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            color: Rgba8::rgb(220, 20, 40),
            ..BrushParams::default()
        };
        let mut session =
            ActiveStrokeSession::begin(1, 1, PainterTool::Brush, params, doc.size, None).with_wrap_around(true);
        let _ = session.push_points(&[StrokePoint::from_mouse(2.0, 64.0)], &mut surf);
        let left_px = surf.read_pixel(2, 64);
        let wrapped_right_px = surf.read_pixel(126, 64);
        assert!(left_px[0] > 200 && left_px[1] < 50);
        assert!(wrapped_right_px[0] > 200 && wrapped_right_px[1] < 50);
        doc.layers[0].kind = crate::doc::LayerKind::Raster(surf);
    }
}
