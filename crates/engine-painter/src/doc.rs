//! Document, layered tree, recent-file tracking, and startup lazy font catalog (`L2`, zero GUI).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::adjustment_layer::AdjustmentData;
use crate::alpha_channels::AlphaChannel;
use crate::channels::{ChannelTarget, ChannelWriteMask};
use crate::color::BlendMode;
use crate::effects::LayerEffects;
use crate::geom::{PixelRect, PixelSize};
use crate::gradient_layer::GradientLayerData;
use crate::mask::{LayerEditTarget, LayerMask};
use crate::new_doc::{DocBgMode, NewDocumentDraft, NewDocumentModalState, PresetCategory, SavedDocumentPreset};
use crate::selection::SelectionMask;
use crate::shapes::VectorLayerData;
use crate::sidebar_ops::{ChannelMask, Guide, SavedPath};
use crate::surface::TiledSurface;
use crate::symmetry::SymmetryMode;
use crate::text::TextLayerData;

/// Document color workspace model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    Rgb8,
    Rgb16,
    Rgb32f,
    Cmyk8,
    Grayscale8,
}

impl ColorMode {
    pub const ALL: [Self; 5] = [Self::Rgb8, Self::Rgb16, Self::Rgb32f, Self::Cmyk8, Self::Grayscale8];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Rgb8 => "rgb8",
            Self::Rgb16 => "rgb16",
            Self::Rgb32f => "rgb32f",
            Self::Cmyk8 => "cmyk8",
            Self::Grayscale8 => "gray8",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rgb8 => "RGB 8-bit",
            Self::Rgb16 => "RGB 16-bit",
            Self::Rgb32f => "RGB 32f HDR",
            Self::Cmyk8 => "CMYK 8-bit",
            Self::Grayscale8 => "Gray 8-bit",
        }
    }

    pub const fn short_tag(self) -> &'static str {
        match self {
            Self::Rgb8 => "RGB/8",
            Self::Rgb16 => "RGB/16",
            Self::Rgb32f => "RGB/32",
            Self::Cmyk8 => "CMYK/8",
            Self::Grayscale8 => "Gray/8",
        }
    }

    pub const fn bytes_per_pixel(self) -> u64 {
        match self {
            Self::Rgb8 => 4,
            Self::Rgb16 => 8,
            Self::Rgb32f => 16,
            Self::Cmyk8 => 5,
            Self::Grayscale8 => 2,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "rgb8" => Some(Self::Rgb8),
            "rgb16" => Some(Self::Rgb16),
            "rgb32f" | "hdr" => Some(Self::Rgb32f),
            "cmyk8" | "cmyk" => Some(Self::Cmyk8),
            "gray8" | "grayscale8" | "grayscale" | "gray" => Some(Self::Grayscale8),
            _ => None,
        }
    }
}

/// Backing data for an externally linked non-destructive [`LayerKind::File`] layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileLayerData {
    pub path: String,
    pub surface: TiledSurface,
}

/// Content carried by a [`LayerNode`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayerKind {
    Raster(TiledSurface),
    Vector(VectorLayerData),
    Blend(Box<crate::blend_spec::BlendLayerData>),
    Text(TextLayerData),
    Group {
        children: Vec<LayerNode>,
        pass_through: bool,
        #[serde(default)]
        vector_layer: bool,
    },
    SolidFill {
        color: Rgba8,
    },
    GradientFill(GradientLayerData),
    Adjustment(AdjustmentData),
    /// Non-destructive live reference to another layer (`source_id`) in the same document.
    Clone {
        source_id: u64,
    },
    /// Non-destructive externally linked image layer with a cached [`TiledSurface`].
    File(FileLayerData),
}

impl LayerKind {
    pub const fn is_vector_layer(&self) -> bool {
        matches!(self, Self::Group { vector_layer: true, .. })
    }

    pub const fn is_vector_child_allowed(&self) -> bool {
        matches!(self, Self::Vector(_) | Self::Text(_) | Self::Blend(_) | Self::Group { vector_layer: true, .. })
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Raster(_) => "Raster",
            Self::Vector(_) => "Vector",
            Self::Blend(_) => "Blend",
            Self::Text(_) => "Text",
            Self::Group { vector_layer: true, .. } => "Vector Layer",
            Self::Group { vector_layer: false, .. } => "Group",
            Self::SolidFill { .. } => "Fill",
            Self::GradientFill(_) => "Gradient",
            Self::Adjustment(_) => "Adjustment",
            Self::Clone { .. } => "Clone",
            Self::File(_) => "File",
        }
    }
}

/// Finds a layer anywhere in a nested layer slice by `id`.
#[must_use]
pub fn find_layer_in_slice(layers: &[LayerNode], id: u64) -> Option<&LayerNode> {
    for layer in layers {
        if layer.id == id {
            return Some(layer);
        }
        match &layer.kind {
            LayerKind::Group { children, .. } => {
                if let Some(found) = find_layer_in_slice(children, id) {
                    return Some(found);
                }
            }
            LayerKind::Blend(b) => {
                if let Some(found) = find_layer_in_slice(&b.keys, id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns `true` if pointing a clone layer (`clone_id`) at `source_id` would form a cycle
/// or reference a group containing `clone_id`.
#[must_use]
pub fn would_create_clone_cycle(layers: &[LayerNode], clone_id: u64, source_id: u64) -> bool {
    let mut cur = source_id;
    for _ in 0..64 {
        if cur == clone_id {
            return true;
        }
        let Some(node) = find_layer_in_slice(layers, cur) else { return false };
        match &node.kind {
            LayerKind::Clone { source_id: next } => cur = *next,
            LayerKind::Group { children, .. } if find_layer_in_slice(children, clone_id).is_some() => return true,
            _ => return false,
        }
    }
    true
}

/// Layer color tag matching PhotoCraft / Photoshop layer labels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerLabelColor {
    #[default]
    None,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Violet,
    Gray,
}

impl LayerLabelColor {
    pub const ALL: [Self; 8] =
        [Self::None, Self::Red, Self::Orange, Self::Yellow, Self::Green, Self::Blue, Self::Violet, Self::Gray];

    pub const fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Blue => "blue",
            Self::Violet => "violet",
            Self::Gray => "gray",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "" => Some(Self::None),
            "red" => Some(Self::Red),
            "orange" => Some(Self::Orange),
            "yellow" => Some(Self::Yellow),
            "green" => Some(Self::Green),
            "blue" => Some(Self::Blue),
            "violet" | "purple" => Some(Self::Violet),
            "gray" | "grey" => Some(Self::Gray),
            _ => None,
        }
    }

    pub const fn rgba(self) -> Option<Rgba8> {
        match self {
            Self::None => None,
            Self::Red => Some(Rgba8::rgb(224, 82, 82)),
            Self::Orange => Some(Rgba8::rgb(232, 146, 56)),
            Self::Yellow => Some(Rgba8::rgb(230, 198, 64)),
            Self::Green => Some(Rgba8::rgb(82, 184, 108)),
            Self::Blue => Some(Rgba8::rgb(78, 146, 232)),
            Self::Violet => Some(Rgba8::rgb(164, 108, 224)),
            Self::Gray => Some(Rgba8::rgb(138, 144, 154)),
        }
    }
}

fn default_expanded() -> bool {
    true
}

/// Non-destructive filter/adjustment mask attached to a single [`LayerNode`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilterMask {
    #[serde(default = "default_expanded")]
    pub enabled: bool,
    #[serde(default = "default_fill_opacity")]
    pub opacity: f32,
    pub filter: AdjustmentData,
    #[serde(default)]
    pub mask: Option<LayerMask>,
}

/// Non-destructive 2D affine transform mask attached to a single [`LayerNode`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformMask {
    #[serde(default = "default_expanded")]
    pub enabled: bool,
    #[serde(default)]
    pub dx: f32,
    #[serde(default)]
    pub dy: f32,
    #[serde(default = "default_fill_opacity")]
    pub scale_x: f32,
    #[serde(default = "default_fill_opacity")]
    pub scale_y: f32,
    #[serde(default)]
    pub rotation_deg: f32,
}

impl Default for TransformMask {
    fn default() -> Self {
        Self { enabled: true, dx: 0.0, dy: 0.0, scale_x: 1.0, scale_y: 1.0, rotation_deg: 0.0 }
    }
}

impl TransformMask {
    #[must_use]
    pub fn is_identity(self) -> bool {
        self.dx.abs() < 1e-4
            && self.dy.abs() < 1e-4
            && (self.scale_x - 1.0).abs() < 1e-4
            && (self.scale_y - 1.0).abs() < 1e-4
            && self.rotation_deg.abs() < 1e-4
    }

    /// Maps a destination pixel center `(wx, wy)` back to source pixel coordinates around pivot `(cx, cy)`.
    #[must_use]
    pub fn inverse_map(self, wx: f32, wy: f32, cx: f32, cy: f32) -> (f32, f32) {
        let tx = wx - self.dx - cx;
        let ty = wy - self.dy - cy;
        let (sin, cos) = (-self.rotation_deg.to_radians()).sin_cos();
        let rx = tx * cos - ty * sin;
        let ry = tx * sin + ty * cos;
        let sx = if self.scale_x.abs() < 1e-4 { 1.0 } else { self.scale_x };
        let sy = if self.scale_y.abs() < 1e-4 { 1.0 } else { self.scale_y };
        (rx / sx + cx, ry / sy + cy)
    }
}

/// Single layer entry inside a layered painting document.
fn default_fill_opacity() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerNode {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    #[serde(default)]
    pub lock_alpha: bool,
    pub opacity: f32,
    /// Interior fill opacity independent of layer effects (`0.0..=1.0`, Photoshop Fill Opacity).
    #[serde(default = "default_fill_opacity")]
    pub fill_opacity: f32,
    pub blend: BlendMode,
    pub kind: LayerKind,
    #[serde(default)]
    pub mask: Option<LayerMask>,
    #[serde(default)]
    pub filter_mask: Option<FilterMask>,
    #[serde(default)]
    pub transform_mask: Option<TransformMask>,
    #[serde(default)]
    pub clip_to_below: bool,
    /// Krita-style Alpha Inheritance (`α`): clip this layer's alpha to the accumulated alpha
    /// of all lower sibling layers in the enclosing Group (or stack).
    #[serde(default)]
    pub inherit_alpha: bool,
    #[serde(default)]
    pub effects: LayerEffects,
    #[serde(default = "default_expanded")]
    pub expanded: bool,
    #[serde(default)]
    pub label_color: LayerLabelColor,
}

