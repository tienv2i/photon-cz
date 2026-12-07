//! Document, layered tree, recent-file tracking, and startup lazy font catalog (`L2`, zero GUI).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use photon_cz_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::color::BlendMode;
use crate::geom::{PixelRect, PixelSize};
use crate::selection::SelectionMask;
use crate::surface::TiledSurface;

/// Document color workspace model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    #[default]
    Rgb8,
    Rgb16,
    Rgb32f,
    Cmyk8,
    Grayscale8,
}

/// Content carried by a [`LayerNode`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayerKind {
    Raster(TiledSurface),
    Vector,
    Text { body: String, family: String, size_pt: u16 },
    Group { children: Vec<LayerNode>, pass_through: bool },
    SolidFill { color: Rgba8 },
}

impl LayerKind {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Raster(_) => "Raster",
            Self::Vector => "Vector",
            Self::Text { .. } => "Text",
            Self::Group { .. } => "Group",
            Self::SolidFill { .. } => "Fill",
        }
    }
}

/// Single layer entry inside a layered painting document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerNode {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub opacity: f32,
    pub blend: BlendMode,
    pub kind: LayerKind,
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
    pub layers: Vec<LayerNode>,
    pub active_layer_id: Option<u64>,
    #[serde(default)]
    pub selection: Option<SelectionMask>,
    pub dirty: bool,
    pub revision: u64,
    pub zoom_override: Option<f32>,
    pub pan: [f32; 2],
    next_layer_id: u64,
}

impl PainterDocument {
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
        let bg_layer = LayerNode {
            id: 1,
            name: "Background".to_string(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            kind: LayerKind::Raster(initial_surface),
        };
        Self {
            id,
            title: title.into(),
            file_path: None,
            size,
            dpi: dpi.max(1),
            color_mode: ColorMode::Rgb8,
            background,
            layers: vec![bg_layer],
            active_layer_id: Some(1),
            selection: None,
            dirty: false,
            revision: 1,
            zoom_override: None,
            pan: [0.0, 0.0],
            next_layer_id: 2,
        }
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
        Self {
            id,
            title: title.into(),
            file_path,
            size,
            dpi: 72,
            color_mode: ColorMode::Rgb8,
            background: Rgba8::rgba(0, 0, 0, 0),
            layers,
            active_layer_id,
            selection: None,
            dirty: false,
            revision: 1,
            zoom_override: None,
            pan: [0.0, 0.0],
            next_layer_id: next_id.max(1),
        }
    }

    /// Marks pixel/layer tree changed and advances `revision` for GPU cache invalidation.
    pub fn touch(&mut self) {
        self.dirty = true;
        self.revision = self.revision.saturating_add(1);
    }

    /// Appends a new empty raster layer on top of the stack and selects it.
    pub fn add_raster_layer(&mut self, name: Option<String>) -> u64 {
        let id = self.next_layer_id;
        self.next_layer_id = self.next_layer_id.saturating_add(1);
        let label = name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("Layer {id}"));
        self.layers.push(LayerNode {
            id,
            name: label,
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            kind: LayerKind::Raster(TiledSurface::empty()),
        });
        self.active_layer_id = Some(id);
        self.touch();
        id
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

    /// Crops canvas to `crop_rect` (clipped to `1..=w x 1..=h`), translating & clipping raster layers.
    pub fn crop_to(&mut self, crop_rect: PixelRect) -> bool {
        let clipped = crop_rect.intersect(&PixelRect::from_size(self.size));
        if clipped.is_empty() {
            return false;
        }
        let new_size = PixelSize { width: clipped.width(), height: clipped.height() };
        let new_bounds = PixelRect::from_size(new_size);
        let dx = -clipped.x0;
        let dy = -clipped.y0;
        translate_layers_rec(&mut self.layers, dx, dy, Some(new_bounds));
        self.size = new_size;
        self.selection = None;
        self.pan = [0.0, 0.0];
        self.touch();
        true
    }
}

