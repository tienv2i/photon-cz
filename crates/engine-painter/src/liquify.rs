//! Filter › Liquify displacement field & tiled pixel resampling engine (`L2`, zero GUI).
//!
//! Ported from PhotoCraft v0.24.6 (`crates/algo/src/liquify.rs`):
//! - Stores an inverse displacement grid `d(p)` (output pixel `p` samples source at `p + d(p)`),
//!   guaranteeing zero holes even under extreme warps.
//! - Supports `ForwardWarp`, `Reconstruct`, `Smooth`, `TwirlCw`/`TwirlCcw`, `Pucker`, `Bloat`,
//!   `PushLeft`, `Freeze`, `Thaw`, plus global `ReconstructAll`, `FreezeAll`, `ThawAll`, `InvertFreeze`.
//! - Full-res commit (`apply_liquify_surface`) operates on `256×256` tiles, skipping untouched tiles.
//! - Interactive preview (`render_liquify_region_rgba8`) resamples only the dirty dab rect.

use photon_painter_engine_ui::IconId;
use serde::{Deserialize, Serialize};

use crate::dirty_tiles::DIRTY_TILE_SIZE;
use crate::geom::PixelRect;
use crate::surface::TiledSurface;

/// Liquify tools matching Photoshop / PhotoCraft's left tool rail plus global operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiquifyTool {
    #[default]
    ForwardWarp,
    Reconstruct,
    Smooth,
    TwirlCw,
    TwirlCcw,
    Pucker,
    Bloat,
    PushLeft,
    Freeze,
    Thaw,
    Hand,
    Zoom,
    ReconstructAll,
    FreezeAll,
    ThawAll,
    InvertFreeze,
}

impl LiquifyTool {
    /// Interactive tools displayed on the Liquify Studio left tool rail in order.
    pub const RAIL_TOOLS: &'static [Self] = &[
        Self::ForwardWarp,
        Self::Reconstruct,
        Self::Smooth,
        Self::TwirlCw,
        Self::Pucker,
        Self::Bloat,
        Self::PushLeft,
        Self::Freeze,
        Self::Thaw,
        Self::Hand,
        Self::Zoom,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::ForwardWarp => "forward_warp",
            Self::Reconstruct => "reconstruct",
            Self::Smooth => "smooth",
            Self::TwirlCw => "twirl_cw",
            Self::TwirlCcw => "twirl_ccw",
            Self::Pucker => "pucker",
            Self::Bloat => "bloat",
            Self::PushLeft => "push_left",
            Self::Freeze => "freeze",
            Self::Thaw => "thaw",
            Self::Hand => "hand",
            Self::Zoom => "zoom",
            Self::ReconstructAll => "reconstruct_all",
            Self::FreezeAll => "freeze_all",
            Self::ThawAll => "thaw_all",
            Self::InvertFreeze => "invert_freeze",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "forward_warp" | "forwardwarp" | "warp" => Some(Self::ForwardWarp),
            "reconstruct" => Some(Self::Reconstruct),
            "smooth" => Some(Self::Smooth),
            "twirl_cw" | "twirlcw" | "twirl" => Some(Self::TwirlCw),
            "twirl_ccw" | "twirlccw" => Some(Self::TwirlCcw),
            "pucker" => Some(Self::Pucker),
            "bloat" => Some(Self::Bloat),
            "push_left" | "pushleft" => Some(Self::PushLeft),
            "freeze" => Some(Self::Freeze),
            "thaw" => Some(Self::Thaw),
            "hand" => Some(Self::Hand),
            "zoom" => Some(Self::Zoom),
            "reconstruct_all" | "reconstructall" => Some(Self::ReconstructAll),
            "freeze_all" | "freezeall" => Some(Self::FreezeAll),
            "thaw_all" | "thawall" => Some(Self::ThawAll),
            "invert_freeze" | "invertfreeze" | "invert_mask" => Some(Self::InvertFreeze),
            _ => None,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::ForwardWarp => "painter.liquify.tool.forward_warp",
            Self::Reconstruct => "painter.liquify.tool.reconstruct",
            Self::Smooth => "painter.liquify.tool.smooth",
            Self::TwirlCw => "painter.liquify.tool.twirl_cw",
            Self::TwirlCcw => "painter.liquify.tool.twirl_ccw",
            Self::Pucker => "painter.liquify.tool.pucker",
            Self::Bloat => "painter.liquify.tool.bloat",
            Self::PushLeft => "painter.liquify.tool.push_left",
            Self::Freeze => "painter.liquify.tool.freeze",
            Self::Thaw => "painter.liquify.tool.thaw",
            Self::Hand => "painter.tool.hand",
            Self::Zoom => "painter.tool.zoom",
            Self::ReconstructAll => "painter.liquify.restore_all",
            Self::FreezeAll => "painter.liquify.mask_all",
            Self::ThawAll => "painter.liquify.mask_none",
            Self::InvertFreeze => "painter.liquify.mask_invert",
        }
    }

    pub const fn icon(self) -> IconId {
        match self {
            Self::ForwardWarp => IconId::TransformWarp,
            Self::Reconstruct => IconId::Undo,
            Self::Smooth => IconId::Blur,
            Self::TwirlCw | Self::TwirlCcw => IconId::RotateRight,
            Self::Pucker => IconId::ZoomOut,
            Self::Bloat => IconId::ZoomIn,
            Self::PushLeft => IconId::Smudge,
            Self::Freeze => IconId::QuickMask,
            Self::Thaw => IconId::Eraser,
            Self::Hand => IconId::Hand,
            Self::Zoom => IconId::Search,
            Self::ReconstructAll | Self::FreezeAll | Self::ThawAll | Self::InvertFreeze => IconId::Effects,
        }
    }

    pub const fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::ForwardWarp => Some("W"),
            Self::Reconstruct => Some("R"),
            Self::Smooth => Some("E"),
            Self::TwirlCw => Some("C"),
            Self::Pucker => Some("S"),
            Self::Bloat => Some("B"),
            Self::PushLeft => Some("O"),
            Self::Freeze => Some("F"),
            Self::Thaw => Some("D"),
            Self::Hand => Some("H"),
            Self::Zoom => Some("Z"),
            _ => None,
        }
    }

    pub const fn is_global(self) -> bool {
        matches!(self, Self::ReconstructAll | Self::FreezeAll | Self::ThawAll | Self::InvertFreeze)
    }

    pub const fn is_navigation(self) -> bool {
        matches!(self, Self::Hand | Self::Zoom)
    }

    pub const fn is_stationary(self) -> bool {
        !matches!(self, Self::ForwardWarp | Self::PushLeft | Self::Hand | Self::Zoom)
    }

    pub const fn edits_mask(self) -> bool {
        matches!(self, Self::Freeze | Self::Thaw | Self::FreezeAll | Self::ThawAll | Self::InvertFreeze)
    }
}

