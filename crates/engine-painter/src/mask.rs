//! Non-destructive 8-bit sparse tiled `LayerMask` (`256x256` tiles, `L2`, zero GUI).
//!
//! Supports Reveal All (`default_value = 255`), Hide All (`default_value = 0`),
//! selection-derived masks, brush/eraser/fill/gradient painting directly into the mask,
//! `density` / `inverted` / `enabled` / `linked` properties, and `Apply Mask` baking.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::color::composite_pixel;
use crate::geom::{PixelRect, PixelSize};
use crate::gradient::{GradientAxis, GradientParams, sample_gradient_stops, triangular_dither_offset};
use crate::paint::{ActiveStrokeSession, BrushBlendMode, BrushParams, StrokePoint};
use crate::quick_mask::luma01;
use crate::selection::SelectionMask;
use crate::surface::{TILE_SIZE, TiledSurface};
use crate::symmetry::SymmetryMode;
use crate::tools::PainterTool;

const MASK_TILE_LEN: usize = TILE_SIZE * TILE_SIZE;

/// Which pixel target receives paint/fill/gradient operations on the active layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerEditTarget {
    #[default]
    Content,
    Mask,
}

impl LayerEditTarget {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Mask => "mask",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "content" | "layer" | "rgb" => Some(Self::Content),
            "mask" | "layer_mask" => Some(Self::Mask),
            _ => None,
        }
    }
}

/// Non-destructive 8-bit sparse tiled layer mask (`256x256` tiles).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerMask {
    /// Sparse `256x256` single-channel tiles (`0` = hidden, `255` = revealed).
    pub tiles: BTreeMap<(i32, i32), Arc<Vec<u8>>>,
    /// Implicit value outside populated tiles (`255` = Reveal All, `0` = Hide All).
    pub default_value: u8,
    /// When `false`, the mask is temporarily bypassed (effective alpha = `255`).
    pub enabled: bool,
    /// When `true`, mask values are logically inverted (`255 - v`) during compositing.
    pub inverted: bool,
    /// Mask strength `0.0..=1.0` (`1.0` = full mask effect, `0.0` = fully transparent mask).
    pub density: f32,
    /// Whether moving/transforming the layer moves the mask together.
    pub linked: bool,
}

impl Default for LayerMask {
    fn default() -> Self {
        Self::reveal_all()
    }
}

impl LayerMask {
    /// Creates an all-white (Reveal All) mask.
    pub fn reveal_all() -> Self {
        Self { tiles: BTreeMap::new(), default_value: 255, enabled: true, inverted: false, density: 1.0, linked: true }
    }

    /// Creates an all-black (Hide All) mask.
    pub fn hide_all() -> Self {
        Self { tiles: BTreeMap::new(), default_value: 0, enabled: true, inverted: false, density: 1.0, linked: true }
    }

    /// Creates a mask initialized from a [`SelectionMask`] (selected = white, unselected = black).
    pub fn from_selection(sel: &SelectionMask) -> Self {
        Self { tiles: sel.tiles.clone(), default_value: 0, enabled: true, inverted: false, density: 1.0, linked: true }
    }

    /// Creates a mask from dense single-channel bytes placed at `(offset_x, offset_y)`.
    pub fn from_gray_offset(
        offset_x: i32,
        offset_y: i32,
        width: u32,
        height: u32,
        gray: &[u8],
        default_value: u8,
    ) -> Self {
        let mut mask =
            Self { tiles: BTreeMap::new(), default_value, enabled: true, inverted: false, density: 1.0, linked: true };
        let expected = (width as usize).saturating_mul(height as usize);
        if width == 0 || height == 0 || gray.len() < expected {
            return mask;
        }
        for sy in 0..height {
            let row = (sy as usize) * (width as usize);
            let wy = offset_y + sy as i32;
            for sx in 0..width {
                let v = gray[row + sx as usize];
                if v != default_value {
                    mask.write_raw_byte(offset_x + sx as i32, wy, v);
                }
            }
        }
        mask
    }

    /// Exports the raw mask values (`0..=255`, without applying `enabled`/`inverted`/`density`)
    /// into a dense `width x height` grayscale buffer for `(0, 0)..(width, height)`.
    pub fn to_raw_gray(&self, width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![self.default_value; (width as usize).saturating_mul(height as usize)];
        for wy in 0..height as i32 {
            let row = (wy as usize) * (width as usize);
            for wx in 0..width as i32 {
                out[row + wx as usize] = self.raw_byte_at(wx, wy);
            }
        }
        out
    }

