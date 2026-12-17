//! Document presets, unit conversions, and logical New Document modal state (`L2`, zero GUI).
//!
//! Ported and adapted from `photon-painter`'s two-pane New Document model (`PresetCategory`,
//! `DocUnit`, `DocBgPreset`, `DocBgMode`, saved user presets, and recent presets).

use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};

use crate::doc::ColorMode;
use crate::geom::PixelSize;

/// Categories organizing built-in and saved canvas presets in the New Document modal dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetCategory {
    #[default]
    Screen,
    Mobile,
    Social,
    Web,
    Print,
    Photo,
    Icons,
    Saved,
}

impl PresetCategory {
    pub const BUILTIN: [Self; 7] =
        [Self::Screen, Self::Mobile, Self::Social, Self::Web, Self::Print, Self::Photo, Self::Icons];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Mobile => "mobile",
            Self::Social => "social",
            Self::Web => "web",
            Self::Print => "print",
            Self::Photo => "photo",
            Self::Icons => "icons",
            Self::Saved => "saved",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "screen" => Some(Self::Screen),
            "mobile" => Some(Self::Mobile),
            "social" => Some(Self::Social),
            "web" => Some(Self::Web),
            "print" => Some(Self::Print),
            "photo" => Some(Self::Photo),
            "icons" => Some(Self::Icons),
            "saved" => Some(Self::Saved),
            _ => None,
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Screen => "painter.new_doc.cat.screen",
            Self::Mobile => "painter.new_doc.cat.mobile",
            Self::Social => "painter.new_doc.cat.social",
            Self::Web => "painter.new_doc.cat.web",
            Self::Print => "painter.new_doc.cat.print",
            Self::Photo => "painter.new_doc.cat.photo",
            Self::Icons => "painter.new_doc.cat.icons",
            Self::Saved => "painter.new_doc.cat.saved",
        }
    }
}

/// Physical or pixel dimension display unit in the New Document dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocUnit {
    #[default]
    Pixels,
    Millimeters,
    Centimeters,
    Inches,
}

impl DocUnit {
    pub const ALL: [Self; 4] = [Self::Pixels, Self::Millimeters, Self::Centimeters, Self::Inches];

    pub const fn key(self) -> &'static str {
        self.suffix()
    }

    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Pixels => "px",
            Self::Millimeters => "mm",
            Self::Centimeters => "cm",
            Self::Inches => "in",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "px" | "pixels" => Some(Self::Pixels),
            "mm" | "millimeters" => Some(Self::Millimeters),
            "cm" | "centimeters" => Some(Self::Centimeters),
            "in" | "inches" => Some(Self::Inches),
            _ => None,
        }
    }
}

/// Initial canvas background fill preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocBgPreset {
    #[default]
    White,
    Black,
    Transparent,
}

impl DocBgPreset {
    pub const ALL: [Self; 3] = [Self::White, Self::Black, Self::Transparent];

    pub const fn key(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::Black => "black",
            Self::Transparent => "transparent",
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::White => "painter.new_doc.bg_white",
            Self::Black => "painter.new_doc.bg_black",
            Self::Transparent => "painter.new_doc.bg_transparent",
        }
    }

    pub const fn rgba(self) -> Rgba8 {
        match self {
            Self::White => Rgba8::rgb(255, 255, 255),
            Self::Black => Rgba8::rgb(0, 0, 0),
            Self::Transparent => Rgba8::rgba(0, 0, 0, 0),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "white" => Some(Self::White),
            "black" => Some(Self::Black),
            "transparent" => Some(Self::Transparent),
            _ => None,
        }
    }
}

/// How initial background is structured inside the created layer stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocBgMode {
    #[default]
    AsFirstLayer,
    AsCanvasColor,
}

impl DocBgMode {
    pub const ALL: [Self; 2] = [Self::AsFirstLayer, Self::AsCanvasColor];

    pub const fn key(self) -> &'static str {
        match self {
            Self::AsFirstLayer => "first_layer",
            Self::AsCanvasColor => "canvas_color",
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::AsFirstLayer => "painter.new_doc.bg_first_layer",
            Self::AsCanvasColor => "painter.new_doc.bg_canvas_color",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "first_layer" | "as_first_layer" => Some(Self::AsFirstLayer),
            "canvas_color" | "as_canvas_color" => Some(Self::AsCanvasColor),
            _ => None,
        }
    }
}