impl LayerNode {
    /// Creates a visible, unlocked normal-blend layer with default mask/clip/effects.
    pub fn new(id: u64, name: impl Into<String>, kind: LayerKind) -> Self {
        Self {
            id,
            name: name.into(),
            visible: true,
            locked: false,
            lock_alpha: false,
            opacity: 1.0,
            fill_opacity: 1.0,
            blend: BlendMode::Normal,
            kind,
            mask: None,
            filter_mask: None,
            transform_mask: None,
            clip_to_below: false,
            inherit_alpha: false,
            effects: LayerEffects::default(),
            expanded: true,
            label_color: LayerLabelColor::None,
        }
    }
}

/// Layered document with bottom-to-top layer stack (`layers[0]` = bottom).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PainterDocument {
    pub id: u64,
    pub title: String,
    pub file_path: Option<String>,
    pub size: PixelSize,
    pub dpi: u16,
    pub color_mode: ColorMode,
    pub background: Rgba8,
    /// Hard-locked document canvas backdrop color composited beneath all user layers (`a == 0` = transparent).
    #[serde(default)]
    pub background_rgba: [u8; 4],
    pub layers: Vec<LayerNode>,
    pub active_layer_id: Option<u64>,
    #[serde(skip)]
    pub move_layer_selection: Vec<u64>,
    #[serde(skip)]
    pub selection_history: Vec<(Option<u64>, Vec<u64>)>,
    #[serde(default)]
    pub edit_target: LayerEditTarget,
    #[serde(default)]
    pub selection: Option<SelectionMask>,
    #[serde(skip)]
    pub last_selection: Option<SelectionMask>,
    pub dirty: bool,
    pub revision: u64,
    #[serde(skip)]
    pub(crate) pixel_revision: u64,
    pub zoom_override: Option<f32>,
    pub pan: [f32; 2],
    /// Non-destructive canvas view rotation in degrees, normalized to `(-180, 180]`.
    #[serde(default)]
    pub view_rotation_deg: f32,
    /// Non-destructive horizontal view mirror (Krita/PhotoCraft Flip View Horizontal).
    #[serde(default)]
    pub view_mirror_h: bool,
    /// Krita-style Wrap-Around Mode (`W`): tiles canvas seamlessly across edges during painting & preview.
    #[serde(default)]
    pub wrap_around: bool,
    #[serde(default)]
    pub(crate) isolation: Option<(u64, Vec<(u64, bool)>)>,
    #[serde(default)]
    pub channel_mask: ChannelMask,
    #[serde(default)]
    pub channel_target: ChannelTarget,
    #[serde(default)]
    pub alpha_channels: Vec<AlphaChannel>,
    #[serde(default)]
    pub saved_paths: Vec<SavedPath>,
    #[serde(default)]
    pub active_path_id: Option<u64>,
    #[serde(default)]
    pub guides: Vec<Guide>,
    #[serde(default)]
    pub guides_locked: bool,
    #[serde(default)]
    pub symmetry_mode: SymmetryMode,
    #[serde(default)]
    pub symmetry_center: Option<[f64; 2]>,
    #[serde(default)]
    pub symmetry_locked: bool,
    #[serde(default = "default_symmetry_visible")]
    pub symmetry_visible: bool,
    #[serde(default)]
    pub assistants: Vec<crate::assistants::DrawingAssistant>,
    #[serde(default = "default_symmetry_visible")]
    pub assistants_visible: bool,
    #[serde(default)]
    pub assistants_snap: bool,
    /// Floating on-canvas Krita-style reference images (never flattened or exported).
    #[serde(default)]
    pub reference_images: Vec<crate::reference::ReferenceImage>,
    /// In-session non-destructive Document Snapshots (preserved across Undo/Redo, not saved in `.pcz`).
    #[serde(skip)]
    pub snapshots: Vec<crate::snapshots::DocumentSnapshot>,
    next_layer_id: u64,
    #[serde(default)]
    next_path_id: u64,
    #[serde(default)]
    next_guide_id: u64,
    #[serde(default = "default_next_alpha_id")]
    next_alpha_channel_id: u64,
    #[serde(default = "default_next_alpha_id")]
    next_assistant_id: u64,
    #[serde(default = "default_next_alpha_id")]
    next_reference_id: u64,
    #[serde(skip, default = "default_next_alpha_id")]
    pub(crate) next_snapshot_id: u64,
    #[serde(skip)]
    pub original_snapshot: Option<Box<crate::snapshots::DocumentSnapshot>>,
    #[serde(skip)]
    pub last_saved_snapshot: Option<Box<crate::snapshots::DocumentSnapshot>>,
}

const fn default_next_alpha_id() -> u64 {
    1
}

const fn default_symmetry_visible() -> bool {
    true
}

impl PainterDocument {
    pub fn move_layer_ids(&self) -> &[u64] {
        if self.move_layer_selection.first().copied() == self.active_layer_id && !self.move_layer_selection.is_empty() {
            &self.move_layer_selection
        } else {
            self.active_layer_id.as_slice()
        }
    }

    pub fn push_layer_selection_history(&mut self) {
        let entry = (self.active_layer_id, self.move_layer_selection.clone());
        if self.selection_history.last() == Some(&entry) {
            return;
        }
        self.selection_history.push(entry);
        if self.selection_history.len() > 32 {
            self.selection_history.remove(0);
        }
    }

    pub fn undo_layer_selection(&mut self) -> bool {
        while let Some((prev_active, prev_sel)) = self.selection_history.pop() {
            if prev_active == self.active_layer_id && prev_sel == self.move_layer_selection {
                continue;
            }
            if prev_active.is_some_and(|id| self.layer(id).is_none()) {
                continue;
            }
            self.active_layer_id = prev_active;
            self.move_layer_selection = prev_sel.into_iter().filter(|id| self.layer(*id).is_some()).collect();
            return true;
        }
        false
    }

    /// Creates a new canvas document with a filled or transparent `"Background"` layer.
    pub fn new(id: u64, title: impl Into<String>, size: PixelSize, dpi: u16, background: Rgba8) -> Self {
        let initial_surface = if background.a > 0 {
            TiledSurface::solid_rect(
                PixelRect { x0: 0, y0: 0, x1: size.width as i32, y1: size.height as i32 },
                background,
            )
        } else {
            TiledSurface::empty()
        };
        let bg_layer = LayerNode::new(1, "Background", LayerKind::Raster(initial_surface));
        let mut doc = Self {
            id,
            title: title.into(),
            file_path: None,
            size,
            dpi: dpi.max(1),
            color_mode: ColorMode::Rgb8,
            background,
            background_rgba: [0, 0, 0, 0],
            layers: vec![bg_layer],
            active_layer_id: Some(1),
            move_layer_selection: Vec::new(),
            selection_history: Vec::new(),
            edit_target: LayerEditTarget::Content,
            selection: None,
            last_selection: None,
            dirty: false,
            revision: 1,
            pixel_revision: 0,
            zoom_override: None,
            pan: [0.0, 0.0],
            view_rotation_deg: 0.0,
            view_mirror_h: false,
            wrap_around: false,
            isolation: None,
            channel_mask: ChannelMask::all(),
            channel_target: ChannelTarget::Composite,
            alpha_channels: Vec::new(),
            saved_paths: Vec::new(),
            active_path_id: None,
            guides: Vec::new(),
            guides_locked: false,
            symmetry_mode: SymmetryMode::Off,
            symmetry_center: None,
            symmetry_locked: false,
            symmetry_visible: true,
            assistants: Vec::new(),
            assistants_visible: true,
            assistants_snap: true,
            reference_images: Vec::new(),
            snapshots: Vec::new(),
            next_layer_id: 2,
            next_path_id: 1,
            next_guide_id: 1,
            next_alpha_channel_id: 1,
            next_assistant_id: 1,
            next_reference_id: 1,
            next_snapshot_id: 1,
            original_snapshot: None,
            last_saved_snapshot: None,
        };
        doc.capture_original_snapshot();
        doc
    }

    /// Creates a new canvas document with full New Document options (background mode & extra paint layer).
    pub fn new_with_draft(id: u64, draft: &NewDocumentDraft) -> Self {
        let size = PixelSize { width: draft.width_px.max(1), height: draft.height_px.max(1) };
        let background = draft.bg_preset.rgba();
        let title = if draft.name.trim().is_empty() { "Untitled-1" } else { draft.name.trim() };
        let mut doc = Self::new(id, title, size, draft.ppi.max(1), background);
        doc.color_mode = draft.color_mode;
        if draft.bg_mode == DocBgMode::AsCanvasColor {
            doc.background_rgba = [background.r, background.g, background.b, background.a];
            // Paint directly onto an empty Layer 1 above the hard-locked canvas backdrop color.
            if let Some(bg) = doc.layers.first_mut() {
                bg.name = "Canvas Color".to_string();
            }
            doc.add_raster_layer(Some("Layer 1".to_string()));
            doc.dirty = false;
        } else if draft.add_empty_layer {
            doc.add_raster_layer(Some("Layer 1".to_string()));
            doc.dirty = false;
        }
        doc
    }