    /// Raw stored byte at `(x, y)` before `enabled`/`inverted`/`density`.
    #[inline]
    pub fn raw_byte_at(&self, x: i32, y: i32) -> u8 {
        let tx = x.div_euclid(TILE_SIZE as i32);
        let ty = y.div_euclid(TILE_SIZE as i32);
        let Some(tile) = self.tiles.get(&(tx, ty)) else {
            return self.default_value;
        };
        let lx = x.rem_euclid(TILE_SIZE as i32) as usize;
        let ly = y.rem_euclid(TILE_SIZE as i32) as usize;
        tile[ly * TILE_SIZE + lx]
    }

    /// Effective alpha multiplier `0..=255` at `(x, y)` honoring `enabled`, `inverted`, and `density`.
    #[inline]
    pub fn effective_alpha(&self, x: i32, y: i32) -> u8 {
        if !self.enabled {
            return 255;
        }
        let raw = self.raw_byte_at(x, y);
        let v = if self.inverted { 255 - raw } else { raw };
        let d = self.density.clamp(0.0, 1.0);
        if (d - 1.0).abs() < 1e-4 {
            v
        } else {
            let hidden = f32::from(255 - v) * d;
            (255.0 - hidden).round().clamp(0.0, 255.0) as u8
        }
    }

    /// Copy-on-write mutable access to tile `(tx, ty)`, initializing with `default_value` if absent.
    pub fn tile_mut(&mut self, tx: i32, ty: i32) -> &mut Vec<u8> {
        let def = self.default_value;
        let entry = self.tiles.entry((tx, ty)).or_insert_with(|| Arc::new(vec![def; MASK_TILE_LEN]));
        Arc::make_mut(entry)
    }

    /// Writes a single raw byte at `(x, y)` via Copy-on-Write.
    pub fn write_raw_byte(&mut self, x: i32, y: i32, value: u8) {
        let tx = x.div_euclid(TILE_SIZE as i32);
        let ty = y.div_euclid(TILE_SIZE as i32);
        if value == self.default_value && !self.tiles.contains_key(&(tx, ty)) {
            return;
        }
        let tile = self.tile_mut(tx, ty);
        let lx = x.rem_euclid(TILE_SIZE as i32) as usize;
        let ly = y.rem_euclid(TILE_SIZE as i32) as usize;
        tile[ly * TILE_SIZE + lx] = value;
    }

    /// Drops tile `(tx, ty)` if every byte matches `default_value`.
    pub fn prune_if_default(&mut self, tx: i32, ty: i32) {
        let def = self.default_value;
        let is_def = self.tiles.get(&(tx, ty)).is_some_and(|buf| buf.iter().all(|&b| b == def));
        if is_def {
            self.tiles.remove(&(tx, ty));
        }
    }

    /// Bounding box covering all mask pixels differing from `default_value`.
    pub fn content_bounds(&self) -> Option<PixelRect> {
        let side = TILE_SIZE as i32;
        let def = self.default_value;
        let mut rect = PixelRect::EMPTY;
        for (&(tx, ty), tile) in &self.tiles {
            let left = tx * side;
            let top = ty * side;
            for ly in 0..TILE_SIZE {
                let row = &tile[ly * TILE_SIZE..(ly + 1) * TILE_SIZE];
                if let (Some(lx0), Some(lx1)) =
                    (row.iter().position(|&b| b != def), row.iter().rposition(|&b| b != def))
                {
                    let wy = top + ly as i32;
                    rect = rect.union(&PixelRect::new(left + lx0 as i32, wy, left + lx1 as i32 + 1, wy + 1));
                }
            }
        }
        (!rect.is_empty()).then_some(rect)
    }

