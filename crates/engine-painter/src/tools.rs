//! Painter tool definitions, workspace presets, screen modes, and undoable UI workspace state (`L2`).

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::color_picker::ModelValues;
use photon_painter_engine_ui::{IconId, Rgba8};
use serde::{Deserialize, Serialize};

use crate::doc::LayerKind;
use crate::float_selection::{ActiveSelectionMove, FloatingSelection};
use crate::geom::PixelRect;
use crate::gradient::{AlphaStop, GradientKind, GradientMethod, GradientPreset, GradientStop, GradientToolMode};
use crate::gradient_presets::{GradientPresetDef, default_gradient_presets};
use crate::inline_text::ActiveInlineTextSession;
use crate::mask::{ActiveLayerMaskStroke, LayerMask};
use crate::paint::{ActiveStrokeSession, BrushBlendMode, BrushTipShape};
use crate::quick_mask::ActiveMaskStroke;
use crate::shapes::{ShapeKind, VectorKnot, VectorLayerData};
use crate::surface::TiledSurface;
use crate::text::TextAlign;
use crate::transform::ActiveTransformSession;
use crate::vector::PathOp;

/// Canonical tool identifiers matching PhotoCraft's `TOOL_SECTIONS` grouping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PainterTool {
    Move,
    MarqueeRect,
    Lasso,
    QuickSelect,
    SelectionBrush,
    Crop,
    Eyedropper,
    SpotHealing,
    #[default]
    Brush,
    VectorBrush,
    Eraser,
    FillBucket,
    OutlineFill,
    Gradient,
    CloneStamp,
    Blur,
    Dodge,
    Pen,
    CurvaturePen,
    Width,
    AddAnchor,
    DeleteAnchor,
    ConvertPoint,
    Type,
    PathSelect,
    DirectSelect,
    Blend,
    Shape,
    Hand,
    RotateView,
    Zoom,
}

impl PainterTool {
    pub const ALL: &'static [Self] = &[
        Self::Move,
        Self::MarqueeRect,
        Self::Lasso,
        Self::QuickSelect,
        Self::SelectionBrush,
        Self::Crop,
        Self::Eyedropper,
        Self::SpotHealing,
        Self::Brush,
        Self::VectorBrush,
        Self::Eraser,
        Self::FillBucket,
        Self::OutlineFill,
        Self::Gradient,
        Self::CloneStamp,
        Self::Blur,
        Self::Dodge,
        Self::Pen,
        Self::CurvaturePen,
        Self::Width,
        Self::AddAnchor,
        Self::DeleteAnchor,
        Self::ConvertPoint,
        Self::Type,
        Self::PathSelect,
        Self::DirectSelect,
        Self::Blend,
        Self::Shape,
        Self::Hand,
        Self::RotateView,
        Self::Zoom,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::MarqueeRect => "marquee_rect",
            Self::Lasso => "lasso",
            Self::QuickSelect => "quick_select",
            Self::SelectionBrush => "selection_brush",
            Self::Crop => "crop",
            Self::Eyedropper => "eyedropper",
            Self::SpotHealing => "spot_healing",
            Self::Brush => "brush",
            Self::VectorBrush => "vector_brush",
            Self::Eraser => "eraser",
            Self::FillBucket => "fill_bucket",
            Self::OutlineFill => "outline_fill",
            Self::Gradient => "gradient",
            Self::CloneStamp => "clone_stamp",
            Self::Blur => "blur",
            Self::Dodge => "dodge",
            Self::Pen => "pen",
            Self::CurvaturePen => "curvature_pen",
            Self::Width => "width",
            Self::AddAnchor => "add_anchor",
            Self::DeleteAnchor => "delete_anchor",
            Self::ConvertPoint => "convert_point",
            Self::Type => "type",
            Self::PathSelect => "path_select",
            Self::DirectSelect => "direct_select",
            Self::Blend => "blend",
            Self::Shape => "shape",
            Self::Hand => "hand",
            Self::RotateView => "rotate_view",
            Self::Zoom => "zoom",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|t| t.id() == raw.trim())
    }

    pub const fn icon(self) -> IconId {
        match self {
            Self::Move => IconId::Move,
            Self::PathSelect => IconId::PathSelect,
            Self::DirectSelect => IconId::DirectSelect,
            Self::Blend => IconId::BlendTool,
            Self::MarqueeRect => IconId::Marquee,
            Self::Lasso => IconId::Lasso,
            Self::QuickSelect => IconId::QuickSelect,
            Self::SelectionBrush => IconId::SelectionBrush,
            Self::Crop => IconId::Crop,
            Self::Eyedropper => IconId::Eyedropper,
            Self::SpotHealing => IconId::Healing,
            Self::Brush => IconId::Brush,
            Self::VectorBrush => IconId::VectorBrush,
            Self::Eraser => IconId::Eraser,
            Self::FillBucket => IconId::Fill,
            Self::OutlineFill => IconId::OutlineFill,
            Self::Gradient => IconId::Gradient,
            Self::CloneStamp => IconId::CloneStamp,
            Self::Blur => IconId::Blur,
            Self::Dodge => IconId::Dodge,
            Self::Pen => IconId::Pen,
            Self::CurvaturePen => IconId::CurvaturePen,
            Self::Width => IconId::StrokeWidth,
            Self::AddAnchor => IconId::AddAnchor,
            Self::DeleteAnchor => IconId::DeleteAnchor,
            Self::ConvertPoint => IconId::ConvertPoint,
            Self::Type => IconId::Text,
            Self::Shape => IconId::Shape,
            Self::Hand => IconId::Hand,
            Self::RotateView => IconId::RotateView,
            Self::Zoom => IconId::ZoomIn,
        }
    }

    pub const fn shortcut(self) -> &'static str {
        match self {
            Self::Move => "V",
            Self::MarqueeRect => "M",
            Self::Lasso => "L",
            Self::QuickSelect => "W",
            Self::SelectionBrush => "",
            Self::Crop => "C",
            Self::Eyedropper => "I",
            Self::SpotHealing => "J",
            Self::Brush => "B",
            Self::VectorBrush => "Shift+B",
            Self::Eraser => "E",
            Self::FillBucket => "G",
            Self::OutlineFill => "",
            Self::Gradient => "Shift+G",
            Self::CloneStamp => "S",
            Self::Blur => "",
            Self::Dodge => "O",
            Self::Pen => "P",
            Self::CurvaturePen => "Shift+P",
            Self::Width => "Shift+P",
            Self::AddAnchor => "Shift+P",
            Self::DeleteAnchor => "Shift+P",
            Self::ConvertPoint => "Shift+P",
            Self::Type => "T",
            Self::PathSelect => "A",
            Self::DirectSelect => "Shift+A",
            Self::Blend => "Shift+A",
            Self::Shape => "U",
            Self::Hand => "H",
            Self::RotateView => "R",
            Self::Zoom => "Z",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Move => "painter.tool.move",
            Self::MarqueeRect => "painter.tool.marquee",
            Self::Lasso => "painter.tool.lasso",
            Self::QuickSelect => "painter.tool.quick_select",
            Self::SelectionBrush => "painter.tool.selection_brush",
            Self::Crop => "painter.tool.crop",
            Self::Eyedropper => "painter.tool.eyedropper",
            Self::SpotHealing => "painter.tool.spot_healing",
            Self::Brush => "painter.tool.brush",
            Self::VectorBrush => "painter.tool.vector_brush",
            Self::Eraser => "painter.tool.eraser",
            Self::FillBucket => "painter.tool.fill",
            Self::OutlineFill => "painter.tool.outline_fill",
            Self::Gradient => "painter.tool.gradient",
            Self::CloneStamp => "painter.tool.clone",
            Self::Blur => "painter.tool.blur",
            Self::Dodge => "painter.tool.dodge",
            Self::Pen => "painter.tool.pen",
            Self::CurvaturePen => "painter.tool.curvature_pen",
            Self::Width => "painter.tool.width",
            Self::AddAnchor => "painter.tool.add_anchor",
            Self::DeleteAnchor => "painter.tool.delete_anchor",
            Self::ConvertPoint => "painter.tool.convert_point",
            Self::Type => "painter.tool.type",
            Self::PathSelect => "painter.tool.path_select",
            Self::DirectSelect => "painter.tool.direct_select",
            Self::Blend => "painter.tool.blend",
            Self::Shape => "painter.tool.shape",
            Self::Hand => "painter.tool.hand",
            Self::RotateView => "painter.tool.rotate",
            Self::Zoom => "painter.tool.zoom",
        }
    }
}