/// Built-in canvas preset descriptor shown in the left pane of New Document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentPreset {
    pub id: &'static str,
    pub category: PresetCategory,
    pub title: &'static str,
    pub size: PixelSize,
    pub dpi: u16,
    pub unit: DocUnit,
}

const fn preset(
    id: &'static str,
    category: PresetCategory,
    title: &'static str,
    width: u32,
    height: u32,
    dpi: u16,
    unit: DocUnit,
) -> DocumentPreset {
    DocumentPreset { id, category, title, size: PixelSize { width, height }, dpi, unit }
}

const BUILT_IN_PRESETS: &[DocumentPreset] = &[
    // Screen
    preset("screen-720p", PresetCategory::Screen, "720p", 1280, 720, 72, DocUnit::Pixels),
    preset("screen-1080p", PresetCategory::Screen, "1080p", 1920, 1080, 72, DocUnit::Pixels),
    preset("screen-1440p", PresetCategory::Screen, "1440p", 2560, 1440, 72, DocUnit::Pixels),
    preset("screen-4k", PresetCategory::Screen, "4K UHD", 3840, 2160, 72, DocUnit::Pixels),
    preset("screen-8k", PresetCategory::Screen, "8K UHD", 7680, 4320, 72, DocUnit::Pixels),
    preset("screen-ultrawide", PresetCategory::Screen, "Ultrawide", 3440, 1440, 72, DocUnit::Pixels),
    preset("screen-square-2048", PresetCategory::Screen, "Square 2K", 2048, 2048, 150, DocUnit::Pixels),
    // Mobile
    preset("mob-iphone16", PresetCategory::Mobile, "iPhone 16", 1179, 2556, 72, DocUnit::Pixels),
    preset("mob-iphone16pm", PresetCategory::Mobile, "iPhone 16 Pro Max", 1320, 2868, 72, DocUnit::Pixels),
    preset("mob-android-fhd", PresetCategory::Mobile, "Android FHD", 1080, 1920, 72, DocUnit::Pixels),
    preset("mob-android-tall", PresetCategory::Mobile, "Android Phone", 1080, 2400, 72, DocUnit::Pixels),
    preset("mob-ipad11", PresetCategory::Mobile, "iPad 11\"", 1640, 2360, 72, DocUnit::Pixels),
    preset("mob-ipadpro", PresetCategory::Mobile, "iPad Pro 13\"", 2064, 2752, 72, DocUnit::Pixels),
    // Social
    preset("soc-post", PresetCategory::Social, "Social Post", 1080, 1080, 72, DocUnit::Pixels),
    preset("soc-portrait", PresetCategory::Social, "Portrait Post", 1080, 1350, 72, DocUnit::Pixels),
    preset("soc-story", PresetCategory::Social, "Story / Reel", 1080, 1920, 72, DocUnit::Pixels),
    preset("soc-yt-thumb", PresetCategory::Social, "YouTube Thumb", 1280, 720, 72, DocUnit::Pixels),
    preset("soc-yt-banner", PresetCategory::Social, "YouTube Banner", 2560, 1440, 72, DocUnit::Pixels),
    preset("soc-x-header", PresetCategory::Social, "X Header", 1500, 500, 72, DocUnit::Pixels),
    // Web
    preset("web-page", PresetCategory::Web, "Web Page", 1440, 900, 72, DocUnit::Pixels),
    preset("web-og", PresetCategory::Web, "Link Preview", 1200, 630, 72, DocUnit::Pixels),
    preset("web-email", PresetCategory::Web, "Email Header", 600, 200, 72, DocUnit::Pixels),
    preset("web-leader", PresetCategory::Web, "Leaderboard Ad", 728, 90, 72, DocUnit::Pixels),
    preset("web-mrec", PresetCategory::Web, "Medium Rect Ad", 300, 250, 72, DocUnit::Pixels),
    // Print (300 PPI)
    preset("print-a6", PresetCategory::Print, "A6", 1240, 1748, 300, DocUnit::Millimeters),
    preset("print-a5", PresetCategory::Print, "A5", 1748, 2480, 300, DocUnit::Millimeters),
    preset("print-a4", PresetCategory::Print, "A4", 2480, 3508, 300, DocUnit::Millimeters),
    preset("print-a3", PresetCategory::Print, "A3", 3508, 4961, 300, DocUnit::Millimeters),
    preset("print-a2", PresetCategory::Print, "A2", 4961, 7016, 300, DocUnit::Millimeters),
    preset("print-letter", PresetCategory::Print, "US Letter", 2550, 3300, 300, DocUnit::Inches),
    preset("print-legal", PresetCategory::Print, "US Legal", 2550, 4200, 300, DocUnit::Inches),
    preset("print-tabloid", PresetCategory::Print, "Tabloid", 3300, 5100, 300, DocUnit::Inches),
    // Photo (300 PPI)
    preset("photo-4x6", PresetCategory::Photo, "4 × 6 in", 1800, 1200, 300, DocUnit::Inches),
    preset("photo-5x7", PresetCategory::Photo, "5 × 7 in", 2100, 1500, 300, DocUnit::Inches),
    preset("photo-8x10", PresetCategory::Photo, "8 × 10 in", 3000, 2400, 300, DocUnit::Inches),
    preset("photo-10x15", PresetCategory::Photo, "10 × 15 cm", 1772, 1181, 300, DocUnit::Centimeters),
    preset("photo-3x2", PresetCategory::Photo, "Photo 3:2", 6000, 4000, 300, DocUnit::Pixels),
    // Icons & Games
    preset("icon-1024", PresetCategory::Icons, "App Icon 1024", 1024, 1024, 72, DocUnit::Pixels),
    preset("icon-512", PresetCategory::Icons, "App Icon 512", 512, 512, 72, DocUnit::Pixels),
    preset("tex-2048", PresetCategory::Icons, "Texture 2K", 2048, 2048, 72, DocUnit::Pixels),
    preset("tex-4096", PresetCategory::Icons, "Texture 4K", 4096, 4096, 72, DocUnit::Pixels),
    preset("sprite-512", PresetCategory::Icons, "Sprite Sheet", 512, 512, 72, DocUnit::Pixels),
    preset("tile-64", PresetCategory::Icons, "Pixel Tile 64", 64, 64, 72, DocUnit::Pixels),
];