    /// Translates all mask tiles by `(dx, dy)` using O(tiles) 2x2 block blitting.
    pub fn translated(&self, dx: i32, dy: i32) -> Self {
        if self.tiles.is_empty() || (dx == 0 && dy == 0) {
            return self.clone();
        }
        let side = TILE_SIZE as i32;
        let td_x = dx.div_euclid(side);
        let td_y = dy.div_euclid(side);
        let ox = dx.rem_euclid(side) as usize;
        let oy = dy.rem_euclid(side) as usize;
        if ox == 0 && oy == 0 {
            let tiles = self.tiles.iter().map(|(&(tx, ty), buf)| ((tx + td_x, ty + td_y), Arc::clone(buf))).collect();
            return Self { tiles, ..*self };
        }
        let mut dst_coords = BTreeSet::new();
        for &(tx, ty) in self.tiles.keys() {
            let x_span = if ox == 0 { 0..=0 } else { 0..=1 };
            let y_span = if oy == 0 { 0..=0 } else { 0..=1 };
            for dy_t in y_span {
                for dx_t in x_span.clone() {
                    dst_coords.insert((tx + td_x + dx_t, ty + td_y + dy_t));
                }
            }
        }
        let def = self.default_value;
        let mut out = BTreeMap::new();
        for (dtx, dty) in dst_coords {
            let mut buf = vec![def; MASK_TILE_LEN];
            blit_shifted_mask_tile(self, &mut buf, (dtx, dty), (td_x, td_y), (ox, oy));
            if buf.iter().any(|&b| b != def) {
                out.insert((dtx, dty), Arc::new(buf));
            }
        }
        Self { tiles: out, ..*self }
    }

    /// Translates all mask tiles by `(dx, dy)` and clips pixels outside `clip` back to `default_value`.
    pub fn translated_clipped(&self, dx: i32, dy: i32, clip: Option<PixelRect>) -> Self {
        let mut shifted = self.translated(dx, dy);
        let Some(bounds) = clip else {
            return shifted;
        };
        if shifted.tiles.is_empty() {
            return shifted;
        }
        let side = TILE_SIZE as i32;
        let def = shifted.default_value;
        let mut kept = BTreeMap::new();
        for ((tx, ty), tile) in std::mem::take(&mut shifted.tiles) {
            let x0 = tx * side;
            let y0 = ty * side;
            let tile_rect = PixelRect::new(x0, y0, x0 + side, y0 + side);
            if tile_rect.intersect(&bounds).is_empty() {
                continue;
            }
            if x0 >= bounds.x0 && y0 >= bounds.y0 && x0 + side <= bounds.x1 && y0 + side <= bounds.y1 {
                kept.insert((tx, ty), tile);
                continue;
            }
            let mut buf = (*tile).clone();
            for ly in 0..TILE_SIZE {
                let wy = y0 + ly as i32;
                let row = ly * TILE_SIZE;
                if wy < bounds.y0 || wy >= bounds.y1 {
                    buf[row..row + TILE_SIZE].fill(def);
                } else {
                    for lx in 0..TILE_SIZE {
                        let wx = x0 + lx as i32;
                        if wx < bounds.x0 || wx >= bounds.x1 {
                            buf[row + lx] = def;
                        }
                    }
                }
            }
            if buf.iter().any(|&b| b != def) {
                kept.insert((tx, ty), Arc::new(buf));
            }
        }
        shifted.tiles = kept;
        shifted
    }

    /// Resamples the mask from `old_size` to `new_size` using bilinear interpolation.
    pub fn resized_bilinear(&self, old_size: PixelSize, new_size: PixelSize) -> Self {
        if self.tiles.is_empty() || old_size == new_size || old_size.width == 0 || old_size.height == 0 {
            return self.clone();
        }
        let mut out = Self { tiles: BTreeMap::new(), ..*self };
        let sx = f64::from(old_size.width) / f64::from(new_size.width.max(1));
        let sy = f64::from(old_size.height) / f64::from(new_size.height.max(1));
        let max_x = old_size.width.saturating_sub(1) as i32;
        let max_y = old_size.height.saturating_sub(1) as i32;
        let def = self.default_value;
        for dy in 0..new_size.height {
            let src_y = ((f64::from(dy) + 0.5) * sy - 0.5).clamp(0.0, f64::from(max_y));
            let y0 = src_y.floor() as i32;
            let y1 = (y0 + 1).min(max_y);
            let fy = src_y - f64::from(y0);
            for dx in 0..new_size.width {
                let src_x = ((f64::from(dx) + 0.5) * sx - 0.5).clamp(0.0, f64::from(max_x));
                let x0 = src_x.floor() as i32;
                let x1 = (x0 + 1).min(max_x);
                let fx = src_x - f64::from(x0);
                let c00 = f64::from(self.raw_byte_at(x0, y0));
                let c10 = f64::from(self.raw_byte_at(x1, y0));
                let c01 = f64::from(self.raw_byte_at(x0, y1));
                let c11 = f64::from(self.raw_byte_at(x1, y1));
                let top = c00 + (c10 - c00) * fx;
                let bot = c01 + (c11 - c01) * fx;
                let v = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
                if v != def {
                    out.write_raw_byte(dx as i32, dy as i32, v);
                }
            }
        }
        out
    }