const fn d_size() -> f64 {
    100.0
}
const fn d_density() -> f64 {
    50.0
}
const fn d_pressure() -> f64 {
    100.0
}
const fn d_rate() -> f64 {
    80.0
}

/// Replayable Liquify stroke data (`[x, y]`, `[x, y, pressure]`, or `[x, y, pressure, ms]`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiquifyStroke {
    #[serde(default)]
    pub tool: LiquifyTool,
    #[serde(default = "d_size")]
    pub size: f64,
    #[serde(default = "d_density")]
    pub density: f64,
    #[serde(default = "d_pressure")]
    pub pressure: f64,
    #[serde(default = "d_rate")]
    pub rate: f64,
    #[serde(default)]
    pub points: Vec<Vec<f64>>,
    #[serde(default)]
    pub amount: Option<f64>,
}

impl LiquifyStroke {
    pub fn new(tool: LiquifyTool, size: f64) -> Self {
        Self {
            tool,
            size,
            density: d_density(),
            pressure: d_pressure(),
            rate: d_rate(),
            points: Vec::new(),
            amount: None,
        }
    }
}

const HELD_DAB_MS: f64 = 1000.0 / 30.0;
const MAX_LIVE_MS: f64 = 250.0;
const MAX_FIELD_NODES: usize = 1 << 22;

#[derive(Clone, Copy, Debug, PartialEq)]
struct StrokeCursor {
    end: [f64; 2],
    last_dab: [f64; 2],
    carry: f64,
}

#[derive(Clone, Debug)]
struct LiveTail {
    i0: usize,
    j0: usize,
    i1: usize,
    saved: Vec<[f32; 2]>,
    dirty: PixelRect,
}

/// Dense inverse displacement field + freeze mask over `bounds` in document pixels.
#[derive(Clone, Debug)]
pub struct LiquifyField {
    pub bounds: PixelRect,
    pub cell: f64,
    pub w: usize,
    pub h: usize,
    pub d: Vec<[f32; 2]>,
    pub freeze: Vec<f32>,
    cursor: Option<StrokeCursor>,
    tail: Option<LiveTail>,
}

impl PartialEq for LiquifyField {
    fn eq(&self, other: &Self) -> bool {
        self.bounds == other.bounds
            && self.cell == other.cell
            && self.w == other.w
            && self.h == other.h
            && self.d == other.d
            && self.freeze == other.freeze
    }
}

/// Default grid cell size: `2 px` per node up to 4 MP, `4 px` beyond.
pub fn auto_cell(bounds: PixelRect) -> f64 {
    let area = u64::from(bounds.width()) * u64::from(bounds.height());
    if area <= 4_200_000 { 2.0 } else { 4.0 }
}