/// PhotoCraft tool-rail divider grouping (`TOOL_SECTIONS` parity, used by Photoshop/Hybrid schemes).
pub const TOOL_SECTIONS: &[&[PainterTool]] = &[
    &[PainterTool::Move],
    &[
        PainterTool::MarqueeRect,
        PainterTool::Lasso,
        PainterTool::QuickSelect,
        PainterTool::Crop,
        PainterTool::Eyedropper,
    ],
    &[
        PainterTool::SpotHealing,
        PainterTool::Brush,
        PainterTool::Eraser,
        PainterTool::FillBucket,
        PainterTool::Gradient,
        PainterTool::CloneStamp,
        PainterTool::Blur,
        PainterTool::Dodge,
    ],
    &[PainterTool::Pen, PainterTool::Type, PainterTool::PathSelect, PainterTool::Shape],
    &[PainterTool::Hand, PainterTool::RotateView, PainterTool::Zoom],
];

/// Painting-first tool-rail grouping for `CanvasControlScheme::Krita`: Brush/Eraser/Fill/Color
/// at the top, Move/Transform/Crop next, then Selections, Vector/Type, Retouch, and View.
pub const TOOL_SECTIONS_KRITA: &[&[PainterTool]] = &[
    &[
        PainterTool::Brush,
        PainterTool::Eraser,
        PainterTool::FillBucket,
        PainterTool::Gradient,
        PainterTool::Eyedropper,
        PainterTool::Blur,
    ],
    &[PainterTool::Move, PainterTool::Crop],
    &[PainterTool::MarqueeRect, PainterTool::Lasso, PainterTool::QuickSelect],
    &[PainterTool::Pen, PainterTool::Type, PainterTool::PathSelect, PainterTool::Shape],
    &[PainterTool::SpotHealing, PainterTool::CloneStamp, PainterTool::Dodge],
    &[PainterTool::Hand, PainterTool::RotateView, PainterTool::Zoom],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarqueeStyle {
    #[default]
    Normal,
    FixedRatio,
    FixedSize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WandToolMode {
    #[default]
    QuickSelect,
    MagicWand,
    ObjectSelection,
}

/// Output mode for the Outline Fill tool (`painter.tool.outlineFill`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutlineFillMode {
    #[default]
    Fill,
    Stroke,
    Enclose,
    FillAndStroke,
}

impl OutlineFillMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Stroke => "stroke",
            Self::Enclose => "enclose",
            Self::FillAndStroke => "fill_and_stroke",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fill" => Some(Self::Fill),
            "stroke" => Some(Self::Stroke),
            "enclose" => Some(Self::Enclose),
            "fill_and_stroke" | "both" => Some(Self::FillAndStroke),
            _ => None,
        }
    }
}

/// Sub-tool mode for the Marquee selection slot (`M`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarqueeMode {
    #[default]
    Rect,
    Ellipse,
}

impl MarqueeMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Rect => "rect",
            Self::Ellipse => "ellipse",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "rect" => Some(Self::Rect),
            "ellipse" => Some(Self::Ellipse),
            _ => None,
        }
    }

    pub const fn icon(self) -> IconId {
        match self {
            Self::Rect => IconId::Marquee,
            Self::Ellipse => IconId::MarqueeEllipse,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Rect => "painter.tool.marquee",
            Self::Ellipse => "painter.tool.marquee_ellipse",
        }
    }
}

/// Sub-tool mode for the Lasso selection slot (`L`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LassoMode {
    #[default]
    Freehand,
    Polygonal,
    Magnetic,
}

impl LassoMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Freehand => "freehand",
            Self::Polygonal => "polygonal",
            Self::Magnetic => "magnetic",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim() {
            "freehand" => Some(Self::Freehand),
            "polygonal" => Some(Self::Polygonal),
            "magnetic" => Some(Self::Magnetic),
            _ => None,
        }
    }

    pub const fn icon(self) -> IconId {
        match self {
            Self::Freehand => IconId::Lasso,
            Self::Polygonal => IconId::LassoPoly,
            Self::Magnetic => IconId::LassoMagnetic,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Freehand => "painter.tool.lasso",
            Self::Polygonal => "painter.tool.lasso_poly",
            Self::Magnetic => "painter.tool.lasso_magnetic",
        }
    }
}

/// Workspace dock arrangement presets (`Window -> Workspace` parity).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspacePreset {
    #[default]
    Essentials,
    Painting,
    Photography,
    GraphicAndWeb,
    PixelArt,
}

impl WorkspacePreset {
    pub const ALL: &'static [Self] =
        &[Self::Essentials, Self::Painting, Self::Photography, Self::GraphicAndWeb, Self::PixelArt];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Essentials => "essentials",
            Self::Painting => "painting",
            Self::Photography => "photography",
            Self::GraphicAndWeb => "graphic_and_web",
            Self::PixelArt => "pixel_art",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|w| w.id() == raw.trim())
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Essentials => "Essentials",
            Self::Painting => "Painting",
            Self::Photography => "Photography",
            Self::GraphicAndWeb => "Graphic and Web",
            Self::PixelArt => "Pixel Art",
        }
    }
}

/// Layout mode for the right inspector sidebar (`Docked` inline vs `Floating` non-reflowing overlay).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RightSidebarMode {
    #[default]
    Docked,
    Floating,
}

impl RightSidebarMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Docked => "docked",
            Self::Floating => "floating",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "docked" => Some(Self::Docked),
            "floating" => Some(Self::Floating),
            _ => None,
        }
    }
}

/// Window screen mode cycling via ToolRail footer (`Standard -> Menu FullScreen -> FullScreen`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenMode {
    #[default]
    Standard,
    FullScreenWithMenu,
    FullScreen,
}

impl ScreenMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Standard => Self::FullScreenWithMenu,
            Self::FullScreenWithMenu => Self::FullScreen,
            Self::FullScreen => Self::Standard,
        }
    }
}

/// Single curated or user-saved palette entry in Studio Swatches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwatchColor {
    pub name: String,
    pub color: Rgba8,
}

/// Curated 24-swatch starter palette shared by Studio panels.
pub fn default_studio_swatches() -> Vec<SwatchColor> {
    [
        ("Black", (0, 0, 0)),
        ("Charcoal", (44, 46, 54)),
        ("Gray 50%", (128, 128, 128)),
        ("Silver", (196, 200, 208)),
        ("White", (255, 255, 255)),
        ("Crimson", (214, 40, 40)),
        ("Coral", (242, 92, 84)),
        ("Orange", (247, 127, 0)),
        ("Amber", (252, 191, 73)),
        ("Lemon", (255, 230, 80)),
        ("Lime", (138, 201, 38)),
        ("Emerald", (42, 157, 143)),
        ("Teal", (0, 180, 216)),
        ("Sky Blue", (72, 202, 228)),
        ("Cobalt", (36, 114, 232)),
        ("Indigo", (67, 56, 202)),
        ("Violet", (131, 56, 236)),
        ("Magenta", (224, 64, 150)),
        ("Rose", (255, 135, 171)),
        ("Peach", (255, 196, 155)),
        ("Tan", (212, 163, 115)),
        ("Umber", (127, 79, 36)),
        ("Forest", (45, 106, 79)),
        ("Navy", (29, 53, 87)),
    ]
    .into_iter()
    .map(|(name, (r, g, b))| SwatchColor { name: name.to_string(), color: Rgba8::rgb(r, g, b) })
    .collect()
}

/// In-memory RGBA8 raster clipboard payload retained across open documents.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipboardBuffer {
    pub width: u32,
    pub height: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub rgba: Arc<Vec<u8>>,
    /// Deterministic FNV-1a 64-bit hash of `(width, height, rgba)` used to detect internal roundtrips.
    pub content_hash: u64,
    /// `true` when imported from the OS system clipboard rather than copied inside `photon-cz`.
    pub from_system: bool,
}

impl ClipboardBuffer {
    /// Constructs a new straight-RGBA8 clipboard buffer and computes its content hash.
    #[must_use]
    pub fn new(width: u32, height: u32, offset_x: i32, offset_y: i32, rgba: Vec<u8>, from_system: bool) -> Self {
        let content_hash = hash_rgba8_payload(width, height, &rgba);
        Self { width, height, offset_x, offset_y, rgba: Arc::new(rgba), content_hash, from_system }
    }
}

