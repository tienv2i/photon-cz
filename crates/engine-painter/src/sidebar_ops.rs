//! Interactive sidebar domain types & snapping helpers (`L2`, zero GUI):
//! - `ChannelMask` (per-channel R/G/B/A visibility/edit flags)
//! - `SavedPath` (named work paths stored on `PainterDocument`)
//! - `Guide` & `snap_coord_to_guides` (canvas guides & snapping math)

use serde::{Deserialize, Serialize};

use crate::geom::PixelRect;
use crate::shapes::VectorPath;

/// Default snap distance in document pixels when snapping coordinates to guides.
pub const DEFAULT_SNAP_THRESHOLD_PX: f64 = 8.0;

/// Per-channel R/G/B/A visibility & edit mask stored on [`crate::doc::PainterDocument`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChannelMask {
    pub r: bool,
    pub g: bool,
    pub b: bool,
    pub a: bool,
}

impl Default for ChannelMask {
    fn default() -> Self {
        Self::all()
    }
}

impl ChannelMask {
    /// Returns a mask with all four channels enabled (`R, G, B, A`).
    pub const fn all() -> Self {
        Self { r: true, g: true, b: true, a: true }
    }

    /// Returns `true` when all four channels are enabled (zero-overhead fast path).
    pub const fn is_all(self) -> bool {
        self.r && self.g && self.b && self.a
    }

    /// Toggles (or sets) a named channel (`"r"`, `"g"`, `"b"`, `"a"`, `"rgb"`, `"all"`).
    /// Returns `false` if `channel` is unrecognized.
    pub fn set_or_toggle(&mut self, channel: &str, explicit: Option<bool>) -> bool {
        match channel.trim().to_ascii_lowercase().as_str() {
            "r" | "red" => {
                self.r = explicit.unwrap_or(!self.r);
                true
            }
            "g" | "green" => {
                self.g = explicit.unwrap_or(!self.g);
                true
            }
            "b" | "blue" => {
                self.b = explicit.unwrap_or(!self.b);
                true
            }
            "a" | "alpha" => {
                self.a = explicit.unwrap_or(!self.a);
                true
            }
            "rgb" => {
                let next = explicit.unwrap_or(!(self.r && self.g && self.b));
                self.r = next;
                self.g = next;
                self.b = next;
                true
            }
            "all" | "rgba" => {
                let next = explicit.unwrap_or(!self.is_all());
                self.r = next;
                self.g = next;
                self.b = next;
                self.a = next;
                true
            }
            _ => false,
        }
    }

    /// Applies the channel visibility mask to a single straight-alpha RGBA8 pixel.
    #[inline]
    pub const fn apply_pixel(self, px: [u8; 4]) -> [u8; 4] {
        [
            if self.r { px[0] } else { 0 },
            if self.g { px[1] } else { 0 },
            if self.b { px[2] } else { 0 },
            if self.a { px[3] } else { 0 },
        ]
    }

    /// Applies the channel visibility mask in place over an RGBA8 pixel buffer.
    pub fn apply_to_rgba(self, rgba: &mut [u8]) {
        if self.is_all() {
            return;
        }
        for px in rgba.as_chunks_mut::<4>().0 {
            if !self.r {
                px[0] = 0;
            }
            if !self.g {
                px[1] = 0;
            }
            if !self.b {
                px[2] = 0;
            }
            if !self.a {
                px[3] = 0;
            }
        }
    }
}

/// Named reusable vector work path stored on [`crate::doc::PainterDocument`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPath {
    pub id: u64,
    pub name: String,
    pub path: VectorPath,
    #[serde(default = "default_true")]
    pub visible: bool,
}

const fn default_true() -> bool {
    true
}

/// Horizontal or vertical canvas alignment guide stored on [`crate::doc::PainterDocument`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub id: u64,
    /// `true` = horizontal guide (fixed Y coordinate `pos_px`); `false` = vertical guide (fixed X coordinate `pos_px`).
    pub horizontal: bool,
    pub pos_px: f32,
}

/// Snaps a single 1D coordinate `val` to the closest matching guide within `threshold_px`.
///
/// Pass `horizontal = true` when snapping a Y coordinate (against horizontal guides)
/// and `horizontal = false` when snapping an X coordinate (against vertical guides).
pub fn snap_coord_to_guides(val: f64, horizontal: bool, guides: &[Guide], threshold_px: f64) -> f64 {
    if guides.is_empty() || threshold_px <= 0.0 {
        return val;
    }
    let mut best_val = val;
    let mut best_dist = threshold_px;
    for g in guides {
        if g.horizontal != horizontal {
            continue;
        }
        let target = f64::from(g.pos_px);
        let dist = (val - target).abs();
        if dist <= best_dist {
            best_dist = dist;
            best_val = target;
        }
    }
    best_val
}

/// Snaps a 2D document coordinate `(x, y)` against vertical (`x`) and horizontal (`y`) guides.
pub fn snap_point_to_guides(x: f64, y: f64, guides: &[Guide], threshold_px: f64) -> (f64, f64) {
    (snap_coord_to_guides(x, false, guides, threshold_px), snap_coord_to_guides(y, true, guides, threshold_px))
}

/// Snaps translation delta `(dx, dy)` so `bbox`'s left/center/right & top/middle/bottom align with `guides`.
pub fn snap_bbox_delta_to_guides(bbox: PixelRect, dx: f64, dy: f64, guides: &[Guide], threshold_px: f64) -> (f64, f64) {
    if guides.is_empty() || threshold_px <= 0.0 || bbox.is_empty() {
        return (dx, dy);
    }
    let sx = snap_axis_edges(
        [f64::from(bbox.x0), (f64::from(bbox.x0) + f64::from(bbox.x1)) * 0.5, f64::from(bbox.x1)],
        dx,
        false,
        guides,
        threshold_px,
    );
    let sy = snap_axis_edges(
        [f64::from(bbox.y0), (f64::from(bbox.y0) + f64::from(bbox.y1)) * 0.5, f64::from(bbox.y1)],
        dy,
        true,
        guides,
        threshold_px,
    );
    (sx, sy)
}

fn snap_axis_edges(edges: [f64; 3], delta: f64, horizontal: bool, guides: &[Guide], threshold_px: f64) -> f64 {
    let mut best_corr = 0.0_f64;
    let mut best_dist = threshold_px;
    for g in guides {
        if g.horizontal != horizontal {
            continue;
        }
        let target = f64::from(g.pos_px);
        for edge in edges {
            let corr = target - (edge + delta);
            let dist = corr.abs();
            if dist <= best_dist {
                best_dist = dist;
                best_corr = corr;
            }
        }
    }
    delta + best_corr
}