fn dab_spacing(r: f64) -> f64 {
    (r * 0.05).max(0.5)
}

fn moving_weight(r: f64) -> f64 {
    dab_spacing(r) / (r * 0.2).max(0.5)
}

/// Smooth C1 brush falloff: 1 at center, 0 with zero slope at rim (`t2 = 1.0`).
pub fn falloff(t2: f64, density: f64) -> f64 {
    let t2 = t2.clamp(0.0, 1.0);
    let density = if density.is_nan() { 0.5 } else { density.clamp(0.0, 1.0) };
    let feathered = (1.0 - t2).powi(3);
    let dense = (1.0 - t2 * t2).powi(2);
    feathered + (dense - feathered) * density
}

impl LiquifyField {
    pub fn new(bounds: PixelRect, cell: f64) -> Self {
        let mut cell = cell.clamp(1.0, 64.0);
        let nodes = |c: f64| {
            ((f64::from(bounds.width()) / c).ceil() as usize + 2, (f64::from(bounds.height()) / c).ceil() as usize + 2)
        };
        let (mut w, mut h) = nodes(cell);
        while w.saturating_mul(h) > MAX_FIELD_NODES {
            cell *= 2.0;
            (w, h) = nodes(cell);
        }
        Self { bounds, cell, w, h, d: vec![[0.0; 2]; w * h], freeze: vec![0.0; w * h], cursor: None, tail: None }
    }

    #[inline]
    pub fn node_pos(&self, i: usize, j: usize) -> [f64; 2] {
        [f64::from(self.bounds.x0) + 0.5 + i as f64 * self.cell, f64::from(self.bounds.y0) + 0.5 + j as f64 * self.cell]
    }