/// Computes a fast deterministic 64-bit FNV-1a hash of `(width, height, rgba)` for clipboard identity checks.
#[must_use]
pub fn hash_rgba8_payload(width: u32, height: u32, rgba: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in width.to_le_bytes().into_iter().chain(height.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    for &byte in rgba {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Auto-Select target mode for the Move tool (`Layer` vs `Group`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveAutoTarget {
    #[default]
    Layer,
    Group,
}

impl MoveAutoTarget {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Layer => "layer",
            Self::Group => "group",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "layer" => Some(Self::Layer),
            "group" => Some(Self::Group),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MoveLayerBase {
    pub id: u64,
    pub duplicated_from: Option<u64>,
    pub kind: LayerKind,
    pub mask: Option<LayerMask>,
    pub mask_only: bool,
}

/// Live in-progress layer drag state committed as one atomic Undo step on release.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveMoveSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub layers: Vec<MoveLayerBase>,
    pub original_selection: Vec<u64>,
    pub original_edit_target: crate::mask::LayerEditTarget,
    pub start_bbox: Option<PixelRect>,
    pub start_revision: u64,
    pub start_dirty: bool,
    pub last_bounds: Option<PixelRect>,
    pub total_dx: f64,
    pub total_dy: f64,
    pub last_ix: i32,
    pub last_iy: i32,
    pub last_eff_dx: f64,
    pub last_eff_dy: f64,
    pub deferred: bool,
}

/// Existing vector subpath that a resumed Pen session should replace on commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PenResumeTarget {
    pub layer_id: u64,
    pub subpath_idx: usize,
}

/// Live in-progress Pen anchor knots (`Pen` / `CurvaturePen` tools) before committing to `LayerKind::Vector`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActivePenSession {
    pub doc_id: u64,
    pub knots: Vec<VectorKnot>,
    /// Set when the session continues an existing open path; commit replaces that subpath in place.
    pub resume: Option<PenResumeTarget>,
}

/// Kind of active modal adjustment/filter preview session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveFilterOp {
    BrightnessContrast,
    Levels,
    Curves,
    HueSaturation,
    Vibrance,
    Exposure,
    ColorBalance,
    Posterize,
    Threshold,
    BlackAndWhite,
    PhotoFilter,
    GradientMap,
    ChannelMixer,
    ShadowsHighlights,
    GaussianBlur,
    BoxBlur,
    MotionBlur,
    RadialBlur,
    SurfaceBlur,
    Sharpen,
    HighPass,
    AddNoise,
    Median,
    Minimum,
    Maximum,
    Offset,
}

impl ActiveFilterOp {
    pub const fn key(self) -> &'static str {
        match self {
            Self::BrightnessContrast => "brightness_contrast",
            Self::Levels => "levels",
            Self::Curves => "curves",
            Self::HueSaturation => "hue_saturation",
            Self::Vibrance => "vibrance",
            Self::Exposure => "exposure",
            Self::ColorBalance => "color_balance",
            Self::Posterize => "posterize",
            Self::Threshold => "threshold",
            Self::BlackAndWhite => "black_and_white",
            Self::PhotoFilter => "photo_filter",
            Self::GradientMap => "gradient_map",
            Self::ChannelMixer => "channel_mixer",
            Self::ShadowsHighlights => "shadows_highlights",
            Self::GaussianBlur => "gaussian_blur",
            Self::BoxBlur => "box_blur",
            Self::MotionBlur => "motion_blur",
            Self::RadialBlur => "radial_blur",
            Self::SurfaceBlur => "surface_blur",
            Self::Sharpen => "sharpen",
            Self::HighPass => "high_pass",
            Self::AddNoise => "add_noise",
            Self::Median => "median",
            Self::Minimum => "minimum",
            Self::Maximum => "maximum",
            Self::Offset => "offset",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        match raw {
            "brightness_contrast" => Some(Self::BrightnessContrast),
            "levels" => Some(Self::Levels),
            "curves" => Some(Self::Curves),
            "hue_saturation" => Some(Self::HueSaturation),
            "vibrance" => Some(Self::Vibrance),
            "exposure" => Some(Self::Exposure),
            "color_balance" => Some(Self::ColorBalance),
            "posterize" => Some(Self::Posterize),
            "threshold" => Some(Self::Threshold),
            "black_and_white" => Some(Self::BlackAndWhite),
            "photo_filter" => Some(Self::PhotoFilter),
            "gradient_map" => Some(Self::GradientMap),
            "channel_mixer" => Some(Self::ChannelMixer),
            "shadows_highlights" => Some(Self::ShadowsHighlights),
            "gaussian_blur" => Some(Self::GaussianBlur),
            "box_blur" => Some(Self::BoxBlur),
            "motion_blur" => Some(Self::MotionBlur),
            "radial_blur" => Some(Self::RadialBlur),
            "surface_blur" => Some(Self::SurfaceBlur),
            "sharpen" => Some(Self::Sharpen),
            "high_pass" => Some(Self::HighPass),
            "add_noise" => Some(Self::AddNoise),
            "median" => Some(Self::Median),
            "minimum" => Some(Self::Minimum),
            "maximum" => Some(Self::Maximum),
            "offset" => Some(Self::Offset),
            _ => None,
        }
    }

    pub const fn is_repeatable_filter(self) -> bool {
        matches!(
            self,
            Self::GaussianBlur
                | Self::BoxBlur
                | Self::MotionBlur
                | Self::RadialBlur
                | Self::SurfaceBlur
                | Self::Sharpen
                | Self::HighPass
                | Self::AddNoise
                | Self::Median
                | Self::Minimum
                | Self::Maximum
                | Self::Offset
        )
    }
}

/// Named brush preset stored in the `Brushes` panel (`L2`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushPreset {
    pub id: String,
    pub name: String,
    pub size: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub flow: f32,
    pub spacing: f32,
    #[serde(default)]
    pub tip_shape: BrushTipShape,
    #[serde(default)]
    pub blend_mode: BrushBlendMode,
    #[serde(default)]
    pub angle_deg: f32,
    #[serde(default = "default_brush_roundness")]
    pub roundness: f32,
    #[serde(default)]
    pub smoothing: f32,
    #[serde(default = "default_true")]
    pub catch_up: bool,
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
    #[serde(default)]
    pub taper_start: f32,
    #[serde(default)]
    pub taper_end: f32,
    #[serde(default = "default_taper_tip_size")]
    pub taper_tip_size: f32,
    #[serde(default)]
    pub taper_opacity: bool,
    #[serde(default)]
    pub smudge_length: f32,
    #[serde(default)]
    pub material: crate::brush_material::Material,
    #[serde(default = "default_smudge_color_rate")]
    pub smudge_color_rate: f32,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub builtin: bool,
}

fn default_taper_tip_size() -> f32 {
    crate::taper::DEFAULT_TIP_SIZE
}

fn default_stabilizer_distance() -> f32 {
    crate::stabilizer::DEFAULT_STABILIZER_DISTANCE
}

fn default_stabilizer_delay() -> f32 {
    crate::stabilizer::DEFAULT_STABILIZER_DELAY
}

fn default_pressure_gamma() -> f32 {
    1.0
}

fn default_smudge_color_rate() -> f32 {
    50.0
}

impl BrushPreset {
    /// Applies this preset's parameters onto `ws` (optionally preserving `ws.brush_size`).
    pub fn apply_to_state(&self, ws: &mut PainterState, keep_size: bool) {
        if !keep_size {
            ws.brush_size = self.size;
        }
        ws.brush_hardness = self.hardness;
        ws.brush_opacity = self.opacity;
        ws.brush_flow = self.flow;
        ws.brush_spacing = self.spacing;
        ws.brush_tip_shape = self.tip_shape;
        ws.brush_blend_mode = self.blend_mode;
        ws.brush_angle_deg = self.angle_deg;
        ws.brush_roundness = self.roundness;
        ws.brush_smoothing = self.smoothing;
        ws.brush_catch_up = self.catch_up;
        ws.brush_scatter = self.scatter;
        ws.brush_scatter_count = self.scatter_count.clamp(1, 16);
        ws.brush_size_jitter = self.size_jitter;
        ws.brush_opacity_jitter = self.opacity_jitter;
        ws.brush_angle_jitter = self.angle_jitter;
        ws.brush_roundness_jitter = self.roundness_jitter;
        ws.brush_follow_direction = self.follow_direction;
        ws.brush_hue_jitter = self.hue_jitter;
        ws.brush_fg_bg_jitter = self.fg_bg_jitter;
        ws.brush_taper_start = self.taper_start;
        ws.brush_taper_end = self.taper_end;
        ws.brush_taper_tip_size = self.taper_tip_size;
        ws.brush_taper_opacity = self.taper_opacity;
        ws.brush_smudge_length = self.smudge_length;
        ws.material = self.material.clone();
        ws.brush_smudge_color_rate = self.smudge_color_rate;
        ws.workflow.visit(&self.id);
        ws.active_brush_preset_id = Some(self.id.clone());
    }