/// Returns all built-in New Document presets across categories.
pub fn built_in_presets() -> &'static [DocumentPreset] {
    BUILT_IN_PRESETS
}

/// Converts pixel length to physical or pixel unit using document DPI/PPI.
pub fn px_to_unit(px: u32, ppi: u16, unit: DocUnit) -> f64 {
    let ppi = f64::from(ppi.max(1));
    match unit {
        DocUnit::Pixels => f64::from(px),
        DocUnit::Inches => f64::from(px) / ppi,
        DocUnit::Centimeters => (f64::from(px) / ppi) * 2.54,
        DocUnit::Millimeters => (f64::from(px) / ppi) * 25.4,
    }
}

/// Converts unit value to clamped integer pixels (`16..=30000`).
pub fn unit_to_px(val: f64, ppi: u16, unit: DocUnit) -> u32 {
    let ppi = f64::from(ppi.max(1));
    let px = match unit {
        DocUnit::Pixels => val,
        DocUnit::Inches => val * ppi,
        DocUnit::Centimeters => (val / 2.54) * ppi,
        DocUnit::Millimeters => (val / 25.4) * ppi,
    };
    px.round().clamp(16.0, 30_000.0) as u32
}

/// Formats one dimension cleanly for numeric inputs and card captions.
pub fn format_unit_dim(px: u32, ppi: u16, unit: DocUnit) -> String {
    match unit {
        DocUnit::Pixels => format!("{px}"),
        DocUnit::Millimeters => format!("{:.0}", px_to_unit(px, ppi, unit)),
        DocUnit::Centimeters | DocUnit::Inches => {
            let v = px_to_unit(px, ppi, unit);
            let s = format!("{v:.1}");
            s.strip_suffix(".0").unwrap_or(&s).to_owned()
        }
    }
}

/// Formats `W × H unit` caption shown under preset thumbnails.
pub fn format_size_label(w: u32, h: u32, ppi: u16, unit: DocUnit) -> String {
    format!("{} × {} {}", format_unit_dim(w, ppi, unit), format_unit_dim(h, ppi, unit), unit.suffix())
}

/// Formats byte estimate per raster layer (`KiB` or `MiB`).
pub fn format_bytes_human(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KiB", (bytes as f64 / 1024.0).max(1.0))
    }
}

/// Multi-word preset search matcher across preset title, category label, and dimensions.
pub fn preset_matches_search(
    name: &str,
    group_name: &str,
    width_px: u32,
    height_px: u32,
    shown_size: &str,
    query: &str,
) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let name_l = name.to_ascii_lowercase();
    let group_l = group_name.to_ascii_lowercase();
    let shown_l = shown_size.to_ascii_lowercase();
    let px_a = format!("{width_px}x{height_px}");
    let px_b = format!("{width_px} x {height_px}");
    q.split_whitespace().all(|word| {
        let w = word.to_ascii_lowercase();
        let has_digit = w.chars().any(|c| c.is_ascii_digit());
        name_l.contains(&w)
            || group_l.contains(&w)
            || (has_digit && (px_a.contains(&w) || px_b.contains(&w) || shown_l.contains(&w)))
    })
}