    #[inline]
    fn to_grid(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - f64::from(self.bounds.x0) - 0.5) / self.cell, (y - f64::from(self.bounds.y0) - 0.5) / self.cell)
    }

    fn node_span(&self, c: [f64; 2], r: f64) -> Option<(usize, usize, usize, usize)> {
        let (gx0, gy0) = self.to_grid(c[0] - r, c[1] - r);
        let (gx1, gy1) = self.to_grid(c[0] + r, c[1] + r);
        let (wmax, hmax) = (self.w as f64 - 1.0, self.h as f64 - 1.0);
        if !(gx1.ceil() >= 0.0 && gy1.ceil() >= 0.0 && gx0.floor() <= wmax && gy0.floor() <= hmax) {
            return None;
        }
        let (x0, y0) = (gx0.floor().max(0.0), gy0.floor().max(0.0));
        let (x1, y1) = (gx1.ceil().min(wmax), gy1.ceil().min(hmax));
        if !(x0 <= x1 && y0 <= y1) {
            return None;
        }
        Some((x0 as usize, y0 as usize, x1 as usize, y1 as usize))
    }

    pub fn is_identity(&self) -> bool {
        self.d.iter().all(|v| v[0] == 0.0 && v[1] == 0.0)
    }

    pub fn has_freeze_mask(&self) -> bool {
        self.freeze.iter().any(|&f| f > 0.0)
    }

    pub fn max_displacement(&self) -> f32 {
        self.d.iter().map(|v| v[0].hypot(v[1])).fold(0.0, f32::max)
    }

    /// Bilinear displacement at document coordinates `(x, y)`.
    pub fn sample(&self, x: f64, y: f64) -> [f64; 2] {
        let (gx, gy) = self.to_grid(x, y);
        bilinear(&self.d, self.w, self.h, gx, gy)
    }

    /// Bilinear freeze mask value (`0.0..=1.0`) at document coordinates `(x, y)`.
    pub fn freeze_at(&self, x: f64, y: f64) -> f32 {
        if self.w < 2 || self.h < 2 {
            return 0.0;
        }
        let (gx, gy) = self.to_grid(x, y);
        let gx = gx.clamp(0.0, (self.w - 1) as f64);
        let gy = gy.clamp(0.0, (self.h - 1) as f64);
        let (i, j) = ((gx as usize).min(self.w - 2), (gy as usize).min(self.h - 2));
        let (fx, fy) = ((gx - i as f64) as f32, (gy - j as f64) as f32);
        let at = |ix: usize, iy: usize| self.freeze[iy * self.w + ix];
        (at(i, j) * (1.0 - fx) + at(i + 1, j) * fx) * (1.0 - fy)
            + (at(i, j + 1) * (1.0 - fx) + at(i + 1, j + 1) * fx) * fy
    }

    /// Clears transient stroke cursor & tail state at pointer release.
    pub fn finish_stroke(&mut self) {
        self.cursor = None;
        self.tail = None;
    }

    /// Applies one full stroke or global operation and returns the changed document rectangle.
    pub fn apply_stroke(&mut self, s: &LiquifyStroke) -> PixelRect {
        self.cursor = None;
        self.tail = None;
        match s.tool {
            LiquifyTool::ReconstructAll => {
                let k = (s.amount.unwrap_or(100.0) / 100.0).clamp(0.0, 1.0) as f32;
                for (v, f) in self.d.iter_mut().zip(&self.freeze) {
                    let m = 1.0 - k * (1.0 - f);
                    v[0] *= m;
                    v[1] *= m;
                }
                return self.bounds;
            }
            LiquifyTool::FreezeAll => {
                self.freeze.fill(1.0);
                return self.bounds;
            }
            LiquifyTool::ThawAll => {
                self.freeze.fill(0.0);
                return self.bounds;
            }
            LiquifyTool::InvertFreeze => {
                for f in &mut self.freeze {
                    *f = 1.0 - *f;
                }
                return self.bounds;
            }
            _ if s.tool.is_navigation() => return PixelRect::EMPTY,
            _ => {}
        }
        let pts: Vec<([f64; 3], Option<f64>)> = s
            .points
            .iter()
            .filter(|p| p.len() >= 2)
            .map(|p| ([p[0], p[1], p.get(2).copied().unwrap_or(1.0)], p.get(3).copied()))
            .collect();
        let Some(&(first, _)) = pts.first() else {
            return PixelRect::EMPTY;
        };
        let mut dirty = self.stroke_begin(s, first);
        for w in pts.windows(2) {
            let ((a, _), (b, ms)) = (w[0], w[1]);
            let d = match ms {
                Some(ms) => self.stroke_segment_live(s, a, b, ms),
                None => self.stroke_segment(s, a, b),
            };
            dirty = dirty.union(&d);
        }
        dirty
    }

    pub fn stroke_begin(&mut self, s: &LiquifyStroke, p: [f64; 3]) -> PixelRect {
        self.tail = None;
        self.cursor = Some(StrokeCursor { end: [p[0], p[1]], last_dab: [p[0], p[1]], carry: 0.0 });
        if s.tool.is_stationary() && !s.tool.is_global() && !s.tool.is_navigation() {
            self.dab(s, [p[0], p[1]], [0.0, 0.0], p[2].clamp(0.0, 1.0), 1.0)
        } else {
            PixelRect::EMPTY
        }
    }

    pub fn stroke_segment(&mut self, s: &LiquifyStroke, a: [f64; 3], b: [f64; 3]) -> PixelRect {
        let undone = self.undo_tail();
        undone.union(&self.walk_segment(s, a, b))
    }

    pub fn stroke_segment_live(&mut self, s: &LiquifyStroke, a: [f64; 3], b: [f64; 3], ms: f64) -> PixelRect {
        let mut dirty = self.undo_tail();
        if s.tool.is_global() || s.tool.is_navigation() {
            return dirty;
        }
        if !s.tool.is_stationary() {
            dirty = dirty.union(&self.walk_segment(s, a, b));
            if let Some(cur) = self.cursor
                && cur.end == [b[0], b[1]]
            {
                let delta = [b[0] - cur.last_dab[0], b[1] - cur.last_dab[1]];
                let pressure = b[2].clamp(0.0, 1.0);
                if (delta[0] != 0.0 || delta[1] != 0.0) && pressure > 0.0 && s.pressure > 0.0 {
                    let r = (s.size / 2.0).max(0.5);
                    let span = self.node_span(cur.last_dab, r);
                    let saved = span.map(|(i0, j0, i1, j1)| {
                        let mut v = Vec::with_capacity((i1 - i0 + 1) * (j1 - j0 + 1));
                        for j in j0..=j1 {
                            v.extend_from_slice(&self.d[j * self.w + i0..=j * self.w + i1]);
                        }
                        v
                    });
                    let tail = self.dab(s, cur.last_dab, delta, pressure, 1.0);
                    if let (Some((i0, j0, i1, _)), Some(saved)) = (span, saved) {
                        self.tail = Some(LiveTail { i0, j0, i1, saved, dirty: tail });
                    }
                    dirty = dirty.union(&tail);
                }
            }
            return dirty;
        }

        self.cursor = Some(StrokeCursor { end: [b[0], b[1]], last_dab: [b[0], b[1]], carry: 0.0 });
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if !len.is_finite() || !b[0].is_finite() || !b[1].is_finite() {
            self.cursor = None;
            return dirty;
        }
        let (pa, pb) = (a[2].clamp(0.0, 1.0), b[2].clamp(0.0, 1.0));
        let r = (s.size / 2.0).max(0.5);
        let spacing = dab_spacing(r);
        let ms = if ms.is_finite() { ms.clamp(0.0, MAX_LIVE_MS) } else { 0.0 };
        let by_time = ms / HELD_DAB_MS;
        let by_distance = len / spacing * moving_weight(r);
        let total = by_time.max(by_distance);
        if total <= 0.0 {
            return dirty;
        }
        let n = total.ceil().max((len / spacing).ceil()).max(1.0);
        let weight = total / n;
        for k in 0..(n as u64) {
            let t = (k as f64 + 1.0) / n;
            let c = [a[0] + dx * t, a[1] + dy * t];
            let p = pa + (pb - pa) * t;
            dirty = dirty.union(&self.dab(s, c, [0.0, 0.0], p, weight));
        }
        dirty
    }

    fn undo_tail(&mut self) -> PixelRect {
        let Some(t) = self.tail.take() else {
            return PixelRect::EMPTY;
        };
        let n = t.i1 - t.i0 + 1;
        for (row, saved) in t.saved.chunks_exact(n).enumerate() {
            let at = (t.j0 + row) * self.w + t.i0;
            self.d[at..at + n].copy_from_slice(saved);
        }
        t.dirty
    }

    fn walk_segment(&mut self, s: &LiquifyStroke, a: [f64; 3], b: [f64; 3]) -> PixelRect {
        let mut dirty = PixelRect::EMPTY;
        let (pa, pb) = (a[2].clamp(0.0, 1.0), b[2].clamp(0.0, 1.0));
        let stationary = s.tool.is_stationary();
        let cur = match self.cursor {
            Some(c) if c.end == [a[0], a[1]] => c,
            _ => StrokeCursor { end: [a[0], a[1]], last_dab: [a[0], a[1]], carry: 0.0 },
        };
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if len == 0.0 {
            self.cursor = Some(cur);
            return if stationary { self.dab(s, [b[0], b[1]], [0.0, 0.0], pb, 1.0) } else { dirty };
        }
        if !len.is_finite() {
            self.cursor = None;
            return dirty;
        }
        let r = (s.size / 2.0).max(0.5);
        let spacing = dab_spacing(r);
        let weight = if stationary { moving_weight(r) } else { 1.0 };
        let first = (spacing - cur.carry).clamp(0.0, spacing);
        let slack = spacing * 1e-6;
        if first > len + slack {
            self.cursor = Some(StrokeCursor { end: [b[0], b[1]], last_dab: cur.last_dab, carry: cur.carry + len });
            return dirty;
        }
        let last_k = ((len - first + slack) / spacing).floor().max(0.0);
        let at = |dist: f64| [a[0] + dx * dist / len, a[1] + dy * dist / len];
        let mut prev = cur.last_dab;
        for k in 0..=(last_k as u64) {
            let dist = (first + k as f64 * spacing).min(len);
            let c = at(dist);
            let delta = [c[0] - prev[0], c[1] - prev[1]];
            let centre = if stationary { c } else { prev };
            dirty = dirty.union(&self.dab(s, centre, delta, pa + (pb - pa) * dist / len, weight));
            prev = c;
        }
        let last = (first + last_k * spacing).min(len);
        self.cursor =
            Some(StrokeCursor { end: [b[0], b[1]], last_dab: at(last), carry: (len - last).clamp(0.0, spacing) });
        dirty
    }

    fn dab(&mut self, s: &LiquifyStroke, c: [f64; 2], delta: [f64; 2], point_pressure: f64, weight: f64) -> PixelRect {
        let r = (s.size / 2.0).max(0.5);
        let strength = (s.pressure / 100.0).clamp(0.0, 1.0) * point_pressure * weight;
        let rate = (s.rate / 100.0).clamp(0.0, 1.0);
        let density = (s.density / 100.0).clamp(0.0, 1.0);
        if strength <= 0.0 {
            return PixelRect::EMPTY;
        }
        let Some((i0, j0, i1, j1)) = self.node_span(c, r) else {
            return PixelRect::EMPTY;
        };
        let m = (((delta[0].abs().max(delta[1].abs()) + r * 0.2) / self.cell).ceil() as usize).saturating_add(2);
        let (si0, sj0) = (i0.saturating_sub(m), j0.saturating_sub(m));
        let (si1, sj1) = (i1.saturating_add(m).min(self.w - 1), j1.saturating_add(m).min(self.h - 1));
        let sw = si1 - si0 + 1;
        let sh = sj1 - sj0 + 1;
        let mut snap = Vec::with_capacity(sw * sh);
        for j in sj0..=sj1 {
            snap.extend_from_slice(&self.d[j * self.w + si0..=j * self.w + si1]);
        }
        let inv_cell = 1.0 / self.cell;
        let mut writes: Vec<(usize, [f32; 2], f32)> = Vec::with_capacity((i1 - i0 + 1) * (j1 - j0 + 1));

        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = self.node_pos(i, j);
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                let t2 = (dx * dx + dy * dy) / (r * r);
                if t2.is_nan() || t2 >= 1.0 {
                    continue;
                }
                let fall = falloff(t2, density);
                let idx = j * self.w + i;
                let k_raw = strength * fall;
                if matches!(s.tool, LiquifyTool::Freeze | LiquifyTool::Thaw) {
                    let f = f64::from(self.freeze[idx]);
                    let v = if s.tool == LiquifyTool::Freeze { (f + k_raw).min(1.0) } else { (f - k_raw).max(0.0) };
                    writes.push((idx, self.d[idx], v as f32));
                    continue;
                }
                let k = k_raw * (1.0 - f64::from(self.freeze[idx]));
                if k <= 0.0 {
                    continue;
                }
                let cur = self.d[idx];
                let new = compute_node_disp(
                    s.tool,
                    cur,
                    p,
                    c,
                    [dx, dy],
                    delta,
                    k,
                    rate,
                    inv_cell,
                    (i, j),
                    (si0, sj0, sw, sh),
                    &snap,
                    &self.d,
                    (self.w, self.h),
                );
                writes.push((idx, new, self.freeze[idx]));
            }
        }
        for (idx, d, f) in writes {
            self.d[idx] = d;
            self.freeze[idx] = f;
        }
        let pad = r.ceil() + 2.0;
        PixelRect::new(
            (c[0].floor() - pad) as i32,
            (c[1].floor() - pad) as i32,
            (c[0].ceil() + pad) as i32,
            (c[1].ceil() + pad) as i32,
        )
        .intersect(&self.bounds)
    }

    /// Whether any displacement node affecting `r` is non-zero.
    pub fn touches(&self, r: PixelRect) -> bool {
        let (gx0, gy0) = self.to_grid(f64::from(r.x0), f64::from(r.y0));
        let (gx1, gy1) = self.to_grid(f64::from(r.x1), f64::from(r.y1));
        let i0 = (gx0.floor() as isize - 2).clamp(0, self.w as isize - 1) as usize;
        let j0 = (gy0.floor() as isize - 2).clamp(0, self.h as isize - 1) as usize;
        let i1 = (gx1.ceil() as isize + 2).clamp(0, self.w as isize - 1) as usize;
        let j1 = (gy1.ceil() as isize + 2).clamp(0, self.h as isize - 1) as usize;
        (j0..=j1).any(|j| self.d[j * self.w + i0..=j * self.w + i1].iter().any(|v| v[0] != 0.0 || v[1] != 0.0))
    }

    fn sample_cubic(&self, xs: &[(usize, f64); 4], ys: &[(usize, f64); 4]) -> [f64; 2] {
        let mut acc = [0.0f64; 2];
        for &(y, wyj) in ys {
            let row = &self.d[y * self.w..(y + 1) * self.w];
            for &(x, wxi) in xs {
                let k = wxi * wyj;
                acc[0] += f64::from(row[x][0]) * k;
                acc[1] += f64::from(row[x][1]) * k;
            }
        }
        acc
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_node_disp(
    tool: LiquifyTool,
    cur: [f32; 2],
    p: [f64; 2],
    c: [f64; 2],
    rel: [f64; 2],
    delta: [f64; 2],
    k: f64,
    rate: f64,
    inv_cell: f64,
    ij: (usize, usize),
    snap_info: (usize, usize, usize, usize),
    snap: &[[f32; 2]],
    live: &[[f32; 2]],
    dims: (usize, usize),
) -> [f32; 2] {
    let (si0, sj0, sw, sh) = snap_info;
    match tool {
        LiquifyTool::Reconstruct => {
            let a = (1.0 - k * (0.1 + 0.4 * rate)) as f32;
            [cur[0] * a, cur[1] * a]
        }
        LiquifyTool::Smooth => {
            let (gx, gy) = ((ij.0 - si0) as isize, (ij.1 - sj0) as isize);
            let at = |x: isize, y: isize| {
                snap[(y.clamp(0, sh as isize - 1) as usize) * sw + x.clamp(0, sw as isize - 1) as usize]
            };
            let mut mean = [0.0f32; 2];
            for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let v = at(gx + ox, gy + oy);
                mean[0] += v[0] / 8.0;
                mean[1] += v[1] / 8.0;
            }
            let a = (k * (0.1 + 0.4 * rate)) as f32;
            [cur[0] + (mean[0] - cur[0]) * a, cur[1] + (mean[1] - cur[1]) * a]
        }
        _ => {
            let q = match tool {
                LiquifyTool::ForwardWarp => [p[0] - k * delta[0], p[1] - k * delta[1]],
                LiquifyTool::PushLeft => [p[0] - k * delta[1], p[1] + k * delta[0]],
                LiquifyTool::TwirlCw | LiquifyTool::TwirlCcw => {
                    let th = k * rate * 0.12 * if tool == LiquifyTool::TwirlCw { 1.0 } else { -1.0 };
                    let (sn, cs) = (-th).sin_cos();
                    [c[0] + rel[0] * cs - rel[1] * sn, c[1] + rel[0] * sn + rel[1] * cs]
                }
                LiquifyTool::Pucker => {
                    let a = 1.0 + k * rate * 0.06;
                    [c[0] + rel[0] * a, c[1] + rel[1] * a]
                }
                _ => {
                    let a = 1.0 - k * rate * 0.06;
                    [c[0] + rel[0] * a, c[1] + rel[1] * a]
                }
            };
            let (qx, qy) = ((q[0] - p[0]) * inv_cell + ij.0 as f64, (q[1] - p[1]) * inv_cell + ij.1 as f64);
            let (lx, ly) = (qx - si0 as f64, qy - sj0 as f64);
            let dq = if lx >= 0.0 && ly >= 0.0 && lx <= (sw - 1) as f64 && ly <= (sh - 1) as f64 {
                bilinear(snap, sw, sh, lx, ly)
            } else {
                bilinear(live, dims.0, dims.1, qx, qy)
            };
            [(q[0] + dq[0] - p[0]) as f32, (q[1] + dq[1] - p[1]) as f32]
        }
    }
}

