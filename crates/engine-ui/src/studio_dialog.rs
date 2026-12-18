//! Pure logical state and specs for interactive 5-region Canvas Studio Dialogs (`L1`, zero GUI).
//!
//! Shared across heavy interactive filter/develop workspaces such as Liquify and Camera Raw so
//! CLI, automation, `ui-kit`, and `ui-iced-kit` operate on one unified domain-agnostic contract.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{DialogFieldSpec, I18nCatalog, IconId, Locale};

/// Minimum allowed split divider ratio (`5%`) so neither side collapses completely.
pub const STUDIO_SPLIT_MIN: f32 = 0.05;
/// Maximum allowed split divider ratio (`95%`) so neither side collapses completely.
pub const STUDIO_SPLIT_MAX: f32 = 0.95;

/// Preview comparison mode inside a [`StudioDialogState`] canvas stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioViewMode {
    /// Show the live processed result (`after_tiles`).
    #[default]
    Result,
    /// Show the unmodified original (`before_tiles`).
    Before,
    /// Side-by-side split (left = Before, right = After) with draggable vertical divider.
    SplitHorizontal,
    /// Top-bottom split (top = Before, bottom = After) with draggable horizontal divider.
    SplitVertical,
    /// Show the processed result with the sparse mask overlay tinted on top.
    MaskOverlay,
}

impl StudioViewMode {
    pub const ALL: &'static [Self] =
        &[Self::Result, Self::Before, Self::SplitHorizontal, Self::SplitVertical, Self::MaskOverlay];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Result => "result",
            Self::Before => "before",
            Self::SplitHorizontal => "split_h",
            Self::SplitVertical => "split_v",
            Self::MaskOverlay => "mask_overlay",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "result" | "after" => Some(Self::Result),
            "before" | "original" => Some(Self::Before),
            "split_h" | "split_horizontal" | "side_by_side" => Some(Self::SplitHorizontal),
            "split_v" | "split_vertical" | "top_bottom" => Some(Self::SplitVertical),
            "mask" | "mask_overlay" => Some(Self::MaskOverlay),
            _ => None,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Result => "painter.studio.view_result",
            Self::Before => "painter.studio.view_before",
            Self::SplitHorizontal => "painter.studio.view_split_h",
            Self::SplitVertical => "painter.studio.view_split_v",
            Self::MaskOverlay => "painter.studio.view_mask",
        }
    }

    pub const fn is_split(self) -> bool {
        matches!(self, Self::SplitHorizontal | Self::SplitVertical)
    }

    pub const fn shows_before_only(self) -> bool {
        matches!(self, Self::Before)
    }

    pub const fn shows_mask_overlay(self) -> bool {
        matches!(self, Self::MaskOverlay)
    }
}

/// Left sidebar presentation mode inside a [`StudioDialogState`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioLeftMode {
    /// Compact vertical icon tool rail (`48 px`, e.g. Liquify warp/mask tools).
    #[default]
    ToolRail,
    /// Wider collapsible panel (`216 px`, e.g. Camera Raw Presets + Local Masks).
    Panel,
}

/// One tool item rendered in the left sidebar tool rail of a Canvas Studio Dialog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioToolItemSpec {
    pub id: String,
    pub icon: IconId,
    pub label: String,
    #[serde(default)]
    pub label_key: Option<String>,
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl StudioToolItemSpec {
    pub fn resolved_label(&self, i18n: &I18nCatalog, locale: Locale) -> String {
        self.label_key.as_deref().map_or_else(|| self.label.clone(), |k| i18n.tr(locale, k))
    }
}

/// One collapsible accordion section rendered inside the right sidebar of a Canvas Studio Dialog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioSectionSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_key: Option<String>,
    #[serde(default = "default_true")]
    pub expanded: bool,
    #[serde(default)]
    pub fields: Vec<DialogFieldSpec>,
}

impl StudioSectionSpec {
    pub fn resolved_title(&self, i18n: &I18nCatalog, locale: Locale) -> String {
        self.title_key.as_deref().map_or_else(|| self.title.clone(), |k| i18n.tr(locale, k))
    }
}

/// Logical state of an interactive 5-region Canvas Studio Dialog (`L1`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioDialogState {
    pub id: u64,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub title_key: Option<String>,
    #[serde(default)]
    pub left_mode: StudioLeftMode,
    #[serde(default)]
    pub left_collapsed: bool,
    #[serde(default)]
    pub right_collapsed: bool,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub view_mode: StudioViewMode,
    #[serde(default = "default_split_ratio")]
    pub split_ratio: f32,
    #[serde(default = "default_true")]
    pub live_preview: bool,
    #[serde(default = "default_zoom_pct")]
    pub zoom_pct: f32,
    #[serde(default)]
    pub active_tool_id: String,
    #[serde(default)]
    pub tools: Vec<StudioToolItemSpec>,
    #[serde(default)]
    pub top_controls: Vec<DialogFieldSpec>,
    #[serde(default)]
    pub sections: Vec<StudioSectionSpec>,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
    #[serde(default)]
    pub reset_fields: BTreeMap<String, Value>,
    pub confirm_command: String,
    #[serde(default)]
    pub cancel_command: Option<String>,
    #[serde(default)]
    pub preview_command: Option<String>,
    #[serde(default)]
    pub can_undo: bool,
    #[serde(default)]
    pub can_redo: bool,
    #[serde(default = "default_true")]
    pub can_apply: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

