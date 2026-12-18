//! Interactive CPU retouch engine: Clone Stamp, Spot Healing, Blur/Sharpen/Smudge, and Dodge/Burn (`L2`, zero GUI).
//!
//! Algorithms adapted from `photocraft` v0.24.2 (`921d1e60721e`) to `photon-cz`'s sparse `256x256` RGBA8
//! `TiledSurface`, `SelectionMask`, and copy-on-write `pre_tiles` undo/cancel pattern.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::channels::ChannelWriteMask;
use crate::compose::sample_document_pixel;
use crate::doc::PainterDocument;
use crate::geom::{PixelRect, PixelSize};
use crate::paint::{BrushParams, StrokePoint};
use crate::selection::SelectionMask;
use crate::surface::{TILE_BYTES, TILE_SIZE, TiledSurface};
use crate::tools::PainterTool;

const COV_TILE: i32 = 64;
const COV_LEN: usize = (COV_TILE * COV_TILE) as usize;
const SUBPIXEL: [f32; 4] = [-0.375, -0.125, 0.125, 0.375];

/// Gaussian sigma for Protect Detail Sharpen (`ceil(3 * 2.5) = 8` px halo).
const PROTECT_DETAIL_SIGMA: f32 = 2.5;
/// Soft-limit per Protect Detail pass (6 levels of 255).
const PROTECT_DETAIL_LIMIT: f32 = 6.0 / 255.0;
/// Reference dab spacing for Protect Detail drag normalization.
const PROTECT_DETAIL_SPACING: f32 = 0.25;

/// SOR convergence threshold and fine-level sweep parameters for Poisson membrane blending.
const POISSON_TOL: f32 = 2e-5;
const POISSON_FINE_ITERS: usize = 30;
const POISSON_FINE_OMEGA: f32 = 1.7;

/// Retouch tool categories handled by the retouch engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetouchToolKind {
    CloneStamp,
    SpotHealing,
    Blur,
    Dodge,
}

impl RetouchToolKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::CloneStamp => "clone_stamp",
            Self::SpotHealing => "spot_healing",
            Self::Blur => "blur",
            Self::Dodge => "dodge",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "clone_stamp" | "cloneStamp" | "clone" => Some(Self::CloneStamp),
            "spot_healing" | "spotHealing" | "heal" => Some(Self::SpotHealing),
            "blur" | "sharpen" | "smudge" => Some(Self::Blur),
            "dodge" | "burn" => Some(Self::Dodge),
            _ => None,
        }
    }

    pub const fn from_painter_tool(tool: PainterTool) -> Option<Self> {
        match tool {
            PainterTool::CloneStamp => Some(Self::CloneStamp),
            PainterTool::SpotHealing => Some(Self::SpotHealing),
            PainterTool::Blur => Some(Self::Blur),
            PainterTool::Dodge => Some(Self::Dodge),
            _ => None,
        }
    }

    pub const fn to_painter_tool(self) -> PainterTool {
        match self {
            Self::CloneStamp => PainterTool::CloneStamp,
            Self::SpotHealing => PainterTool::SpotHealing,
            Self::Blur => PainterTool::Blur,
            Self::Dodge => PainterTool::Dodge,
        }
    }
}

/// Synthesis mode for the Spot Healing Brush (`J`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealMode {
    #[default]
    ContentAware,
    ProximityMatch,
    CreateTexture,
}

impl HealMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::ContentAware => "content_aware",
            Self::ProximityMatch => "proximity_match",
            Self::CreateTexture => "create_texture",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "content_aware" | "contentAware" => Some(Self::ContentAware),
            "proximity_match" | "proximityMatch" => Some(Self::ProximityMatch),
            "create_texture" | "createTexture" => Some(Self::CreateTexture),
            _ => None,
        }
    }
}

/// Sub-mode for the Blur / Sharpen / Smudge focus retouch tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlurBrushMode {
    #[default]
    Blur,
    Sharpen,
    Smudge,
}

impl BlurBrushMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Blur => "blur",
            Self::Sharpen => "sharpen",
            Self::Smudge => "smudge",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "blur" => Some(Self::Blur),
            "sharpen" => Some(Self::Sharpen),
            "smudge" => Some(Self::Smudge),
            _ => None,
        }
    }
}

/// Mode for the Dodge / Burn / Sponge toning tool (`O`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneMode {
    #[default]
    Dodge,
    Burn,
    Sponge,
}

impl ToneMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Dodge => "dodge",
            Self::Burn => "burn",
            Self::Sponge => "sponge",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "dodge" => Some(Self::Dodge),
            "burn" => Some(Self::Burn),
            "sponge" => Some(Self::Sponge),
            _ => None,
        }
    }
}

/// Tonal range targeted by Dodge / Burn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneRange {
    Shadows,
    #[default]
    Midtones,
    Highlights,
}

impl ToneRange {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Shadows => "shadows",
            Self::Midtones => "midtones",
            Self::Highlights => "highlights",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "shadows" => Some(Self::Shadows),
            "midtones" => Some(Self::Midtones),
            "highlights" => Some(Self::Highlights),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpongeMode {
    #[default]
    Desaturate,
    Saturate,
}

impl SpongeMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Desaturate => "desaturate",
            Self::Saturate => "saturate",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "desaturate" => Some(Self::Desaturate),
            "saturate" => Some(Self::Saturate),
            _ => None,
        }
    }
}

/// Standalone `Session` slot holding all retouch tool options and any in-progress retouch stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RetouchState {
    pub clone_source: Option<[f32; 2]>,
    pub clone_aligned: bool,
    pub clone_locked_offset: Option<[f32; 2]>,
    pub clone_sample_all: bool,
    pub heal_mode: HealMode,
    pub heal_sample_all: bool,
    pub blur_mode: BlurBrushMode,
    pub blur_strength: f32,
    pub blur_sample_all: bool,
    pub smudge_finger_painting: bool,
    pub dodge_mode: ToneMode,
    pub dodge_range: ToneRange,
    pub dodge_exposure: f32,
    pub dodge_protect_tones: bool,
    #[serde(default)]
    pub sponge_mode: SpongeMode,
    #[serde(skip)]
    pub active: Option<ActiveRetouchSession>,
}

impl Default for RetouchState {
    fn default() -> Self {
        Self {
            clone_source: None,
            clone_aligned: true,
            clone_locked_offset: None,
            clone_sample_all: false,
            heal_mode: HealMode::ContentAware,
            heal_sample_all: false,
            blur_mode: BlurBrushMode::Blur,
            blur_strength: 0.5,
            blur_sample_all: false,
            smudge_finger_painting: false,
            dodge_mode: ToneMode::Dodge,
            dodge_range: ToneRange::Midtones,
            dodge_exposure: 0.5,
            dodge_protect_tones: true,
            sponge_mode: SpongeMode::Desaturate,
            active: None,
        }
    }
}

impl RetouchState {
    /// Sets the Alt+Click Clone Stamp source anchor and resets any locked aligned offset.
    pub fn set_clone_source(&mut self, x: f32, y: f32) {
        self.clone_source = Some([x, y]);
        self.clone_locked_offset = None;
    }

    /// Resolves `(dx, dy)` source offset for a Clone Stamp stroke beginning at `(dst_x, dst_y)`.
    pub fn resolve_clone_offset(
        &mut self,
        dst_x: f32,
        dst_y: f32,
        explicit_source: Option<[f32; 2]>,
        explicit_offset: Option<[f32; 2]>,
    ) -> Result<[f32; 2], String> {
        if let Some(off) = explicit_offset {
            return Ok(off);
        }
        if let Some(src) = explicit_source {
            self.clone_source = Some(src);
            let off = [src[0] - dst_x, src[1] - dst_y];
            self.clone_locked_offset = self.clone_aligned.then_some(off);
            return Ok(off);
        }
        let Some(src) = self.clone_source else {
            return Err("clone stamp source not set (Alt+Click to define source)".to_string());
        };
        if self.clone_aligned {
            if let Some(locked) = self.clone_locked_offset {
                return Ok(locked);
            }
            let off = [src[0] - dst_x, src[1] - dst_y];
            self.clone_locked_offset = Some(off);
            Ok(off)
        } else {
            Ok([src[0] - dst_x, src[1] - dst_y])
        }
    }
}

/// Snapshot of immutable retouch options captured when a stroke begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetouchStrokeConfig {
    pub tool: RetouchToolKind,
    pub brush: BrushParams,
    pub clone_offset: [f32; 2],
    pub clone_sample_all: bool,
    pub heal_mode: HealMode,
    pub heal_sample_all: bool,
    pub blur_mode: BlurBrushMode,
    pub blur_strength: f32,
    pub blur_sample_all: bool,
    pub smudge_finger_painting: bool,
    pub dodge_mode: ToneMode,
    pub dodge_range: ToneRange,
    pub dodge_exposure: f32,
    pub dodge_protect_tones: bool,
    pub sponge_mode: SpongeMode,
}

impl RetouchStrokeConfig {
    pub fn from_state(state: &RetouchState, tool: RetouchToolKind, brush: BrushParams, clone_offset: [f32; 2]) -> Self {
        Self {
            tool,
            brush: brush.clamped(),
            clone_offset,
            clone_sample_all: state.clone_sample_all,
            heal_mode: state.heal_mode,
            heal_sample_all: state.heal_sample_all,
            blur_mode: state.blur_mode,
            blur_strength: state.blur_strength.clamp(0.01, 1.0),
            blur_sample_all: state.blur_sample_all,
            smudge_finger_painting: state.smudge_finger_painting,
            dodge_mode: state.dodge_mode,
            dodge_range: state.dodge_range,
            dodge_exposure: state.dodge_exposure.clamp(0.01, 1.0),
            dodge_protect_tones: state.dodge_protect_tones,
            sponge_mode: state.sponge_mode,
        }
    }

    fn uses_sample_all(self) -> bool {
        match self.tool {
            RetouchToolKind::CloneStamp => self.clone_sample_all,
            RetouchToolKind::SpotHealing => self.heal_sample_all,
            RetouchToolKind::Blur => self.blur_sample_all,
            RetouchToolKind::Dodge => false,
        }
    }
}

/// Pre-stroke pixel source (either the active raster layer or full visible document composite).
#[derive(Clone, Debug, PartialEq)]
enum SampleSource {
    Layer(TiledSurface),
    Document(Box<PainterDocument>),
}