fn bilinear(d: &[[f32; 2]], w: usize, h: usize, gx: f64, gy: f64) -> [f64; 2] {
    if !(gx > -1.0 && gy > -1.0 && gx < w as f64 && gy < h as f64) || w == 0 || h == 0 {
        return [0.0, 0.0];
    }
    let gx = gx.clamp(0.0, (w - 1) as f64);
    let gy = gy.clamp(0.0, (h - 1) as f64);
    let (i, j) = ((gx as usize).min(w.saturating_sub(2)), (gy as usize).min(h.saturating_sub(2)));
    let (fx, fy) = (gx - i as f64, gy - j as f64);
    let i1 = (i + 1).min(w - 1);
    let j1 = (j + 1).min(h - 1);
    let (a, b, c, e) = (d[j * w + i], d[j * w + i1], d[j1 * w + i], d[j1 * w + i1]);
    let l = |k: usize| {
        (f64::from(a[k]) * (1.0 - fx) + f64::from(b[k]) * fx) * (1.0 - fy)
            + (f64::from(c[k]) * (1.0 - fx) + f64::from(e[k]) * fx) * fy
    };
    [l(0), l(1)]
}

fn catmull_rom(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2]
}

fn cubic_taps(g: f64, len: usize) -> [(usize, f64); 4] {
    let i = g.floor() as isize;
    let weights = catmull_rom(g - g.floor());
    std::array::from_fn(|k| ((i - 1 + k as isize).clamp(0, len as isize - 1) as usize, weights[k]))
}