const fn default_true() -> bool {
    true
}

const fn default_split_ratio() -> f32 {
    0.5
}

const fn default_zoom_pct() -> f32 {
    100.0
}

impl StudioDialogState {
    /// Creates a new studio dialog state with safe defaults (`live_preview = true`, `split_ratio = 0.5`).
    pub fn new(
        id: u64,
        kind: impl Into<String>,
        title: impl Into<String>,
        title_key: Option<String>,
        confirm_command: impl Into<String>,
    ) -> Self {
        Self {
            id,
            kind: kind.into(),
            title: title.into(),
            title_key,
            left_mode: StudioLeftMode::ToolRail,
            left_collapsed: false,
            right_collapsed: false,
            maximized: false,
            view_mode: StudioViewMode::Result,
            split_ratio: default_split_ratio(),
            live_preview: true,
            zoom_pct: default_zoom_pct(),
            active_tool_id: String::new(),
            tools: Vec::new(),
            top_controls: Vec::new(),
            sections: Vec::new(),
            fields: BTreeMap::new(),
            reset_fields: BTreeMap::new(),
            confirm_command: confirm_command.into(),
            cancel_command: None,
            preview_command: None,
            can_undo: false,
            can_redo: false,
            can_apply: true,
            error: None,
        }
    }

    /// Resolves the localized dialog title against `i18n` and `locale`.
    pub fn resolved_title(&self, i18n: &I18nCatalog, locale: Locale) -> String {
        self.title_key.as_deref().map_or_else(|| self.title.clone(), |k| i18n.tr(locale, k))
    }

    /// Clamps a split divider ratio into `[STUDIO_SPLIT_MIN, STUDIO_SPLIT_MAX]`.
    pub fn clamp_split_ratio(ratio: f32) -> f32 {
        if ratio.is_finite() { ratio.clamp(STUDIO_SPLIT_MIN, STUDIO_SPLIT_MAX) } else { default_split_ratio() }
    }

    /// Updates `split_ratio`, clamping invalid or out-of-range values safely.
    pub fn set_split_ratio(&mut self, ratio: f32) {
        self.split_ratio = Self::clamp_split_ratio(ratio);
    }

    /// Restores all editable fields from `reset_fields` and clears any transient error.
    pub fn reset_to_defaults(&mut self) {
        if !self.reset_fields.is_empty() {
            self.fields = self.reset_fields.clone();
        }
        self.error = None;
    }

    /// Toggles the expanded state of an accordion section by `section_id`.
    pub fn toggle_section(&mut self, section_id: &str) -> bool {
        if let Some(sec) = self.sections.iter_mut().find(|s| s.id == section_id) {
            sec.expanded = !sec.expanded;
            return true;
        }
        false
    }

    /// Selects a tool by `tool_id` and updates `active` flags on `tools`.
    pub fn select_tool(&mut self, tool_id: &str) -> bool {
        if !self.tools.iter().any(|t| t.id == tool_id && t.enabled) {
            return false;
        }
        self.active_tool_id = tool_id.to_string();
        for tool in &mut self.tools {
            tool.active = tool.id == tool_id;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn studio_view_mode_roundtrips_all_variants() {
        for &mode in StudioViewMode::ALL {
            assert_eq!(StudioViewMode::from_id(mode.id()), Some(mode));
            assert!(!mode.label_key().is_empty());
        }
        assert!(StudioViewMode::SplitHorizontal.is_split());
        assert!(StudioViewMode::SplitVertical.is_split());
        assert!(!StudioViewMode::Result.is_split());
        assert!(StudioViewMode::Before.shows_before_only());
        assert!(StudioViewMode::MaskOverlay.shows_mask_overlay());
    }

    #[test]
    fn studio_dialog_state_clamps_split_selects_tools_and_resets() {
        let mut st = StudioDialogState::new(7, "liquify", "Liquify", None, "painter.filter.liquify.apply");
        st.tools.push(StudioToolItemSpec {
            id: "warp".to_string(),
            icon: IconId::TransformWarp,
            label: "Forward Warp".to_string(),
            label_key: None,
            shortcut: Some("W".to_string()),
            active: true,
            enabled: true,
        });
        st.tools.push(StudioToolItemSpec {
            id: "freeze".to_string(),
            icon: IconId::QuickMask,
            label: "Freeze Mask".to_string(),
            label_key: None,
            shortcut: Some("F".to_string()),
            active: false,
            enabled: true,
        });
        st.sections.push(StudioSectionSpec {
            id: "brush".to_string(),
            title: "Brush Options".to_string(),
            title_key: None,
            expanded: true,
            fields: Vec::new(),
        });
        st.reset_fields.insert("size".to_string(), json!(64.0));
        st.fields.insert("size".to_string(), json!(128.0));
        st.error = Some("invalid".to_string());

        st.set_split_ratio(2.0);
        assert!((st.split_ratio - STUDIO_SPLIT_MAX).abs() < 1e-6);
        st.set_split_ratio(f32::NAN);
        assert!((st.split_ratio - 0.5).abs() < 1e-6);

        assert!(st.select_tool("freeze"));
        assert_eq!(st.active_tool_id, "freeze");
        assert!(!st.tools[0].active && st.tools[1].active);

        assert!(st.toggle_section("brush"));
        assert!(!st.sections[0].expanded);

        st.reset_to_defaults();
        assert_eq!(st.fields.get("size"), Some(&json!(64.0)));
        assert!(st.error.is_none());
    }
}