impl SampleSource {
    fn read_pixel(&self, x: i32, y: i32, size: PixelSize) -> [u8; 4] {
        if x < 0 || y < 0 || x >= size.width as i32 || y >= size.height as i32 {
            return [0, 0, 0, 0];
        }
        match self {
            Self::Layer(surf) => surf.read_pixel(x, y),
            Self::Document(doc) => sample_document_pixel(doc, x, y),
        }
    }

    fn sample_bilinear_premul(&self, sx: f32, sy: f32, size: PixelSize) -> [f32; 4] {
        let x0 = sx.floor() as i32;
        let y0 = sy.floor() as i32;
        let fx = sx - x0 as f32;
        let fy = sy - y0 as f32;
        if fx.abs() < 1e-4 && fy.abs() < 1e-4 {
            return u8_to_f32(self.read_pixel(x0, y0, size));
        }
        let p00 = straight_to_premul(u8_to_f32(self.read_pixel(x0, y0, size)));
        let p10 = straight_to_premul(u8_to_f32(self.read_pixel(x0 + 1, y0, size)));
        let p01 = straight_to_premul(u8_to_f32(self.read_pixel(x0, y0 + 1, size)));
        let p11 = straight_to_premul(u8_to_f32(self.read_pixel(x0 + 1, y0 + 1, size)));
        let w00 = (1.0 - fx) * (1.0 - fy);
        let w10 = fx * (1.0 - fy);
        let w01 = (1.0 - fx) * fy;
        let w11 = fx * fy;
        let mut pm = [0.0f32; 4];
        for c in 0..4 {
            pm[c] = p00[c] * w00 + p10[c] * w10 + p01[c] * w01 + p11[c] * w11;
        }
        premul_to_straight(pm)
    }

    fn read_region_premul(&self, rect: PixelRect, size: PixelSize) -> Vec<f32> {
        let w = rect.width() as usize;
        let h = rect.height() as usize;
        let mut buf = vec![0.0f32; w * h * 4];
        for ly in 0..h {
            let wy = rect.y0 + ly as i32;
            for lx in 0..w {
                let wx = rect.x0 + lx as i32;
                let pm = straight_to_premul(u8_to_f32(self.read_pixel(wx, wy, size)));
                let off = (ly * w + lx) * 4;
                buf[off..off + 4].copy_from_slice(&pm);
            }
        }
        buf
    }
}

/// Incremental distance walker emitting evenly spaced dabs along input segments.
#[derive(Clone, Debug, PartialEq)]
struct RetouchDabWalker {
    last: StrokePoint,
    residual: f64,
    step_px: f64,
    started: bool,
}

impl RetouchDabWalker {
    fn new(step_px: f64) -> Self {
        Self { last: StrokePoint::default(), residual: 0.0, step_px: step_px.max(0.5), started: false }
    }

    fn push(&mut self, pt: StrokePoint) -> Vec<StrokePoint> {
        if !self.started {
            self.started = true;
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
        let mut d = self.step_px - self.residual;
        while d <= seg_len && out.len() < 4096 {
            let t = (d / seg_len).clamp(0.0, 1.0);
            out.push(lerp_stroke_point(&self.last, &pt, t));
            d += self.step_px;
        }
        let consumed = d - self.step_px;
        self.residual = (seg_len - consumed).max(0.0);
        self.last = pt;
        out
    }
}

fn lerp_stroke_point(a: &StrokePoint, b: &StrokePoint, t: f64) -> StrokePoint {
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

/// Sparse 64x64 f32 coverage accumulator for stroke-wide coverage tools (CloneStamp, SpotHealing, Dodge/Burn).
#[derive(Clone, Debug, Default, PartialEq)]
struct RetouchCoverage {
    tiles: BTreeMap<(i32, i32), Vec<f32>>,
    bounds: PixelRect,
}

impl RetouchCoverage {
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

    fn accumulate_dab(&mut self, pt: StrokePoint, brush: BrushParams, bounds: PixelSize) -> PixelRect {
        let fp = compute_dab_footprint(pt, brush, bounds);
        if fp.rect.is_empty() {
            return PixelRect::EMPTY;
        }
        let flow = brush.flow.clamp(0.01, 1.0);
        let fw = fp.rect.width() as usize;
        for wy in fp.rect.y0..fp.rect.y1 {
            let ty = wy.div_euclid(COV_TILE);
            let ly = wy.rem_euclid(COV_TILE) as usize;
            let row_off = ly * COV_TILE as usize;
            let fp_row = (wy - fp.rect.y0) as usize * fw;
            for wx in fp.rect.x0..fp.rect.x1 {
                let alpha = fp.cov[fp_row + (wx - fp.rect.x0) as usize];
                if alpha <= 1e-4 {
                    continue;
                }
                let tx = wx.div_euclid(COV_TILE);
                let lx = wx.rem_euclid(COV_TILE) as usize;
                let tile = self.tiles.entry((tx, ty)).or_insert_with(|| vec![0.0; COV_LEN]);
                let cell = &mut tile[row_off + lx];
                let dab_val = alpha * flow;
                *cell = (*cell + dab_val * (1.0 - *cell)).min(1.0);
            }
        }
        self.bounds = self.bounds.union(&fp.rect);
        fp.rect
    }
}

/// Dense coverage footprint for a single dab.
struct DabFootprint {
    rect: PixelRect,
    center: [f32; 2],
    radius: f32,
    cov: Vec<f32>,
}

impl DabFootprint {
    #[inline]
    fn at(&self, x: i32, y: i32) -> f32 {
        if x < self.rect.x0 || x >= self.rect.x1 || y < self.rect.y0 || y >= self.rect.y1 {
            return 0.0;
        }
        let idx = (y - self.rect.y0) as usize * self.rect.width() as usize + (x - self.rect.x0) as usize;
        self.cov[idx]
    }
}

fn compute_dab_footprint(pt: StrokePoint, brush: BrushParams, bounds: PixelSize) -> DabFootprint {
    let press_scale = if pt.pressure_present { 0.25 + 0.75 * pt.pressure.clamp(0.0, 1.0) } else { 1.0 };
    let radius = (brush.size * 0.5 * press_scale).max(0.5);
    let reach = radius + 1.0;
    let x0 = ((pt.x - f64::from(reach)).floor() as i32).max(0);
    let y0 = ((pt.y - f64::from(reach)).floor() as i32).max(0);
    let x1 = ((pt.x + f64::from(reach)).ceil() as i32 + 1).min(bounds.width as i32);
    let y1 = ((pt.y + f64::from(reach)).ceil() as i32 + 1).min(bounds.height as i32);
    let rect = if x0 < x1 && y0 < y1 { PixelRect { x0, y0, x1, y1 } } else { PixelRect::EMPTY };
    if rect.is_empty() {
        return DabFootprint { rect, center: [pt.x as f32, pt.y as f32], radius, cov: Vec::new() };
    }
    let w = rect.width() as usize;
    let h = rect.height() as usize;
    let small = radius < 3.0;
    let (cx, cy) = (pt.x as f32, pt.y as f32);
    let mut cov = vec![0.0f32; w * h];
    for wy in rect.y0..rect.y1 {
        let py = wy as f32 + 0.5;
        let row = (wy - rect.y0) as usize * w;
        for wx in rect.x0..rect.x1 {
            let px = wx as f32 + 0.5;
            cov[row + (wx - rect.x0) as usize] = dab_alpha(px - cx, py - cy, radius, brush.hardness, small);
        }
    }
    DabFootprint { rect, center: [cx, cy], radius, cov }
}

fn dab_alpha(dx: f32, dy: f32, radius: f32, hardness: f32, small: bool) -> f32 {
    if !small {
        return radial_profile((dx * dx + dy * dy).sqrt(), radius, hardness);
    }
    let mut sum = 0.0f32;
    for oy in SUBPIXEL {
        let sdy = dy + oy;
        for ox in SUBPIXEL {
            let sdx = dx + ox;
            sum += radial_profile((sdx * sdx + sdy * sdy).sqrt(), radius, hardness);
        }
    }
    sum * (1.0 / 16.0)
}

fn radial_profile(dist: f32, radius: f32, hardness: f32) -> f32 {
    if dist >= radius + 0.5 {
        return 0.0;
    }
    if hardness >= 0.99 {
        return (radius + 0.5 - dist).clamp(0.0, 1.0);
    }
    let norm = (dist / radius.max(0.5)).clamp(0.0, 1.0);
    if norm >= 1.0 {
        return 0.0;
    }
    let core = hardness.clamp(0.0, 0.99);
    if norm <= core {
        return 1.0;
    }
    let t = (norm - core) / (1.0 - core);
    0.5 * (1.0 + (t * std::f32::consts::PI).cos())
}

/// Premultiplied RGBA carry buffer for Smudge.
#[derive(Clone, Debug, PartialEq)]
struct SmudgeCarry {
    radius: i32,
    side: usize,
    buf: Vec<[f32; 4]>,
    initialized: bool,
}

impl SmudgeCarry {
    fn new(brush_size: f32) -> Self {
        let radius = ((brush_size * 0.5).ceil() as i32).saturating_add(2).clamp(2, 260);
        let side = (2 * radius + 1) as usize;
        Self { radius, side, buf: vec![[0.0; 4]; side * side], initialized: false }
    }
}

/// Tracks previous Sharpen dab center for Protect Detail spacing normalization.
#[derive(Clone, Debug, Default, PartialEq)]
struct SharpenTracker {
    prev_center: Option<[f32; 2]>,
}

/// Live in-progress retouch stroke with copy-on-write `pre_tiles` rollback support.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveRetouchSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub config: RetouchStrokeConfig,
    pub doc_size: PixelSize,
    pub dab_count: u64,
    pub dirty_bounds: PixelRect,
    pub dirty: bool,
    pub channel_mask: ChannelWriteMask,
    selection: Option<SelectionMask>,
    walker: RetouchDabWalker,
    coverage: RetouchCoverage,
    pre_tiles: BTreeMap<(i32, i32), Option<Arc<Vec<u8>>>>,
    pre_source: SampleSource,
    work_surface: TiledSurface,
    work_seeded_tiles: BTreeSet<(i32, i32)>,
    smudge: Option<SmudgeCarry>,
    sharpen: SharpenTracker,
}

impl ActiveRetouchSession {
    /// Begins a new retouch stroke against `doc` / `layer_id`.
    pub fn begin(
        doc: &PainterDocument,
        layer_id: u64,
        config: RetouchStrokeConfig,
        active_surface: &TiledSurface,
    ) -> Self {
        let step = (f64::from(config.brush.size) * f64::from(config.brush.spacing)).max(0.5);
        let pre_source = if config.uses_sample_all() {
            SampleSource::Document(Box::new(doc.clone()))
        } else {
            SampleSource::Layer(active_surface.clone())
        };
        let work_surface = if config.tool == RetouchToolKind::Blur && !config.blur_sample_all {
            active_surface.clone()
        } else {
            TiledSurface::empty()
        };
        let smudge = (config.tool == RetouchToolKind::Blur && config.blur_mode == BlurBrushMode::Smudge)
            .then(|| SmudgeCarry::new(config.brush.size));
        Self {
            doc_id: doc.id,
            layer_id,
            config,
            doc_size: doc.size,
            dab_count: 0,
            dirty_bounds: PixelRect::EMPTY,
            dirty: false,
            channel_mask: doc.channel_write_mask(),
            selection: doc.selection.clone(),
            walker: RetouchDabWalker::new(step),
            coverage: RetouchCoverage::default(),
            pre_tiles: BTreeMap::new(),
            pre_source,
            work_surface,
            work_seeded_tiles: BTreeSet::new(),
            smudge,
            sharpen: SharpenTracker::default(),
        }
    }