    /// Creates a document with caller-supplied bottom-to-top layers (used by `.ora` and image import).
    pub fn from_layers(
        id: u64,
        title: impl Into<String>,
        file_path: Option<String>,
        size: PixelSize,
        layers: Vec<LayerNode>,
    ) -> Self {
        let mut next_id = 1u64;
        assign_missing_ids(&layers, &mut next_id);
        let active_layer_id = layers.last().map(|l| l.id);
        let mut doc = Self {
            id,
            title: title.into(),
            file_path,
            size,
            dpi: 72,
            color_mode: ColorMode::Rgb8,
            background: Rgba8::rgba(0, 0, 0, 0),
            background_rgba: [0, 0, 0, 0],
            layers,
            active_layer_id,
            move_layer_selection: Vec::new(),
            selection_history: Vec::new(),
            edit_target: LayerEditTarget::Content,
            selection: None,
            last_selection: None,
            dirty: false,
            revision: 1,
            pixel_revision: 0,
            zoom_override: None,
            pan: [0.0, 0.0],
            view_rotation_deg: 0.0,
            view_mirror_h: false,
            wrap_around: false,
            isolation: None,
            channel_mask: ChannelMask::all(),
            channel_target: ChannelTarget::Composite,
            alpha_channels: Vec::new(),
            saved_paths: Vec::new(),
            active_path_id: None,
            guides: Vec::new(),
            guides_locked: false,
            symmetry_mode: SymmetryMode::Off,
            symmetry_center: None,
            symmetry_locked: false,
            symmetry_visible: true,
            assistants: Vec::new(),
            assistants_visible: true,
            assistants_snap: true,
            reference_images: Vec::new(),
            snapshots: Vec::new(),
            next_layer_id: next_id.max(1),
            next_path_id: 1,
            next_guide_id: 1,
            next_alpha_channel_id: 1,
            next_assistant_id: 1,
            next_reference_id: 1,
            next_snapshot_id: 1,
            original_snapshot: None,
            last_saved_snapshot: None,
        };
        doc.capture_original_snapshot();
        doc
    }

    pub fn capture_original_snapshot(&mut self) {
        self.original_snapshot = Some(Box::new(crate::snapshots::DocumentSnapshot {
            id: crate::snapshots::ORIGINAL_SNAPSHOT_ID,
            name: "Original".to_string(),
            layer_count: self.total_layer_count(),
            size: self.size,
            background_rgba: self.background_rgba,
            layers: self.layers.clone(),
            active_layer_id: self.active_layer_id,
        }));
    }

    pub fn capture_last_saved_snapshot(&mut self) {
        self.last_saved_snapshot = Some(Box::new(crate::snapshots::DocumentSnapshot {
            id: crate::snapshots::LAST_SAVED_SNAPSHOT_ID,
            name: "Last Saved".to_string(),
            layer_count: self.total_layer_count(),
            size: self.size,
            background_rgba: self.background_rgba,
            layers: self.layers.clone(),
            active_layer_id: self.active_layer_id,
        }));
    }

    /// Recursively counts all layers in the document tree (including children inside Groups).
    pub fn total_layer_count(&self) -> usize {
        fn count_slice(nodes: &[LayerNode]) -> usize {
            nodes
                .iter()
                .map(|n| {
                    1 + match &n.kind {
                        LayerKind::Group { children, .. } => count_slice(children),
                        _ => 0,
                    }
                })
                .sum()
        }
        count_slice(&self.layers)
    }

    /// Marks pixel/layer tree changed and advances `revision` for GPU cache invalidation.
    /// View rotation in radians (non-destructive, display only).
    pub fn view_rotation_rad(&self) -> f32 {
        self.view_rotation_deg.to_radians()
    }

    /// Sets view rotation, normalizing into `(-180, 180]`.
    pub fn set_view_rotation_deg(&mut self, deg: f32) {
        self.view_rotation_deg = normalize_deg(deg);
    }

    /// Adds a new Krita-style drawing assistant to this document.
    pub fn add_assistant(&mut self, kind: crate::assistants::AssistantKind) -> crate::assistants::DrawingAssistant {
        let id = self.next_assistant_id.max(1);
        self.next_assistant_id = id + 1;
        let assistant = crate::assistants::DrawingAssistant { id, kind, visible: true };
        self.assistants.push(assistant.clone());
        self.assistants_visible = true;
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        assistant
    }

    /// Removes a drawing assistant by `id`. Returns `true` if removed.
    pub fn remove_assistant(&mut self, id: u64) -> bool {
        let before = self.assistants.len();
        self.assistants.retain(|a| a.id != id);
        if self.assistants.len() != before {
            self.dirty = true;
            self.revision = self.revision.wrapping_add(1);
            true
        } else {
            false
        }
    }

    /// Removes all drawing assistants on this document. Returns the number removed.
    pub fn clear_assistants(&mut self) -> usize {
        let n = self.assistants.len();
        if n > 0 {
            self.assistants.clear();
            self.dirty = true;
            self.revision = self.revision.wrapping_add(1);
        }
        n
    }

    /// Adds a floating reference image (excluded from flatten/export).
    pub fn add_reference_image(
        &mut self,
        mut item: crate::reference::ReferenceImage,
    ) -> crate::reference::ReferenceImage {
        let id = self.next_reference_id.max(1);
        self.next_reference_id = id + 1;
        item.id = id;
        self.reference_images.push(item.clone());
        self.revision = self.revision.wrapping_add(1);
        item
    }

    /// Removes a reference image by `id`.
    pub fn remove_reference_image(&mut self, id: u64) -> bool {
        let before = self.reference_images.len();
        self.reference_images.retain(|r| r.id != id);
        if self.reference_images.len() != before {
            self.revision = self.revision.wrapping_add(1);
            true
        } else {
            false
        }
    }

    /// Clears all reference images on this document.
    pub fn clear_reference_images(&mut self) -> usize {
        let n = self.reference_images.len();
        if n > 0 {
            self.reference_images.clear();
            self.revision = self.revision.wrapping_add(1);
        }
        n
    }

    /// Returns the active symmetry center in document pixels (defaulting to canvas center).
    pub fn symmetry_center_px(&self) -> [f64; 2] {
        self.symmetry_center.unwrap_or([f64::from(self.size.width) * 0.5, f64::from(self.size.height) * 0.5])
    }

    pub fn touch(&mut self) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_PIXEL_REVISION: AtomicU64 = AtomicU64::new(1);