    /// Destructively inverts all stored mask pixels (`255 - v`) and `default_value`.
    pub fn invert_pixels(&mut self) {
        self.default_value = 255 - self.default_value;
        for tile in self.tiles.values_mut() {
            let buf = Arc::make_mut(tile);
            for b in buf.iter_mut() {
                *b = 255 - *b;
            }
        }
    }

    /// Paints a single circular dab with `target_gray` (`0..=255`) into the mask.
    pub fn paint_dab(&mut self, dab: MaskDab, size: PixelSize, selection: Option<&SelectionMask>) -> PixelRect {
        let r = dab.radius.max(0.5);
        let hard = dab.hardness.clamp(0.0, 1.0);
        let s = dab.strength.clamp(0.0, 1.0);
        if s <= 0.0 || size.width == 0 || size.height == 0 {
            return PixelRect::EMPTY;
        }
        let x0 = ((dab.center[0] - r).floor() as i32).max(0);
        let y0 = ((dab.center[1] - r).floor() as i32).max(0);
        let x1 = ((dab.center[0] + r).ceil() as i32 + 1).min(size.width as i32);
        let y1 = ((dab.center[1] + r).ceil() as i32 + 1).min(size.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return PixelRect::EMPTY;
        }
        let target_f = f32::from(dab.target_gray);
        let inner = r * hard;
        let feather = (r - inner).max(1e-4);

        for wy in y0..y1 {
            let dy = (wy as f32 + 0.5) - dab.center[1];
            for wx in x0..x1 {
                let dx = (wx as f32 + 0.5) - dab.center[0];
                let dist = (dx * dx + dy * dy).sqrt();
                if dist >= r {
                    continue;
                }
                let sel_f = selection.map_or(1.0, |m| m.coverage_at(wx, wy));
                if sel_f <= 0.0 {
                    continue;
                }
                let falloff = if dist <= inner { 1.0 } else { ((r - dist) / feather).clamp(0.0, 1.0) };
                let alpha = (falloff * s * sel_f).clamp(0.0, 1.0);
                if alpha <= 0.0 {
                    continue;
                }
                let cur = f32::from(self.raw_byte_at(wx, wy));
                let next = (cur + (target_f - cur) * alpha).round().clamp(0.0, 255.0) as u8;
                self.write_raw_byte(wx, wy, next);
            }
        }
        PixelRect { x0, y0, x1, y1 }
    }

    /// Fills the mask (or active selection) with grayscale luminance of `color` at `opacity`.
    pub fn fill_rect(
        &mut self,
        size: PixelSize,
        color: Rgba8,
        opacity: f32,
        selection: Option<&SelectionMask>,
    ) -> PixelRect {
        let op = opacity.clamp(0.0, 1.0);
        if op <= 0.0 || size.width == 0 || size.height == 0 {
            return PixelRect::EMPTY;
        }
        let target = (luma01(color) * 255.0).round().clamp(0.0, 255.0);
        let bounds = selection.and_then(SelectionMask::bounds).unwrap_or_else(|| PixelRect::from_size(size));
        let clipped = bounds.intersect(&PixelRect::from_size(size));
        for wy in clipped.y0..clipped.y1 {
            for wx in clipped.x0..clipped.x1 {
                let sel_f = selection.map_or(1.0, |m| m.coverage_at(wx, wy));
                if sel_f <= 0.0 {
                    continue;
                }
                let a = op * sel_f;
                let cur = f32::from(self.raw_byte_at(wx, wy));
                let next = (cur + (target - cur) * a).round().clamp(0.0, 255.0) as u8;
                self.write_raw_byte(wx, wy, next);
            }
        }
        clipped
    }