    /// Captures the current brush settings into a preset (`Brushes` panel Save/Undo parity).
    pub fn capture_from_state(id: &str, name: &str, builtin: bool, ws: &PainterState) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            size: ws.brush_size,
            hardness: ws.brush_hardness,
            opacity: ws.brush_opacity,
            flow: ws.brush_flow,
            spacing: ws.brush_spacing,
            tip_shape: ws.brush_tip_shape,
            blend_mode: ws.brush_blend_mode,
            angle_deg: ws.brush_angle_deg,
            roundness: ws.brush_roundness,
            smoothing: ws.brush_smoothing,
            catch_up: ws.brush_catch_up,
            scatter: ws.brush_scatter,
            scatter_count: ws.brush_scatter_count,
            size_jitter: ws.brush_size_jitter,
            opacity_jitter: ws.brush_opacity_jitter,
            angle_jitter: ws.brush_angle_jitter,
            roundness_jitter: ws.brush_roundness_jitter,
            follow_direction: ws.brush_follow_direction,
            hue_jitter: ws.brush_hue_jitter,
            fg_bg_jitter: ws.brush_fg_bg_jitter,
            taper_start: ws.brush_taper_start,
            taper_end: ws.brush_taper_end,
            taper_tip_size: ws.brush_taper_tip_size,
            taper_opacity: ws.brush_taper_opacity,
            smudge_length: ws.brush_smudge_length,
            material: ws.material.clone(),
            smudge_color_rate: ws.brush_smudge_color_rate,
            tags: if ws.brush_smudge_length > 0.0 {
                vec!["smudge".to_string(), "paint".to_string()]
            } else {
                vec!["paint".to_string()]
            },
            builtin,
        }
    }
}

/// Curated 11-brush starter presets matching Studio `Brushes` panel (`5%` spacing for hard-round presets).
pub fn default_brush_presets() -> Vec<BrushPreset> {
    let specs = [
        ("hard_round", "Hard Round", 24.0, 95.0, 100.0, 100.0, 0.05, BrushTipShape::Round, 0.0, 1.0, 15.0, 0.0),
        ("soft_round", "Soft Round", 40.0, 20.0, 100.0, 85.0, 0.08, BrushTipShape::Round, 0.0, 1.0, 15.0, 0.0),
        ("hard_pressure", "Hard Pressure", 16.0, 100.0, 100.0, 100.0, 0.05, BrushTipShape::Round, 0.0, 1.0, 10.0, 0.0),
        ("soft_airbrush", "Soft Airbrush", 72.0, 0.0, 60.0, 35.0, 0.08, BrushTipShape::Round, 0.0, 1.0, 20.0, 0.0),
        ("fine_ink", "Fine Ink Pen", 4.0, 100.0, 100.0, 100.0, 0.05, BrushTipShape::Round, 0.0, 1.0, 45.0, 0.0),
        ("marker_chisel", "Marker Chisel", 30.0, 90.0, 85.0, 95.0, 0.06, BrushTipShape::Square, -35.0, 0.4, 30.0, 0.0),
        ("sketch_pencil", "Sketch Pencil", 6.0, 75.0, 80.0, 75.0, 0.10, BrushTipShape::Chalk, -20.0, 0.85, 10.0, 0.0),
        ("charcoal", "Charcoal", 28.0, 50.0, 80.0, 70.0, 0.14, BrushTipShape::Chalk, -15.0, 0.75, 10.0, 8.0),
        ("wash_blend", "Wash Blend", 56.0, 10.0, 45.0, 40.0, 0.10, BrushTipShape::Round, 0.0, 1.0, 20.0, 0.0),
        (
            "detail_stipple",
            "Detail Stipple",
            10.0,
            85.0,
            90.0,
            80.0,
            0.45,
            BrushTipShape::SoftStar,
            0.0,
            1.0,
            0.0,
            35.0,
        ),
    ];
    let mut presets: Vec<BrushPreset> = specs
        .into_iter()
        .map(
            |(
                id,
                name,
                size,
                hardness,
                opacity,
                flow,
                spacing,
                tip_shape,
                angle_deg,
                roundness,
                smoothing,
                scatter,
            )| {
                BrushPreset {
                    id: id.to_string(),
                    name: name.to_string(),
                    size,
                    hardness,
                    opacity,
                    flow,
                    spacing,
                    tip_shape,
                    blend_mode: BrushBlendMode::Normal,
                    angle_deg,
                    roundness,
                    smoothing,
                    catch_up: true,
                    scatter,
                    scatter_count: 1,
                    size_jitter: 0.0,
                    opacity_jitter: 0.0,
                    angle_jitter: 0.0,
                    roundness_jitter: 0.0,
                    follow_direction: false,
                    hue_jitter: 0.0,
                    fg_bg_jitter: 0.0,
                    taper_start: 0.0,
                    taper_end: 0.0,
                    taper_tip_size: crate::taper::DEFAULT_TIP_SIZE,
                    taper_opacity: false,
                    smudge_length: 0.0,
                    material: Default::default(),
                    smudge_color_rate: 50.0,
                    tags: default_tags_for_preset(id),
                    builtin: true,
                }
            },
        )
        .collect();

    // Ready-to-use 2-ended taper brush so tapered strokes are testable immediately.
    presets.push(BrushPreset {
        id: "tapered_ink".to_string(),
        name: "Tapered Ink".to_string(),
        size: 18.0,
        hardness: 100.0,
        opacity: 100.0,
        flow: 100.0,
        spacing: 0.04,
        tip_shape: BrushTipShape::Round,
        blend_mode: BrushBlendMode::Normal,
        angle_deg: 0.0,
        roundness: 1.0,
        smoothing: 0.0,
        catch_up: true,
        scatter: 0.0,
        scatter_count: 1,
        size_jitter: 0.0,
        opacity_jitter: 0.0,
        angle_jitter: 0.0,
        roundness_jitter: 0.0,
        follow_direction: false,
        hue_jitter: 0.0,
        fg_bg_jitter: 0.0,
        taper_start: 36.0,
        taper_end: 48.0,
        taper_tip_size: crate::taper::DEFAULT_TIP_SIZE,
        taper_opacity: false,
        smudge_length: 0.0,
        material: Default::default(),
        smudge_color_rate: 50.0,
        tags: vec!["ink".to_string(), "sketch".to_string()],
        builtin: true,
    });
    presets.push(BrushPreset {
        id: "wet_oil_smudge".to_string(),
        name: "Wet Oil Smudge".to_string(),
        size: 36.0,
        hardness: 45.0,
        opacity: 95.0,
        flow: 75.0,
        spacing: 0.08,
        tip_shape: BrushTipShape::Round,
        blend_mode: BrushBlendMode::Normal,
        angle_deg: 0.0,
        roundness: 1.0,
        smoothing: 15.0,
        catch_up: true,
        scatter: 0.0,
        scatter_count: 1,
        size_jitter: 0.0,
        opacity_jitter: 0.0,
        angle_jitter: 0.0,
        roundness_jitter: 0.0,
        follow_direction: false,
        hue_jitter: 0.0,
        fg_bg_jitter: 0.0,
        taper_start: 0.0,
        taper_end: 0.0,
        taper_tip_size: crate::taper::DEFAULT_TIP_SIZE,
        taper_opacity: false,
        smudge_length: 72.0,
        material: Default::default(),
        smudge_color_rate: 45.0,
        tags: vec!["smudge".to_string(), "paint".to_string()],
        builtin: true,
    });
    presets.push(BrushPreset {
        id: "soft_blender".to_string(),
        name: "Soft Blender".to_string(),
        size: 48.0,
        hardness: 20.0,
        opacity: 85.0,
        flow: 65.0,
        spacing: 0.08,
        tip_shape: BrushTipShape::Round,
        blend_mode: BrushBlendMode::Normal,
        angle_deg: 0.0,
        roundness: 1.0,
        smoothing: 20.0,
        catch_up: true,
        scatter: 0.0,
        scatter_count: 1,
        size_jitter: 0.0,
        opacity_jitter: 0.0,
        angle_jitter: 0.0,
        roundness_jitter: 0.0,
        follow_direction: false,
        hue_jitter: 0.0,
        fg_bg_jitter: 0.0,
        taper_start: 0.0,
        taper_end: 0.0,
        taper_tip_size: crate::taper::DEFAULT_TIP_SIZE,
        taper_opacity: false,
        smudge_length: 85.0,
        material: Default::default(),
        smudge_color_rate: 0.0,
        tags: vec!["smudge".to_string()],
        builtin: true,
    });
    // Sparser-dab watercolour starter presets (fast painting with subtle texture/scatter).
    let wc_specs = [
        ("watercolor_wash", "Watercolor Wash", 96.0, 12.0, 50.0, 38.0, 0.14, BrushTipShape::Round, 4.0, 0.08, 0.12),
        ("watercolor_detail", "Watercolor Detail", 18.0, 40.0, 75.0, 65.0, 0.08, BrushTipShape::Round, 2.0, 0.06, 0.10),
        ("watercolor_salt", "Watercolor Salt", 52.0, 65.0, 45.0, 50.0, 0.30, BrushTipShape::SoftStar, 45.0, 0.35, 0.40),
    ];
    for (id, name, size, hardness, opacity, flow, spacing, tip_shape, scatter, size_jitter, opacity_jitter) in wc_specs
    {
        presets.push(BrushPreset {
            id: id.to_string(),
            name: name.to_string(),
            size,
            hardness,
            opacity,
            flow,
            spacing,
            tip_shape,
            blend_mode: BrushBlendMode::Normal,
            angle_deg: 0.0,
            roundness: 0.92,
            smoothing: 18.0,
            catch_up: true,
            scatter,
            scatter_count: 1,
            size_jitter,
            opacity_jitter,
            angle_jitter: 1.0,
            roundness_jitter: 0.08,
            follow_direction: false,
            hue_jitter: 0.0,
            fg_bg_jitter: 0.0,
            taper_start: 0.0,
            taper_end: 0.0,
            taper_tip_size: crate::taper::DEFAULT_TIP_SIZE,
            taper_opacity: false,
            smudge_length: 0.0,
            material: Default::default(),
            smudge_color_rate: 50.0,
            tags: vec!["watercolor".to_string(), "wet".to_string(), "paint".to_string()],
            builtin: true,
        });
    }
    presets
}