    /// Processes pointer samples and writes live results onto `target`.
    pub fn push_points(&mut self, points: &[StrokePoint], target: &mut TiledSurface) -> PixelRect {
        if self.doc_size.is_empty() {
            return PixelRect::EMPTY;
        }
        let mut dabs = Vec::new();
        for &pt in points {
            dabs.extend(self.walker.push(pt));
        }
        if dabs.is_empty() {
            return PixelRect::EMPTY;
        }
        self.dab_count = self.dab_count.saturating_add(dabs.len() as u64);
        let step_dirty = match self.config.tool {
            RetouchToolKind::CloneStamp => self.apply_clone_dabs(&dabs, target),
            RetouchToolKind::SpotHealing => self.apply_spot_heal_dabs(&dabs, target),
            RetouchToolKind::Blur => self.apply_blur_family_dabs(&dabs, target),
            RetouchToolKind::Dodge => self.apply_dodge_burn_dabs(&dabs, target),
        };
        if !step_dirty.is_empty() {
            self.dirty_bounds = self.dirty_bounds.union(&step_dirty);
            self.dirty = true;
        }
        step_dirty
    }

    /// Restores all touched tiles to their exact pre-stroke `Arc` snapshots in `O(touched tiles)`.
    pub fn restore_pre_tiles(&self, target: &mut TiledSurface) {
        for (&(tx, ty), snap) in &self.pre_tiles {
            target.set_tile(tx, ty, snap.clone());
        }
    }

    fn snapshot_tile(&mut self, tx: i32, ty: i32, target: &TiledSurface) -> Option<Arc<Vec<u8>>> {
        self.pre_tiles.entry((tx, ty)).or_insert_with(|| target.tile(tx, ty).cloned()).clone()
    }

