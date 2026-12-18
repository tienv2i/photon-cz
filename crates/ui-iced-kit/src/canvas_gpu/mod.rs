//! Shared GPU canvas preview & tiled pixel pipeline (`L5`, domain-free).
//!
//! Unifies multi-LOD tiled pixel caches ([`TilePyramid`]), sparse `256×256` mask overlays
//! ([`SparseTileOverlay`]), split layer backdrops ([`SplitBackdrop`]), and live GPU previews
//! ([`ActiveGpuPreview`]) across Painter tools, adjustments, filters, and Viewer shells.

pub mod sparse_overlay;
pub mod tile_pyramid;

use std::collections::BTreeMap;
use std::sync::Arc;

use iced::widget::image::Handle;

use crate::image_stage::{StageLayerQuad, StageTransformQuad};
pub use sparse_overlay::{SparseGpuTile, SparseTileOverlay};
pub use tile_pyramid::{GpuTile, TilePyramid, slice_tile_rgba8};

/// Shared map `(lod, tx, ty) -> (width, height, Handle)` compatible with `ImageStage`.
pub type GpuTileHandleMap = BTreeMap<(u8, u32, u32), (u32, u32, Handle)>;

/// Integer pixel rectangle `[x0, x1) × [y0, y1)` used for dirty-rect GPU tile patching.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectPx {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl RectPx {
    pub const EMPTY: Self = Self { x0: 0, y0: 0, x1: 0, y1: 0 };

    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub const fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub const fn width(self) -> u32 {
        if self.x1 > self.x0 { (self.x1 - self.x0) as u32 } else { 0 }
    }

    pub const fn height(self) -> u32 {
        if self.y1 > self.y0 { (self.y1 - self.y0) as u32 } else { 0 }
    }

    pub fn intersect(self, other: Self) -> Self {
        Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }
}

/// Reusable split layer backdrop built ONCE when an interactive preview begins
/// (Move, Transform, Warp, Vector Edit, Gradient Drag, Levels/Curves/Filter Proxy).
#[derive(Clone, Debug)]
pub struct SplitBackdrop {
    pub doc_id: u64,
    pub layer_id: u64,
    pub below_overview: Handle,
    pub below_tiles: GpuTileHandleMap,
    pub above_quads: Vec<StageLayerQuad>,
}

/// Unified live GPU preview slot rendered over or between split backdrop layers without
/// mutating CPU document surfaces during interactive drags.
#[derive(Clone, Debug)]
pub enum ActiveGpuPreview {
    /// Interactive pixel/layer/selection offset preview (Move tool, multi-select move, float drag).
    OffsetQuads { backdrop: SplitBackdrop, quads: Vec<(RectPx, Handle)>, offset_px: [i32; 2] },
    /// Interactive affine/perspective/warp quad preview (Free Transform, Scale, Rotate, Warp).
    QuadTransform { backdrop: SplitBackdrop, quad: StageTransformQuad },
    /// Tiled `1:1` (or proxy) textures rendered between `below` and `above` layers (Gradient drag,
    /// Vector edit, and zero-mutation Levels / Curves / Adjustment / Filter live slider preview).
    ProxyLayer { backdrop: SplitBackdrop, quads: Vec<StageLayerQuad> },
    /// Top-most overlay mask rendered above all document layers (Quick Mask, Selection Brush tint,
    /// Color Range, Refine Edge, and Levels Alt-Clipping preview).
    OverlayMask { tiles: Option<Arc<SparseTileOverlay>>, full_proxy: Option<Handle>, opacity: f32 },
}

/// Consolidated GPU frame payload consumed by `ImageStage`.
#[derive(Clone, Debug, Default)]
pub struct CanvasRenderFrame {
    pub overview: Option<Handle>,
    pub move_quads: Vec<StageLayerQuad>,
    pub above_quads: Vec<StageLayerQuad>,
    pub transform_quad: Option<StageTransformQuad>,
    pub top_overlay_quads: Vec<StageLayerQuad>,
}

impl ActiveGpuPreview {
    /// Projects this active preview into stage quads ready for `ImageStage`.
    pub fn project_quads(&self, doc_w: u32, doc_h: u32) -> CanvasRenderFrame {
        let dw = doc_w.max(1) as f32;
        let dh = doc_h.max(1) as f32;
        match self {
            Self::OffsetQuads { backdrop, quads, offset_px } => {
                let move_quads = quads
                    .iter()
                    .map(|(r, h)| StageLayerQuad {
                        handle: h.clone(),
                        rect_uv: [
                            (r.x0 + offset_px[0]) as f32 / dw,
                            (r.y0 + offset_px[1]) as f32 / dh,
                            (r.x1 + offset_px[0]) as f32 / dw,
                            (r.y1 + offset_px[1]) as f32 / dh,
                        ],
                        opacity: 1.0,
                    })
                    .collect();
                CanvasRenderFrame {
                    overview: Some(backdrop.below_overview.clone()),
                    move_quads,
                    above_quads: backdrop.above_quads.clone(),
                    transform_quad: None,
                    top_overlay_quads: Vec::new(),
                }
            }
            Self::QuadTransform { backdrop, quad } => CanvasRenderFrame {
                overview: Some(backdrop.below_overview.clone()),
                move_quads: Vec::new(),
                above_quads: backdrop.above_quads.clone(),
                transform_quad: Some(quad.clone()),
                top_overlay_quads: Vec::new(),
            },
            Self::ProxyLayer { backdrop, quads } => CanvasRenderFrame {
                overview: Some(backdrop.below_overview.clone()),
                move_quads: quads.clone(),
                above_quads: backdrop.above_quads.clone(),
                transform_quad: None,
                top_overlay_quads: Vec::new(),
            },
            Self::OverlayMask { tiles, full_proxy, opacity } => {
                let mut top = tiles.as_ref().map_or_else(Vec::new, |t| t.to_stage_quads(doc_w, doc_h, *opacity));
                if let Some(h) = full_proxy {
                    top.push(StageLayerQuad { handle: h.clone(), rect_uv: [0.0, 0.0, 1.0, 1.0], opacity: *opacity });
                }
                CanvasRenderFrame {
                    overview: None,
                    move_quads: Vec::new(),
                    above_quads: Vec::new(),
                    transform_quad: None,
                    top_overlay_quads: top,
                }
            }
        }
    }
}