        self.dirty = true;
        self.pixel_revision = NEXT_PIXEL_REVISION.fetch_add(1, Ordering::Relaxed);
        self.touch_selection();
    }

    pub fn set_selection(&mut self, selection: Option<SelectionMask>, remember_previous: bool) {
        if remember_previous && self.selection.as_ref().is_some_and(|mask| !mask.is_empty()) {
            self.last_selection = self.selection.take();
        }
        self.selection = selection;
        self.touch_selection();
    }

    /// Revision of document content including layer and mask parameters.
    pub const fn pixel_revision(&self) -> u64 {
        self.pixel_revision
    }

    pub fn touch_selection(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    /// Appends a new empty raster layer on top of the stack and selects it.
    pub fn add_raster_layer(&mut self, name: Option<String>) -> u64 {
        let id = self.next_layer_id;
        self.next_layer_id = self.next_layer_id.saturating_add(1);
        let label = name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Layer {id}"));
        self.layers.push(LayerNode::new(id, label, LayerKind::Raster(TiledSurface::empty())));
        self.active_layer_id = Some(id);
        self.edit_target = LayerEditTarget::Content;
        self.touch();
        id
    }

    /// Appends a new empty group-like vector layer container on top of the stack and selects it.
    pub fn add_vector_layer(&mut self, name: Option<String>) -> u64 {
        let id = self.next_layer_id;
        self.next_layer_id = self.next_layer_id.saturating_add(1);
        let label = name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Vector Layer {id}"));
        let mut node = LayerNode::new(
            id,
            label,
            LayerKind::Group { children: Vec::new(), pass_through: false, vector_layer: true },
        );
        node.expanded = false;
        self.layers.push(node);
        self.active_layer_id = Some(id);
        self.move_layer_selection = vec![id];
        self.edit_target = LayerEditTarget::Content;
        self.touch();
        id
    }

    /// Returns `true` when `id` is a Vector Layer container or a descendant inside one.
    pub fn is_inside_vector_layer(&self, id: u64) -> bool {
        find_vector_container_target(&self.layers, id, false).is_some()
    }

    /// Resolves where a new vector/text object should be inserted based on `active_layer_id`.
    pub fn resolve_vector_insert_target(&self) -> Result<VectorInsertTarget, String> {
        let Some(active_id) = self.active_layer_id else {
            return Ok(VectorInsertTarget::CreateNew { insert_idx: self.layers.len() });
        };
        if let Some((container_id, insert_idx, locked)) = find_vector_container_target(&self.layers, active_id, false) {
            if locked {
                return Err("active vector layer is locked".to_string());
            }
            return Ok(VectorInsertTarget::Existing { container_id, insert_idx });
        }
        let insert_idx =
            find_top_level_ancestor_index(&self.layers, active_id).map_or(self.layers.len(), |idx| idx + 1);
        Ok(VectorInsertTarget::CreateNew { insert_idx })
    }

    /// Inserts a vector/text child object into the active Vector Layer, or creates a new Vector Layer container
    /// wrapping `child` right above the active non-vector layer. Returns `(child_id, created_container_id)`.
    pub fn insert_into_vector_layer(&mut self, child: LayerNode) -> Result<(u64, Option<u64>), String> {
        let child_id = child.id;
        let created_container = match self.resolve_vector_insert_target()? {
            VectorInsertTarget::Existing { container_id, insert_idx } => {
                let Some(container) = self.layer_mut(container_id) else {
                    return Err(format!("vector layer {container_id} not found"));
                };
                let LayerKind::Group { children, .. } = &mut container.kind else {
                    return Err(format!("layer {container_id} is not a vector layer"));
                };
                let at = insert_idx.min(children.len());
                children.insert(at, child);
                None
            }
            VectorInsertTarget::CreateNew { insert_idx } => {
                let vid = self.alloc_layer_id();
                let mut container = LayerNode::new(
                    vid,
                    format!("Vector Layer {vid}"),
                    LayerKind::Group { children: vec![child], pass_through: false, vector_layer: true },
                );
                container.expanded = false;
                let at = insert_idx.min(self.layers.len());
                self.layers.insert(at, container);
                Some(vid)
            }
        };
        self.active_layer_id = Some(child_id);
        self.move_layer_selection = vec![child_id];
        self.edit_target = LayerEditTarget::Content;
        Ok((child_id, created_container))
    }

    /// Appends a non-destructive adjustment layer (with an initial Reveal All mask) and selects it.
    pub fn add_adjustment_layer(&mut self, data: AdjustmentData, name: Option<String>) -> u64 {
        let id = self.next_layer_id;
        self.next_layer_id = self.next_layer_id.saturating_add(1);
        let label = name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| data.default_layer_name().to_string());
        let mut node = LayerNode::new(id, label, LayerKind::Adjustment(data));
        node.mask = Some(LayerMask::reveal_all());
        self.layers.push(node);
        self.active_layer_id = Some(id);
        self.edit_target = LayerEditTarget::Content;
        self.touch();
        id
    }

    /// Returns `true` when the active layer has a `LayerMask` and `edit_target == Mask`.
    pub fn is_editing_mask(&self) -> bool {
        self.edit_target == LayerEditTarget::Mask && self.active_layer().is_some_and(|l| l.mask.is_some())
    }

    /// Updates layer edit target (`Content` / `Mask`) and keeps `channel_target` synchronized.
    pub fn set_edit_target(&mut self, target: LayerEditTarget) {
        self.edit_target = target;
        match target {
            LayerEditTarget::Mask => self.channel_target = ChannelTarget::LayerMask,
            LayerEditTarget::Content => {
                if self.channel_target == ChannelTarget::LayerMask {
                    self.channel_target = ChannelTarget::Composite;
                }
            }
        }
    }

    /// Active RGB channel write mask derived from [`Self::channel_target`].
    pub const fn channel_write_mask(&self) -> ChannelWriteMask {
        self.channel_target.write_mask()
    }

    /// Allocates a monotonically increasing unique identifier for a new [`AlphaChannel`].
    pub fn alloc_alpha_channel_id(&mut self) -> u64 {
        let id = self.next_alpha_channel_id.max(1);
        self.next_alpha_channel_id = id.saturating_add(1);
        id
    }

    /// Returns the next non-colliding `"Alpha N"` (or `"Spot Color N"`) default channel name.
    pub fn next_alpha_channel_name(&self, spot: bool) -> String {
        let prefix = if spot { "Spot Color" } else { "Alpha" };
        let mut n = self.alpha_channels.len() + 1;
        loop {
            let candidate = format!("{prefix} {n}");
            if !self.alpha_channels.iter().any(|c| c.name == candidate) {
                return candidate;
            }
            n = n.saturating_add(1);
        }
    }

    /// Returns active targeted alpha channel index (`ChannelTarget::Alpha(idx)`) if valid.
    pub fn active_alpha_index(&self) -> Option<usize> {
        match self.channel_target {
            ChannelTarget::Alpha(idx) if idx < self.alpha_channels.len() => Some(idx),
            _ => None,
        }
    }

    /// Returns mutable reference to the currently targeted [`AlphaChannel`], if any.
    pub fn active_alpha_channel_mut(&mut self) -> Option<&mut AlphaChannel> {
        let idx = self.active_alpha_index()?;
        self.alpha_channels.get_mut(idx)
    }

    /// Looks up a mutable [`AlphaChannel`] by `id`.
    pub fn alpha_channel_by_id_mut(&mut self, id: u64) -> Option<&mut AlphaChannel> {
        self.alpha_channels.iter_mut().find(|c| c.id == id)
    }

    pub fn active_layer(&self) -> Option<&LayerNode> {
        self.active_layer_id.and_then(|id| find_layer(&self.layers, id))
    }

    pub fn layer(&self, id: u64) -> Option<&LayerNode> {
        find_layer(&self.layers, id)
    }

    pub fn layer_mut(&mut self, id: u64) -> Option<&mut LayerNode> {
        find_layer_mut(&mut self.layers, id)
    }

    /// Mutable access to an unlocked raster layer's sparse `TiledSurface`.
    pub fn raster_surface_mut(&mut self, id: u64) -> std::result::Result<&mut TiledSurface, String> {
        let layer = self.layer_mut(id).ok_or_else(|| format!("layer {id} not found"))?;
        if layer.locked {
            return Err(format!("layer `{}` is locked", layer.name));
        }
        match &mut layer.kind {
            LayerKind::Raster(surf) => Ok(surf),
            other => Err(format!("layer `{}` ({}) is not a raster layer", layer.name, other.kind_name())),
        }
    }

    /// Removes `id` from top-level or nested group lists, updating `active_layer_id` if removed.
    pub fn remove_layer(&mut self, id: u64) -> bool {
        if self.layers.len() <= 1 && self.layers.first().is_some_and(|l| l.id == id) {
            return false;
        }
        let removed = remove_layer_rec(&mut self.layers, id);
        if removed {
            if self.active_layer_id == Some(id) {
                self.active_layer_id = self.layers.last().map(|l| l.id);
            }
            self.touch();
        }
        removed
    }

    /// Allocates next monotonically unique layer ID (`doc.next_layer_id`).
    pub fn alloc_layer_id(&mut self) -> u64 {
        let id = self.next_layer_id;
        self.next_layer_id = self.next_layer_id.saturating_add(1);
        id
    }

    /// Allocates next monotonically unique saved path ID (`doc.next_path_id`).
    pub fn alloc_path_id(&mut self) -> u64 {
        let id = self.next_path_id.max(1);
        self.next_path_id = id.saturating_add(1);
        id
    }

    /// Allocates next monotonically unique canvas guide ID (`doc.next_guide_id`).
    pub fn alloc_guide_id(&mut self) -> u64 {
        let id = self.next_guide_id.max(1);
        self.next_guide_id = id.saturating_add(1);
        id
    }

    /// Crops canvas to `crop_rect` (clipped to `1..=w x 1..=h`), translating & clipping raster layers.
    pub fn crop_to(&mut self, crop_rect: PixelRect) -> bool {
        self.crop_to_with_options(crop_rect, false)
    }

    /// Crops canvas to `crop_rect`. When `preserve_pixels` is `true`, out-of-bounds layer, mask,
    /// and alpha-channel tiles are retained (non-destructive crop) and can be recovered by expanding
    /// the canvas later.
    pub fn crop_to_with_options(&mut self, crop_rect: PixelRect, preserve_pixels: bool) -> bool {
        self.crop_to_extended(crop_rect, preserve_pixels, false)
    }

    /// Crops (or expands, when `allow_outside` is `true`) the canvas to `crop_rect`.
    /// When `allow_outside` is `true`, negative coordinates or extents beyond the current canvas
    /// expand the canvas with transparent margin while translating all layers, masks, alpha
    /// channels, guides, and selections by `(-crop_rect.x0, -crop_rect.y0)`.
    pub fn crop_to_extended(&mut self, crop_rect: PixelRect, preserve_pixels: bool, allow_outside: bool) -> bool {
        let target = if allow_outside { crop_rect } else { crop_rect.intersect(&PixelRect::from_size(self.size)) };
        if target.is_empty() {
            return false;
        }
        let new_size = PixelSize {
            width: target.width().clamp(1, MAX_CANVAS_SIDE),
            height: target.height().clamp(1, MAX_CANVAS_SIDE),
        };
        let new_bounds = PixelRect::from_size(new_size);
        let clip = (!preserve_pixels).then_some(new_bounds);
        let dx = -target.x0;
        let dy = -target.y0;
        let dpi = self.dpi;
        translate_layers_rec(&mut self.layers, dx, dy, new_bounds, clip, dpi);
        for ch in &mut self.alpha_channels {
            ch.surface = ch.surface.translated_clipped(dx, dy, clip);
        }
        self.guides.retain_mut(|g| {
            g.pos_px += if g.horizontal { dy as f32 } else { dx as f32 };
            let limit = if g.horizontal { new_size.height as f32 } else { new_size.width as f32 };
            g.pos_px >= 0.0 && g.pos_px <= limit
        });
        self.selection = self.selection.take().and_then(|sel| {
            let shifted = sel.translated(dx, dy, new_size);
            (!shifted.is_empty()).then_some(shifted)
        });
        self.last_selection = self.last_selection.take().and_then(|sel| {
            let shifted = sel.translated(dx, dy, new_size);
            (!shifted.is_empty()).then_some(shifted)
        });
        self.size = new_size;
        self.pan = [0.0, 0.0];
        self.touch();
        true
    }

    /// Resamples the entire document (raster layers & metadata) to `(new_w, new_h, new_dpi)`.
    pub fn resize_image(&mut self, new_w: u32, new_h: u32, new_dpi: u16) {
        self.resize_image_with_options(
            new_w,
            new_h,
            new_dpi,
            crate::resample::ResampleFilter::Lanczos,
            crate::resample::ImageResizeMode::Exact,
            None,
        );
    }

    /// Resamples the entire document using `filter` and `mode` (`Exact` or `PadFill`), optionally
    /// updating `background_rgba` for padded margins, while preserving/resampling selections,
    /// masks, guides, and alpha channels.
    pub fn resize_image_with_options(
        &mut self,
        new_w: u32,
        new_h: u32,
        new_dpi: u16,
        filter: crate::resample::ResampleFilter,
        mode: crate::resample::ImageResizeMode,
        bg_rgba: Option<[u8; 4]>,
    ) {
        let clamped_w = new_w.clamp(1, MAX_CANVAS_SIDE);
        let clamped_h = new_h.clamp(1, MAX_CANVAS_SIDE);
        let old_size = self.size;
        let clamped_dpi = new_dpi.clamp(1, crate::dimensions::MAX_DPI);
        let preview = crate::resample::preview_image_size(old_size, clamped_w, clamped_h, mode);
        let new_size = preview.new_size;
        let fit_size =
            PixelSize { width: preview.content_rect.width().max(1), height: preview.content_rect.height().max(1) };
        if old_size != new_size || old_size != fit_size {
            if old_size != fit_size {
                let sx_f = fit_size.width as f32 / old_size.width.max(1) as f32;
                let sy_f = fit_size.height as f32 / old_size.height.max(1) as f32;
                resize_layers_rec(&mut self.layers, old_size, fit_size, clamped_dpi, filter);
                for ch in &mut self.alpha_channels {
                    ch.surface = crate::resample::resample_mask(&ch.surface, old_size, fit_size, filter);
                }
                for g in &mut self.guides {
                    g.pos_px *= if g.horizontal { sy_f } else { sx_f };
                }
                self.selection = self.selection.take().and_then(|sel| {
                    let out = crate::resample::resample_selection(&sel, old_size, fit_size, filter);
                    (!out.is_empty()).then_some(out)
                });
                self.last_selection = self.last_selection.take().and_then(|sel| {
                    let out = crate::resample::resample_selection(&sel, old_size, fit_size, filter);
                    (!out.is_empty()).then_some(out)
                });
            }
            if fit_size != new_size {
                let dx = preview.content_rect.x0;
                let dy = preview.content_rect.y0;
                let new_bounds = PixelRect::from_size(new_size);
                translate_layers_rec(&mut self.layers, dx, dy, new_bounds, Some(new_bounds), clamped_dpi);
                for ch in &mut self.alpha_channels {
                    ch.surface = ch.surface.translated_clipped(dx, dy, Some(new_bounds));
                }
                for g in &mut self.guides {
                    g.pos_px += if g.horizontal { dy as f32 } else { dx as f32 };
                }
                self.selection = self.selection.take().and_then(|sel| {
                    let shifted = sel.translated(dx, dy, new_size);
                    (!shifted.is_empty()).then_some(shifted)
                });
                self.last_selection = self.last_selection.take().and_then(|sel| {
                    let shifted = sel.translated(dx, dy, new_size);
                    (!shifted.is_empty()).then_some(shifted)
                });
            }
            self.pan = [0.0, 0.0];
        } else if clamped_dpi != self.dpi {
            refresh_text_layers_dpi_rec(&mut self.layers, clamped_dpi);
        }
        if let Some(bg) = bg_rgba {
            self.background_rgba = bg;
        }
        self.size = new_size;
        self.dpi = clamped_dpi;
        self.touch();
    }

    /// Expands or trims canvas bounds without scaling layer pixels, anchored by `anchor`.
    pub fn resize_canvas(&mut self, new_w: u32, new_h: u32, anchor: CanvasAnchor) {
        self.resize_canvas_with_bg(new_w, new_h, anchor, None);
    }

    /// Expands or trims canvas bounds around `anchor`, optionally updating the canvas backdrop
    /// color (`bg_rgba`), while translating and clipping layers, masks, selections, guides, and
    /// alpha channels consistently.
    pub fn resize_canvas_with_bg(&mut self, new_w: u32, new_h: u32, anchor: CanvasAnchor, bg_rgba: Option<[u8; 4]>) {
        let clamped_w = new_w.clamp(1, MAX_CANVAS_SIDE);
        let clamped_h = new_h.clamp(1, MAX_CANVAS_SIDE);
        let new_size = PixelSize { width: clamped_w, height: clamped_h };
        let new_bounds = PixelRect::from_size(new_size);
        let (dx, dy) = canvas_offset(anchor, self.size, new_size);
        // Expanding the canvas keeps preserved out-of-bounds pixels intact so non-destructive crops recover cleanly.
        let clip = (new_size.width < self.size.width || new_size.height < self.size.height).then_some(new_bounds);
        let dpi = self.dpi;
        translate_layers_rec(&mut self.layers, dx, dy, new_bounds, clip, dpi);
        for ch in &mut self.alpha_channels {
            ch.surface = ch.surface.translated_clipped(dx, dy, clip);
        }
        self.guides.retain_mut(|g| {
            g.pos_px += if g.horizontal { dy as f32 } else { dx as f32 };
            let limit = if g.horizontal { new_size.height as f32 } else { new_size.width as f32 };
            g.pos_px >= 0.0 && g.pos_px <= limit
        });
        self.selection = self.selection.take().and_then(|sel| {
            let shifted = sel.translated(dx, dy, new_size);
            (!shifted.is_empty()).then_some(shifted)
        });
        self.last_selection = self.last_selection.take().and_then(|sel| {
            let shifted = sel.translated(dx, dy, new_size);
            (!shifted.is_empty()).then_some(shifted)
        });
        if let Some(bg) = bg_rgba {
            self.background_rgba = bg;
        }
        self.size = new_size;
        self.pan = [0.0, 0.0];
        self.touch();
    }

    /// Rebuilds the cached surface of any ancestor [`LayerKind::Blend`] containing `child_id`.
    pub fn rebuild_ancestor_blends(&mut self, child_id: u64) -> bool {
        let bounds = PixelRect::from_size(self.size);
        rebuild_ancestor_blends_rec(&mut self.layers, child_id, bounds)
    }
}

