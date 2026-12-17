//! Channel target, write mask, and non-destructive display transforms (`L2`, zero GUI).
//!
//! Keeps document compositing (`flatten_document`, exports, Eyedropper) independent of
//! display channel visibility while allowing strokes, fills, gradients, retouch,
//! filters, and adjustments to restrict writes to targeted color channels or masks.

use photon_painter_engine_core::{EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::alpha_channel_handlers::{focus_alpha_channel, resolve_alpha_index};
use crate::alpha_channels::blend_alpha_overlay_pixel;
use crate::compose::{flatten_document, sample_document_pixel};
use crate::doc::{ColorMode, PainterDocument, PainterDocumentSlot};
use crate::geom::{PixelRect, PixelSize};
use crate::mask::LayerEditTarget;
use crate::sidebar_ops::ChannelMask;
use crate::surface::{TILE_SIZE, TiledSurface};
use crate::tools::PainterState;

/// Active edit target inside the Channels panel & canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ChannelTarget {
    #[default]
    Composite,
    /// Bitmask of targeted color channels (`1 = R/Gray`, `2 = G`, `4 = B`).
    /// `0b111` (all three) automatically normalizes to [`ChannelTarget::Composite`].
    ColorBits(u8),
    /// Alpha/Spot channel index in document `alpha_channels` (Phase 2).
    Alpha(usize),
    QuickMask,
    LayerMask,
}

impl ChannelTarget {
    /// Normalizes raw RGB/CMYK bit flags into [`Self::Composite`] or [`Self::ColorBits`].
    pub const fn from_color_bits(bits: u8) -> Self {
        let masked = bits & 0b1111;
        if masked == 0 || masked == 0b0111 || masked == 0b1111 { Self::Composite } else { Self::ColorBits(masked) }
    }

    /// Returns the bitmask for a single color channel index (`0=R`, `1=G`, `2=B`).
    pub const fn color_index(idx: usize) -> Self {
        match idx {
            0 => Self::ColorBits(0b001),
            1 => Self::ColorBits(0b010),
            2 => Self::ColorBits(0b100),
            _ => Self::Composite,
        }
    }

    /// Parses a named target (`composite`, `rgb`, `cmyk`, `gray`, `r`/`c`, `g`/`m`, `b`/`y`, `k`, `mask`, `quick_mask`).
    pub fn parse_bit(raw: &str) -> Option<u8> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "r" | "red" | "gray" | "c" | "cyan" => Some(0b0001),
            "g" | "green" | "m" | "magenta" => Some(0b0010),
            "b" | "blue" | "y" | "yellow" => Some(0b0100),
            "k" | "black" => Some(0b1000),
            _ => None,
        }
    }

    /// Machine-readable string identifier for UI & RPC serialization.
    pub fn key(self) -> &'static str {
        match self {
            Self::Composite => "composite",
            Self::ColorBits(1) => "r",
            Self::ColorBits(2) => "g",
            Self::ColorBits(4) => "b",
            Self::ColorBits(3) => "rg",
            Self::ColorBits(5) => "rb",
            Self::ColorBits(6) => "gb",
            Self::ColorBits(_) => "composite",
            Self::Alpha(_) => "alpha",
            Self::QuickMask => "quick_mask",
            Self::LayerMask => "mask",
        }
    }

    /// Active RGB channel write mask (`ALL` when composite or mask-based).
    pub const fn write_mask(self) -> ChannelWriteMask {
        match self {
            Self::ColorBits(bits) => {
                ChannelWriteMask { r: (bits & 0b001) != 0, g: (bits & 0b010) != 0, b: (bits & 0b100) != 0 }
            }
            _ => ChannelWriteMask::ALL,
        }
    }

    /// Effective color channel bitmask (`0b1111` for composite).
    pub const fn active_color_bits(self) -> u8 {
        match self {
            Self::Composite => 0b1111,
            Self::ColorBits(b) => b & 0b1111,
            _ => 0,
        }
    }

    /// Number of color channels shown by the document's color mode.
    pub const fn mode_color_count(mode: ColorMode) -> usize {
        match mode {
            ColorMode::Grayscale8 => 1,
            ColorMode::Cmyk8 => 4,
            _ => 3,
        }
    }
}

/// Restricts raster RGBA writes so untargeted channels preserve their pre-edit values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChannelWriteMask {
    pub r: bool,
    pub g: bool,
    pub b: bool,
}