fn default_tags_for_preset(id: &str) -> Vec<String> {
    let tags: &[&str] = match id {
        "hard_round" | "hard_round_pressure" | "soft_round" => &["paint", "eraser"],
        "soft_airbrush" | "marker_chisel" | "chalk_texture" | "charcoal" => &["paint"],
        "fine_ink" | "ink_pen" | "tapered_ink" => &["ink"],
        "sketch_pencil" | "pencil" => &["sketch"],
        _ => &["paint"],
    };
    tags.iter().map(|s| (*s).to_string()).collect()
}

/// Which control handle of a [`crate::shapes::VectorKnot`] is currently targeted by Direct Selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathHandleKind {
    Anchor,
    InCtrl,
    OutCtrl,
    /// Alt+Drag on an anchor: split its handles along the drag direction and make it smooth.
    Convert,
}

/// Active selected vector anchor point in a [`crate::shapes::VectorLayerData`] layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedPathNode {
    pub layer_id: u64,
    pub subpath_idx: usize,
    pub knot_idx: usize,
}

/// Live in-progress anchor or Bézier handle drag state committed as 1 atomic Undo step on release.
/// Interactive sub-mode for the `PathSelect` (`A`) tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathEditSubMode {
    #[default]
    Select,
    AddNode,
    DeleteNode,
}

impl PathEditSubMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::AddNode => "add_node",
            Self::DeleteNode => "delete_node",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "select" => Some(Self::Select),
            "add_node" | "add" => Some(Self::AddNode),
            "delete_node" | "delete" | "remove" => Some(Self::DeleteNode),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivePathEditSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub start_data: VectorLayerData,
    pub subpath_idx: usize,
    pub knot_idx: usize,
    pub handle: PathHandleKind,
    pub start_pos: [f64; 2],
    pub break_smooth: bool,
}

/// Live segment-bend drag state committed as 1 atomic Undo step on pointer release.
#[derive(Clone, Debug, PartialEq)]
pub struct ActivePathBendSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub start_data: VectorLayerData,
    pub subpath_idx: usize,
    pub segment_idx: usize,
    pub t: f64,
    pub start_pos: [f64; 2],
}

/// Live multi-anchor drag state committed as 1 atomic Undo step on pointer release.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveMultiNodeEditSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub start_data: VectorLayerData,
    pub nodes: Vec<SelectedPathNode>,
    pub start_pos: [f64; 2],
}

/// Precomputed downscaled proxy input cached once when a live filter modal opens (`0` full-res scans per slider tick).
#[derive(Clone, Debug, PartialEq)]
pub struct CachedFilterProxy {
    pub region: PixelRect,
    pub scale: u32,
    pub proxy_size: crate::geom::PixelSize,
    pub proxy_in: Arc<TiledSurface>,
}

/// Snapshot of pre-filter layer pixels enabling instant live preview and clean Cancel rollback.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveFilterSession {
    pub op: ActiveFilterOp,
    pub doc_id: u64,
    pub layer_id: u64,
    pub base_surface: Arc<TiledSurface>,
    pub proxy_cache: Option<CachedFilterProxy>,
}