fn translate_layers_rec(layers: &mut [LayerNode], dx: i32, dy: i32, clip: Option<PixelRect>) {
    for l in layers {
        match &mut l.kind {
            LayerKind::Raster(surf) => *surf = surf.translated(dx, dy, clip),
            LayerKind::Group { children, .. } => translate_layers_rec(children, dx, dy, clip),
            _ => {}
        }
    }
}

fn assign_missing_ids(layers: &[LayerNode], next_id: &mut u64) {
    for l in layers {
        *next_id = (*next_id).max(l.id.saturating_add(1));
        if let LayerKind::Group { children, .. } = &l.kind {
            assign_missing_ids(children, next_id);
        }
    }
}

fn find_layer(layers: &[LayerNode], id: u64) -> Option<&LayerNode> {
    for layer in layers {
        if layer.id == id {
            return Some(layer);
        }
        if let LayerKind::Group { children, .. } = &layer.kind
            && let Some(found) = find_layer(children, id)
        {
            return Some(found);
        }
    }
    None
}

fn find_layer_mut(layers: &mut [LayerNode], id: u64) -> Option<&mut LayerNode> {
    for layer in layers {
        if layer.id == id {
            return Some(layer);
        }
        if let LayerKind::Group { children, .. } = &mut layer.kind
            && let Some(found) = find_layer_mut(children, id)
        {
            return Some(found);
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

/// Standard canvas dimension preset shown on the Splash screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentPreset {
    pub id: &'static str,
    pub title: &'static str,
    pub size: PixelSize,
    pub dpi: u16,
}

const BUILT_IN_PRESETS: &[DocumentPreset] = &[
    DocumentPreset { id: "hd_1080p", title: "HD 1080p", size: PixelSize { width: 1920, height: 1080 }, dpi: 72 },
    DocumentPreset { id: "4k_uhd", title: "4K UHD", size: PixelSize { width: 3840, height: 2160 }, dpi: 72 },
    DocumentPreset { id: "a4_print", title: "A4 Print", size: PixelSize { width: 2480, height: 3508 }, dpi: 300 },
    DocumentPreset { id: "square_2k", title: "Square 2048", size: PixelSize { width: 2048, height: 2048 }, dpi: 150 },
];

pub fn built_in_presets() -> &'static [DocumentPreset] {
    BUILT_IN_PRESETS
}

/// Recent file path remembered on the Splash screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub path: String,
    pub file_name: String,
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

/// Engine state slot owning open documents, Splash state, and lazy font catalog.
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
        }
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
        id
    }

    pub fn push_document(&mut self, doc: PainterDocument) -> u64 {
        let id = doc.id;
        self.next_doc_id = self.next_doc_id.max(id.saturating_add(1));
        if let Some(path) = doc.file_path.as_deref() {
            self.record_recent(Path::new(path));
        }
        self.documents.push(doc);
        self.active_id = Some(id);
        self.splash_open = false;
        id
    }

    pub fn record_recent(&mut self, path: &Path) {
        let path_str = path.to_string_lossy().into_owned();
        let file_name = path.file_name().map_or_else(|| path_str.clone(), |n| n.to_string_lossy().into_owned());
        self.recent_files.retain(|e| e.path != path_str);
        self.recent_files.insert(0, RecentEntry { path: path_str, file_name });
        self.recent_files.truncate(8);
    }

    pub fn open_splash(&mut self) {
        self.splash_open = true;
    }

    pub fn close_active(&mut self) -> bool {
        let Some(id) = self.active_id else {
            return false;
        };
        self.documents.retain(|d| d.id != id);
        self.active_id = self.documents.last().map(|d| d.id);
        if self.active_id.is_none() {
            self.splash_open = true;
        }
        true
    }
}

/// Convenience helper for wrapping pre-decoded RGBA buffers as [`Arc<Vec<u8>>`] when caching.
pub type SharedRgbaBuffer = Arc<Vec<u8>>;