fn rebuild_ancestor_blends_rec(layers: &mut [LayerNode], child_id: u64, bounds: PixelRect) -> bool {
    let mut rebuilt = false;
    for layer in layers.iter_mut() {
        match &mut layer.kind {
            LayerKind::Group { children, .. } => {
                if rebuild_ancestor_blends_rec(children, child_id, bounds) {
                    rebuilt = true;
                }
            }
            LayerKind::Blend(blend) => {
                let contains = find_layer(&blend.keys, child_id).is_some();
                let nested = rebuild_ancestor_blends_rec(&mut blend.keys, child_id, bounds);
                if contains || nested {
                    blend.rebuild_cache(bounds);
                    rebuilt = true;
                }
            }
            _ => {}
        }
    }
    rebuilt
}

pub use crate::TransformAnchor as CanvasAnchor;

pub(crate) const MAX_CANVAS_SIDE: u32 = 32_768;

pub fn canvas_offset(anchor: CanvasAnchor, old: PixelSize, new: PixelSize) -> (i32, i32) {
    let [u, v] = anchor.uv();
    // Preserve the existing center convention for odd expansions and trims.
    let dx = (f64::from(new.width) - f64::from(old.width)) * u;
    let dy = (f64::from(new.height) - f64::from(old.height)) * v;
    (dx as i32, dy as i32)
}

/// Geometry preview for a pending Canvas Size operation, guaranteed to match commit placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanvasSizePreview {
    pub old_size: PixelSize,
    pub new_size: PixelSize,
    pub offset_x: i32,
    pub offset_y: i32,
    pub clipped: bool,
}

pub fn preview_canvas_size(old_size: PixelSize, new_w: u32, new_h: u32, anchor: CanvasAnchor) -> CanvasSizePreview {
    let new_size = PixelSize { width: new_w.clamp(1, MAX_CANVAS_SIDE), height: new_h.clamp(1, MAX_CANVAS_SIDE) };
    let (offset_x, offset_y) = canvas_offset(anchor, old_size, new_size);
    let clipped = new_size.width < old_size.width || new_size.height < old_size.height;
    CanvasSizePreview { old_size, new_size, offset_x, offset_y, clipped }
}

/// Background extension fill choice for Canvas Size and Pad & Fill resizing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasBgChoice {
    #[default]
    KeepCurrent,
    Transparent,
    White,
    Black,
    Custom,
}

impl CanvasBgChoice {
    pub const ALL: [Self; 5] = [Self::KeepCurrent, Self::Transparent, Self::White, Self::Black, Self::Custom];

    pub const fn id(self) -> &'static str {
        match self {
            Self::KeepCurrent => "keep_current",
            Self::Transparent => "transparent",
            Self::White => "white",
            Self::Black => "black",
            Self::Custom => "custom",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "keep_current" | "keep" => Some(Self::KeepCurrent),
            "transparent" | "clear" => Some(Self::Transparent),
            "white" => Some(Self::White),
            "black" => Some(Self::Black),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::KeepCurrent => "painter.dialog.bg_keep_current",
            Self::Transparent => "painter.dialog.bg_transparent",
            Self::White => "painter.dialog.bg_white",
            Self::Black => "painter.dialog.bg_black",
            Self::Custom => "painter.dialog.bg_custom",
        }
    }

    pub const fn resolve_rgba(self, custom_rgb: [u8; 3], current_rgba: [u8; 4]) -> [u8; 4] {
        match self {
            Self::KeepCurrent => current_rgba,
            Self::Transparent => [0, 0, 0, 0],
            Self::White => [255, 255, 255, 255],
            Self::Black => [0, 0, 0, 255],
            Self::Custom => [custom_rgb[0], custom_rgb[1], custom_rgb[2], 255],
        }
    }
}