/// Undoable workspace & tool settings state owned by `Session::painter()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PainterState {
    pub active_tool: PainterTool,
    pub tool_rail_two_columns: bool,
    pub show_tool_rail: bool,
    pub show_options_bar: bool,
    pub show_right_sidebar: bool,
    #[serde(default)]
    pub canvas_only: bool,
    #[serde(skip)]
    pub popup_palette_open: bool,
    #[serde(default)]
    pub favorite_brush_ids: Vec<String>,
    #[serde(default)]
    pub brush_tag_filter: Option<String>,
    pub splash_visible: bool,
    pub brush_size: f32,
    pub brush_opacity: f32,
    pub brush_flow: f32,
    pub brush_hardness: f32,
    pub brush_spacing: f32,
    #[serde(default)]
    pub brush_tip_shape: BrushTipShape,
    #[serde(default)]
    pub brush_blend_mode: BrushBlendMode,
    #[serde(default)]
    pub brush_stabilizer_mode: crate::stabilizer::StabilizerMode,
    #[serde(default)]
    pub brush_smoothing: f32,
    #[serde(default = "default_stabilizer_distance")]
    pub brush_stabilizer_distance: f32,
    #[serde(default = "default_stabilizer_delay")]
    pub brush_stabilizer_delay: f32,
    #[serde(default = "default_true")]
    pub brush_catch_up: bool,
    #[serde(default)]
    pub brush_angle_deg: f32,
    #[serde(default = "default_brush_roundness")]
    pub brush_roundness: f32,
    #[serde(default)]
    pub brush_scatter: f32,
    #[serde(default = "default_scatter_count")]
    pub brush_scatter_count: u8,
    #[serde(default)]
    pub brush_size_jitter: f32,
    #[serde(default)]
    pub brush_opacity_jitter: f32,
    #[serde(default)]
    pub brush_angle_jitter: f32,
    #[serde(default)]
    pub brush_roundness_jitter: f32,
    #[serde(default)]
    pub brush_follow_direction: bool,
    #[serde(default)]
    pub brush_hue_jitter: f32,
    #[serde(default)]
    pub brush_fg_bg_jitter: f32,
    #[serde(default)]
    pub brush_taper_start: f32,
    #[serde(default)]
    pub brush_taper_end: f32,
    #[serde(default = "default_taper_tip_size")]
    pub brush_taper_tip_size: f32,
    #[serde(default)]
    pub brush_taper_opacity: bool,
    #[serde(default = "default_true")]
    pub brush_taper_enabled: bool,
    #[serde(default = "default_true")]
    pub brush_shape_dynamics_enabled: bool,
    #[serde(default = "default_true")]
    pub brush_scattering_enabled: bool,
    /// Krita-style eraser mode on the active `Brush` tool (erases with the current tip/dynamics).
    #[serde(default)]
    pub brush_eraser_mode: bool,
    #[serde(default = "default_true")]
    pub brush_color_dynamics_enabled: bool,
    #[serde(default = "default_true")]
    pub brush_transfer_enabled: bool,
    #[serde(default = "default_true")]
    pub brush_smoothing_enabled: bool,
    #[serde(default = "default_pressure_gamma")]
    pub brush_pressure_curve_gamma: f32,
    #[serde(default = "default_true")]
    pub brush_pressure_size: bool,
    #[serde(default)]
    pub brush_pressure_opacity: bool,
    #[serde(default = "default_true")]
    pub brush_tilt_angle: bool,
    #[serde(default)]
    pub brush_smudge_length: f32,
    #[serde(default)]
    pub material: crate::brush_material::Material,
    #[serde(default = "default_smudge_color_rate")]
    pub brush_smudge_color_rate: f32,
    pub fg_color: Rgba8,
    pub bg_color: Rgba8,
    pub picker_hue_deg: f32,
    #[serde(default)]
    pub picker_target_bg: bool,
    #[serde(default)]
    pub picker_model: Option<ModelValues>,
    #[serde(default)]
    pub picker_only_web: bool,
    #[serde(default)]
    pub recent_colors: Vec<Rgba8>,
    #[serde(default = "default_color_selector_mode")]
    pub color_selector_mode: String,
    #[serde(default = "default_gamut_mask")]
    pub gamut_mask: String,
    #[serde(skip)]
    pub color_picker_tool_restore: Option<PainterTool>,
    #[serde(skip)]
    pub color_picker_preview: Option<crate::color_picker::preview::ColorPickerPreview>,
    #[serde(default)]
    pub selection_op: crate::selection::SelectOp,
    pub selection_feather_px: f32,
    pub marquee_style: MarqueeStyle,
    pub marquee_ratio_w: f32,
    pub marquee_ratio_h: f32,
    pub marquee_fixed_w: u32,
    pub marquee_fixed_h: u32,
    pub wand_mode: WandToolMode,
    pub object_finder: bool,
    pub object_lasso: bool,
    pub object_show_all: bool,
    pub selection_brush_tint: Rgba8,
    #[serde(skip)]
    pub(crate) active_selection_brush: Option<crate::selection_brush::SelectionBrushStroke>,
    pub show_selection_edges: bool,
    pub marquee_mode: MarqueeMode,
    #[serde(default)]
    pub lasso_mode: LassoMode,
    pub magnetic_width_px: f32,
    pub magnetic_contrast: f32,
    pub magnetic_frequency: u8,
    #[serde(skip)]
    pub color_range_preview: Option<crate::ColorRangePreview>,
    #[serde(skip)]
    pub refine_preview: Option<crate::RefinePreview>,
    #[serde(skip)]
    pub(crate) magnetic_cache: Option<crate::selection_magnetic::Cache>,
    #[serde(default = "default_brush_slot_tool")]
    pub last_brush_slot_tool: PainterTool,
    #[serde(default = "default_pen_slot_tool")]
    pub last_pen_slot_tool: PainterTool,
    #[serde(default = "default_path_slot_tool")]
    pub last_path_slot_tool: PainterTool,
    pub swatches: Vec<SwatchColor>,
    pub quick_mask: bool,
    pub screen_mode: ScreenMode,
    #[serde(default)]
    pub right_sidebar_mode: RightSidebarMode,
    #[serde(default)]
    pub floating_sidebar_pinned: bool,
    pub workspace: WorkspacePreset,
    pub active_flyout: Option<String>,
    pub group_tabs: BTreeMap<String, usize>,
    pub show_rulers: bool,
    pub show_grid: bool,
    #[serde(default = "default_true")]
    pub pixel_grid: bool,
    #[serde(default)]
    pub split_view: bool,
    #[serde(default)]
    pub split_view_horizontal: bool,
    #[serde(default)]
    pub split_view_zoom: Option<f32>,
    #[serde(default)]
    pub split_view_pan: [f32; 2],
    #[serde(default)]
    pub split_view_rotation_deg: f32,
    #[serde(default)]
    pub layer_label_filter: Option<crate::doc::LayerLabelColor>,
    pub show_guides: bool,
    pub snap_enabled: bool,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub session_pending: bool,
    pub recent_files: Vec<String>,
    #[serde(default)]
    pub shape_kind: ShapeKind,
    #[serde(default = "default_shape_corner_radius")]
    pub shape_corner_radius: f32,
    #[serde(default = "default_shape_corner_radii")]
    pub shape_corner_radii: [f32; 4],
    #[serde(default = "default_true")]
    pub shape_corners_linked: bool,
    #[serde(default = "default_shape_sides")]
    pub shape_sides: u32,
    #[serde(default = "default_shape_star_inner_ratio")]
    pub shape_star_inner_ratio: f32,
    #[serde(default = "default_true")]
    pub shape_fill_enabled: bool,
    #[serde(default)]
    pub shape_stroke_enabled: bool,
    #[serde(default = "default_shape_stroke_width")]
    pub shape_stroke_width: f32,
    #[serde(default)]
    pub shape_stroke_cap: crate::stroke_style::StrokeCap,
    #[serde(default)]
    pub shape_stroke_join: crate::stroke_style::StrokeJoin,
    #[serde(default)]
    pub shape_stroke_align: crate::stroke_style::StrokeAlign,
    #[serde(default)]
    pub shape_stroke_dash: crate::stroke_style::StrokeDash,
    #[serde(default)]
    pub shape_arrowhead: crate::stroke_style::ArrowheadKind,
    #[serde(default)]
    pub shape_path_op: PathOp,
    #[serde(default)]
    pub shape_add_to_active: bool,
    #[serde(default)]
    pub path_edit_mode: PathEditSubMode,
    #[serde(default = "default_true")]
    pub path_select_all_layers: bool,
    #[serde(default = "default_true")]
    pub pen_rubber_band: bool,
    #[serde(default = "default_vector_brush_tolerance")]
    pub vector_brush_tolerance: f32,
    #[serde(default)]
    pub vector_brush_taper_start: f32,
    #[serde(default)]
    pub vector_brush_taper_end: f32,
    #[serde(default = "default_true")]
    pub vector_brush_add_to_active: bool,
    #[serde(default = "default_true")]
    pub vector_brush_quick_shape: bool,
    #[serde(default)]
    pub vector_eraser_mode: crate::vector_hybrid_ops::VectorEraserMode,
    #[serde(default = "default_type_size_pt")]
    pub type_size_pt: f32,
    #[serde(default)]
    pub type_align: TextAlign,
    #[serde(default = "default_type_line_height")]
    pub type_line_height: f32,
    #[serde(default)]
    pub type_tracking: f32,
    #[serde(default = "default_brush_presets")]
    pub brush_presets: Vec<BrushPreset>,
    #[serde(default)]
    pub workflow: crate::brush_workflow::BrushWorkflow,
    #[serde(default)]
    pub geometry: crate::raster_geometry::Geometry,
    #[serde(default)]
    pub active_brush_preset_id: Option<String>,
    #[serde(default)]
    pub gradient_kind: GradientKind,
    #[serde(default)]
    pub gradient_mode: GradientToolMode,
    #[serde(default)]
    pub gradient_preset: GradientPreset,
    #[serde(default = "default_gradient_stops")]
    pub gradient_stops: Vec<GradientStop>,
    #[serde(default = "default_gradient_alpha_stops")]
    pub gradient_alpha_stops: Vec<AlphaStop>,
    #[serde(default)]
    pub gradient_reverse: bool,
    #[serde(default = "default_gradient_opacity")]
    pub gradient_opacity: f32,
    #[serde(default = "default_true")]
    pub gradient_dither: bool,
    #[serde(default = "default_true")]
    pub gradient_transparency: bool,
    #[serde(default)]
    pub gradient_method: GradientMethod,
    #[serde(default)]
    pub gradient_blend_mode: BrushBlendMode,
    #[serde(default = "default_gradient_presets")]
    pub gradient_presets: Vec<GradientPresetDef>,
    #[serde(default)]
    pub active_gradient_preset_id: Option<String>,
    #[serde(default = "default_quick_select_tolerance")]
    pub quick_select_tolerance: u8,
    #[serde(default = "default_fill_tolerance")]
    pub fill_tolerance: u8,
    #[serde(default)]
    pub fill_grow_px: i32,
    #[serde(default)]
    pub fill_feather_px: f32,
    #[serde(default = "default_true")]
    pub fill_contiguous: bool,
    #[serde(default = "default_true")]
    pub fill_anti_alias: bool,
    #[serde(default)]
    pub fill_sample_all_layers: bool,
    #[serde(default)]
    pub outline_fill_mode: OutlineFillMode,
    #[serde(default = "default_outline_fill_stroke_width")]
    pub outline_fill_stroke_width: f32,
    #[serde(default)]
    pub outline_fill_feather: f32,
    #[serde(default = "default_true")]
    pub outline_fill_anti_alias: bool,
    #[serde(default = "default_one_u8")]
    pub eyedrop_sample_size: u8,
    #[serde(default = "default_true")]
    pub eyedrop_sample_all_layers: bool,
    #[serde(default = "default_hundred_f32")]
    pub eyedrop_blend: f32,
    #[serde(default)]
    pub color_mix_mode: crate::color_mix::ColorMixMode,
    #[serde(default = "default_crop_ratio")]
    pub crop_ratio: String,
    #[serde(default)]
    pub crop_allow_outside: bool,
    #[serde(default)]
    pub crop_width_unit: crate::crop::CropUnit,
    #[serde(default)]
    pub crop_height_unit: crate::crop::CropUnit,
    #[serde(default)]
    pub crop_lock_width: bool,
    #[serde(default)]
    pub crop_lock_height: bool,
    #[serde(default)]
    pub crop_lock_ratio: bool,
    #[serde(default)]
    pub crop_preserve_pixels: bool,
    #[serde(skip)]
    pub crop_rect: Option<[f64; 4]>,
    #[serde(skip)]
    pub crop_rect_doc_id: Option<u64>,
    #[serde(default = "default_true")]
    pub quick_select_contiguous: bool,
    #[serde(default = "default_true")]
    pub selection_anti_alias: bool,
    #[serde(default)]
    pub quick_select_sample_all: bool,
    #[serde(default = "default_true")]
    pub move_auto_select: bool,
    #[serde(default)]
    pub move_auto_target: MoveAutoTarget,
    #[serde(default)]
    pub move_show_transform: bool,
    #[serde(default = "default_true")]
    pub transform_live_preview: bool,
    #[serde(skip)]
    pub preview_viewport: Option<PixelRect>,
    #[serde(skip)]
    pub selected_path_node: Option<SelectedPathNode>,
    #[serde(skip)]
    pub selected_path_nodes: Vec<SelectedPathNode>,
    #[serde(skip)]
    pub hovered_path_segment: Option<(u64, usize, usize)>,
    #[serde(skip)]
    pub active_path_edit: Option<ActivePathEditSession>,
    #[serde(skip)]
    pub active_path_bend: Option<ActivePathBendSession>,
    #[serde(skip)]
    pub active_multi_node_edit: Option<ActiveMultiNodeEditSession>,
    #[serde(skip)]
    pub active_stroke: Option<ActiveStrokeSession>,
    #[serde(skip)]
    pub active_mask_stroke: Option<ActiveMaskStroke>,
    #[serde(skip)]
    pub active_layer_mask_stroke: Option<ActiveLayerMaskStroke>,
    #[serde(skip)]
    pub active_move: Option<ActiveMoveSession>,
    #[serde(skip)]
    pub active_float: Option<FloatingSelection>,
    #[serde(skip)]
    pub active_selection_move: Option<ActiveSelectionMove>,
    #[serde(skip)]
    pub active_filter: Option<ActiveFilterSession>,
    #[serde(skip)]
    pub active_liquify: Option<crate::liquify_session::LiquifySession>,
    #[serde(skip)]
    pub active_camera_raw: Option<crate::camera_raw_session::CameraRawSession>,
    #[serde(skip)]
    pub active_ai_studio: Option<crate::ai_studio_session::AiStudioSession>,
    /// Most recently applied repeatable filter + JSON params for `Filter > Last Filter` (`Ctrl+F`).
    #[serde(skip)]
    pub last_filter: Option<(ActiveFilterOp, serde_json::Value)>,
    /// Pre-dialog `(doc_id, layer_id, fill_opacity, effects)` snapshot for `Layer Style` Live Preview / Cancel.
    #[serde(skip)]
    pub active_effects_preview: Option<(u64, u64, f32, crate::effects::LayerEffects)>,
    /// Pre-dialog `(doc_id, layer_id, name, spec)` snapshot for live `Blend Options` preview & cancel rollback.
    #[serde(skip)]
    pub active_blend_preview: Option<(u64, u64, String, crate::blend_spec::BlendSpec)>,
    /// First picked vector/blend object for `PainterTool::Blend` click-to-blend chaining.
    #[serde(skip)]
    pub blend_first_pick: Option<crate::blend_tool::BlendFirstPick>,
    #[serde(skip)]
    pub active_remove_bg: Option<crate::remove_background::ActiveRemoveBgSession>,
    #[serde(skip)]
    pub active_pen: Option<ActivePenSession>,
    #[serde(skip)]
    pub active_transform: Option<ActiveTransformSession>,
    #[serde(skip)]
    pub active_inline_text: Option<ActiveInlineTextSession>,
    #[serde(skip)]
    pub clipboard: Option<ClipboardBuffer>,
    #[serde(skip)]
    pub last_dirty_doc_id: u64,
    #[serde(skip)]
    pub last_dirty_revision: u64,
    #[serde(skip)]
    pub last_dirty_rect: Option<PixelRect>,
    #[serde(skip)]
    pub stroke_seed_counter: u64,
}