/// Editable draft inside the engine-owned New Document modal dialog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDocumentDraft {
    pub name: String,
    pub width_px: u32,
    pub height_px: u32,
    pub ppi: u16,
    pub unit: DocUnit,
    pub color_mode: ColorMode,
    pub bg_preset: DocBgPreset,
    pub bg_mode: DocBgMode,
    pub add_empty_layer: bool,
}

impl Default for NewDocumentDraft {
    fn default() -> Self {
        Self {
            name: "Untitled-1".to_string(),
            width_px: 1920,
            height_px: 1080,
            ppi: 72,
            unit: DocUnit::Pixels,
            color_mode: ColorMode::Rgb8,
            bg_preset: DocBgPreset::White,
            bg_mode: DocBgMode::AsFirstLayer,
            add_empty_layer: true,
        }
    }
}

impl NewDocumentDraft {
    pub fn estimated_layer_bytes(&self) -> u64 {
        u64::from(self.width_px) * u64::from(self.height_px) * self.color_mode.bytes_per_pixel()
    }
}

/// Saved or recently used New Document preset stored in `PainterDocumentSlot`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDocumentPreset {
    pub id: String,
    pub name: String,
    pub width_px: u32,
    pub height_px: u32,
    pub ppi: u16,
    pub unit: DocUnit,
    pub color_mode: ColorMode,
    pub bg_preset: DocBgPreset,
    pub bg_mode: DocBgMode,
    pub add_empty_layer: bool,
}

impl SavedDocumentPreset {
    pub fn apply_to(&self, draft: &mut NewDocumentDraft) {
        draft.width_px = self.width_px;
        draft.height_px = self.height_px;
        draft.ppi = self.ppi;
        draft.unit = self.unit;
        draft.color_mode = self.color_mode;
        draft.bg_preset = self.bg_preset;
        draft.bg_mode = self.bg_mode;
        draft.add_empty_layer = self.add_empty_layer;
    }

    pub fn from_draft(id: String, name: String, d: &NewDocumentDraft) -> Self {
        Self {
            id,
            name,
            width_px: d.width_px,
            height_px: d.height_px,
            ppi: d.ppi,
            unit: d.unit,
            color_mode: d.color_mode,
            bg_preset: d.bg_preset,
            bg_mode: d.bg_mode,
            add_empty_layer: d.add_empty_layer,
        }
    }

    pub fn matches_draft(&self, d: &NewDocumentDraft) -> bool {
        self.width_px == d.width_px
            && self.height_px == d.height_px
            && self.ppi == d.ppi
            && self.color_mode == d.color_mode
            && self.bg_preset == d.bg_preset
            && self.bg_mode == d.bg_mode
    }
}

/// Engine-owned active New Document modal state (`None` = closed, CLI + GUI parity).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDocumentModalState {
    pub search: String,
    pub category: PresetCategory,
    pub selected_preset_id: String,
    pub draft: NewDocumentDraft,
    /// Monotonically incremented whenever a preset/reset/swap modifies dimensions externally.
    pub sync_nonce: u64,
}

impl Default for NewDocumentModalState {
    fn default() -> Self {
        Self {
            search: String::new(),
            category: PresetCategory::Screen,
            selected_preset_id: "screen-1080p".to_string(),
            draft: NewDocumentDraft::default(),
            sync_nonce: 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_conversion_round_trips_a4_at_300_ppi() {
        let mm_w = px_to_unit(2480, 300, DocUnit::Millimeters);
        assert!((mm_w - 210.0).abs() < 0.2);
        assert_eq!(unit_to_px(210.0, 300, DocUnit::Millimeters), 2480);
    }

    #[test]
    fn preset_search_matches_name_category_and_dimensions() {
        assert!(preset_matches_search("A4", "Print", 2480, 3508, "210 × 297 mm", "print 210"));
        assert!(preset_matches_search("1080p", "Screen", 1920, 1080, "1920 × 1080 px", "1920"));
        assert!(!preset_matches_search("1080p", "Screen", 1920, 1080, "1920 × 1080 px", "4k"));
    }
}