    /// Applies a multi-stop grayscale linear/radial/reflected/angle/diamond gradient directly into the mask.
    pub fn apply_gradient(
        &mut self,
        size: PixelSize,
        params: &GradientParams,
        selection: Option<&SelectionMask>,
    ) -> PixelRect {
        let op = params.opacity.clamp(0.0, 1.0);
        let Some(axis) = GradientAxis::from_endpoints(params.x0, params.y0, params.x1, params.y1) else {
            return PixelRect::EMPTY;
        };
        if op <= 0.0 || size.width == 0 || size.height == 0 {
            return PixelRect::EMPTY;
        }
        let mask_blend = match params.blend_mode {
            BrushBlendMode::Behind | BrushBlendMode::Clear => BrushBlendMode::Normal,
            other => other,
        }
        .to_layer_blend();

        let bounds = selection.and_then(SelectionMask::bounds).unwrap_or_else(|| PixelRect::from_size(size));
        let clipped = bounds.intersect(&PixelRect::from_size(size));
        for wy in clipped.y0..clipped.y1 {
            let fy = f64::from(wy) + 0.5;
            for wx in clipped.x0..clipped.x1 {
                let sel_f = selection.map_or(1.0, |m| m.coverage_at(wx, wy));
                if sel_f <= 0.0 {
                    continue;
                }
                let fx = f64::from(wx) + 0.5;
                let t = params.eval_t(fx, fy, &axis);
                let sample = sample_gradient_stops(
                    &params.stops,
                    &params.alpha_stops,
                    params.fg,
                    params.bg,
                    t,
                    params.method,
                    params.transparency,
                );
                let src_a = (sample[3] * op * sel_f).clamp(0.0, 1.0);
                if src_a <= 1e-5 {
                    continue;
                }
                let dither = if params.dither { triangular_dither_offset(wx, wy) / 255.0 } else { 0.0 };
                let luma = (0.2126 * sample[0] + 0.7152 * sample[1] + 0.0722 * sample[2] + dither).clamp(0.0, 1.0);
                let cur = f32::from(self.raw_byte_at(wx, wy)) / 255.0;
                let blended = composite_pixel(
                    mask_blend,
                    [cur, cur, cur, 1.0],
                    [luma, luma, luma, src_a],
                    1.0,
                    wx as u32,
                    wy as u32,
                );
                let next = (blended[0] * 255.0).round().clamp(0.0, 255.0) as u8;
                self.write_raw_byte(wx, wy, next);
            }
        }
        clipped
    }

    /// Permanently bakes this mask's `effective_alpha` into a raster `TiledSurface`.
    pub fn apply_to_surface(&self, surface: &mut TiledSurface, size: PixelSize) {
        let coords: Vec<(i32, i32)> = surface.tiles().keys().copied().collect();
        let side = TILE_SIZE as i32;
        let w = size.width as i32;
        let h = size.height as i32;
        for (tx, ty) in coords {
            let x0 = (tx * side).max(0);
            let y0 = (ty * side).max(0);
            let x1 = ((tx + 1) * side).min(w);
            let y1 = ((ty + 1) * side).min(h);
            for wy in y0..y1 {
                for wx in x0..x1 {
                    let mut px = surface.read_pixel(wx, wy);
                    if px[3] == 0 {
                        continue;
                    }
                    let m = self.effective_alpha(wx, wy);
                    if m < 255 {
                        px[3] = ((u16::from(px[3]) * u16::from(m) + 127) / 255) as u8;
                        surface.write_pixel(wx, wy, px);
                    }
                }
            }
            surface.prune_if_empty(tx, ty);
        }
    }
}

/// Parameters for a single circular dab painted into a [`LayerMask`].
#[derive(Clone, Copy, Debug)]
pub struct MaskDab {
    pub center: [f32; 2],
    pub radius: f32,
    pub hardness: f32,
    pub strength: f32,
    pub target_gray: u8,
}

fn blit_shifted_mask_tile(
    src: &LayerMask,
    dst: &mut [u8],
    dst_tile: (i32, i32),
    tile_delta: (i32, i32),
    sub_off: (usize, usize),
) {
    let (dtx, dty) = dst_tile;
    let (td_x, td_y) = tile_delta;
    let (ox, oy) = sub_off;
    let x_quads: [(i32, usize, usize, usize); 2] =
        [(dtx - td_x - 1, TILE_SIZE - ox, 0, ox), (dtx - td_x, 0, ox, TILE_SIZE - ox)];
    let y_quads: [(i32, usize, usize, usize); 2] =
        [(dty - td_y - 1, TILE_SIZE - oy, 0, oy), (dty - td_y, 0, oy, TILE_SIZE - oy)];
    for &(stx, sx, dx, w) in &x_quads {
        if w == 0 {
            continue;
        }
        for &(sty, sy, dy, h) in &y_quads {
            if h == 0 {
                continue;
            }
            let Some(st) = src.tiles.get(&(stx, sty)) else {
                continue;
            };
            for r in 0..h {
                let s_off = (sy + r) * TILE_SIZE + sx;
                let d_off = (dy + r) * TILE_SIZE + dx;
                dst[d_off..d_off + w].copy_from_slice(&st[s_off..s_off + w]);
            }
        }
    }
}