const fn default_shape_corner_radius() -> f32 {
    16.0
}

const fn default_shape_corner_radii() -> [f32; 4] {
    [16.0; 4]
}

const fn default_shape_sides() -> u32 {
    5
}

const fn default_shape_star_inner_ratio() -> f32 {
    0.45
}

const fn default_true() -> bool {
    true
}

const fn default_shape_stroke_width() -> f32 {
    3.0
}

const fn default_vector_brush_tolerance() -> f32 {
    2.5
}

const fn default_type_size_pt() -> f32 {
    36.0
}

const fn default_type_line_height() -> f32 {
    1.2
}

const fn default_gradient_opacity() -> f32 {
    100.0
}

fn default_gradient_stops() -> Vec<GradientStop> {
    vec![GradientStop::fg(0.0), GradientStop::bg(1.0)]
}

fn default_gradient_alpha_stops() -> Vec<AlphaStop> {
    vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)]
}

const fn default_quick_select_tolerance() -> u8 {
    32
}

const fn default_fill_tolerance() -> u8 {
    24
}

const fn default_outline_fill_stroke_width() -> f32 {
    2.0
}

const fn default_one_u8() -> u8 {
    1
}

const fn default_hundred_f32() -> f32 {
    100.0
}

fn default_crop_ratio() -> String {
    "free".to_string()
}

const fn default_brush_roundness() -> f32 {
    1.0
}

const fn default_scatter_count() -> u8 {
    1
}

const fn default_brush_slot_tool() -> PainterTool {
    PainterTool::Brush
}

const fn default_pen_slot_tool() -> PainterTool {
    PainterTool::Pen
}

const fn default_path_slot_tool() -> PainterTool {
    PainterTool::PathSelect
}

impl PainterState {
    /// Returns `true` if `preset` matches the currently active brush tag filter (`All` / `Favorites` / tag).
    pub fn preset_matches_tag_filter(&self, preset: &BrushPreset) -> bool {
        let Some(tag) = self.brush_tag_filter.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return true;
        };
        if tag.eq_ignore_ascii_case("all") {
            return true;
        }
        if tag.eq_ignore_ascii_case("favorites") {
            return self.resolved_favorite_brushes().iter().any(|p| p.id == preset.id);
        }
        preset.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
    }

    /// Resolves up to 10 favorite brush presets for the Krita Pop-up Palette.
    pub fn resolved_favorite_brushes(&self) -> Vec<&BrushPreset> {
        if self.favorite_brush_ids.is_empty() {
            return self.brush_presets.iter().take(8).collect();
        }
        let mut out = Vec::with_capacity(self.favorite_brush_ids.len().min(10));
        for id in &self.favorite_brush_ids {
            if let Some(p) = self.brush_presets.iter().find(|b| &b.id == id) {
                out.push(p);
                if out.len() >= 10 {
                    break;
                }
            }
        }
        if out.is_empty() { self.brush_presets.iter().take(8).collect() } else { out }
    }
}

fn default_color_selector_mode() -> String {
    "wheel".to_string()
}

fn default_gamut_mask() -> String {
    "none".to_string()
}