fn sample_rgba8_bilinear(src: &[u8], w: u32, h: u32, sx: f64, sy: f64) -> [u8; 4] {
    let cx = sx.clamp(0.0, f64::from(w.saturating_sub(1)));
    let cy = sy.clamp(0.0, f64::from(h.saturating_sub(1)));
    let x0 = cx.floor() as u32;
    let y0 = cy.floor() as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = (cx - f64::from(x0)) as f32;
    let fy = (cy - f64::from(y0)) as f32;
    let px = |x: u32, y: u32| -> [f32; 4] {
        let off = (y as usize * w as usize + x as usize) * 4;
        let a = f32::from(src[off + 3]) / 255.0;
        [f32::from(src[off]) * a, f32::from(src[off + 1]) * a, f32::from(src[off + 2]) * a, a]
    };
    let c00 = px(x0, y0);
    let c10 = px(x1, y0);
    let c01 = px(x0, y1);
    let c11 = px(x1, y1);
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;
    let a = (c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11).clamp(0.0, 1.0);
    if a <= 1e-5 {
        return [0, 0, 0, 0];
    }
    let inv_a = 1.0 / a;
    let r = ((c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11) * inv_a).clamp(0.0, 255.0) as u8;
    let g = ((c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11) * inv_a).clamp(0.0, 255.0) as u8;
    let b = ((c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11) * inv_a).clamp(0.0, 255.0) as u8;
    [r, g, b, (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8]
}

/// Fast dirty-rect resampler updating ONLY `dirty` pixels inside `out_rgba` for 60 fps GPU tile patching.
pub fn render_liquify_region_rgba8(
    src_rgba: &[u8],
    doc_w: u32,
    doc_h: u32,
    field: &LiquifyField,
    dirty: PixelRect,
    out_rgba: &mut [u8],
) {
    let expected = doc_w as usize * doc_h as usize * 4;
    if doc_w == 0 || doc_h == 0 || src_rgba.len() < expected || out_rgba.len() < expected {
        return;
    }
    let clipped = dirty.intersect(&PixelRect::new(0, 0, doc_w as i32, doc_h as i32));
    if clipped.is_empty() {
        return;
    }
    for y in clipped.y0..clipped.y1 {
        let py = f64::from(y) + 0.5;
        let row_off = y as usize * doc_w as usize * 4;
        for x in clipped.x0..clipped.x1 {
            let px = f64::from(x) + 0.5;
            let d = field.sample(px, py);
            let off = row_off + x as usize * 4;
            if d[0].abs() < 1e-4 && d[1].abs() < 1e-4 {
                out_rgba[off..off + 4].copy_from_slice(&src_rgba[off..off + 4]);
            } else {
                let sample = sample_rgba8_bilinear(src_rgba, doc_w, doc_h, f64::from(x) + d[0], f64::from(y) + d[1]);
                out_rgba[off..off + 4].copy_from_slice(&sample);
            }
        }
    }
}

/// Full-resolution `256×256` tile-bounded Liquify commit using Catmull-Rom bicubic field interpolation.
///
/// Untouched tiles (where `field.touches(tile_rect)` is `false`) are left completely untouched.
pub fn apply_liquify_surface(src: &TiledSurface, w: u32, h: u32, field: &LiquifyField) -> TiledSurface {
    let mut out = src.clone();
    if field.is_identity() || field.bounds.is_empty() || w == 0 || h == 0 {
        return out;
    }
    let flat_src = src.to_rgba8(w, h);
    let ts = DIRTY_TILE_SIZE as i32;
    let b = field.bounds.intersect(&PixelRect::new(0, 0, w as i32, h as i32));
    if b.is_empty() {
        return out;
    }
    let tx0 = b.x0 / ts;
    let ty0 = b.y0 / ts;
    let tx1 = (b.x1 - 1) / ts;
    let ty1 = (b.y1 - 1) / ts;

    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let tile_rect = PixelRect::new(tx * ts, ty * ts, (tx + 1) * ts, (ty + 1) * ts).intersect(&b);
            if tile_rect.is_empty() || !field.touches(tile_rect) {
                continue;
            }
            let xs: Vec<[(usize, f64); 4]> = (tile_rect.x0..tile_rect.x1)
                .map(|x| {
                    let (gx, _) = field.to_grid(f64::from(x) + 0.5, 0.5);
                    cubic_taps(gx, field.w)
                })
                .collect();
            for y in tile_rect.y0..tile_rect.y1 {
                let (_, gy) = field.to_grid(0.5, f64::from(y) + 0.5);
                let ytaps = cubic_taps(gy, field.h);
                for (xi, x) in (tile_rect.x0..tile_rect.x1).enumerate() {
                    let d = field.sample_cubic(&xs[xi], &ytaps);
                    let px = sample_rgba8_bilinear(&flat_src, w, h, f64::from(x) + d[0], f64::from(y) + d[1]);
                    out.write_pixel(x, y, px);
                }
            }
        }
    }
    out
}