/// Parses `#RRGGBB` or `RRGGBB` hex color strings into RGB bytes.
pub fn parse_hex_rgb(raw: &str) -> Option<[u8; 3]> {
    let s = raw.trim().strip_prefix('#').unwrap_or_else(|| raw.trim());
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

fn resize_layers_rec(
    layers: &mut [LayerNode],
    old_size: PixelSize,
    new_size: PixelSize,
    dpi: u16,
    filter: crate::resample::ResampleFilter,
) {
    let sx = f64::from(new_size.width) / f64::from(old_size.width.max(1));
    let sy = f64::from(new_size.height) / f64::from(old_size.height.max(1));
    let s_avg = (sx * sy).abs().sqrt();
    let clip = PixelRect::from_size(new_size);
    for l in layers {
        if let Some(mask) = l.mask.as_mut() {
            *mask = crate::resample::resample_mask(mask, old_size, new_size, filter);
        }
        match &mut l.kind {
            LayerKind::Raster(surf) => *surf = crate::resample::resample_surface(surf, old_size, new_size, filter),
            LayerKind::File(f) => {
                f.surface = crate::resample::resample_surface(&f.surface, old_size, new_size, filter);
            }
            LayerKind::Vector(vec_data) => {
                for sub in &mut vec_data.path.subpaths {
                    for k in &mut sub.knots {
                        k.anchor[0] *= sx;
                        k.anchor[1] *= sy;
                        k.in_ctrl[0] *= sx;
                        k.in_ctrl[1] *= sy;
                        k.out_ctrl[0] *= sx;
                        k.out_ctrl[1] *= sy;
                    }
                }
                if let Some(live) = vec_data.live_shape.as_mut() {
                    live.scale(sx, sy);
                }
                if let Some(stroke) = vec_data.stroke.as_mut() {
                    stroke.width = (stroke.width * s_avg as f32).max(0.1);
                }
                if let Some(bs) = vec_data.brush_stroke.as_mut() {
                    bs.params.size = (bs.params.size * s_avg as f32).clamp(1.0, 512.0);
                }
                vec_data.rebuild_cache(clip);
            }
            LayerKind::Text(text_data) => {
                text_data.origin[0] *= sx;
                text_data.origin[1] *= sy;
                text_data.size_pt = (text_data.size_pt as f64 * sy.max(0.01)).clamp(4.0, 600.0) as f32;
                text_data.rebuild_cache(clip, dpi, true);
            }
            LayerKind::Group { children, .. } => resize_layers_rec(children, old_size, new_size, dpi, filter),
            LayerKind::Blend(blend) => {
                resize_layers_rec(&mut blend.keys, old_size, new_size, dpi, filter);
                if let Some(spine) = &mut blend.spec.spine {
                    for sub in &mut spine.subpaths {
                        for k in &mut sub.knots {
                            k.anchor[0] *= sx;
                            k.anchor[1] *= sy;
                            k.in_ctrl[0] *= sx;
                            k.in_ctrl[1] *= sy;
                            k.out_ctrl[0] *= sx;
                            k.out_ctrl[1] *= sy;
                        }
                    }
                }
                blend.rebuild_cache(clip);
            }
            LayerKind::GradientFill(grad) => grad.scale_axes(sx, sy, new_size),
            LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {}
        }
    }
}

fn translate_layers_rec(
    layers: &mut [LayerNode],
    dx: i32,
    dy: i32,
    canvas_bounds: PixelRect,
    clip: Option<PixelRect>,
    dpi: u16,
) {
    for l in layers {
        if let Some(mask) = l.mask.as_mut() {
            *mask = mask.translated_clipped(dx, dy, clip);
        }
        match &mut l.kind {
            LayerKind::Raster(surf) => *surf = surf.translated(dx, dy, clip),
            LayerKind::File(f) => f.surface = f.surface.translated(dx, dy, clip),
            LayerKind::Vector(vec_data) => vec_data.translate(f64::from(dx), f64::from(dy), clip),
            LayerKind::Text(text_data) => text_data.translate(f64::from(dx), f64::from(dy), clip, dpi, true),
            LayerKind::Group { children, .. } => translate_layers_rec(children, dx, dy, canvas_bounds, clip, dpi),
            LayerKind::Blend(blend) => {
                translate_layers_rec(&mut blend.keys, dx, dy, canvas_bounds, clip, dpi);
                if let Some(spine) = &mut blend.spec.spine {
                    let fx = f64::from(dx);
                    let fy = f64::from(dy);
                    for sub in &mut spine.subpaths {
                        for k in &mut sub.knots {
                            k.anchor[0] += fx;
                            k.anchor[1] += fy;
                            k.in_ctrl[0] += fx;
                            k.in_ctrl[1] += fy;
                            k.out_ctrl[0] += fx;
                            k.out_ctrl[1] += fy;
                        }
                    }
                }
                blend.rebuild_cache(canvas_bounds);
            }
            LayerKind::GradientFill(grad) => {
                let sz = PixelSize { width: canvas_bounds.width(), height: canvas_bounds.height() };
                grad.translate(f64::from(dx), f64::from(dy), sz);
            }
            LayerKind::SolidFill { .. } | LayerKind::Adjustment(_) | LayerKind::Clone { .. } => {}
        }
    }
}

fn refresh_text_layers_dpi_rec(layers: &mut [LayerNode], dpi: u16) {
    for l in layers {
        match &mut l.kind {
            LayerKind::Text(text_data) => text_data.translate(0.0, 0.0, None, dpi, true),
            LayerKind::Group { children, .. } => refresh_text_layers_dpi_rec(children, dpi),
            LayerKind::Blend(blend) => refresh_text_layers_dpi_rec(&mut blend.keys, dpi),
            _ => {}
        }
    }
}

fn assign_missing_ids(layers: &[LayerNode], next_id: &mut u64) {
    for l in layers {
        *next_id = (*next_id).max(l.id.saturating_add(1));
        match &l.kind {
            LayerKind::Group { children, .. } => assign_missing_ids(children, next_id),
            LayerKind::Blend(blend) => assign_missing_ids(&blend.keys, next_id),
            _ => {}
        }
    }
}

/// Insertion destination resolved for new vector/text objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorInsertTarget {
    Existing { container_id: u64, insert_idx: usize },
    CreateNew { insert_idx: usize },
}

fn find_vector_container_target(
    layers: &[LayerNode],
    target_id: u64,
    ancestor_locked: bool,
) -> Option<(u64, usize, bool)> {
    for layer in layers {
        let locked = ancestor_locked || layer.locked;
        if layer.id == target_id {
            if let LayerKind::Group { children, vector_layer: true, .. } = &layer.kind {
                return Some((layer.id, children.len(), locked));
            }
            return None;
        }
        if let LayerKind::Group { children, vector_layer, .. } = &layer.kind {
            if let Some(hit) = find_vector_container_target(children, target_id, locked) {
                return Some(hit);
            }
            if *vector_layer && let Some(direct_idx) = children.iter().position(|c| subtree_has_id(c, target_id)) {
                return Some((layer.id, direct_idx + 1, locked));
            }
        }
    }
    None
}

fn subtree_has_id(node: &LayerNode, id: u64) -> bool {
    if node.id == id {
        return true;
    }
    if let LayerKind::Group { children, .. } = &node.kind {
        return children.iter().any(|c| subtree_has_id(c, id));
    }
    false
}

fn find_top_level_ancestor_index(layers: &[LayerNode], target_id: u64) -> Option<usize> {
    layers.iter().position(|l| subtree_has_id(l, target_id))
}