    fn apply_clone_dabs(&mut self, dabs: &[StrokePoint], target: &mut TiledSurface) -> PixelRect {
        let mut step_dirty = PixelRect::EMPTY;
        for &dab in dabs {
            step_dirty = step_dirty.union(&self.coverage.accumulate_dab(dab, self.config.brush, self.doc_size));
        }
        let opacity = self.config.brush.opacity.clamp(0.0, 1.0);
        if step_dirty.is_empty() || opacity <= 0.0 {
            return PixelRect::EMPTY;
        }
        let (tx0, ty0, tx1, ty1) = tile_range(step_dirty);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let pre = self.snapshot_tile(tx, ty, target);
                self.composite_clone_tile((tx, ty), step_dirty, pre.as_ref(), opacity, target);
            }
        }
        step_dirty
    }

    fn composite_clone_tile(
        &self,
        coord: (i32, i32),
        dirty: PixelRect,
        pre: Option<&Arc<Vec<u8>>>,
        opacity: f32,
        target: &mut TiledSurface,
    ) {
        let (tx, ty) = coord;
        let side = TILE_SIZE as i32;
        let tile_rect = tile_intersection(tx, ty, dirty);
        let [dx, dy] = self.config.clone_offset;
        let mut tile_buf = pre.map_or_else(|| vec![0u8; TILE_BYTES], |s| s.as_ref().clone());
        let mut any_written = false;

        for wy in tile_rect.y0..tile_rect.y1 {
            let ly = (wy - ty * side) as usize;
            for wx in tile_rect.x0..tile_rect.x1 {
                let sel_cov = self.selection.as_ref().map_or(1.0, |m| m.coverage_at(wx, wy));
                let cov = (self.coverage.get(wx, wy) * sel_cov * opacity).clamp(0.0, 1.0);
                if cov <= 1e-4 {
                    continue;
                }
                let src = self.pre_source.sample_bilinear_premul(wx as f32 + dx, wy as f32 + dy, self.doc_size);
                let lx = (wx - tx * side) as usize;
                let off = (ly * TILE_SIZE + lx) * 4;
                let before = [tile_buf[off], tile_buf[off + 1], tile_buf[off + 2], tile_buf[off + 3]];
                let dst = u8_to_f32(before);
                let out = self.channel_mask.mask_pixel(before, f32_to_u8(over_premultiplied(dst, src, cov)));
                tile_buf[off..off + 4].copy_from_slice(&out);
                any_written = true;
            }
        }
        if any_written {
            target.set_tile(tx, ty, Some(Arc::new(tile_buf)));
            target.prune_if_empty(tx, ty);
        }
    }

    fn apply_spot_heal_dabs(&mut self, dabs: &[StrokePoint], target: &mut TiledSurface) -> PixelRect {
        let mut step_dirty = PixelRect::EMPTY;
        for &dab in dabs {
            step_dirty = step_dirty.union(&self.coverage.accumulate_dab(dab, self.config.brush, self.doc_size));
        }
        if step_dirty.is_empty() {
            return PixelRect::EMPTY;
        }
        let hole_bounds = self.coverage.bounds.intersect(&PixelRect::from_size(self.doc_size));
        if hole_bounds.is_empty() {
            return PixelRect::EMPTY;
        }
        let region_rect = compute_heal_sampling_window(hole_bounds, self.doc_size);
        let w = region_rect.width() as usize;
        let h = region_rect.height() as usize;
        let Some(stroke_cov) = self.build_heal_coverage(region_rect, hole_bounds) else {
            return PixelRect::EMPTY;
        };
        let img = self.pre_source.read_region_premul(region_rect, self.doc_size);
        let healed = spot_heal_region(w, h, &img, &stroke_cov, self.config.heal_mode, self.config.brush.size);
        self.composite_healed_region(target, region_rect, hole_bounds, &stroke_cov, &healed);
        hole_bounds
    }

    fn build_heal_coverage(&self, region_rect: PixelRect, hole_bounds: PixelRect) -> Option<Vec<f32>> {
        let w = region_rect.width() as usize;
        let h = region_rect.height() as usize;
        let mut stroke_cov = vec![0.0f32; w * h];
        let mut has_hole = false;
        for wy in hole_bounds.y0..hole_bounds.y1 {
            let ly = (wy - region_rect.y0) as usize;
            for wx in hole_bounds.x0..hole_bounds.x1 {
                let sel_cov = self.selection.as_ref().map_or(1.0, |m| m.coverage_at(wx, wy));
                let cov = (self.coverage.get(wx, wy) * sel_cov).clamp(0.0, 1.0);
                if cov > 1e-4 {
                    stroke_cov[ly * w + (wx - region_rect.x0) as usize] = cov;
                    has_hole = true;
                }
            }
        }
        has_hole.then_some(stroke_cov)
    }

    fn composite_healed_region(
        &mut self,
        target: &mut TiledSurface,
        region_rect: PixelRect,
        hole_bounds: PixelRect,
        stroke_cov: &[f32],
        healed_premul: &[f32],
    ) {
        let opacity = self.config.brush.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let patch = HealedPatch {
            region_rect,
            hole_bounds,
            stroke_cov,
            healed_premul,
            opacity,
            channel_mask: self.channel_mask,
        };
        let (tx0, ty0, tx1, ty1) = tile_range(hole_bounds);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let pre = self.snapshot_tile(tx, ty, target);
                composite_healed_tile((tx, ty), &patch, pre.as_ref(), target);
            }
        }
    }

    fn apply_blur_family_dabs(&mut self, dabs: &[StrokePoint], target: &mut TiledSurface) -> PixelRect {
        let mut step_dirty = PixelRect::EMPTY;
        for &dab in dabs {
            let fp = compute_dab_footprint(dab, self.config.brush, self.doc_size);
            if fp.rect.is_empty() {
                continue;
            }
            let halo = match self.config.blur_mode {
                BlurBrushMode::Blur => 1,
                BlurBrushMode::Sharpen => (PROTECT_DETAIL_SIGMA * 3.0).ceil() as i32,
                BlurBrushMode::Smudge => self.smudge.as_ref().map_or(2, |s| s.radius),
            };
            self.ensure_work_tiles_seeded(expand_rect_clamped(fp.rect, halo, self.doc_size));
            match self.config.blur_mode {
                BlurBrushMode::Blur => self.apply_blur_dab(&fp),
                BlurBrushMode::Sharpen => self.apply_sharpen_dab(&fp),
                BlurBrushMode::Smudge => self.apply_smudge_dab(&fp),
            }
            step_dirty = step_dirty.union(&fp.rect);
        }
        if !step_dirty.is_empty() {
            self.mix_work_back(target, step_dirty);
        }
        step_dirty
    }

    fn ensure_work_tiles_seeded(&mut self, rect: PixelRect) {
        if !self.config.blur_sample_all || rect.is_empty() {
            return;
        }
        let (tx0, ty0, tx1, ty1) = tile_range(rect);
        let doc_rect = PixelRect::from_size(self.doc_size);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                if self.work_seeded_tiles.insert((tx, ty)) {
                    seed_work_tile((tx, ty), doc_rect, &self.pre_source, self.doc_size, &mut self.work_surface);
                }
            }
        }
    }

    fn apply_blur_dab(&mut self, fp: &DabFootprint) {
        let strength = self.config.blur_strength;
        let src_rect = expand_rect_clamped(fp.rect, 1, self.doc_size);
        let sw = src_rect.width() as usize;
        let src_pm = read_surface_region_premul(&self.work_surface, src_rect);

        for wy in fp.rect.y0..fp.rect.y1 {
            for wx in fp.rect.x0..fp.rect.x1 {
                let k = (fp.at(wx, wy) * strength).clamp(0.0, 1.0);
                if k <= 1e-4 {
                    continue;
                }
                let blurred = binomial_3x3_at(&src_pm, src_rect, sw, wx, wy);
                let cur = u8_to_f32(self.work_surface.read_pixel(wx, wy));
                let blurred_straight = if blurred[3] > 1e-6 {
                    [blurred[0] / blurred[3], blurred[1] / blurred[3], blurred[2] / blurred[3], blurred[3]]
                } else {
                    [cur[0], cur[1], cur[2], 0.0]
                };
                self.work_surface.write_pixel(wx, wy, f32_to_u8(mix_premultiplied(cur, blurred_straight, k)));
            }
        }
    }

    fn apply_sharpen_dab(&mut self, fp: &DabFootprint) {
        let share = match self.sharpen.prev_center {
            Some(prev) => {
                let moved = (fp.center[0] - prev[0]).hypot(fp.center[1] - prev[1]);
                if moved < 1e-3 {
                    0.0
                } else {
                    (moved / (2.0 * fp.radius.max(0.5) * PROTECT_DETAIL_SPACING)).clamp(0.0, 1.0)
                }
            }
            None => 1.0,
        };
        self.sharpen.prev_center = Some(fp.center);
        if share <= 1e-4 {
            return;
        }
        let strength = self.config.blur_strength * share;
        let blurred = gaussian_blur_window_premul(&self.work_surface, fp.rect, self.doc_size, PROTECT_DETAIL_SIGMA);
        let fw = fp.rect.width() as usize;

        for wy in fp.rect.y0..fp.rect.y1 {
            let ly = (wy - fp.rect.y0) as usize;
            for wx in fp.rect.x0..fp.rect.x1 {
                let k = (fp.at(wx, wy) * strength).clamp(0.0, 1.0);
                if k <= 1e-4 {
                    continue;
                }
                let cur = u8_to_f32(self.work_surface.read_pixel(wx, wy));
                if cur[3] <= 1e-6 {
                    continue;
                }
                let bi = (ly * fw + (wx - fp.rect.x0) as usize) * 4;
                let mut out = cur;
                for c in 0..3 {
                    let d = cur[c] - blurred[bi + c];
                    let limited = d * PROTECT_DETAIL_LIMIT / (PROTECT_DETAIL_LIMIT + d.abs());
                    out[c] = (cur[c] + k * 4.0 * limited).clamp(0.0, 1.0);
                }
                self.work_surface.write_pixel(wx, wy, f32_to_u8(out));
            }
        }
    }

    fn apply_smudge_dab(&mut self, fp: &DabFootprint) {
        let Some(mut smudge) = self.smudge.take() else {
            return;
        };
        let cx = fp.center[0].floor() as i32;
        let cy = fp.center[1].floor() as i32;
        if !smudge.initialized {
            init_smudge_carry(&mut smudge, &self.work_surface, self.doc_size, (cx, cy), self.config);
        }
        lay_down_smudge(&smudge, &mut self.work_surface, fp, (cx, cy), self.config.blur_strength);
        pick_up_smudge(&mut smudge, &self.work_surface, self.doc_size, (cx, cy), self.config.blur_strength);
        self.smudge = Some(smudge);
    }

    fn mix_work_back(&mut self, target: &mut TiledSurface, rect: PixelRect) {
        let opacity = self.config.brush.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let (tx0, ty0, tx1, ty1) = tile_range(rect);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let pre = self.snapshot_tile(tx, ty, target);
                self.mix_work_tile((tx, ty), rect, pre.as_ref(), opacity, target);
            }
        }
    }

    fn mix_work_tile(
        &self,
        coord: (i32, i32),
        rect: PixelRect,
        pre: Option<&Arc<Vec<u8>>>,
        opacity: f32,
        target: &mut TiledSurface,
    ) {
        let (tx, ty) = coord;
        let side = TILE_SIZE as i32;
        let tile_rect = tile_intersection(tx, ty, rect);
        let mut tile_buf = pre.map_or_else(|| vec![0u8; TILE_BYTES], |s| s.as_ref().clone());
        let mut any_written = false;

        for wy in tile_rect.y0..tile_rect.y1 {
            let ly = (wy - ty * side) as usize;
            for wx in tile_rect.x0..tile_rect.x1 {
                let sel_cov = self.selection.as_ref().map_or(1.0, |m| m.coverage_at(wx, wy));
                let k = (sel_cov * opacity).clamp(0.0, 1.0);
                if k <= 1e-4 {
                    continue;
                }
                let lx = (wx - tx * side) as usize;
                let off = (ly * TILE_SIZE + lx) * 4;
                let orig_u8 = [tile_buf[off], tile_buf[off + 1], tile_buf[off + 2], tile_buf[off + 3]];
                let mixed = f32_to_u8(mix_premultiplied(
                    u8_to_f32(orig_u8),
                    u8_to_f32(self.work_surface.read_pixel(wx, wy)),
                    k,
                ));
                let out = self.channel_mask.mask_pixel(orig_u8, mixed);
                if out != orig_u8 {
                    tile_buf[off..off + 4].copy_from_slice(&out);
                    any_written = true;
                }
            }
        }
        if any_written {
            target.set_tile(tx, ty, Some(Arc::new(tile_buf)));
            target.prune_if_empty(tx, ty);
        }
    }

    fn apply_dodge_burn_dabs(&mut self, dabs: &[StrokePoint], target: &mut TiledSurface) -> PixelRect {
        let mut step_dirty = PixelRect::EMPTY;
        for &dab in dabs {
            step_dirty = step_dirty.union(&self.coverage.accumulate_dab(dab, self.config.brush, self.doc_size));
        }
        let opacity = self.config.brush.opacity.clamp(0.0, 1.0);
        if step_dirty.is_empty() || opacity <= 0.0 {
            return PixelRect::EMPTY;
        }
        let (tx0, ty0, tx1, ty1) = tile_range(step_dirty);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                if let Some(pre) = self.snapshot_tile(tx, ty, target) {
                    self.composite_dodge_tile((tx, ty), step_dirty, &pre, opacity, target);
                }
            }
        }
        step_dirty
    }

    fn composite_dodge_tile(
        &self,
        coord: (i32, i32),
        dirty: PixelRect,
        pre: &Arc<Vec<u8>>,
        opacity: f32,
        target: &mut TiledSurface,
    ) {
        let (tx, ty) = coord;
        let side = TILE_SIZE as i32;
        let tile_rect = tile_intersection(tx, ty, dirty);
        let mode = self.config.dodge_mode;
        let range = self.config.dodge_range;
        let exposure = self.config.dodge_exposure;
        let protect = self.config.dodge_protect_tones;
        let mut tile_buf = pre.as_ref().clone();
        let mut any_written = false;

        for wy in tile_rect.y0..tile_rect.y1 {
            let ly = (wy - ty * side) as usize;
            for wx in tile_rect.x0..tile_rect.x1 {
                let sel_cov = self.selection.as_ref().map_or(1.0, |m| m.coverage_at(wx, wy));
                let cov = (self.coverage.get(wx, wy) * sel_cov * opacity).clamp(0.0, 1.0);
                if cov <= 1e-4 {
                    continue;
                }
                let lx = (wx - tx * side) as usize;
                let off = (ly * TILE_SIZE + lx) * 4;
                let before = [tile_buf[off], tile_buf[off + 1], tile_buf[off + 2], tile_buf[off + 3]];
                let orig = u8_to_f32(before);
                if orig[3] <= 1e-6 {
                    continue;
                }
                let toned = match mode {
                    ToneMode::Dodge => dodge_burn_rgb([orig[0], orig[1], orig[2]], exposure, range, false, protect),
                    ToneMode::Burn => dodge_burn_rgb([orig[0], orig[1], orig[2]], exposure, range, true, protect),
                    ToneMode::Sponge => sponge_rgb_mode(
                        [orig[0], orig[1], orig[2]],
                        exposure,
                        self.config.sponge_mode == SpongeMode::Saturate,
                    ),
                };
                let out = [
                    orig[0] + (toned[0] - orig[0]) * cov,
                    orig[1] + (toned[1] - orig[1]) * cov,
                    orig[2] + (toned[2] - orig[2]) * cov,
                    orig[3],
                ];
                let masked = self.channel_mask.mask_pixel(before, f32_to_u8(out));
                tile_buf[off..off + 4].copy_from_slice(&masked);
                any_written = true;
            }
        }
        if any_written {
            target.set_tile(tx, ty, Some(Arc::new(tile_buf)));
        }
    }
}

struct HealedPatch<'a> {
    region_rect: PixelRect,
    hole_bounds: PixelRect,
    stroke_cov: &'a [f32],
    healed_premul: &'a [f32],
    opacity: f32,
    channel_mask: ChannelWriteMask,
}