/// Renders one sparse `tile_size × tile_size` rubylith freeze-mask RGBA8 tile for GPU overlay.
///
/// Returns `None` when the tile has zero frozen coverage so `SparseTileOverlay` can evict it.
pub fn render_freeze_mask_tile_rgba8(
    field: &LiquifyField,
    tx: i32,
    ty: i32,
    tile_size: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let x0 = tx.checked_mul(tile_size as i32)?;
    let y0 = ty.checked_mul(tile_size as i32)?;
    if x0 < 0 || y0 < 0 || x0 >= field.bounds.x1 || y0 >= field.bounds.y1 {
        return None;
    }
    let tw = tile_size.min((field.bounds.x1 - x0) as u32);
    let th = tile_size.min((field.bounds.y1 - y0) as u32);
    if tw == 0 || th == 0 {
        return None;
    }
    let mut rgba = vec![0u8; tw as usize * th as usize * 4];
    let mut any_frozen = false;
    for row in 0..th {
        let py = f64::from(y0 + row as i32) + 0.5;
        let row_off = row as usize * tw as usize * 4;
        for col in 0..tw {
            let px = f64::from(x0 + col as i32) + 0.5;
            let f = field.freeze_at(px, py);
            if f > 0.01 {
                any_frozen = true;
                let off = row_off + col as usize * 4;
                rgba[off] = 228;
                rgba[off + 1] = 48;
                rgba[off + 2] = 68;
                rgba[off + 3] = (f * 200.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
    any_frozen.then_some((tw, th, rgba))
}