/// In-flight brush/eraser stroke targeting a layer's [`LayerMask`] via [`ActiveStrokeSession`].
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveLayerMaskStroke {
    pub doc_id: u64,
    pub layer_id: u64,
    pub alpha_channel_id: Option<u64>,
    pub pre_mask: LayerMask,
    pub target_gray: u8,
    pub dab_count: u32,
    pub(crate) stroke: ActiveStrokeSession,
}

impl ActiveLayerMaskStroke {
    pub fn update_live_size_hardness(&mut self, size: f32, hardness: f32) {
        self.stroke.update_live_size_hardness(size, hardness);
    }

    pub fn stabilizer_tether(&self) -> Option<([f64; 2], [f64; 2], f32)> {
        self.stroke.stabilizer_tether()
    }

    pub fn new(
        doc_id: u64,
        layer_id: u64,
        pre_mask: LayerMask,
        params: &BrushParams,
        size: PixelSize,
        symmetry: SymmetryMode,
        sym_center: [f64; 2],
    ) -> Self {
        let target_gray = if params.erase { 0 } else { (luma01(params.color) * 255.0).round().clamp(0.0, 255.0) as u8 };
        let tool = if params.erase { PainterTool::Eraser } else { PainterTool::Brush };
        let stroke =
            ActiveStrokeSession::begin(doc_id, layer_id, tool, *params, size, None).with_symmetry(symmetry, sym_center);
        Self { doc_id, layer_id, alpha_channel_id: None, pre_mask, target_gray, dab_count: 0, stroke }
    }

    /// Binds this mask stroke to a document `AlphaChannel` instead of a layer's mask.
    pub const fn for_alpha(mut self, alpha_id: u64) -> Self {
        self.alpha_channel_id = Some(alpha_id);
        self
    }

    fn composite_dirty(
        &self,
        mask: &mut LayerMask,
        dirty: PixelRect,
        size: PixelSize,
        selection: Option<&SelectionMask>,
    ) {
        let clipped = dirty.intersect(&PixelRect::from_size(size));
        if clipped.is_empty() {
            return;
        }
        let opacity = self.stroke.params.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            return;
        }
        let target_f = f32::from(self.target_gray);
        for wy in clipped.y0..clipped.y1 {
            for wx in clipped.x0..clipped.x1 {
                let sel_f = selection.map_or(1.0, |m| m.coverage_at(wx, wy));
                if sel_f <= 1e-4 {
                    continue;
                }
                let cov = self.stroke.coverage_at(wx, wy);
                if cov <= 1e-4 {
                    continue;
                }
                let alpha = (cov * opacity * sel_f).clamp(0.0, 1.0);
                let base = f32::from(self.pre_mask.raw_byte_at(wx, wy));
                let next = (base + (target_f - base) * alpha).round().clamp(0.0, 255.0) as u8;
                mask.write_raw_byte(wx, wy, next);
            }
        }
    }

    pub fn push_points(
        &mut self,
        mask: &mut LayerMask,
        pts: &[StrokePoint],
        size: PixelSize,
        selection: Option<&SelectionMask>,
    ) -> PixelRect {
        let dirty = self.stroke.push_points_to_coverage(pts);
        self.dab_count = self.stroke.dab_count as u32;
        if !dirty.is_empty() {
            self.composite_dirty(mask, dirty, size, selection);
        }
        dirty
    }

    pub fn finish(&mut self, mask: &mut LayerMask, size: PixelSize, selection: Option<&SelectionMask>) -> PixelRect {
        let dirty = self.stroke.finish_coverage();
        self.dab_count = self.stroke.dab_count as u32;
        if !dirty.is_empty() {
            self.composite_dirty(mask, dirty, size, selection);
        }
        dirty
    }
}
