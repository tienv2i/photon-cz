//! Live Vector Blend specification and layer data (`L2`, zero GUI).
//!
//! Ported from `vectorcraft/crates/doc/src/live/blend_spec.rs` and adapted to
//! `photon-cz`'s `LayerKind` / `TiledSurface` model.

use serde::{Deserialize, Serialize};

use crate::doc::LayerNode;
use crate::geom::PixelRect;
use crate::shapes::{VectorLayerData, VectorPath};
use crate::surface::TiledSurface;

/// Blend Options → Spacing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlendSpacing {
    /// Step count chosen from the colour difference (or distance when colours match).
    #[default]
    SmoothColor,
    /// Specified number of steps between each pair of key objects (`1..=1000`).
    Steps(u32),
    /// Specified distance (`px`) between steps along the spine.
    Distance(f64),
}

impl BlendSpacing {
    pub fn mode_id(self) -> &'static str {
        match self {
            Self::SmoothColor => "smooth",
            Self::Steps(_) => "steps",
            Self::Distance(_) => "distance",
        }
    }
}

/// Blend Options → Orientation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlendOrientation {
    #[default]
    AlignToPage,
    AlignToPath,
}

impl BlendOrientation {
    pub fn id(self) -> &'static str {
        match self {
            Self::AlignToPage => "page",
            Self::AlignToPath => "path",
        }
    }

    pub fn from_id(s: &str) -> Self {
        match s {
            "path" | "alignToPath" => Self::AlignToPath,
            _ => Self::AlignToPage,
        }
    }
}

/// Distribution of blend steps along the spine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlendEaseType {
    #[default]
    In,
    Out,
    InOut,
    OutIn,
}

impl BlendEaseType {
    pub fn id(self) -> &'static str {
        match self {
            Self::In => "easeIn",
            Self::Out => "easeOut",
            Self::InOut => "easeInOut",
            Self::OutIn => "easeOutIn",
        }
    }

    pub fn from_id(s: &str) -> Self {
        match s {
            "easeOut" | "out" => Self::Out,
            "easeInOut" | "inOut" => Self::InOut,
            "easeOutIn" | "outIn" => Self::OutIn,
            _ => Self::In,
        }
    }
}

/// Easing type and ramp (`0.0` = linear, `1.0` = full ease curve).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlendEase {
    #[serde(default)]
    pub kind: BlendEaseType,
    #[serde(default)]
    pub ramp: f64,
}

impl BlendEase {
    pub fn is_default(&self) -> bool {
        self.kind == BlendEaseType::In && self.ramp == 0.0
    }

    /// Monotone polynomial distribution blended with even spacing by `ramp` (`0..=1`).
    pub fn apply(&self, u: f64) -> f64 {
        let u = if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.0 };
        let r = if self.ramp.is_finite() { self.ramp.clamp(0.0, 1.0) } else { 0.0 };
        let eased = match self.kind {
            BlendEaseType::In => u * u,
            BlendEaseType::Out => u * (2.0 - u),
            BlendEaseType::InOut => u * u * (3.0 - 2.0 * u),
            BlendEaseType::OutIn if u < 0.5 => 2.0 * u * (1.0 - u),
            BlendEaseType::OutIn => 0.5 + 2.0 * (u - 0.5) * (u - 0.5),
        };
        u + r * (eased - u)
    }
}

/// Live Blend specification stored inside [`BlendLayerData`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlendSpec {
    #[serde(default)]
    pub spacing: BlendSpacing,
    #[serde(default)]
    pub orientation: BlendOrientation,
    /// Acceleration of step positions along the spine between two keys.
    #[serde(default, skip_serializing_if = "BlendEase::is_default")]
    pub ease: BlendEase,
    /// Independent color transition acceleration (`-100..=100`, `0` = even).
    #[serde(default, rename = "colorShift")]
    pub color_shift: f64,
    /// Optional custom spine path. `None` = straight segments connecting key centers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spine: Option<VectorPath>,
    /// Optional per-key start anchor index to control correspondence/twist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starts: Vec<Option<u32>>,
    /// Blend created without a spine (no spine editing/easing until Replace Spine).
    #[serde(default, rename = "noSpine")]
    pub no_spine: bool,
    /// When true, reverse Z-order stacking of generated blend steps (front-to-back).
    #[serde(default, rename = "reverseStack")]
    pub reverse_stack: bool,
}

impl BlendSpec {
    /// Start anchor index for key `i`, if explicitly pinned.
    pub fn start(&self, i: usize) -> Option<usize> {
        self.starts.get(i).copied().flatten().map(|a| a as usize)
    }

    /// Whether easing affects step placement along the spine.
    pub fn eases_along_spine(&self) -> bool {
        !self.no_spine
            && (self.spine.is_some() || self.orientation == BlendOrientation::AlignToPath || self.ease.ramp > 0.0)
    }

    /// Shift the color transition independently of geometric placement.
    pub fn color_position(&self, u: f64) -> f64 {
        let u = if u.is_finite() { u.clamp(0.0, 1.0) } else { 0.0 };
        let shift = if self.color_shift.is_finite() { self.color_shift.clamp(-100.0, 100.0) } else { 0.0 };
        if shift == 0.0 { u } else { u.powf(2.0_f64.powf(shift / 50.0)) }
    }
}

/// Live vector Blend layer payload (`LayerKind::Blend`).
///
/// Holds editable key [`LayerNode`]s (`>= 2` vector layers), the live [`BlendSpec`],
/// and a rasterized [`TiledSurface`] cache for fast compositing and effects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlendLayerData {
    pub keys: Vec<LayerNode>,
    #[serde(default)]
    pub spec: BlendSpec,
    #[serde(default)]
    pub cache: TiledSurface,
}

impl BlendLayerData {
    /// Create a live blend layer and immediately populate its rasterized cache.
    pub fn new(keys: Vec<LayerNode>, spec: BlendSpec, bounds: PixelRect) -> Self {
        let mut data = Self { keys, spec, cache: TiledSurface::empty() };
        data.rebuild_cache(bounds);
        data
    }

    /// Re-evaluate all intermediate vector steps and re-rasterize `self.cache`.
    pub fn rebuild_cache(&mut self, bounds: PixelRect) {
        self.cache = crate::blend_eval::render_blend_surface(&self.keys, &self.spec, bounds);
    }

    /// Evaluate and return all vector layers (keys + intermediate steps) in stacking order.
    pub fn evaluate_steps(&self, bounds: PixelRect) -> Vec<(String, VectorLayerData)> {
        crate::blend_eval::evaluate_blend_steps(&self.keys, &self.spec, bounds)
    }

    /// Return the effective spine path (explicit `spec.spine` or straight line through key centers).
    pub fn effective_spine(&self) -> VectorPath {
        crate::blend_eval::effective_spine_path(&self.keys, &self.spec)
    }
}