impl Default for ChannelWriteMask {
    fn default() -> Self {
        Self::ALL
    }
}

impl ChannelWriteMask {
    pub const ALL: Self = Self { r: true, g: true, b: true };

    pub const fn is_all(self) -> bool {
        self.r && self.g && self.b
    }

    /// Combines `before` and `after` pixels keeping untargeted channels from `before`.
    /// Preserves existing alpha when `before[3] > 0` so single-channel edits never punch holes.
    #[inline]
    pub const fn mask_pixel(self, before: [u8; 4], after: [u8; 4]) -> [u8; 4] {
        if self.is_all() {
            return after;
        }
        [
            if self.r { after[0] } else { before[0] },
            if self.g { after[1] } else { before[1] },
            if self.b { after[2] } else { before[2] },
            if before[3] > 0 { before[3] } else { after[3] },
        ]
    }

    /// Attenuates only targeted color channels toward `0` while keeping other channels & alpha intact.
    #[inline]
    pub fn erase_pixel(self, before: [u8; 4], keep: f32) -> [u8; 4] {
        if self.is_all() {
            let next_a = (f32::from(before[3]) * keep).round().clamp(0.0, 255.0) as u8;
            return if next_a == 0 { [0, 0, 0, 0] } else { [before[0], before[1], before[2], next_a] };
        }
        if before[3] == 0 {
            return before;
        }
        let scale = |v: u8| (f32::from(v) * keep).round().clamp(0.0, 255.0) as u8;
        [
            if self.r { scale(before[0]) } else { before[0] },
            if self.g { scale(before[1]) } else { before[1] },
            if self.b { scale(before[2]) } else { before[2] },
            before[3],
        ]
    }

    /// Applies channel masking between an original `base` surface and an `edited` surface (for filters/adjustments).
    pub fn apply_surface_mask(base: &TiledSurface, size: PixelSize, edited: TiledSurface, mask: Self) -> TiledSurface {
        if mask.is_all() || size.is_empty() {
            return edited;
        }
        let mut out = base.clone();
        let side = TILE_SIZE as i32;
        let w = size.width as i32;
        let h = size.height as i32;
        let mut coords: std::collections::BTreeSet<(i32, i32)> = base.tiles().keys().copied().collect();
        coords.extend(edited.tiles().keys().copied());

        for (tx, ty) in coords {
            let x0 = (tx * side).max(0);
            let y0 = (ty * side).max(0);
            let x1 = ((tx + 1) * side).min(w);
            let y1 = ((ty + 1) * side).min(h);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            for wy in y0..y1 {
                for wx in x0..x1 {
                    let before = base.read_pixel(wx, wy);
                    let after = edited.read_pixel(wx, wy);
                    let final_px = mask.mask_pixel(before, after);
                    if final_px != before {
                        out.write_pixel(wx, wy, final_px);
                    }
                }
            }
            out.prune_if_empty(tx, ty);
        }
        out
    }
}

/// Applies non-destructive [`ChannelMask`] view rules (grayscale solo preview when 1 color channel visible) to `px`.
#[inline]
pub const fn apply_channel_view_pixel(mask: ChannelMask, px: [u8; 4]) -> [u8; 4] {
    let count = (mask.r as u8) + (mask.g as u8) + (mask.b as u8);
    match count {
        3 => px,
        1 => {
            let v = if mask.r {
                px[0]
            } else if mask.g {
                px[1]
            } else {
                px[2]
            };
            [v, v, v, px[3]]
        }
        2 => [if mask.r { px[0] } else { 0 }, if mask.g { px[1] } else { 0 }, if mask.b { px[2] } else { 0 }, px[3]],
        _ => {
            if mask.a {
                [px[3], px[3], px[3], 255]
            } else {
                [0, 0, 0, 0]
            }
        }
    }
}

/// Applies display channel visibility in place over a straight-alpha RGBA8 slice without touching document data.
pub fn apply_channel_view_to_rgba(mask: ChannelMask, rgba: &mut [u8]) {
    if mask.r && mask.g && mask.b {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        *px = apply_channel_view_pixel(mask, *px);
    }
}