fn find_layer(layers: &[LayerNode], id: u64) -> Option<&LayerNode> {
    for layer in layers {
        if layer.id == id {
            return Some(layer);
        }
        match &layer.kind {
            LayerKind::Group { children, .. } => {
                if let Some(found) = find_layer(children, id) {
                    return Some(found);
                }
            }
            LayerKind::Blend(blend) => {
                if let Some(found) = find_layer(&blend.keys, id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_layer_mut(layers: &mut [LayerNode], id: u64) -> Option<&mut LayerNode> {
    for layer in layers {
        if layer.id == id {
            return Some(layer);
        }
        match &mut layer.kind {
            LayerKind::Group { children, .. } => {
                if let Some(found) = find_layer_mut(children, id) {
                    return Some(found);
                }
            }
            LayerKind::Blend(blend) => {
                if let Some(found) = find_layer_mut(&mut blend.keys, id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn remove_layer_rec(layers: &mut Vec<LayerNode>, id: u64) -> bool {
    if let Some(pos) = layers.iter().position(|l| l.id == id) {
        layers.remove(pos);
        return true;
    }
    for layer in layers {
        if let LayerKind::Group { children, .. } = &mut layer.kind
            && remove_layer_rec(children, id)
        {
            return true;
        }
    }
    false
}

/// Maximum number of recently opened/exported files persisted in Painter open history.
pub const MAX_RECENT_FILES: usize = 12;

/// Recent file path remembered on the Splash screen and `File -> Open Recent` menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub path: String,
    pub file_name: String,
}

/// Persisted Painter open history & custom New Document presets (`$XDG_CONFIG_HOME/photon-cz/painter_history.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PainterHistoryStore {
    #[serde(default)]
    pub recent_files: Vec<RecentEntry>,
    #[serde(default)]
    pub recent_presets: Vec<SavedDocumentPreset>,
    #[serde(default)]
    pub user_presets: Vec<SavedDocumentPreset>,
    #[serde(default = "default_next_preset_id")]
    pub next_user_preset_id: u64,
}

impl Default for PainterHistoryStore {
    fn default() -> Self {
        Self {
            recent_files: Vec::new(),
            recent_presets: Vec::new(),
            user_presets: Vec::new(),
            next_user_preset_id: default_next_preset_id(),
        }
    }
}

impl PainterHistoryStore {
    /// Resolves the default persistence path (`$XDG_CONFIG_HOME/photon-painter/painter_history.json`).
    pub fn default_path() -> Option<PathBuf> {
        for var in ["PHOTON_PAINTER_HISTORY", "PHOTON_CZ_PAINTER_HISTORY"] {
            if let Ok(custom) = std::env::var(var)
                && !custom.trim().is_empty()
            {
                return Some(PathBuf::from(custom));
            }
        }
        let base = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            PathBuf::from(xdg)
        } else if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            PathBuf::from(home).join(".config")
        } else {
            PathBuf::from(std::env::var("APPDATA").ok().filter(|v| !v.trim().is_empty())?)
        };
        let primary = base.join("photon-painter/painter_history.json");
        if !primary.exists() {
            let legacy = base.join("photon-cz/painter_history.json");
            if legacy.exists() {
                return Some(legacy);
            }
        }
        Some(primary)
    }

    /// Loads persisted history from `path`, gracefully falling back to empty on missing/corrupt files.
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut store: Self = serde_json::from_str(&raw).unwrap_or_default();
        let mut deduped = Vec::with_capacity(store.recent_files.len());
        for entry in store.recent_files {
            if !entry.path.trim().is_empty() && !deduped.iter().any(|e: &RecentEntry| e.path == entry.path) {
                deduped.push(entry);
            }
        }
        deduped.truncate(MAX_RECENT_FILES);
        store.recent_files = deduped;
        store.recent_presets.truncate(4);
        store.next_user_preset_id = store.next_user_preset_id.max(1);
        store
    }

    /// Saves persisted history atomically (`temp file + rename`) to `path`.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, body)?;
        fs::rename(&tmp, path)
    }
}

/// Startup font strategy: loads **0 OS fonts** during startup (`Noto Sans` embedded only),
/// then lazily enumerates OS system fonts when Type tool or `painter.fonts.loadSystem` runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LazyFontCatalog {
    pub families: Vec<String>,
    pub system_loaded: bool,
    pub active_family: String,
}

impl Default for LazyFontCatalog {
    fn default() -> Self {
        Self { families: vec!["Noto Sans".to_string()], system_loaded: false, active_family: "Noto Sans".to_string() }
    }
}

impl LazyFontCatalog {
    pub fn ensure_system_fonts_loaded(&mut self) -> usize {
        if self.system_loaded {
            return self.families.len();
        }
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut unique: BTreeSet<String> = self.families.iter().cloned().collect();
        for face in db.faces() {
            for (family, _) in &face.families {
                let trimmed = family.trim();
                if !trimmed.is_empty() {
                    unique.insert(trimmed.to_string());
                }
            }
        }
        self.families = unique.into_iter().collect();
        self.system_loaded = true;
        self.families.len()
    }
}

/// Engine state slot owning open documents, Splash state, New Document modal state, and lazy font catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseScope {
    Single(Option<u64>),
    Others(Option<u64>),
    Right(Option<u64>),
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingUnsavedClose {
    pub scope: CloseScope,
    pub queue: Vec<u64>,
    pub closed_count: usize,
    pub needs_save_dialog: bool,
    pub for_app_exit: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PainterDocumentSlot {
    pub documents: Vec<PainterDocument>,
    pub active_id: Option<u64>,
    pub splash_open: bool,
    pub recent_files: Vec<RecentEntry>,
    pub right_sidebar_open: bool,
    pub right_active_group_tab: [usize; 2],
    pub right_flyout: Option<String>,
    pub next_doc_id: u64,
    pub fonts: LazyFontCatalog,
    #[serde(default)]
    pub new_doc_modal: Option<NewDocumentModalState>,
    #[serde(default)]
    pub modal_sync_seq: u64,
    #[serde(default)]
    pub last_preset_category: PresetCategory,
    #[serde(default)]
    pub recent_presets: Vec<SavedDocumentPreset>,
    #[serde(default)]
    pub user_presets: Vec<SavedDocumentPreset>,
    #[serde(default = "default_next_preset_id")]
    pub next_user_preset_id: u64,
    #[serde(skip)]
    pub history_storage_path: Option<PathBuf>,
    #[serde(skip)]
    pub pending_unsaved: Option<PendingUnsavedClose>,
    #[serde(skip)]
    pub(crate) opened_outside_history: BTreeSet<u64>,
    #[serde(skip)]
    pub(crate) closed_outside_history: BTreeSet<u64>,
}

const fn default_next_preset_id() -> u64 {
    1
}

impl Default for PainterDocumentSlot {
    fn default() -> Self {
        Self {
            documents: Vec::new(),
            active_id: None,
            splash_open: true,
            recent_files: Vec::new(),
            right_sidebar_open: true,
            right_active_group_tab: [0, 0],
            right_flyout: None,
            next_doc_id: 1,
            fonts: LazyFontCatalog::default(),
            new_doc_modal: None,
            modal_sync_seq: 0,
            last_preset_category: PresetCategory::Screen,
            recent_presets: Vec::new(),
            user_presets: Vec::new(),
            next_user_preset_id: 1,
            history_storage_path: None,
            pending_unsaved: None,
            opened_outside_history: BTreeSet::new(),
            closed_outside_history: BTreeSet::new(),
        }
    }
}

impl PainterDocumentSlot {
    /// Records that `doc_id` was added outside undo history (e.g. `painter.doc.open` or crash
    /// recovery) so Undo/Redo of earlier snapshots on other tabs never drops it.
    pub fn mark_opened_outside_history(&mut self, doc_id: u64) {
        self.closed_outside_history.remove(&doc_id);
        self.opened_outside_history.insert(doc_id);
    }

    /// Records that `doc_ids` were closed outside undo history (e.g. `closeOthers`/`closeAll`/
    /// `closeSaved`/`unsavedResolve`) so Undo/Redo never resurrects them.
    pub fn mark_closed_outside_history(&mut self, doc_ids: &[u64]) {
        for &id in doc_ids {
            self.opened_outside_history.remove(&id);
            self.closed_outside_history.insert(id);
        }
    }

    pub(crate) fn restore_history(live: &mut Self, snapshot: &Self) {
        let mut restored = snapshot.clone();
        // Preserve non-historical app/UI shell state from live so Undo/Redo never
        // rolls back sidebar layout, flyouts, modals, presets, recent files, or fonts.
        restored.right_sidebar_open = live.right_sidebar_open;
        restored.right_active_group_tab = live.right_active_group_tab;
        restored.right_flyout.clone_from(&live.right_flyout);
        restored.recent_files.clone_from(&live.recent_files);
        restored.fonts.clone_from(&live.fonts);
        restored.new_doc_modal.clone_from(&live.new_doc_modal);
        restored.modal_sync_seq = live.modal_sync_seq;
        restored.last_preset_category = live.last_preset_category;
        restored.recent_presets.clone_from(&live.recent_presets);
        restored.user_presets.clone_from(&live.user_presets);
        restored.next_user_preset_id = live.next_user_preset_id;
        restored.next_doc_id = live.next_doc_id.max(restored.next_doc_id);
        restored.history_storage_path.clone_from(&live.history_storage_path);
        restored.pending_unsaved.clone_from(&live.pending_unsaved);
        restored.opened_outside_history.clone_from(&live.opened_outside_history);
        restored.closed_outside_history.clone_from(&live.closed_outside_history);

        // Never resurrect documents closed outside undo history.
        restored.documents.retain(|doc| !live.closed_outside_history.contains(&doc.id));

        for doc in &mut restored.documents {
            if let Some(current) = live.documents.iter().find(|current| current.id == doc.id) {
                // Always preserve live camera/viewport state so Undo/Redo never jerks zoom/pan/rotation/mirror.
                doc.zoom_override = current.zoom_override;
                doc.pan = current.pan;
                doc.view_rotation_deg = current.view_rotation_deg;
                doc.view_mirror_h = current.view_mirror_h;
                doc.snapshots.clone_from(&current.snapshots);
                doc.next_snapshot_id = current.next_snapshot_id;
                doc.original_snapshot.clone_from(&current.original_snapshot);
                doc.last_saved_snapshot.clone_from(&current.last_saved_snapshot);

                if current.pixel_revision == doc.pixel_revision {
                    doc.dirty = current.dirty;
                    doc.file_path.clone_from(&current.file_path);
                    doc.title.clone_from(&current.title);
                }
            }
        }

        // Preserve documents opened outside undo history that did not exist when `snapshot` was taken.
        for live_doc in &live.documents {
            if live.opened_outside_history.contains(&live_doc.id)
                && !restored.documents.iter().any(|d| d.id == live_doc.id)
            {
                restored.documents.push(live_doc.clone());
            }
        }

        // Reconcile active_id and splash_open against the surviving document set.
        if restored.documents.is_empty() {
            restored.active_id = None;
            restored.splash_open = true;
        } else if restored.active_id.is_none_or(|id| !restored.documents.iter().any(|d| d.id == id)) {
            restored.active_id = live
                .active_id
                .filter(|id| restored.documents.iter().any(|d| d.id == *id))
                .or_else(|| restored.documents.last().map(|d| d.id));
            if restored.active_id.is_some() && !live.splash_open {
                restored.splash_open = false;
            }
        }

        *live = restored;
    }
}

impl PainterDocumentSlot {
    pub fn active_doc(&self) -> Option<&PainterDocument> {
        let id = self.active_id?;
        self.documents.iter().find(|d| d.id == id)
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut PainterDocument> {
        let id = self.active_id?;
        self.documents.iter_mut().find(|d| d.id == id)
    }

    pub fn create_document(&mut self, title: impl Into<String>, size: PixelSize, dpi: u16, background: Rgba8) -> u64 {
        let id = self.next_doc_id;
        self.next_doc_id = self.next_doc_id.saturating_add(1);
        let doc = PainterDocument::new(id, title, size, dpi, background);
        self.documents.push(doc);
        self.active_id = Some(id);
        self.splash_open = false;
        self.new_doc_modal = None;
        id
    }

    pub fn create_document_with_draft(&mut self, draft: &NewDocumentDraft) -> u64 {
        let id = self.next_doc_id;
        self.next_doc_id = self.next_doc_id.saturating_add(1);
        let doc = PainterDocument::new_with_draft(id, draft);
        self.record_recent_preset(draft);
        self.documents.push(doc);
        self.active_id = Some(id);
        self.splash_open = false;
        self.new_doc_modal = None;
        id
    }

    pub fn open_new_doc_modal(&mut self) {
        let idx = self.next_doc_id;
        let default_name = format!("Untitled-{idx}");
        let category = if self.last_preset_category == PresetCategory::Saved && self.user_presets.is_empty() {
            PresetCategory::Screen
        } else {
            self.last_preset_category
        };
        let mut draft = NewDocumentDraft { name: default_name, ..NewDocumentDraft::default() };
        let selected_preset_id = if let Some(last) = self.recent_presets.first() {
            last.apply_to(&mut draft);
            "recent-0".to_string()
        } else {
            "screen-1080p".to_string()
        };
        self.modal_sync_seq = self.modal_sync_seq.saturating_add(1);
        self.new_doc_modal = Some(NewDocumentModalState {
            search: String::new(),
            category,
            selected_preset_id,
            draft,
            sync_nonce: self.modal_sync_seq,
        });
    }

    pub fn close_new_doc_modal(&mut self) {
        self.new_doc_modal = None;
    }

    /// Attaches a disk backing file for Painter open history (`recent_files`, `recent_presets`, `user_presets`)
    /// and immediately hydrates existing entries from disk if present.
    pub fn attach_history_storage(&mut self, path: Option<PathBuf>) {
        if let Some(ref p) = path {
            let loaded = PainterHistoryStore::load(p);
            self.recent_files = loaded.recent_files;
            self.recent_presets = loaded.recent_presets;
            self.user_presets = loaded.user_presets;
            self.next_user_preset_id = self.next_user_preset_id.max(loaded.next_user_preset_id);
        }
        self.history_storage_path = path;
    }

    /// Writes current open history & presets to the attached storage path (no-op when headless/unattached).
    pub fn persist_history(&self) {
        let Some(ref path) = self.history_storage_path else {
            return;
        };
        let store = PainterHistoryStore {
            recent_files: self.recent_files.clone(),
            recent_presets: self.recent_presets.clone(),
            user_presets: self.user_presets.clone(),
            next_user_preset_id: self.next_user_preset_id,
        };
        let _ = store.save(path);
    }

    pub fn record_recent_preset(&mut self, draft: &NewDocumentDraft) {
        if let Some(pos) = self.recent_presets.iter().position(|r| r.matches_draft(draft)) {
            let item = self.recent_presets.remove(pos);
            self.recent_presets.insert(0, item);
            self.persist_history();
            return;
        }
        let label = format!("{} × {}", draft.width_px, draft.height_px);
        let entry = SavedDocumentPreset::from_draft(format!("recent-{}", self.next_doc_id), label, draft);
        self.recent_presets.insert(0, entry);
        self.recent_presets.truncate(4);
        self.persist_history();
    }

    pub fn save_user_preset(&mut self, draft: &NewDocumentDraft) -> String {
        let id = format!("user-{}", self.next_user_preset_id);
        self.next_user_preset_id = self.next_user_preset_id.saturating_add(1);
        let name = if draft.name.trim().is_empty() || draft.name.starts_with("Untitled") {
            format!("Custom {}×{}", draft.width_px, draft.height_px)
        } else {
            draft.name.trim().to_string()
        };
        self.user_presets.push(SavedDocumentPreset::from_draft(id.clone(), name, draft));
        self.last_preset_category = PresetCategory::Saved;
        self.persist_history();
        id
    }

    pub fn delete_user_preset(&mut self, id: &str) -> bool {
        let before = self.user_presets.len();
        self.user_presets.retain(|p| p.id != id);
        let removed = self.user_presets.len() != before;
        if removed && self.user_presets.is_empty() && self.last_preset_category == PresetCategory::Saved {
            self.last_preset_category = PresetCategory::Screen;
        }
        if removed {
            self.persist_history();
        }
        removed
    }

    pub fn remove_recent(&mut self, path: &str) -> bool {
        let before = self.recent_files.len();
        self.recent_files.retain(|e| e.path != path);
        let removed = self.recent_files.len() != before;
        if removed {
            self.persist_history();
        }
        removed
    }

    pub fn clear_recent(&mut self) {
        if !self.recent_files.is_empty() {
            self.recent_files.clear();
            self.persist_history();
        }
    }

    pub fn push_document(&mut self, doc: PainterDocument) -> u64 {
        self.push_document_with_focus(doc, true)
    }

    pub fn push_document_with_focus(&mut self, doc: PainterDocument, focus: bool) -> u64 {
        let id = self.push_document_batch_entry(doc);
        if self.documents.last().and_then(|d| d.file_path.as_deref()).is_some() {
            self.persist_history();
        }
        if focus {
            self.active_id = Some(id);
            self.splash_open = false;
        }
        id
    }

    /// Appends `doc` without changing `active_id` or persisting history (caller calls [`Self::persist_history`] once).
    pub fn push_document_batch_entry(&mut self, doc: PainterDocument) -> u64 {
        let id = doc.id;
        self.next_doc_id = self.next_doc_id.max(id.saturating_add(1));
        if let Some(path) = doc.file_path.as_deref() {
            self.record_recent_no_persist(Path::new(path));
        }
        self.documents.push(doc);
        id
    }

    pub fn record_recent(&mut self, path: &Path) {
        self.record_recent_no_persist(path);
        self.persist_history();
    }

    /// Updates in-memory MRU `recent_files` without flushing to disk (for batched multi-file opens).
    pub fn record_recent_no_persist(&mut self, path: &Path) {
        let normalized = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let path_str = normalized.to_string_lossy().into_owned();
        let file_name = normalized.file_name().map_or_else(|| path_str.clone(), |n| n.to_string_lossy().into_owned());
        self.recent_files.retain(|e| e.path != path_str);
        self.recent_files.insert(0, RecentEntry { path: path_str, file_name });
        self.recent_files.truncate(MAX_RECENT_FILES);
    }

    pub fn open_splash(&mut self) {
        self.splash_open = true;
    }

    pub fn select_document(&mut self, id: u64) -> bool {
        if self.documents.iter().any(|d| d.id == id) {
            self.active_id = Some(id);
            self.splash_open = false;
            true
        } else {
            false
        }
    }

    fn reconcile_active_after_close(&mut self, fallback_index: usize) {
        if let Some(active) = self.active_id
            && self.documents.iter().any(|d| d.id == active)
        {
            return;
        }
        let clamped = fallback_index.min(self.documents.len());
        self.active_id = self
            .documents
            .get(clamped)
            .or_else(|| clamped.checked_sub(1).and_then(|i| self.documents.get(i)))
            .map(|d| d.id);
        if self.active_id.is_none() {
            self.splash_open = true;
        }
    }

    pub fn close_by_id(&mut self, target_id: Option<u64>) -> bool {
        let Some(id) = target_id.or(self.active_id) else {
            return false;
        };
        let Some(idx) = self.documents.iter().position(|d| d.id == id) else {
            return false;
        };
        self.documents.remove(idx);
        if self.active_id == Some(id) {
            self.active_id = None;
            self.reconcile_active_after_close(idx);
        }
        true
    }

    pub fn close_active(&mut self) -> bool {
        self.close_by_id(None)
    }

    pub fn close_others(&mut self, keep_id: Option<u64>) -> usize {
        let Some(keep) = keep_id.or(self.active_id) else {
            return 0;
        };
        if !self.documents.iter().any(|d| d.id == keep) {
            return 0;
        }
        let before = self.documents.len();
        self.documents.retain(|d| d.id == keep);
        if self.active_id.is_some_and(|a| !self.documents.iter().any(|d| d.id == a)) {
            self.active_id = Some(keep);
        }
        before.saturating_sub(self.documents.len())
    }

    pub fn close_to_right(&mut self, target_id: Option<u64>) -> usize {
        let Some(anchor) = target_id.or(self.active_id) else {
            return 0;
        };
        let Some(pos) = self.documents.iter().position(|d| d.id == anchor) else {
            return 0;
        };
        let closed = self.documents.len().saturating_sub(pos + 1);
        self.documents.truncate(pos + 1);
        if self.active_id.is_some_and(|a| !self.documents.iter().any(|d| d.id == a)) {
            self.active_id = Some(anchor);
        }
        closed
    }

    pub fn close_saved(&mut self) -> usize {
        let prev_idx = self.active_id.and_then(|a| self.documents.iter().position(|d| d.id == a)).unwrap_or(0);
        let before = self.documents.len();
        self.documents.retain(|d| d.dirty);
        if self.active_id.is_some_and(|a| !self.documents.iter().any(|d| d.id == a)) {
            self.active_id = None;
            self.reconcile_active_after_close(prev_idx);
        } else if self.documents.is_empty() {
            self.active_id = None;
            self.splash_open = true;
        }
        before.saturating_sub(self.documents.len())
    }

    pub fn close_all(&mut self) -> usize {
        let closed = self.documents.len();
        self.documents.clear();
        self.active_id = None;
        self.splash_open = true;
        closed
    }

    pub fn dirty_targets_for_scope(&self, scope: &CloseScope) -> Vec<(u64, String)> {
        match *scope {
            CloseScope::Single(target_id) => {
                let Some(id) = target_id.or(self.active_id) else {
                    return Vec::new();
                };
                self.documents.iter().filter(|d| d.id == id && d.dirty).map(|d| (d.id, d.title.clone())).collect()
            }
            CloseScope::Others(keep_id) => {
                let Some(keep) = keep_id.or(self.active_id) else {
                    return Vec::new();
                };
                if !self.documents.iter().any(|d| d.id == keep) {
                    return Vec::new();
                }
                self.documents.iter().filter(|d| d.id != keep && d.dirty).map(|d| (d.id, d.title.clone())).collect()
            }
            CloseScope::Right(target_id) => {
                let Some(anchor) = target_id.or(self.active_id) else {
                    return Vec::new();
                };
                let Some(pos) = self.documents.iter().position(|d| d.id == anchor) else {
                    return Vec::new();
                };
                self.documents.iter().skip(pos + 1).filter(|d| d.dirty).map(|d| (d.id, d.title.clone())).collect()
            }
            CloseScope::All => self.documents.iter().filter(|d| d.dirty).map(|d| (d.id, d.title.clone())).collect(),
        }
    }

    pub fn close_by_scope(&mut self, scope: &CloseScope) -> usize {
        match *scope {
            CloseScope::Single(target_id) => usize::from(self.close_by_id(target_id)),
            CloseScope::Others(keep_id) => self.close_others(keep_id),
            CloseScope::Right(target_id) => self.close_to_right(target_id),
            CloseScope::All => self.close_all(),
        }
    }
}

/// Convenience helper for wrapping pre-decoded RGBA buffers as [`Arc<Vec<u8>>`] when caching.
pub type SharedRgbaBuffer = Arc<Vec<u8>>;

/// Normalizes an angle in degrees into `(-180.0, 180.0]` (non-finite becomes `0.0`).
pub fn normalize_deg(deg: f32) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    let mut a = deg.rem_euclid(360.0);
    if a > 180.0 {
        a -= 360.0;
    }
    a
}

#[cfg(test)]
mod history_scope_tests {
    use photon_painter_engine_core::{CommandInvocation, Install, Session};
    use serde_json::json;

    use super::PainterDocumentSlot;

    #[test]
    fn undo_redo_preserves_viewport_and_ui_shell_state() {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut session = Session::from_install(install);

        assert!(
            session.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 }))).is_ok()
        );
        assert!(session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "L2" }))).is_ok());

        // Mutate live viewport & UI shell state after the undoable edit.
        if let Ok(slot) = session.slot_mut::<PainterDocumentSlot>() {
            slot.right_sidebar_open = false;
            slot.right_active_group_tab = [1, 2];
            slot.right_flyout = Some("brushes".to_string());
            if let Some(doc) = slot.active_doc_mut() {
                doc.zoom_override = Some(3.5);
                doc.pan = [42.0, -18.0];
                doc.view_rotation_deg = 25.0;
                doc.view_mirror_h = true;
            }
        }

        // Undo should roll back the added layer, while keeping camera & UI shell untouched.
        assert!(session.execute(CommandInvocation::new("engine.history.undo", json!({}))).is_ok());
        let ok_after_undo = session.slot::<PainterDocumentSlot>().ok().is_some_and(|slot| {
            let doc = slot.active_doc();
            !slot.right_sidebar_open
                && slot.right_active_group_tab == [1, 2]
                && slot.right_flyout.as_deref() == Some("brushes")
                && doc.is_some_and(|d| {
                    d.layers.len() == 1
                        && d.zoom_override == Some(3.5)
                        && d.pan == [42.0, -18.0]
                        && (d.view_rotation_deg - 25.0).abs() < 1e-4
                        && d.view_mirror_h
                })
        });
        assert!(ok_after_undo, "undo must preserve live viewport and UI shell state");
    }
}