fn composite_healed_tile(
    coord: (i32, i32),
    patch: &HealedPatch<'_>,
    pre: Option<&Arc<Vec<u8>>>,
    target: &mut TiledSurface,
) {
    let (tx, ty) = coord;
    let side = TILE_SIZE as i32;
    let rw = patch.region_rect.width() as usize;
    let tile_rect = tile_intersection(tx, ty, patch.hole_bounds);
    let mut tile_buf = pre.map_or_else(|| vec![0u8; TILE_BYTES], |s| s.as_ref().clone());
    let mut any_written = false;

    for wy in tile_rect.y0..tile_rect.y1 {
        let ly = (wy - ty * side) as usize;
        let ry = (wy - patch.region_rect.y0) as usize;
        for wx in tile_rect.x0..tile_rect.x1 {
            let rx = (wx - patch.region_rect.x0) as usize;
            let k = (patch.stroke_cov[ry * rw + rx] * patch.opacity).clamp(0.0, 1.0);
            if k <= 1e-4 {
                continue;
            }
            let hi = (ry * rw + rx) * 4;
            let healed = premul_to_straight([
                patch.healed_premul[hi],
                patch.healed_premul[hi + 1],
                patch.healed_premul[hi + 2],
                patch.healed_premul[hi + 3],
            ]);
            let lx = (wx - tx * side) as usize;
            let off = (ly * TILE_SIZE + lx) * 4;
            let before = [tile_buf[off], tile_buf[off + 1], tile_buf[off + 2], tile_buf[off + 3]];
            let dst = u8_to_f32(before);
            let out = patch.channel_mask.mask_pixel(before, f32_to_u8(mix_premultiplied(dst, healed, k)));
            tile_buf[off..off + 4].copy_from_slice(&out);
            any_written = true;
        }
    }
    if any_written {
        target.set_tile(tx, ty, Some(Arc::new(tile_buf)));
        target.prune_if_empty(tx, ty);
    }
}

fn seed_work_tile(
    coord: (i32, i32),
    doc_rect: PixelRect,
    pre_source: &SampleSource,
    doc_size: PixelSize,
    work_surface: &mut TiledSurface,
) {
    let (tx, ty) = coord;
    let tr = tile_intersection(tx, ty, doc_rect);
    if tr.is_empty() {
        return;
    }
    let side = TILE_SIZE as i32;
    let mut buf = vec![0u8; TILE_BYTES];
    let mut any = false;
    for wy in tr.y0..tr.y1 {
        let ly = (wy - ty * side) as usize;
        for wx in tr.x0..tr.x1 {
            let px = pre_source.read_pixel(wx, wy, doc_size);
            if px[3] != 0 {
                let lx = (wx - tx * side) as usize;
                let off = (ly * TILE_SIZE + lx) * 4;
                buf[off..off + 4].copy_from_slice(&px);
                any = true;
            }
        }
    }
    if any {
        work_surface.set_tile(tx, ty, Some(Arc::new(buf)));
    }
}

fn binomial_3x3_at(src_pm: &[f32], src_rect: PixelRect, sw: usize, wx: i32, wy: i32) -> [f32; 4] {
    const W3: [f32; 3] = [0.25, 0.5, 0.25];
    let mut acc = [0.0f32; 4];
    for (dy_idx, &wy_w) in W3.iter().enumerate() {
        let ny = (wy + dy_idx as i32 - 1).clamp(src_rect.y0, src_rect.y1 - 1);
        let sy = (ny - src_rect.y0) as usize;
        for (dx_idx, &wx_w) in W3.iter().enumerate() {
            let nx = (wx + dx_idx as i32 - 1).clamp(src_rect.x0, src_rect.x1 - 1);
            let sx = (nx - src_rect.x0) as usize;
            let w = wy_w * wx_w;
            let off = (sy * sw + sx) * 4;
            for c in 0..4 {
                acc[c] += src_pm[off + c] * w;
            }
        }
    }
    acc
}

fn init_smudge_carry(
    smudge: &mut SmudgeCarry,
    work_surface: &TiledSurface,
    doc_size: PixelSize,
    center: (i32, i32),
    config: RetouchStrokeConfig,
) {
    if config.smudge_finger_painting {
        let fg = config.brush.color;
        smudge.buf.fill(straight_to_premul(u8_to_f32([fg.r, fg.g, fg.b, fg.a])));
    } else {
        let (cx, cy) = center;
        let max_x = doc_size.width as i32 - 1;
        let max_y = doc_size.height as i32 - 1;
        let r = smudge.radius;
        let side = smudge.side;
        for qy in 0..side {
            let y = (cy + qy as i32 - r).clamp(0, max_y);
            for qx in 0..side {
                let x = (cx + qx as i32 - r).clamp(0, max_x);
                smudge.buf[qy * side + qx] = straight_to_premul(u8_to_f32(work_surface.read_pixel(x, y)));
            }
        }
    }
    smudge.initialized = true;
}

fn lay_down_smudge(
    smudge: &SmudgeCarry,
    work_surface: &mut TiledSurface,
    fp: &DabFootprint,
    center: (i32, i32),
    strength: f32,
) {
    let (cx, cy) = center;
    let r = smudge.radius;
    let side = smudge.side;
    for wy in fp.rect.y0..fp.rect.y1 {
        let qy = wy - cy + r;
        if qy < 0 || qy >= side as i32 {
            continue;
        }
        for wx in fp.rect.x0..fp.rect.x1 {
            let qx = wx - cx + r;
            if qx < 0 || qx >= side as i32 {
                continue;
            }
            let k = (fp.at(wx, wy) * strength).clamp(0.0, 1.0);
            if k <= 1e-4 {
                continue;
            }
            let carried = premul_to_straight(smudge.buf[qy as usize * side + qx as usize]);
            let cur = u8_to_f32(work_surface.read_pixel(wx, wy));
            work_surface.write_pixel(wx, wy, f32_to_u8(mix_premultiplied(cur, carried, k)));
        }
    }
}