/// Computes a lightweight display signature capturing `channel_mask`, `channel_target`,
/// and all [`AlphaChannel`] display attributes so GPU display cache refreshes immediately.
pub fn alpha_display_signature(doc: &PainterDocument) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100_0000_01b3);
    };
    let bits = u64::from(doc.channel_mask.r)
        | (u64::from(doc.channel_mask.g) << 1)
        | (u64::from(doc.channel_mask.b) << 2)
        | (u64::from(doc.channel_mask.a) << 3);
    mix(bits);
    mix(doc.alpha_channels.len() as u64);
    for ch in &doc.alpha_channels {
        mix(ch.id);
        mix(u64::from(ch.visible));
        mix(u64::from(ch.color.r)
            | (u64::from(ch.color.g) << 8)
            | (u64::from(ch.color.b) << 16)
            | (u64::from(ch.color.a) << 24));
        mix(u64::from(ch.opacity.to_bits()));
        mix(match ch.indicates {
            crate::alpha_channels::ChannelIndicates::MaskedAreas => 1,
            crate::alpha_channels::ChannelIndicates::SelectedAreas => 2,
        });
        mix(ch.spot.map_or(0, |s| {
            u64::from(s.color.r)
                | (u64::from(s.color.g) << 8)
                | (u64::from(s.color.b) << 16)
                | (u64::from(s.solidity.to_bits()) << 32)
        }));
    }
    h
}

/// Evaluates final display pixel `(x, y)` from true composited `composite_px` by applying
/// non-destructive [`ChannelMask`] solo grayscale, Spot overprints, and Alpha rubylith overlays.
#[inline]
pub fn compose_channel_display_pixel(doc: &PainterDocument, x: i32, y: i32, composite_px: [u8; 4]) -> [u8; 4] {
    let any_alpha_visible = doc.alpha_channels.iter().any(|c| c.visible);
    if doc.color_mode == ColorMode::Cmyk8
        && let ChannelTarget::ColorBits(bits) = doc.channel_target
        && bits.count_ones() == 1
    {
        let [c, m, y_ink, k] = crate::color_mode_ops::rgb_to_cmyk_u8(composite_px[0], composite_px[1], composite_px[2]);
        let ink = match bits {
            0b0001 => c,
            0b0010 => m,
            0b0100 => y_ink,
            _ => k,
        };
        let v = 255u8.saturating_sub(ink);
        return [v, v, v, composite_px[3]];
    }
    let mask = doc.channel_mask;
    let vis_colors = (mask.r as u8) + (mask.g as u8) + (mask.b as u8);
    if !any_alpha_visible && (vis_colors > 0 || mask.a) {
        return apply_channel_view_pixel(mask, composite_px);
    }

    if vis_colors == 0 {
        let primary_idx = match doc.channel_target {
            ChannelTarget::Alpha(idx) if doc.alpha_channels.get(idx).is_some_and(|c| c.visible) => Some(idx),
            _ => doc.alpha_channels.iter().position(|c| c.visible),
        };
        if let Some(pidx) = primary_idx {
            let v = doc.alpha_channels[pidx].surface.raw_byte_at(x, y);
            let mut out = [v, v, v, 255];
            for (i, ch) in doc.alpha_channels.iter().enumerate() {
                if i != pidx && ch.visible {
                    out = blend_alpha_overlay_pixel(ch, x, y, out);
                }
            }
            return out;
        }
        return apply_channel_view_pixel(mask, composite_px);
    }

    let mut out = apply_channel_view_pixel(mask, composite_px);
    // Spot inks overprint before non-spot Alpha rubylith overlays.
    for ch in &doc.alpha_channels {
        if ch.visible && ch.spot.is_some() {
            out = blend_alpha_overlay_pixel(ch, x, y, out);
        }
    }
    for ch in &doc.alpha_channels {
        if ch.visible && ch.spot.is_none() {
            out = blend_alpha_overlay_pixel(ch, x, y, out);
        }
    }
    out
}

/// Flattens `doc` and applies display channel preview rules (grayscale solo / hidden channels / alpha overlays).
pub fn flatten_display_rgba(doc: &PainterDocument) -> Vec<u8> {
    let mut canvas = flatten_document(doc);
    let has_alpha_vis = doc.alpha_channels.iter().any(|c| c.visible);
    let cmyk_solo = doc.color_mode == ColorMode::Cmyk8
        && matches!(doc.channel_target, ChannelTarget::ColorBits(b) if b.count_ones() == 1);
    if !has_alpha_vis && !cmyk_solo {
        apply_channel_view_to_rgba(doc.channel_mask, &mut canvas);
        return canvas;
    }
    let w = doc.size.width as usize;
    let h = doc.size.height as usize;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let i = (row + x) * 4;
            let px = [canvas[i], canvas[i + 1], canvas[i + 2], canvas[i + 3]];
            let next = compose_channel_display_pixel(doc, x as i32, y as i32, px);
            canvas[i..i + 4].copy_from_slice(&next);
        }
    }
    canvas
}