impl Default for PainterState {
    fn default() -> Self {
        let mut group_tabs = BTreeMap::new();
        group_tabs.insert("color".to_string(), 0);
        group_tabs.insert("properties".to_string(), 0);
        group_tabs.insert("layers".to_string(), 0);
        Self {
            active_tool: PainterTool::Brush,
            tool_rail_two_columns: true,
            show_tool_rail: true,
            show_options_bar: true,
            show_right_sidebar: true,
            canvas_only: false,
            popup_palette_open: false,
            favorite_brush_ids: Vec::new(),
            brush_tag_filter: None,
            splash_visible: true,
            brush_size: 24.0,
            brush_opacity: 100.0,
            brush_flow: 100.0,
            brush_hardness: 80.0,
            brush_spacing: 0.05,
            brush_tip_shape: BrushTipShape::Round,
            brush_blend_mode: BrushBlendMode::Normal,
            brush_stabilizer_mode: crate::stabilizer::StabilizerMode::Basic,
            brush_smoothing: 0.0,
            brush_stabilizer_distance: crate::stabilizer::DEFAULT_STABILIZER_DISTANCE,
            brush_stabilizer_delay: crate::stabilizer::DEFAULT_STABILIZER_DELAY,
            brush_catch_up: true,
            brush_angle_deg: 0.0,
            brush_roundness: default_brush_roundness(),
            brush_scatter: 0.0,
            brush_scatter_count: 1,
            brush_size_jitter: 0.0,
            brush_opacity_jitter: 0.0,
            brush_angle_jitter: 0.0,
            brush_roundness_jitter: 0.0,
            brush_follow_direction: false,
            brush_hue_jitter: 0.0,
            brush_fg_bg_jitter: 0.0,
            brush_taper_start: 0.0,
            brush_taper_end: 0.0,
            brush_taper_tip_size: default_taper_tip_size(),
            brush_taper_opacity: false,
            brush_taper_enabled: true,
            brush_shape_dynamics_enabled: true,
            brush_scattering_enabled: true,
            brush_color_dynamics_enabled: true,
            brush_transfer_enabled: true,
            brush_smoothing_enabled: true,
            brush_pressure_curve_gamma: 1.0,
            brush_pressure_size: true,
            brush_pressure_opacity: false,
            brush_tilt_angle: true,
            brush_smudge_length: 0.0,
            material: Default::default(),
            brush_smudge_color_rate: 50.0,
            fg_color: Rgba8::rgb(24, 24, 28),
            bg_color: Rgba8::rgb(255, 255, 255),
            picker_hue_deg: 240.0,
            picker_target_bg: false,
            picker_model: None,
            picker_only_web: false,
            recent_colors: Vec::new(),
            color_selector_mode: default_color_selector_mode(),
            gamut_mask: default_gamut_mask(),
            color_picker_tool_restore: None,
            color_picker_preview: None,
            selection_op: crate::selection::SelectOp::Replace,
            selection_feather_px: 0.0,
            marquee_style: MarqueeStyle::Normal,
            marquee_ratio_w: 1.0,
            marquee_ratio_h: 1.0,
            marquee_fixed_w: 64,
            marquee_fixed_h: 64,
            wand_mode: WandToolMode::QuickSelect,
            object_finder: true,
            object_lasso: false,
            object_show_all: false,
            selection_brush_tint: Rgba8::rgba(245, 67, 128, 140),
            active_selection_brush: None,
            show_selection_edges: true,
            marquee_mode: MarqueeMode::Rect,
            lasso_mode: LassoMode::Freehand,
            magnetic_width_px: 10.0,
            magnetic_contrast: 0.1,
            magnetic_frequency: 57,
            magnetic_cache: None,
            color_range_preview: None,
            refine_preview: None,
            last_brush_slot_tool: PainterTool::Brush,
            brush_eraser_mode: false,
            last_pen_slot_tool: PainterTool::Pen,
            last_path_slot_tool: PainterTool::PathSelect,
            swatches: default_studio_swatches(),
            quick_mask: false,
            screen_mode: ScreenMode::Standard,
            right_sidebar_mode: RightSidebarMode::Docked,
            floating_sidebar_pinned: false,
            workspace: WorkspacePreset::Essentials,
            active_flyout: None,
            group_tabs,
            show_rulers: false,
            show_grid: false,
            pixel_grid: true,
            split_view: false,
            split_view_horizontal: false,
            split_view_zoom: None,
            split_view_pan: [0.0, 0.0],
            split_view_rotation_deg: 0.0,
            layer_label_filter: None,
            show_guides: true,
            snap_enabled: true,
            zoom: 1.0,
            pan: [0.0, 0.0],
            session_pending: false,
            recent_files: Vec::new(),
            shape_kind: ShapeKind::Rectangle,
            shape_corner_radius: default_shape_corner_radius(),
            shape_corner_radii: default_shape_corner_radii(),
            shape_corners_linked: true,
            shape_sides: default_shape_sides(),
            shape_star_inner_ratio: default_shape_star_inner_ratio(),
            shape_fill_enabled: true,
            shape_stroke_enabled: false,
            shape_stroke_width: default_shape_stroke_width(),
            shape_stroke_cap: crate::stroke_style::StrokeCap::Round,
            shape_stroke_join: crate::stroke_style::StrokeJoin::Round,
            shape_stroke_align: crate::stroke_style::StrokeAlign::Center,
            shape_stroke_dash: crate::stroke_style::StrokeDash::Solid,
            shape_arrowhead: crate::stroke_style::ArrowheadKind::None,
            shape_path_op: PathOp::Combine,
            shape_add_to_active: false,
            path_edit_mode: PathEditSubMode::Select,
            path_select_all_layers: true,
            pen_rubber_band: true,
            vector_brush_tolerance: default_vector_brush_tolerance(),
            vector_brush_taper_start: 0.0,
            vector_brush_taper_end: 0.0,
            vector_brush_add_to_active: true,
            vector_brush_quick_shape: true,
            vector_eraser_mode: crate::vector_hybrid_ops::VectorEraserMode::Intersection,
            type_size_pt: default_type_size_pt(),
            type_align: TextAlign::Left,
            type_line_height: default_type_line_height(),
            type_tracking: 0.0,
            workflow: Default::default(),
            geometry: Default::default(),
            brush_presets: default_brush_presets(),
            active_brush_preset_id: Some("hard_round".to_string()),
            gradient_kind: GradientKind::Linear,
            gradient_mode: GradientToolMode::Gradient,
            gradient_preset: GradientPreset::FgToBg,
            gradient_stops: default_gradient_stops(),
            gradient_alpha_stops: default_gradient_alpha_stops(),
            gradient_reverse: false,
            gradient_opacity: default_gradient_opacity(),
            gradient_dither: true,
            gradient_transparency: true,
            gradient_method: GradientMethod::Perceptual,
            gradient_blend_mode: BrushBlendMode::Normal,
            gradient_presets: default_gradient_presets(),
            active_gradient_preset_id: Some("fg_bg".to_string()),
            quick_select_tolerance: default_quick_select_tolerance(),
            fill_grow_px: 0,
            fill_feather_px: 0.0,
            fill_tolerance: default_fill_tolerance(),
            fill_contiguous: true,
            fill_anti_alias: true,
            fill_sample_all_layers: false,
            outline_fill_mode: OutlineFillMode::Fill,
            outline_fill_stroke_width: default_outline_fill_stroke_width(),
            outline_fill_feather: 0.0,
            outline_fill_anti_alias: true,
            eyedrop_sample_size: 1,
            eyedrop_sample_all_layers: true,
            eyedrop_blend: 100.0,
            color_mix_mode: crate::color_mix::ColorMixMode::Rgb,
            crop_ratio: default_crop_ratio(),
            crop_allow_outside: false,
            crop_width_unit: crate::crop::CropUnit::Px,
            crop_height_unit: crate::crop::CropUnit::Px,
            crop_lock_width: false,
            crop_lock_height: false,
            crop_lock_ratio: false,
            crop_preserve_pixels: false,
            crop_rect: None,
            crop_rect_doc_id: None,
            quick_select_contiguous: true,
            selection_anti_alias: true,
            quick_select_sample_all: false,
            move_auto_select: true,
            move_auto_target: MoveAutoTarget::Layer,
            move_show_transform: false,
            transform_live_preview: true,
            preview_viewport: None,
            selected_path_node: None,
            selected_path_nodes: Vec::new(),
            hovered_path_segment: None,
            active_path_edit: None,
            active_path_bend: None,
            active_multi_node_edit: None,
            active_stroke: None,
            active_mask_stroke: None,
            active_layer_mask_stroke: None,
            active_move: None,
            active_float: None,
            active_selection_move: None,
            active_filter: None,
            active_liquify: None,
            active_camera_raw: None,
            active_ai_studio: None,
            last_filter: None,
            active_effects_preview: None,
            active_blend_preview: None,
            blend_first_pick: None,
            active_remove_bg: None,
            active_pen: None,
            active_transform: None,
            active_inline_text: None,
            clipboard: None,
            last_dirty_doc_id: 0,
            last_dirty_revision: 0,
            last_dirty_rect: None,
            stroke_seed_counter: 0,
        }
    }
}

impl PainterState {
    /// Records the latest document revision and optional dirty pixel rectangle for incremental GPU tile patching.
    pub fn record_dirty(&mut self, doc_id: u64, revision: u64, dirty: Option<PixelRect>) {
        self.last_dirty_doc_id = doc_id;
        self.last_dirty_revision = revision;
        self.last_dirty_rect = dirty.filter(|r| !r.is_empty());
    }
}