fn pick_up_smudge(
    smudge: &mut SmudgeCarry,
    work_surface: &TiledSurface,
    doc_size: PixelSize,
    center: (i32, i32),
    strength: f32,
) {
    let (cx, cy) = center;
    let max_x = doc_size.width as i32 - 1;
    let max_y = doc_size.height as i32 - 1;
    let r = smudge.radius;
    let side = smudge.side;
    let keep = strength;
    let take = 1.0 - keep;
    for qy in 0..side {
        let wy = cy + qy as i32 - r;
        if wy < 0 || wy > max_y {
            continue;
        }
        for qx in 0..side {
            let wx = cx + qx as i32 - r;
            if wx < 0 || wx > max_x {
                continue;
            }
            let pm = straight_to_premul(u8_to_f32(work_surface.read_pixel(wx, wy)));
            let slot = &mut smudge.buf[qy * side + qx];
            for c in 0..4 {
                slot[c] = slot[c] * keep + pm[c] * take;
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Dodge / Burn tone curves (ported from photocraft-algo)
// -----------------------------------------------------------------------------

/// Rec. 601 luma of a straight RGB triple.
#[inline]
pub fn rec601_luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// Dodge (`burn = false`) or Burn transfer for one normalized channel value `v` at exposure `e`.
#[inline]
pub fn tone_curve(v: f32, e: f32, range: ToneRange, burn: bool) -> f32 {
    let v = v.clamp(0.0, 1.0);
    let e = e.clamp(0.0, 1.0);
    match (range, burn) {
        (ToneRange::Midtones, false) => {
            let w = (4.0 * v * (1.0 - v)).clamp(0.0, 1.0);
            (v + w * (v.powf(1.0 / (1.0 + e)) - v)).clamp(0.0, 1.0)
        }
        (ToneRange::Midtones, true) => {
            let w = (4.0 * v * (1.0 - v)).clamp(0.0, 1.0);
            (v + w * (v.powf(1.0 + e) - v)).clamp(0.0, 1.0)
        }
        (ToneRange::Shadows, false) => (v + e * (1.0 - v).powi(3)).clamp(0.0, 1.0),
        (ToneRange::Shadows, true) => (v - e * (1.0 - v).powi(2) * v).clamp(0.0, 1.0),
        (ToneRange::Highlights, false) => (v + e * v.powi(2) * (1.0 - v)).clamp(0.0, 1.0),
        (ToneRange::Highlights, true) => (v - e * v.powi(3)).clamp(0.0, 1.0),
    }
}

#[inline]
fn compress_gamut(c: [f32; 3], luma_target: f32) -> [f32; 3] {
    let l = luma_target.clamp(0.0, 1.0);
    let lo = c[0].min(c[1]).min(c[2]);
    let hi = c[0].max(c[1]).max(c[2]);
    let mut t = 1.0f32;
    if hi > 1.0 && hi - l > 1e-9 {
        t = t.min((1.0 - l) / (hi - l));
    }
    if lo < 0.0 && l - lo > 1e-9 {
        t = t.min(l / (l - lo));
    }
    [(l + (c[0] - l) * t).clamp(0.0, 1.0), (l + (c[1] - l) * t).clamp(0.0, 1.0), (l + (c[2] - l) * t).clamp(0.0, 1.0)]
}

/// Applies Dodge or Burn to a straight RGB color, optionally preserving hue via Rec.601 luma scaling + gamut clamp.
pub fn dodge_burn_rgb(c: [f32; 3], exposure: f32, range: ToneRange, burn: bool, protect_tones: bool) -> [f32; 3] {
    if exposure <= 0.0 {
        return c;
    }
    if protect_tones {
        let l = rec601_luma(c);
        let nl = tone_curve(l, exposure, range, burn);
        let scaled = if l > 1e-6 { [c[0] * nl / l, c[1] * nl / l, c[2] * nl / l] } else { [nl; 3] };
        compress_gamut(scaled, nl)
    } else {
        [
            tone_curve(c[0], exposure, range, burn),
            tone_curve(c[1], exposure, range, burn),
            tone_curve(c[2], exposure, range, burn),
        ]
    }
}

/// Applies Sponge desaturation toward Rec.601 luma at `exposure`.
pub fn sponge_rgb(c: [f32; 3], exposure: f32) -> [f32; 3] {
    sponge_rgb_mode(c, exposure, false)
}

/// Applies Sponge desaturation (`saturate = false`) or saturation boost (`saturate = true`) around Rec.601 luma.
pub fn sponge_rgb_mode(c: [f32; 3], exposure: f32, saturate: bool) -> [f32; 3] {
    let e = exposure.clamp(0.0, 1.0);
    let l = rec601_luma(c);
    let factor = if saturate { 1.0 + e } else { 1.0 - e };
    [
        (l + (c[0] - l) * factor).clamp(0.0, 1.0),
        (l + (c[1] - l) * factor).clamp(0.0, 1.0),
        (l + (c[2] - l) * factor).clamp(0.0, 1.0),
    ]
}

// -----------------------------------------------------------------------------
// Premultiplied RGBA & Local Gaussian Blur Helpers
// -----------------------------------------------------------------------------

#[inline]
fn u8_to_f32(px: [u8; 4]) -> [f32; 4] {
    [
        f32::from(px[0]) * (1.0 / 255.0),
        f32::from(px[1]) * (1.0 / 255.0),
        f32::from(px[2]) * (1.0 / 255.0),
        f32::from(px[3]) * (1.0 / 255.0),
    ]
}

#[inline]
fn f32_to_u8(px: [f32; 4]) -> [u8; 4] {
    let a = (px[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    if a == 0 {
        return [0, 0, 0, 0];
    }
    [
        (px[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (px[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (px[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        a,
    ]
}

#[inline]
fn straight_to_premul(px: [f32; 4]) -> [f32; 4] {
    let a = px[3].clamp(0.0, 1.0);
    [px[0] * a, px[1] * a, px[2] * a, a]
}

#[inline]
fn premul_to_straight(pm: [f32; 4]) -> [f32; 4] {
    let a = pm[3].clamp(0.0, 1.0);
    if a > 1e-6 {
        [(pm[0] / a).clamp(0.0, 1.0), (pm[1] / a).clamp(0.0, 1.0), (pm[2] / a).clamp(0.0, 1.0), a]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    }
}

/// Premultiplied linear interpolation (`dst` -> `src` by `k`), avoiding dark fringes near transparency.
#[inline]
pub fn mix_premultiplied(dst: [f32; 4], src: [f32; 4], k: f32) -> [f32; 4] {
    let k = k.clamp(0.0, 1.0);
    let inv = 1.0 - k;
    let da = dst[3].clamp(0.0, 1.0);
    let sa = src[3].clamp(0.0, 1.0);
    let oa = da * inv + sa * k;
    if oa > 1e-6 {
        [
            ((dst[0] * da * inv + src[0] * sa * k) / oa).clamp(0.0, 1.0),
            ((dst[1] * da * inv + src[1] * sa * k) / oa).clamp(0.0, 1.0),
            ((dst[2] * da * inv + src[2] * sa * k) / oa).clamp(0.0, 1.0),
            oa.clamp(0.0, 1.0),
        ]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    }
}

/// Porter-Duff Source-Over in premultiplied space (straight in, straight out).
#[inline]
pub fn over_premultiplied(dst: [f32; 4], src: [f32; 4], k: f32) -> [f32; 4] {
    let eff = (src[3].clamp(0.0, 1.0) * k.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    if eff <= 1e-6 {
        return dst;
    }
    let da = dst[3].clamp(0.0, 1.0);
    let inv = 1.0 - eff;
    let oa = eff + da * inv;
    if oa > 1e-6 {
        [
            ((src[0] * eff + dst[0] * da * inv) / oa).clamp(0.0, 1.0),
            ((src[1] * eff + dst[1] * da * inv) / oa).clamp(0.0, 1.0),
            ((src[2] * eff + dst[2] * da * inv) / oa).clamp(0.0, 1.0),
            oa.clamp(0.0, 1.0),
        ]
    } else {
        [0.0, 0.0, 0.0, 0.0]
    }
}

fn tile_range(rect: PixelRect) -> (i32, i32, i32, i32) {
    let side = TILE_SIZE as i32;
    (rect.x0.div_euclid(side), rect.y0.div_euclid(side), (rect.x1 - 1).div_euclid(side), (rect.y1 - 1).div_euclid(side))
}

fn tile_intersection(tx: i32, ty: i32, rect: PixelRect) -> PixelRect {
    let side = TILE_SIZE as i32;
    PixelRect {
        x0: rect.x0.max(tx * side),
        y0: rect.y0.max(ty * side),
        x1: rect.x1.min((tx + 1) * side),
        y1: rect.y1.min((ty + 1) * side),
    }
}

fn expand_rect_clamped(rect: PixelRect, pad: i32, size: PixelSize) -> PixelRect {
    PixelRect {
        x0: (rect.x0 - pad).max(0),
        y0: (rect.y0 - pad).max(0),
        x1: (rect.x1 + pad).min(size.width as i32),
        y1: (rect.y1 + pad).min(size.height as i32),
    }
}

fn read_surface_region_premul(surf: &TiledSurface, rect: PixelRect) -> Vec<f32> {
    let w = rect.width() as usize;
    let h = rect.height() as usize;
    let mut out = vec![0.0f32; w * h * 4];
    for ly in 0..h {
        let wy = rect.y0 + ly as i32;
        for lx in 0..w {
            let wx = rect.x0 + lx as i32;
            let pm = straight_to_premul(u8_to_f32(surf.read_pixel(wx, wy)));
            let off = (ly * w + lx) * 4;
            out[off..off + 4].copy_from_slice(&pm);
        }
    }
    out
}

fn build_gaussian_kernel(sigma: f32) -> (i32, Vec<f32>) {
    let r = (sigma * 3.0).ceil().max(1.0) as i32;
    let denom = (2.0 * sigma * sigma).max(1e-6);
    let mut kernel: Vec<f32> = (-r..=r).map(|i| (-((i * i) as f32) / denom).exp()).collect();
    let ksum: f32 = kernel.iter().sum();
    for v in &mut kernel {
        *v /= ksum;
    }
    (r, kernel)
}

fn gaussian_blur_window_premul(surf: &TiledSurface, win: PixelRect, doc_size: PixelSize, sigma: f32) -> Vec<f32> {
    let ow = win.width() as usize;
    let oh = win.height() as usize;
    if ow == 0 || oh == 0 || doc_size.is_empty() {
        return Vec::new();
    }
    let (r, kernel) = build_gaussian_kernel(sigma);
    let max_x = doc_size.width as i32 - 1;
    let max_y = doc_size.height as i32 - 1;
    let th = oh + (2 * r) as usize;
    let row_w = ow + (2 * r) as usize;
    let mut tmp = vec![0.0f32; ow * th * 4];
    let mut row_buf = vec![0.0f32; row_w * 4];

    for ty in 0..th {
        let wy = (win.y0 + ty as i32 - r).clamp(0, max_y);
        for rx in 0..row_w {
            let wx = (win.x0 + rx as i32 - r).clamp(0, max_x);
            let pm = straight_to_premul(u8_to_f32(surf.read_pixel(wx, wy)));
            row_buf[rx * 4..rx * 4 + 4].copy_from_slice(&pm);
        }
        convolve_row_h(&row_buf, &kernel, ow, &mut tmp[ty * ow * 4..(ty + 1) * ow * 4]);
    }
    convolve_vertical_to_straight(&tmp, &kernel, ow, oh)
}

fn convolve_row_h(row_buf: &[f32], kernel: &[f32], ow: usize, dst_row: &mut [f32]) {
    for (ki, &kv) in kernel.iter().enumerate() {
        for ox in 0..ow {
            let s = (ox + ki) * 4;
            let d = ox * 4;
            for c in 0..4 {
                dst_row[d + c] += row_buf[s + c] * kv;
            }
        }
    }
}

fn convolve_vertical_to_straight(tmp: &[f32], kernel: &[f32], ow: usize, oh: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; ow * oh * 4];
    for oy in 0..oh {
        let dst_row = &mut out[oy * ow * 4..(oy + 1) * ow * 4];
        for (ki, &kv) in kernel.iter().enumerate() {
            let src_row = &tmp[(oy + ki) * ow * 4..(oy + ki + 1) * ow * 4];
            for (d, &s) in dst_row.iter_mut().zip(src_row) {
                *d += s * kv;
            }
        }
        for ox in 0..ow {
            let off = ox * 4;
            let straight = premul_to_straight([dst_row[off], dst_row[off + 1], dst_row[off + 2], dst_row[off + 3]]);
            dst_row[off..off + 4].copy_from_slice(&straight);
        }
    }
    out
}

// -----------------------------------------------------------------------------
// Spot Healing: Patch Synthesis + Cascadic Multigrid Poisson Seamless Blend
// -----------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ImageGrid<'a> {
    w: usize,
    h: usize,
    data: &'a [f32],
}

#[derive(Clone, Copy)]
struct QuiltBlock {
    bx: i32,
    by: i32,
    size: i32,
    overlap: i32,
}

struct ProximityCtx<'a> {
    grid: ImageGrid<'a>,
    integral: &'a MaskIntegral,
    pts: &'a [(i32, i32)],
    bbox: (i32, i32, i32, i32),
    max_rad: i32,
}

pub(crate) fn compute_heal_sampling_window(hole_bounds: PixelRect, doc_size: PixelSize) -> PixelRect {
    let max_dim = hole_bounds.width().max(hole_bounds.height()) as i32;
    let margin = (max_dim * 2).clamp(20, 128);
    expand_rect_clamped(hole_bounds, margin, doc_size)
}

fn dilate_mask(w: usize, h: usize, mask: &[bool], radius: usize) -> Vec<bool> {
    let mut tmp = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                for xx in x.saturating_sub(radius)..(x + radius + 1).min(w) {
                    tmp[y * w + xx] = true;
                }
            }
        }
    }
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if tmp[y * w + x] {
                for yy in y.saturating_sub(radius)..(y + radius + 1).min(h) {
                    out[yy * w + x] = true;
                }
            }
        }
    }
    out
}

fn mask_bbox(w: usize, h: usize, mask: &[bool]) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
}

struct MaskIntegral {
    w: usize,
    h: usize,
    sum: Vec<u32>,
}

impl MaskIntegral {
    fn new(w: usize, h: usize, mask: &[bool]) -> Self {
        let mut sum = vec![0u32; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row_acc = 0u32;
            for x in 0..w {
                row_acc += u32::from(mask[y * w + x]);
                sum[(y + 1) * (w + 1) + (x + 1)] = sum[y * (w + 1) + (x + 1)] + row_acc;
            }
        }
        Self { w, h, sum }
    }

    fn count(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> u32 {
        let ax0 = x0.clamp(0, self.w as i32) as usize;
        let ay0 = y0.clamp(0, self.h as i32) as usize;
        let ax1 = x1.clamp(0, self.w as i32) as usize;
        let ay1 = y1.clamp(0, self.h as i32) as usize;
        if ax0 >= ax1 || ay0 >= ay1 {
            return 0;
        }
        let s = self.w + 1;
        self.sum[ay1 * s + ax1] + self.sum[ay0 * s + ax0] - self.sum[ay0 * s + ax1] - self.sum[ay1 * s + ax0]
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Runs content-aware synthesis + seamless cloning on a straight-RGBA8 window using soft `cov` (`0..=1`).
pub(crate) fn content_aware_heal_rgba8(
    w: usize,
    h: usize,
    src_rgba8: &[u8],
    cov: &[f32],
    mode: HealMode,
    block_hint: f32,
) -> Vec<u8> {
    let mut img = Vec::with_capacity(w * h * 4);
    for &px in src_rgba8.as_chunks::<4>().0 {
        let pm = straight_to_premul(u8_to_f32(px));
        img.extend_from_slice(&pm);
    }
    let healed = spot_heal_region(w, h, &img, cov, mode, block_hint);
    let mut out = Vec::with_capacity(w * h * 4);
    for &pm in healed.as_chunks::<4>().0 {
        let st = f32_to_u8(premul_to_straight(pm));
        out.extend_from_slice(&st);
    }
    out
}

fn spot_heal_region(w: usize, h: usize, img: &[f32], stroke_cov: &[f32], mode: HealMode, brush_size: f32) -> Vec<f32> {
    // Use a soft threshold for synthesis hole detection so faint feathered-selection tails
    // remain available as boundary context while `composite_healed_tile` blends smoothly by `stroke_cov`.
    let mut hole: Vec<bool> = stroke_cov.iter().map(|&c| c > 0.05).collect();
    if !hole.iter().any(|&b| b) {
        hole = stroke_cov.iter().map(|&c| c > 1e-4).collect();
        if !hole.iter().any(|&b| b) {
            return img.to_vec();
        }
    }
    let grid = ImageGrid { w, h, data: img };
    let domain = dilate_mask(w, h, &hole, 2);
    let heal_mask = dilate_mask(w, h, &hole, 1);

    let synthesized = match mode {
        HealMode::ProximityMatch => {
            let ring = (brush_size / 8.0).clamp(3.0, 16.0) as i32;
            let max_rad = (w.max(h) / 2) as i32;
            best_proximity_offset(grid, &domain, ring, max_rad)
                .and_then(|(dx, dy)| copy_translated_patch(grid, &domain, dx, dy))
                .unwrap_or_else(|| membrane_fill_rgba(w, h, img, &domain))
        }
        HealMode::ContentAware => {
            let block = (brush_size / 3.0).clamp(6.0, 20.0) as usize;
            content_aware_fill(grid, &domain, block)
        }
        HealMode::CreateTexture => {
            let block = (brush_size / 4.0).clamp(6.0, 28.0) as usize;
            synthesize_texture(grid, &domain, block, 0x5EED_C0DE)
        }
    };
    seamless_clone_rgba(w, h, &synthesized, img, &heal_mask)
}

fn best_proximity_offset(grid: ImageGrid<'_>, hole: &[bool], ring: i32, max_radius: i32) -> Option<(i32, i32)> {
    let (bx0, by0, bx1, by1) = mask_bbox(grid.w, grid.h, hole)?;
    let max_rad = max_radius.clamp(0, grid.w.max(grid.h) as i32);
    if max_rad == 0 {
        return None;
    }
    let ring = ring.max(1);
    let integral = MaskIntegral::new(grid.w, grid.h, hole);
    let pts = sample_ring_points(grid.w, grid.h, hole, &integral, (bx0, by0, bx1, by1), ring);
    if pts.is_empty() {
        return None;
    }
    let ctx = ProximityCtx {
        grid,
        integral: &integral,
        pts: &pts,
        bbox: (bx0 as i32, by0 as i32, bx1 as i32, by1 as i32),
        max_rad,
    };
    let step = (max_rad / 20).max(1);
    let mut best = search_offset_grid(&ctx, (-max_rad, -max_rad), (max_rad, max_rad), step, None);
    if step > 1
        && let Some(((bx, by), _)) = best
    {
        best = search_offset_grid(&ctx, (bx - step, by - step), (bx + step, by + step), 1, best);
    }
    best.map(|(off, _)| off)
}

fn sample_ring_points(
    w: usize,
    h: usize,
    hole: &[bool],
    integral: &MaskIntegral,
    bbox: (usize, usize, usize, usize),
    ring: i32,
) -> Vec<(i32, i32)> {
    let (bx0, by0, bx1, by1) = bbox;
    let (rx0, ry0) = ((bx0 as i32 - ring).max(0), (by0 as i32 - ring).max(0));
    let (rx1, ry1) = ((bx1 as i32 + ring).min(w as i32), (by1 as i32 + ring).min(h as i32));
    let mut ring_pts = Vec::new();
    for y in ry0..ry1 {
        for x in rx0..rx1 {
            if !hole[y as usize * w + x as usize] && integral.count(x - ring, y - ring, x + ring + 1, y + ring + 1) > 0
            {
                ring_pts.push((x, y));
            }
        }
    }
    let stride = (ring_pts.len() / 1200).max(1);
    ring_pts.into_iter().step_by(stride).collect()
}

fn search_offset_grid(
    ctx: &ProximityCtx<'_>,
    min_off: (i32, i32),
    max_off: (i32, i32),
    step: i32,
    mut best: Option<((i32, i32), f32)>,
) -> Option<((i32, i32), f32)> {
    let mut dy = min_off.1;
    while dy <= max_off.1 {
        let mut dx = min_off.0;
        while dx <= max_off.0 {
            let cutoff = best.map_or(f32::INFINITY, |(_, e)| e);
            if let Some(err) = eval_offset_ssd(ctx, (dx, dy), cutoff)
                && err < cutoff
            {
                best = Some(((dx, dy), err));
            }
            dx += step;
        }
        dy += step;
    }
    best
}

fn eval_offset_ssd(ctx: &ProximityCtx<'_>, off: (i32, i32), cutoff: f32) -> Option<f32> {
    let (dx, dy) = off;
    let w = ctx.grid.w;
    let h = ctx.grid.h;
    if (dx, dy) == (0, 0) {
        return None;
    }
    let (hx0, hy0, hx1, hy1) = (ctx.bbox.0 + dx, ctx.bbox.1 + dy, ctx.bbox.2 + dx, ctx.bbox.3 + dy);
    if hx0 < 0 || hy0 < 0 || hx1 > w as i32 || hy1 > h as i32 || ctx.integral.count(hx0, hy0, hx1, hy1) != 0 {
        return None;
    }
    let n = ctx.pts.len() as f32;
    let penalty = 1.0 + 1e-3 * (dx as f32).hypot(dy as f32) / (ctx.max_rad as f32).max(1.0);
    let mut err = 0.0f32;
    for (idx, &(x, y)) in ctx.pts.iter().enumerate() {
        let sx = x + dx;
        let sy = y + dy;
        if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
            return None;
        }
        let a = (y as usize * w + x as usize) * 4;
        let b = (sy as usize * w + sx as usize) * 4;
        for c in 0..4 {
            let d = ctx.grid.data[a + c] - ctx.grid.data[b + c];
            err += d * d;
        }
        if idx % 32 == 31 && cutoff.is_finite() && (err / n) * penalty >= cutoff {
            return None;
        }
    }
    Some((err / n) * penalty)
}

fn copy_translated_patch(grid: ImageGrid<'_>, mask: &[bool], dx: i32, dy: i32) -> Option<Vec<f32>> {
    let mut out = grid.data.to_vec();
    for (i, &masked) in mask.iter().enumerate() {
        if !masked {
            continue;
        }
        let sx = (i % grid.w) as i32 + dx;
        let sy = (i / grid.w) as i32 + dy;
        if sx < 0 || sy < 0 || sx >= grid.w as i32 || sy >= grid.h as i32 {
            return None;
        }
        let src = (sy as usize * grid.w + sx as usize) * 4;
        let dst = i * 4;
        out[dst..dst + 4].copy_from_slice(&grid.data[src..src + 4]);
    }
    Some(out)
}

fn content_aware_fill(grid: ImageGrid<'_>, domain: &[bool], block: usize) -> Vec<f32> {
    let ring = (block / 2).clamp(3, 12) as i32;
    let max_rad = (grid.w.max(grid.h) / 2) as i32;
    if let Some((dx, dy)) = best_proximity_offset(grid, domain, ring, max_rad)
        && let Some(patched) = copy_translated_patch(grid, domain, dx, dy)
    {
        return patched;
    }
    synthesize_texture(grid, domain, block, 0xC0A7_E471)
}

fn synthesize_texture(grid: ImageGrid<'_>, hole: &[bool], block: usize, seed: u64) -> Vec<f32> {
    let mut out = grid.data.to_vec();
    let Some((bx0, by0, bx1, by1)) = mask_bbox(grid.w, grid.h, hole) else {
        return out;
    };
    let b = block.clamp(4, grid.w.max(grid.h).max(4)) as i32;
    let ov = (b / 3).max(1);
    let integral = MaskIntegral::new(grid.w, grid.h, hole);
    let cands = collect_texture_candidates(grid.w, grid.h, &integral, b, ov);
    if cands.is_empty() {
        return membrane_fill_rgba(grid.w, grid.h, grid.data, hole);
    }

    let mut filled: Vec<bool> = hole.iter().map(|&x| !x).collect();
    let mut rng = SplitMix64::new(seed);
    let mut by = by0 as i32;
    while by < by1 as i32 {
        let mut bx = bx0 as i32;
        while bx < bx1 as i32 {
            if integral.count(bx, by, bx + b, by + b) > 0 {
                let qb = QuiltBlock { bx, by, size: b, overlap: ov };
                let cand = pick_best_texture_block(grid, &out, &filled, &cands, qb, &mut rng);
                paste_quilted_block(grid, &mut out, hole, &mut filled, qb, cand);
            }
            bx += b;
        }
        by += b;
    }
    out
}

fn collect_texture_candidates(w: usize, h: usize, integral: &MaskIntegral, b: i32, ov: i32) -> Vec<(i32, i32)> {
    let mut cands = Vec::new();
    for y in ov..(h as i32 - b - ov) {
        for x in ov..(w as i32 - b - ov) {
            if integral.count(x - ov, y - ov, x + b + ov, y + b + ov) == 0 {
                cands.push((x, y));
            }
        }
    }
    cands
}

fn pick_best_texture_block(
    grid: ImageGrid<'_>,
    out: &[f32],
    filled: &[bool],
    cands: &[(i32, i32)],
    qb: QuiltBlock,
    rng: &mut SplitMix64,
) -> (i32, i32) {
    let mut best = (cands[0], f32::INFINITY);
    for _ in 0..48 {
        let cand = cands[(rng.next() as usize) % cands.len()];
        let score = score_texture_candidate(grid, out, filled, qb, cand);
        if score < best.1 {
            best = (cand, score);
        }
    }
    best.0
}

fn score_texture_candidate(grid: ImageGrid<'_>, out: &[f32], filled: &[bool], qb: QuiltBlock, cand: (i32, i32)) -> f32 {
    let (mut err, mut cnt) = (0.0f32, 0u32);
    for y in (qb.by - qb.overlap)..(qb.by + qb.size + qb.overlap) {
        for x in (qb.bx - qb.overlap)..(qb.bx + qb.size + qb.overlap) {
            if x < 0 || y < 0 || x >= grid.w as i32 || y >= grid.h as i32 || !filled[y as usize * grid.w + x as usize] {
                continue;
            }
            let a = (y as usize * grid.w + x as usize) * 4;
            let s = ((y - qb.by + cand.1) as usize * grid.w + (x - qb.bx + cand.0) as usize) * 4;
            for ch in 0..4 {
                let d = out[a + ch] - grid.data[s + ch];
                err += d * d;
            }
            cnt += 1;
        }
    }
    if cnt == 0 { 0.0 } else { err / cnt as f32 }
}

fn paste_quilted_block(
    grid: ImageGrid<'_>,
    out: &mut [f32],
    hole: &[bool],
    filled: &mut [bool],
    qb: QuiltBlock,
    cand: (i32, i32),
) {
    let x0 = (qb.bx - qb.overlap).max(0);
    let y0 = (qb.by - qb.overlap).max(0);
    let x1 = (qb.bx + qb.size + qb.overlap).min(grid.w as i32);
    let y1 = (qb.by + qb.size + qb.overlap).min(grid.h as i32);

    let err_at = |x: i32, y: i32| -> f32 {
        let idx = y as usize * grid.w + x as usize;
        if !(hole[idx] && filled[idx]) {
            return 0.0;
        }
        let a = idx * 4;
        let s = ((y - qb.by + cand.1) as usize * grid.w + (x - qb.bx + cand.0) as usize) * 4;
        (0..4).map(|c| (out[a + c] - grid.data[s + c]).powi(2)).sum()
    };

    let left = min_error_cut((x0..(qb.bx + qb.overlap).min(x1)).len(), (y0..y1).len(), |u, v| {
        err_at(x0 + u as i32, y0 + v as i32)
    });
    let top = min_error_cut((y0..(qb.by + qb.overlap).min(y1)).len(), (x0..x1).len(), |u, v| {
        err_at(x0 + v as i32, y0 + u as i32)
    });

    for y in y0..y1 {
        for x in x0..x1 {
            let idx = y as usize * grid.w + x as usize;
            if !hole[idx] {
                continue;
            }
            let u = (x - x0) as usize;
            let v = (y - y0) as usize;
            let keep = filled[idx] && (left.get(v).is_some_and(|&s| u < s) || top.get(u).is_some_and(|&s| v < s));
            if !keep {
                let a = idx * 4;
                let s = ((y - qb.by + cand.1) as usize * grid.w + (x - qb.bx + cand.0) as usize) * 4;
                out[a..a + 4].copy_from_slice(&grid.data[s..s + 4]);
            }
            filled[idx] = true;
        }
    }
}

fn min_error_cut(across: usize, along: usize, err: impl Fn(usize, usize) -> f32) -> Vec<usize> {
    if across == 0 || along == 0 {
        return Vec::new();
    }
    let mut acc: Vec<f32> = (0..along).flat_map(|v| (0..across).map(move |u| (u, v))).map(|(u, v)| err(u, v)).collect();
    if acc.iter().all(|&x| x == 0.0) {
        return Vec::new();
    }
    for v in 1..along {
        for u in 0..across {
            let lo = u.saturating_sub(1);
            let hi = (u + 1).min(across - 1);
            let m = (lo..=hi).map(|k| acc[(v - 1) * across + k]).fold(f32::INFINITY, f32::min);
            acc[v * across + u] += m;
        }
    }
    let argmin = |v: usize, lo: usize, hi: usize| -> usize {
        (lo..=hi).min_by(|a, b| acc[v * across + a].total_cmp(&acc[v * across + b])).unwrap_or(lo)
    };
    let mut cut = vec![0usize; along];
    let mut u = argmin(along - 1, 0, across - 1);
    for v in (0..along).rev() {
        if v + 1 < along {
            u = argmin(v, u.saturating_sub(1), (u + 1).min(across - 1));
        }
        cut[v] = u;
    }
    cut
}

fn seamless_clone_rgba(w: usize, h: usize, src: &[f32], dst: &[f32], mask: &[bool]) -> Vec<f32> {
    let mut out = dst.to_vec();
    for ch in 0..4 {
        let mut hv: Vec<f32> =
            (0..w * h).map(|i| if mask[i] { 0.0 } else { dst[i * 4 + ch] - src[i * 4 + ch] }).collect();
        solve_membrane(w, h, mask, &mut hv, 0);
        for i in 0..w * h {
            if mask[i] {
                out[i * 4 + ch] = (src[i * 4 + ch] + hv[i]).clamp(0.0, 1.0);
            }
        }
    }
    out
}

fn membrane_fill_rgba(w: usize, h: usize, img: &[f32], hole: &[bool]) -> Vec<f32> {
    let mut out = img.to_vec();
    for ch in 0..4 {
        let mut v: Vec<f32> = (0..w * h).map(|i| if hole[i] { 0.0 } else { img[i * 4 + ch] }).collect();
        solve_membrane(w, h, hole, &mut v, 0);
        for i in 0..w * h {
            if hole[i] {
                out[i * 4 + ch] = v[i].clamp(0.0, 1.0);
            }
        }
    }
    out
}

fn solve_membrane(w: usize, h: usize, unknown: &[bool], v: &mut [f32], depth: usize) {
    let n_unknown = unknown.iter().filter(|&&u| u).count();
    if n_unknown == 0 {
        return;
    }
    let (mut known_sum, mut known_cnt) = (0.0f32, 0usize);
    for (&val, &u) in v.iter().zip(unknown) {
        if !u {
            known_sum += val;
            known_cnt += 1;
        }
    }
    if known_cnt == 0 {
        return;
    }

    if w >= 8 && h >= 8 && n_unknown > 64 && depth < 14 {
        let (cw, chh) = (w.div_ceil(2), h.div_ceil(2));
        let (cu, mut cv) = restrict_membrane(w, h, cw, chh, unknown, v);
        solve_membrane(cw, chh, &cu, &mut cv, depth + 1);
        prolong_membrane(w, h, cw, chh, unknown, &cv, v);
        sor_sweep(w, h, unknown, v, POISSON_FINE_ITERS, POISSON_FINE_OMEGA);
    } else {
        let mean = known_sum / known_cnt as f32;
        for (val, &u) in v.iter_mut().zip(unknown) {
            if u {
                *val = mean;
            }
        }
        sor_sweep(w, h, unknown, v, 1000, 1.85);
    }
}

fn restrict_membrane(w: usize, h: usize, cw: usize, chh: usize, unknown: &[bool], v: &[f32]) -> (Vec<bool>, Vec<f32>) {
    let mut cu = vec![true; cw * chh];
    let mut cv = vec![0.0f32; cw * chh];
    for cy in 0..chh {
        for cx in 0..cw {
            let (mut s, mut n) = (0.0f32, 0u32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (cx * 2 + dx, cy * 2 + dy);
                if x < w && y < h && !unknown[y * w + x] {
                    s += v[y * w + x];
                    n += 1;
                }
            }
            if n > 0 {
                cu[cy * cw + cx] = false;
                cv[cy * cw + cx] = s / n as f32;
            }
        }
    }
    (cu, cv)
}

fn prolong_membrane(w: usize, h: usize, cw: usize, chh: usize, unknown: &[bool], cv: &[f32], v: &mut [f32]) {
    if cw == 0 || chh == 0 {
        return;
    }
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, (chh - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(chh - 1);
        let ty = fy - y0 as f32;
        for x in 0..w {
            if !unknown[y * w + x] {
                continue;
            }
            let fx = ((x as f32 + 0.5) * 0.5 - 0.5).clamp(0.0, (cw - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(cw - 1);
            let tx = fx - x0 as f32;
            let top = cv[y0 * cw + x0] + (cv[y0 * cw + x1] - cv[y0 * cw + x0]) * tx;
            let bot = cv[y1 * cw + x0] + (cv[y1 * cw + x1] - cv[y1 * cw + x0]) * tx;
            v[y * w + x] = top + (bot - top) * ty;
        }
    }
}

fn sor_sweep(w: usize, h: usize, unknown: &[bool], v: &mut [f32], max_iter: usize, omega: f32) {
    let cells: Vec<(usize, u8)> = (0..w * h)
        .filter(|&i| unknown[i])
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let m = u8::from(x > 0) | (u8::from(x + 1 < w) << 1) | (u8::from(y > 0) << 2) | (u8::from(y + 1 < h) << 3);
            (i, m)
        })
        .collect();
    for _ in 0..max_iter {
        let mut max_d = 0.0f32;
        for &(i, m) in &cells {
            let (s, n) = neighbor_sum(w, v, i, m);
            if n == 0.0 {
                continue;
            }
            let d = omega * (s / n - v[i]);
            v[i] += d;
            max_d = max_d.max(d.abs());
        }
        if max_d < POISSON_TOL {
            break;
        }
    }
}

#[inline]
fn neighbor_sum(w: usize, v: &[f32], i: usize, m: u8) -> (f32, f32) {
    if m == 0b1111 {
        return (v[i - 1] + v[i + 1] + v[i - w] + v[i + w], 4.0);
    }
    let (mut s, mut n) = (0.0f32, 0.0f32);
    if m & 1 != 0 {
        s += v[i - 1];
        n += 1.0;
    }
    if m & 2 != 0 {
        s += v[i + 1];
        n += 1.0;
    }
    if m & 4 != 0 {
        s += v[i - w];
        n += 1.0;
    }
    if m & 8 != 0 {
        s += v[i + w];
        n += 1.0;
    }
    (s, n)
}