/// Samples display pixel `(x, y)` after applying `doc.channel_mask` and visible Alpha overlays.
pub fn sample_display_pixel(doc: &PainterDocument, x: i32, y: i32) -> [u8; 4] {
    let px = sample_document_pixel(doc, x, y);
    if x < 0 || y < 0 || x >= doc.size.width as i32 || y >= doc.size.height as i32 {
        return px;
    }
    compose_channel_display_pixel(doc, x, y, px)
}

/// Updates `rgba` in-place within `region` using `channel_view` rules.
pub fn apply_channel_view_region(mask: ChannelMask, width: u32, region: PixelRect, rgba: &mut [u8]) {
    if (mask.r && mask.g && mask.b) || region.is_empty() {
        return;
    }
    let w = width as usize;
    for wy in region.y0.max(0)..region.y1 {
        let row_start = (wy as usize * w + region.x0.max(0) as usize) * 4;
        let row_end = (wy as usize * w + region.x1.max(0) as usize) * 4;
        if row_end <= rgba.len() && row_start < row_end {
            apply_channel_view_to_rgba(mask, &mut rgba[row_start..row_end]);
        }
    }
}

fn invalid(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: cmd.to_string(), message: msg.into() }
}

/// Selects a channel edit target (`painter.channels.target`) and syncs display visibility + mask modes.
pub fn handle_channels_target(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.channels.target";
    let raw = args
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(CMD, "missing `target` (composite|r|g|b|mask|quick_mask)"))?;
    let extend = args.get("extend").and_then(Value::as_bool).unwrap_or(false);
    let key = raw.trim().to_ascii_lowercase();

    let (target_out, mask_out, quick_mask_out) = {
        let docs = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = docs.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;

        let mut quick_mask_next = false;
        if let Some(bit) = ChannelTarget::parse_bit(&key) {
            let next_target = if extend {
                let cur = doc.channel_target.active_color_bits();
                let toggled = if (cur & bit) != 0 {
                    let rem = cur & !bit;
                    if rem == 0 { cur } else { rem }
                } else {
                    cur | bit
                };
                ChannelTarget::from_color_bits(toggled)
            } else {
                ChannelTarget::ColorBits(bit)
            };
            let bits = next_target.active_color_bits();
            doc.channel_target = next_target;
            doc.channel_mask = ChannelMask { r: (bits & 1) != 0, g: (bits & 2) != 0, b: (bits & 4) != 0, a: true };
            doc.edit_target = LayerEditTarget::Content;
            for ch in &mut doc.alpha_channels {
                if ch.spot.is_none() {
                    ch.visible = false;
                }
            }
        } else {
            match key.as_str() {
                "composite" | "rgb" => {
                    doc.channel_target = ChannelTarget::Composite;
                    doc.channel_mask = ChannelMask::all();
                    doc.edit_target = LayerEditTarget::Content;
                    for ch in &mut doc.alpha_channels {
                        if ch.spot.is_none() {
                            ch.visible = false;
                        }
                    }
                }
                "mask" | "layer_mask" => {
                    let has_mask = doc.active_layer().is_some_and(|l| l.mask.is_some());
                    if !has_mask {
                        return Err(EngineError::Failed("active layer has no layer mask".to_string()));
                    }
                    doc.channel_target = ChannelTarget::LayerMask;
                    doc.edit_target = LayerEditTarget::Mask;
                }
                "quick_mask" => {
                    doc.channel_target = ChannelTarget::QuickMask;
                    doc.edit_target = LayerEditTarget::Content;
                    quick_mask_next = true;
                }
                "alpha" => {
                    let idx = resolve_alpha_index(doc, args)?;
                    focus_alpha_channel(doc, idx);
                }
                _ => return Err(invalid(CMD, format!("unknown channel target `{raw}`"))),
            }
        }
        doc.touch();
        (doc.channel_target, doc.channel_mask, quick_mask_next)
    };

    if let Ok(ws) = session.slot_mut::<PainterState>() {
        ws.quick_mask = quick_mask_out;
    }

    Ok(json!({
        "target": target_out.key(),
        "r": mask_out.r,
        "g": mask_out.g,
        "b": mask_out.b,
        "a": mask_out.a,
        "quick_mask": quick_mask_out,
    }))
}
