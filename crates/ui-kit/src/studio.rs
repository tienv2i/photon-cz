//! Shared domain-agnostic Studio chrome models & layout specs (`L4`, zero GUI).
//!
//! Defines pure-data specifications for Splash/Home landing cards, Contextual Options Toolbar,
//! Collapsible Left ToolRail (1-col / 2-col + FG/BG Swatches + Quick Mask + Screen Mode), and
//! PhotoCraft-style 2-column Dockable Right Sidebar (Main Tabbed Groups + Collapsed Icon Strip + Flyout).

use photon_painter_engine_ui::{IconId, Rgba8};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::menu_bar::{MenuBarModel, MenuNode};

/// Recent document entry shown in Home / Blank Page workspace screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentFileItem {
    pub path: String,
    pub file_name: String,
    pub exists: bool,
}

/// Pure view-model driving the centered Studio Home / Blank Page screen (`photon-painter` layout).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplashSpec {
    pub app_title: String,
    pub version_label: String,
    pub app_tooltip: String,
    pub new_doc_label: String,
    pub new_doc_tooltip: String,
    pub from_clipboard_label: String,
    pub from_clipboard_tooltip: String,
    pub has_clipboard: bool,
    pub open_file_label: String,
    pub open_file_tooltip: String,
    pub recent_heading: String,
    pub clear_recent_label: String,
    pub empty_recent_label: String,
    pub missing_label: String,
    pub remove_recent_tooltip: String,
    pub recent: Vec<RecentFileItem>,
}

/// Category chip inside the two-pane New Document modal dialog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetCategoryChipSpec {
    pub key: String,
    pub label: String,
    pub active: bool,
}

/// Thumbnail preset card inside the New Document modal dialog (`Screen`, `Print`, `Recent`, `Saved`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetCardSpec {
    pub id: String,
    pub name: String,
    pub size_label: String,
    pub ppi_label: String,
    pub width_px: u32,
    pub height_px: u32,
    pub selected: bool,
}

/// Key/label pair used for segmented selectors inside Studio dialogs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioChoiceSpec {
    pub key: String,
    pub label: String,
}

/// Pure view-model for the two-pane `photon-painter`-style New Document modal dialog (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDocumentDialogSpec {
    pub title: String,
    pub create_label: String,
    pub cancel_label: String,
    pub reset_label: String,
    pub from_clipboard_label: String,
    pub from_clipboard_tooltip: String,
    pub has_clipboard: bool,
    pub search_query: String,
    pub search_hint: String,
    pub recent_heading: String,
    pub grid_heading: String,
    pub empty_grid_label: String,
    pub categories: Vec<PresetCategoryChipSpec>,
    pub recent_cards: Vec<PresetCardSpec>,
    pub grid_cards: Vec<PresetCardSpec>,
    pub name_label: String,
    pub width_label: String,
    pub height_label: String,
    pub swap_orientation_tooltip: String,
    pub resolution_label: String,
    pub color_model_label: String,
    pub background_label: String,
    pub bg_mode_label: String,
    pub add_empty_layer_label: String,
    pub save_preset_label: String,
    pub delete_preset_label: String,
    pub can_delete_preset: bool,
    pub doc_name: String,
    pub unit_key: String,
    pub unit_choices: Vec<StudioChoiceSpec>,
    pub color_model_key: String,
    pub color_model_choices: Vec<StudioChoiceSpec>,
    pub bg_preset_key: String,
    pub bg_preset_choices: Vec<StudioChoiceSpec>,
    pub bg_mode_key: String,
    pub bg_mode_choices: Vec<StudioChoiceSpec>,
    pub show_add_empty_layer: bool,
    pub add_empty_layer: bool,
    pub summary_label: String,
    pub sync_nonce: u64,
}

/// Single open canvas tab displayed inside [`DocumentTabBarSpec`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentTabSpec {
    pub id: u64,
    pub title: String,
    pub zoom_label: String,
    pub dirty: bool,
    pub active: bool,
    pub close_tooltip: String,
}

/// Pure view-model for the Document Tab Strip (`[Home] | [Doc 1 x] [Doc 2 x] [+]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentTabBarSpec {
    pub home_active: bool,
    pub home_tooltip: String,
    pub new_doc_tooltip: String,
    pub tabs: Vec<DocumentTabSpec>,
}

/// Localized labels supplied when building the document tab right-click context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabContextLabels {
    pub close: String,
    pub close_others: String,
    pub close_right: String,
    pub close_saved: String,
    pub close_all: String,
}

/// Builds the right-click context menu nodes for a document tab matching `photon-painter`/`photocraft` parity.
pub fn build_tab_context_menu(tabs: &[DocumentTabSpec], target_id: u64, labels: &TabContextLabels) -> Vec<MenuNode> {
    let Some(target_idx) = tabs.iter().position(|t| t.id == target_id) else {
        return Vec::new();
    };
    let has_others = tabs.len() > 1;
    let has_right = target_idx + 1 < tabs.len();
    let has_saved = tabs.iter().any(|t| !t.dirty);
    let has_any = !tabs.is_empty();

    vec![
        MenuBarModel::action(
            "tab.close",
            labels.close.clone(),
            "Ctrl+W",
            "painter.doc.close",
            json!({ "id": target_id }),
            true,
        ),
        MenuBarModel::action(
            "tab.close_others",
            labels.close_others.clone(),
            "",
            "painter.doc.closeOthers",
            json!({ "id": target_id }),
            has_others,
        ),
        MenuBarModel::action(
            "tab.close_right",
            labels.close_right.clone(),
            "",
            "painter.doc.closeRight",
            json!({ "id": target_id }),
            has_right,
        ),
        MenuNode::Separator,
        MenuBarModel::action(
            "tab.close_saved",
            labels.close_saved.clone(),
            "",
            "painter.doc.closeSaved",
            json!({}),
            has_saved,
        ),
        MenuBarModel::action(
            "tab.close_all",
            labels.close_all.clone(),
            "Ctrl+Alt+W",
            "painter.doc.closeAll",
            json!({}),
            has_any,
        ),
    ]
}

/// Geometry metrics for left vertical ToolRail, right Dock Sidebar, Home screen, and cohesive Studio padding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudioChromeMetrics {
    pub tab_bar_height: f32,
    pub options_bar_height: f32,
    pub tool_rail_1col_width: f32,
    pub tool_rail_2col_width: f32,
    pub tool_button_size: f32,
    pub right_icon_strip_width: f32,
    pub right_panel_width: f32,
    pub right_flyout_width: f32,
    pub right_tab_height: f32,
    pub home_max_width: f32,
    pub home_padding: u16,
    pub home_logo_size: f32,
    pub home_cta_height: f32,
    pub home_recent_empty_height: f32,
    pub home_recent_row_height: f32,
    pub tooltip_padding: u16,
}

impl Default for StudioChromeMetrics {
    fn default() -> Self {
        Self {
            tab_bar_height: 28.0,
            options_bar_height: 32.0,
            tool_rail_1col_width: 40.0,
            tool_rail_2col_width: 70.0,
            tool_button_size: 28.0,
            right_icon_strip_width: 40.0,
            right_panel_width: 280.0,
            right_flyout_width: 248.0,
            right_tab_height: 26.0,
            home_max_width: 620.0,
            home_padding: 24,
            home_logo_size: 48.0,
            home_cta_height: 32.0,
            home_recent_empty_height: 120.0,
            home_recent_row_height: 28.0,
            tooltip_padding: 6,
        }
    }
}

/// Prefix stored in [`ToolItemSpec::sub_mode`] when a flyout item dispatches a `RunCommand`
/// action instead of selecting a sub-tool (`cmd:<command_id>` or `cmd:<command_id>|<json>`).
pub const FLYOUT_COMMAND_PREFIX: &str = "cmd:";

/// Single interactive entry inside a tool slot (supports primary click + flyout alternatives).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolItemSpec {
    pub id: String,
    pub label: String,
    pub shortcut: String,
    pub icon: IconId,
    #[serde(default)]
    pub sub_mode: Option<String>,
}

impl ToolItemSpec {
    /// Creates a standard selectable tool or sub-tool entry.
    pub fn tool(
        id: impl Into<String>,
        label: impl Into<String>,
        shortcut: impl Into<String>,
        icon: IconId,
        sub_mode: Option<String>,
    ) -> Self {
        Self { id: id.into(), label: label.into(), shortcut: shortcut.into(), icon, sub_mode }
    }

    /// Creates a flyout menu action entry that dispatches `RunCommand(command_id, params)` on press.
    pub fn command_action(
        id: impl Into<String>,
        label: impl Into<String>,
        shortcut: impl Into<String>,
        icon: IconId,
        command_id: impl Into<String>,
        params: Value,
    ) -> Self {
        let cmd = command_id.into();
        let encoded = if params == Value::Object(serde_json::Map::new()) || params.is_null() {
            format!("{FLYOUT_COMMAND_PREFIX}{cmd}")
        } else {
            format!("{FLYOUT_COMMAND_PREFIX}{cmd}|{params}")
        };
        Self { id: id.into(), label: label.into(), shortcut: shortcut.into(), icon, sub_mode: Some(encoded) }
    }

    /// Returns `(command_id, params)` when this flyout entry represents a command action.
    pub fn flyout_command(&self) -> Option<(&str, Value)> {
        let raw = self.sub_mode.as_deref()?.strip_prefix(FLYOUT_COMMAND_PREFIX)?;
        if let Some((cmd, json_str)) = raw.split_once('|') {
            let params = serde_json::from_str(json_str).unwrap_or_else(|_| json!({}));
            Some((cmd, params))
        } else {
            Some((raw, json!({})))
        }
    }

    /// Returns `true` when this entry dispatches a command action rather than selecting a tool.
    pub fn is_command_action(&self) -> bool {
        self.sub_mode.as_deref().is_some_and(|s| s.starts_with(FLYOUT_COMMAND_PREFIX))
    }
}

/// Grouped tool button slot (`Move | Artboard`, `Brush | Pencil`, ...).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSlotSpec {
    pub active_item: ToolItemSpec,
    pub group_items: Vec<ToolItemSpec>,
    pub active: bool,
}

/// Vertical section inside [`ToolRailSpec`] separated by `1px` hairlines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSectionSpec {
    pub slots: Vec<ToolSlotSpec>,
}

/// Complete specification of the collapsible Left ToolRail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRailSpec {
    pub two_columns: bool,
    pub toggle_tooltip: String,
    pub sections: Vec<ToolSectionSpec>,
    pub fg_color: Rgba8,
    pub bg_color: Rgba8,
    #[serde(default)]
    pub swatches_tooltip: String,
    #[serde(default)]
    pub swap_colors_tooltip: String,
    #[serde(default)]
    pub reset_colors_tooltip: String,
    pub quick_mask_active: bool,
    pub quick_mask_label: String,
    pub screen_mode_label: String,
}

/// Pure brush-tip preview data rendered as a compact dot on a `PopoverTrigger` (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushTipPreviewSpec {
    pub tip_shape: String,
    pub hardness: f32,
    pub roundness: f32,
    pub angle_deg: f32,
    pub size_px: f32,
    pub is_eraser: bool,
}

impl BrushTipPreviewSpec {
    /// Returns `true` when the tip is rendered as a hard square rather than a soft round dab.
    pub fn is_square(&self) -> bool {
        matches!(self.tip_shape.as_str(), "square" | "block" | "bristle")
    }
}

/// Viewport margin (px) kept clear on every side when anchoring a toolbar popover.
pub const TOOLBAR_POPOVER_MARGIN_PX: f32 = 6.0;
/// Vertical gap (px) between the trigger bounds and the popover card.
pub const TOOLBAR_POPOVER_GAP_PX: f32 = 2.0;

/// Computes the top-left origin of an Options Toolbar popover anchored to its trigger.
///
/// The popover opens directly below the trigger (`anchor` = trigger top-left, `anchor_h` = trigger
/// height), flips above the trigger when it would overflow the bottom edge, and is finally clamped
/// inside `viewport` keeping [`TOOLBAR_POPOVER_MARGIN_PX`] clear on every side.
pub fn compute_toolbar_popover_origin(
    anchor: [f32; 2],
    anchor_h: f32,
    pop_size: [f32; 2],
    viewport: [f32; 2],
) -> [f32; 2] {
    let margin = TOOLBAR_POPOVER_MARGIN_PX;
    let gap = TOOLBAR_POPOVER_GAP_PX;
    let [view_w, view_h] = [viewport[0].max(1.0), viewport[1].max(1.0)];
    let [pop_w, pop_h] = [pop_size[0].max(1.0), pop_size[1].max(1.0)];

    let max_x = (view_w - pop_w - margin).max(margin);
    let x = anchor[0].clamp(margin, max_x);

    let below = anchor[1] + anchor_h.max(0.0) + gap;
    let above = anchor[1] - gap - pop_h;
    let fits_below = below + pop_h <= view_h - margin;
    let raw_y = if fits_below || above < margin { below } else { above };

    let max_y = (view_h - pop_h - margin).max(margin);
    [x, raw_y.clamp(margin, max_y)]
}

/// Pure resolved gradient color stop rendered on swatch widgets & preset previews (`L4`, zero GUI).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientSwatchStopSpec {
    pub pos: f32,
    pub rgba: Rgba8,
    #[serde(default = "default_swatch_midpoint")]
    pub midpoint: f32,
}

const fn default_swatch_midpoint() -> f32 {
    0.5
}

impl GradientSwatchStopSpec {
    /// Samples `stops` at normalized `t in [0.0, 1.0]` (reversing when `reverse == true`).
    #[must_use]
    pub fn sample(stops: &[Self], t: f32, reverse: bool) -> Rgba8 {
        let t = if reverse { 1.0 - t.clamp(0.0, 1.0) } else { t.clamp(0.0, 1.0) };
        if stops.is_empty() {
            return Rgba8::rgba(0, 0, 0, 255);
        }
        if stops.len() == 1 || t <= stops[0].pos {
            return stops[0].rgba;
        }
        let last = &stops[stops.len() - 1];
        if t >= last.pos {
            return last.rgba;
        }
        let mut idx = 0usize;
        for i in 0..stops.len() - 1 {
            if t <= stops[i + 1].pos {
                idx = i;
                break;
            }
        }
        let s0 = stops[idx];
        let s1 = stops[idx + 1];
        let span = (s1.pos - s0.pos).max(1e-6);
        let raw_u = ((t - s0.pos) / span).clamp(0.0, 1.0);
        let m = s0.midpoint.clamp(0.05, 0.95);
        let u = if (m - 0.5).abs() < 1e-4 { raw_u } else { raw_u.powf(std::f32::consts::LN_2 / (-m.ln())) };
        let inv = 1.0 - u;
        Rgba8::rgba(
            (f32::from(s0.rgba.r) * inv + f32::from(s1.rgba.r) * u).round().clamp(0.0, 255.0) as u8,
            (f32::from(s0.rgba.g) * inv + f32::from(s1.rgba.g) * u).round().clamp(0.0, 255.0) as u8,
            (f32::from(s0.rgba.b) * inv + f32::from(s1.rgba.b) * u).round().clamp(0.0, 255.0) as u8,
            (f32::from(s0.rgba.a) * inv + f32::from(s1.rgba.a) * u).round().clamp(0.0, 255.0) as u8,
        )
    }
}

/// Single icon segment inside [`OptionControlSpec::SegmentedIcons`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SegmentedIconItemSpec {
    pub id: String,
    pub icon: IconId,
    pub tooltip: String,
    pub command_id: String,
    pub params: Value,
    pub active: bool,
    pub enabled: bool,
}

/// Single preset entry displayed in the Gradient Preset Popover (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientPresetItemSpec {
    pub id: String,
    pub name: String,
    pub category_id: String,
    pub category_label: String,
    pub stops: Vec<GradientSwatchStopSpec>,
    pub active: bool,
    pub builtin: bool,
}

/// View-model for the Gradient Preset Popover (`L4`, zero GUI).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GradientPopoverSpec {
    pub title: String,
    pub search_query: String,
    pub search_placeholder: String,
    pub new_preset_label: String,
    pub manage_label: String,
    pub reverse: bool,
    pub presets: Vec<GradientPresetItemSpec>,
}

/// Opacity stop projected for the Gradient Editor dialog (`L4`, zero GUI).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientEditorAlphaStopSpec {
    pub pos: f32,
    pub alpha: f32,
    pub midpoint: f32,
}

/// Pure view-model for the Gradient Editor Dialog (`Pattern C`, `L4`, zero GUI).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GradientEditorSpec {
    pub title: String,
    pub preset_name: String,
    pub preset_name_placeholder: String,
    pub stops: Vec<GradientSwatchStopSpec>,
    pub alpha_stops: Vec<GradientEditorAlphaStopSpec>,
    pub preview_stops: Vec<GradientSwatchStopSpec>,
    pub reverse: bool,
    pub selected_is_alpha: bool,
    pub selected_index: usize,
    pub hex_input: String,
    pub selected_stop_rgba: [u8; 4],
    pub selected_stop_source: String,
    pub pick_color_tooltip: String,
    pub source_label: String,
    pub source_options: Vec<(String, String)>,
    pub can_delete_selected: bool,
    pub color_label: String,
    pub opacity_label: String,
    pub location_label: String,
    pub midpoint_label: String,
    pub reverse_label: String,
    pub delete_label: String,
    pub save_preset_label: String,
    pub ok_label: String,
    pub cancel_label: String,
    pub presets: Vec<GradientPresetItemSpec>,
}

/// Individual widget rendered inside the horizontal contextual Options Toolbar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OptionControlSpec {
    Label {
        text: String,
    },
    Action {
        id: String,
        label: String,
        command_id: String,
        params: Value,
        active: bool,
        enabled: bool,
    },
    Toggle {
        id: String,
        label: String,
        command_id: String,
        params: Value,
        checked: bool,
        enabled: bool,
    },
    Stepper {
        id: String,
        label: String,
        value_text: String,
        dec_command: String,
        inc_command: String,
        enabled: bool,
    },
    Slider {
        id: String,
        label: String,
        value_text: String,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        command_id: String,
        param_key: String,
        enabled: bool,
    },
    Scrubber {
        id: String,
        label: String,
        value_text: String,
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        width: f32,
        command_id: String,
        param_key: String,
        tooltip: String,
        enabled: bool,
        #[serde(default)]
        preview_on_drag: bool,
    },
    Dropdown {
        id: String,
        selected: String,
        options: Vec<(String, String)>,
        width: f32,
        command_id: String,
        param_key: String,
        tooltip: String,
        enabled: bool,
    },
    /// Compact single-line text input (`24 px`) for free-form toolbar parameters (e.g., crop ratio `16:9` / `1.5`).
    TextInput {
        id: String,
        value: String,
        placeholder: String,
        width: f32,
        command_id: String,
        param_key: String,
        tooltip: String,
        enabled: bool,
    },
    /// Compact trigger with a menu of choices and context-sensitive controls.
    OptionGroup {
        id: String,
        icon: IconId,
        active: bool,
        open: bool,
        enabled: bool,
        controls: Vec<OptionControlSpec>,
    },
    /// Generic Options Toolbar trigger that opens a rich toolbar popover (L4 data only).
    PopoverTrigger {
        id: String,
        label: String,
        tooltip: String,
        width: f32,
        open: bool,
        enabled: bool,
        #[serde(default)]
        brush_tip: Option<BrushTipPreviewSpec>,
    },
    IconAction {
        id: String,
        icon: IconId,
        tooltip: String,
        command_id: String,
        params: Value,
        active: bool,
        enabled: bool,
    },
    ColorSwatch {
        id: String,
        label: String,
        color: Option<Rgba8>,
        is_stroke_ring: bool,
        tooltip: String,
        command_id: String,
        params: Value,
        enabled: bool,
    },
    /// Split Gradient Swatch trigger: left swatch opens Gradient Editor, right chevron opens Preset Popover.
    GradientSwatchTrigger {
        id: String,
        stops: Vec<GradientSwatchStopSpec>,
        reverse: bool,
        open: bool,
        tooltip: String,
        edit_tooltip: String,
        width: f32,
        enabled: bool,
    },
    /// Contiguous segmented icon button bar (`spacing = 0`, shared `1 px` border, outer `radius_sm`).
    SegmentedIcons {
        id: String,
        items: Vec<SegmentedIconItemSpec>,
    },
    Divider,
}

/// Secondary session action rendered beside Commit/Cancel at the far right of [`OptionsBarSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionExtraActionSpec {
    pub icon: IconId,
    pub label: String,
    pub command_id: String,
    pub params: serde_json::Value,
    pub enabled: bool,
}

fn default_true_opt() -> bool {
    true
}

/// Pure view-model for the horizontal Options Toolbar above the canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OptionsBarSpec {
    pub home_tooltip: String,
    pub active_tool_icon: IconId,
    pub active_tool_label: String,
    pub controls: Vec<OptionControlSpec>,
    pub show_commit_cancel: bool,
    pub commit_label: String,
    pub cancel_label: String,
    #[serde(default = "default_true_opt")]
    pub commit_enabled: bool,
    #[serde(default = "default_true_opt")]
    pub cancel_enabled: bool,
    #[serde(default)]
    pub secondary_commit: Option<SessionExtraActionSpec>,
}

/// Interactive row inside [`LayersPanelSpec`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerRowSpec {
    pub id: u64,
    pub name: String,
    pub kind_label: String,
    pub blend_label: String,
    pub opacity_pct: u8,
    pub visible: bool,
    pub active: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub lock_alpha: bool,
    #[serde(default)]
    pub is_group: bool,
    #[serde(default)]
    pub is_vector_layer: bool,
    #[serde(default)]
    pub child_count: u16,
    #[serde(default = "default_true_row")]
    pub expanded: bool,
    #[serde(default)]
    pub depth: u8,
    #[serde(default)]
    pub has_mask: bool,
    #[serde(default)]
    pub mask_enabled: bool,
    #[serde(default = "default_true_row")]
    pub mask_linked: bool,
    #[serde(default)]
    pub editing_mask: bool,
    #[serde(default)]
    pub clip_to_below: bool,
    #[serde(default)]
    pub inherit_alpha: bool,
    #[serde(default)]
    pub is_clipping_base: bool,
    #[serde(default)]
    pub has_effects: bool,
    #[serde(default)]
    pub label_color: Option<Rgba8>,
    #[serde(default)]
    pub fill_swatch: Option<Rgba8>,
    #[serde(default = "default_layer_icon")]
    pub kind_icon: IconId,
    #[serde(default)]
    pub can_rasterize: bool,
    #[serde(default)]
    pub can_merge_down: bool,
}

fn default_true_row() -> bool {
    true
}

fn default_layer_icon() -> IconId {
    IconId::Layers
}

/// Pure view-model for a Photoshop/PhotoCraft-style Layers inspector panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayersPanelSpec {
    pub add_label: String,
    pub delete_label: String,
    #[serde(default)]
    pub new_vector_tooltip: String,
    #[serde(default)]
    pub new_group_tooltip: String,
    #[serde(default)]
    pub mask_link_tooltip: String,
    #[serde(default)]
    pub layer_thumb_tooltip: String,
    #[serde(default)]
    pub mask_thumb_tooltip: String,
    #[serde(default)]
    pub search_placeholder: String,
    #[serde(default)]
    pub filter_tooltip: String,
    #[serde(default)]
    pub opacity_label: String,
    #[serde(default)]
    pub lock_label: String,
    #[serde(default)]
    pub visibility_tooltip: String,
    #[serde(default)]
    pub blend_prev_tooltip: String,
    #[serde(default)]
    pub blend_next_tooltip: String,
    #[serde(default)]
    pub opacity_dec_tooltip: String,
    #[serde(default)]
    pub opacity_inc_tooltip: String,
    #[serde(default)]
    pub add_mask_tooltip: String,
    #[serde(default)]
    pub toggle_clip_tooltip: String,
    #[serde(default)]
    pub add_adjustment_tooltip: String,
    #[serde(default)]
    pub effects_tooltip: String,
    #[serde(default)]
    pub lock_tooltip: String,
    #[serde(default)]
    pub lock_alpha_tooltip: String,
    #[serde(default)]
    pub inherit_alpha_tooltip: String,
    #[serde(default)]
    pub move_up_tooltip: String,
    #[serde(default)]
    pub move_down_tooltip: String,
    #[serde(default)]
    pub group_tooltip: String,
    #[serde(default)]
    pub ungroup_tooltip: String,
    #[serde(default)]
    pub blend_options: Vec<String>,
    #[serde(default)]
    pub active_is_group: bool,
    #[serde(default)]
    pub active_has_mask: bool,
    #[serde(default)]
    pub active_clipped: bool,
    #[serde(default)]
    pub active_locked: bool,
    #[serde(default)]
    pub active_lock_alpha: bool,
    #[serde(default)]
    pub active_inherit_alpha: bool,
    #[serde(default)]
    pub active_can_ungroup: bool,
    pub active_blend_label: String,
    pub active_opacity_pct: u8,
    pub active_layer_id: Option<u64>,
    pub can_delete: bool,
    #[serde(default)]
    pub label_options: Vec<(String, String)>,
    #[serde(default)]
    pub filter_label: String,
    #[serde(default)]
    pub filter_query: String,
    #[serde(default)]
    pub show_filter: bool,
    #[serde(default)]
    pub renaming_layer_id: Option<u64>,
    #[serde(default)]
    pub rename_draft: String,
    #[serde(default)]
    pub background_rgba: [u8; 4],
    #[serde(default)]
    pub background_label: String,
    #[serde(default)]
    pub background_tag: String,
    #[serde(default)]
    pub background_tooltip: String,
    #[serde(default)]
    pub bg_popup_open: bool,
    #[serde(default)]
    pub bg_transparent_label: String,
    #[serde(default)]
    pub bg_white_label: String,
    #[serde(default)]
    pub bg_black_label: String,
    #[serde(default)]
    pub bg_use_fg_label: String,
    #[serde(default)]
    pub bg_clone_label: String,
    #[serde(default)]
    pub fg_rgba: [u8; 4],
    #[serde(default)]
    pub add_kind_tooltip: String,
    pub rows: Vec<LayerRowSpec>,
}

/// Translated labels for PhotoCraft-style Layer Row right-click context menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerContextLabels {
    pub layer_style: String,
    pub duplicate: String,
    pub delete: String,
    pub rename: String,
    pub group: String,
    pub ungroup: String,
    pub merge_down: String,
    pub merge_visible: String,
    pub flatten: String,
    pub rasterize: String,
    pub copy_svg: String,
    pub add_mask: String,
    pub enable_mask: String,
    pub disable_mask: String,
    pub apply_mask: String,
    pub delete_mask: String,
    pub clip_create: String,
    pub clip_release: String,
    pub lock: String,
    pub lock_alpha: String,
    pub label_color: String,
    pub color_names: [(String, String); 8],
    pub collapse_all: String,
}

/// Builds a pure [`MenuNode`] list for a layer row context menu (PhotoCraft order & engine parity).
pub fn build_layer_row_context_menu(
    row: &LayerRowSpec,
    can_delete: bool,
    can_ungroup: bool,
    labels: &LayerContextLabels,
) -> Vec<MenuNode> {
    let id = row.id;
    let multi_params = if row.active { serde_json::json!({}) } else { serde_json::json!({ "id": id }) };
    let act = |mid: &str, label: &str, shortcut: &str, cmd: &str, params: serde_json::Value, enabled: bool| {
        MenuBarModel::action(mid, label, shortcut, cmd, params, enabled)
    };
    let mut items = vec![
        act(
            "layer.ctx.fx",
            &labels.layer_style,
            "",
            "painter.effectsDialog.open",
            serde_json::json!({ "id": id }),
            !row.locked,
        ),
        MenuNode::Separator,
        act("layer.ctx.duplicate", &labels.duplicate, "Ctrl+J", "painter.layer.duplicate", multi_params.clone(), true),
        act(
            "layer.ctx.delete",
            &labels.delete,
            "",
            "painter.layer.delete",
            multi_params.clone(),
            can_delete && !row.locked,
        ),
        act(
            "layer.ctx.rename",
            &labels.rename,
            "",
            "painter.layer.startRename",
            serde_json::json!({ "id": id }),
            !row.locked,
        ),
        act("layer.ctx.group", &labels.group, "Ctrl+G", "painter.layer.group", multi_params, true),
        act(
            "layer.ctx.ungroup",
            &labels.ungroup,
            "Ctrl+Shift+G",
            "painter.layer.ungroup",
            serde_json::json!({ "id": id }),
            can_ungroup,
        ),
        MenuNode::Separator,
        act(
            "layer.ctx.merge_down",
            &labels.merge_down,
            "Ctrl+E",
            "painter.layer.mergeDown",
            serde_json::json!({ "id": id }),
            row.can_merge_down && !row.locked,
        ),
        act(
            "layer.ctx.merge_visible",
            &labels.merge_visible,
            "Ctrl+Shift+E",
            "painter.layer.mergeVisible",
            serde_json::json!({}),
            true,
        ),
        act("layer.ctx.flatten", &labels.flatten, "", "painter.layer.flattenImage", serde_json::json!({}), true),
    ];
    if row.can_rasterize {
        items.push(act(
            "layer.ctx.rasterize",
            &labels.rasterize,
            "",
            "painter.layer.rasterize",
            serde_json::json!({ "id": id }),
            !row.locked,
        ));
    }
    if row.is_vector_layer || row.kind_label == "Vector" {
        items.push(act(
            "layer.ctx.copy_svg",
            &labels.copy_svg,
            "",
            "painter.layer.copySvg",
            serde_json::json!({ "id": id }),
            true,
        ));
    }
    items.push(MenuNode::Separator);
    if row.has_mask {
        items.push(act(
            "layer.ctx.mask_toggle",
            if row.mask_enabled { &labels.disable_mask } else { &labels.enable_mask },
            "",
            "painter.mask.toggle",
            serde_json::json!({ "id": id, "enabled": !row.mask_enabled }),
            !row.locked,
        ));
        items.push(act(
            "layer.ctx.mask_apply",
            &labels.apply_mask,
            "",
            "painter.mask.apply",
            serde_json::json!({ "id": id }),
            !row.locked,
        ));
        items.push(act(
            "layer.ctx.mask_delete",
            &labels.delete_mask,
            "",
            "painter.mask.remove",
            serde_json::json!({ "id": id }),
            !row.locked,
        ));
    } else {
        items.push(act(
            "layer.ctx.mask_add",
            &labels.add_mask,
            "",
            "painter.mask.add",
            serde_json::json!({ "id": id, "mode": "reveal_all" }),
            !row.locked,
        ));
    }
    items.push(act(
        "layer.ctx.clip",
        if row.clip_to_below { &labels.clip_release } else { &labels.clip_create },
        "Ctrl+Alt+G",
        "painter.layer.toggleClippingMask",
        serde_json::json!({ "id": id }),
        !row.locked,
    ));
    items.push(MenuNode::Separator);
    items.push(MenuBarModel::check(
        "layer.ctx.lock",
        &labels.lock,
        "",
        "painter.layer.toggleLock",
        serde_json::json!({ "id": id }),
        true,
        row.locked,
    ));
    items.push(MenuBarModel::check(
        "layer.ctx.lock_alpha",
        &labels.lock_alpha,
        "",
        "painter.layer.toggleLockAlpha",
        serde_json::json!({ "id": id }),
        true,
        row.lock_alpha,
    ));
    let color_children: Vec<MenuNode> = labels
        .color_names
        .iter()
        .map(|(key, lbl)| {
            act(
                &format!("layer.ctx.color.{key}"),
                lbl,
                "",
                "painter.layer.setLabelColor",
                serde_json::json!({ "id": id, "color": key }),
                true,
            )
        })
        .collect();
    items.push(MenuNode::Submenu {
        id: "layer.ctx.label_color".to_string(),
        label: labels.label_color.clone(),
        enabled: true,
        children: color_children,
    });
    items.push(MenuNode::Separator);
    items.push(act(
        "layer.ctx.collapse_all",
        &labels.collapse_all,
        "",
        "painter.layer.setExpanded",
        serde_json::json!({ "all": true, "expanded": false }),
        true,
    ));
    items
}

/// View-model for an interactive HSV/RGB Color Picker sidebar panel (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorPanelSpec {
    pub fg_color: Rgba8,
    pub bg_color: Rgba8,
    #[serde(default)]
    pub target_bg: bool,
    pub hue_deg: f32,
    pub sat: f32,
    pub val: f32,
    pub hex_label: String,
    pub fg_label: String,
    pub bg_label: String,
    pub swap_label: String,
    #[serde(default)]
    pub selector_mode: crate::ColorSelectorMode,
    #[serde(default)]
    pub gamut_mask: crate::GamutMaskPreset,
    #[serde(default)]
    pub wheel_mode_label: String,
    #[serde(default)]
    pub box_mode_label: String,
    #[serde(default)]
    pub gamut_options: Vec<String>,
    #[serde(default)]
    pub active_gamut_label: String,
    #[serde(default)]
    pub recent_label: String,
    #[serde(default)]
    pub recent_colors: Vec<Rgba8>,
    #[serde(default)]
    pub shade_label: String,
    #[serde(default)]
    pub shade_colors: Vec<Rgba8>,
    #[serde(default)]
    pub mixer_label: String,
    #[serde(default)]
    pub mixer_mode_label: String,
    #[serde(default)]
    pub pigment_mix: bool,
    #[serde(default)]
    pub mixer_colors: Vec<Rgba8>,
}

/// One color chip inside [`SwatchesPanelSpec`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwatchEntrySpec {
    pub name: String,
    pub color: Rgba8,
}

/// One channel row in the full Color Picker's active model group (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerChannel {
    pub id: String,
    pub label: String,
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

/// One model choice in the full Color Picker (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerModelChoice {
    pub id: String,
    pub label: String,
    pub active: bool,
}

/// Localized labels for the full Color Picker dialog (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerLabels {
    pub hex: String,
    pub model: String,
    pub alpha: String,
    pub old: String,
    pub new: String,
    pub only_web: String,
    pub out_of_gamut: String,
    pub not_web_safe: String,
    pub swatches: String,
    pub recent: String,
    pub pick_screen: String,
}

/// Complete view-model for the Pattern C full Color Picker dialog (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPickerSpec {
    pub dialog_id: u64,
    pub title: String,
    pub target_bg: bool,
    pub color: Rgba8,
    pub opening_color: Rgba8,
    pub hue_deg: f32,
    pub active_model: String,
    pub models: Vec<ColorPickerModelChoice>,
    pub channels: Vec<ColorPickerChannel>,
    pub hex: String,
    pub alpha: u8,
    pub only_web_colors: bool,
    pub out_of_gamut: bool,
    pub not_web_safe: bool,
    pub swatches: Vec<SwatchEntrySpec>,
    pub recent: Vec<Rgba8>,
    pub labels: ColorPickerLabels,
    pub left_buttons: Vec<crate::dialog::DialogButtonModel>,
    pub right_buttons: Vec<crate::dialog::DialogButtonModel>,
}

/// View-model for an interactive Studio Swatches palette panel (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwatchesPanelSpec {
    pub active_fg: Rgba8,
    pub add_current_label: String,
    #[serde(default)]
    pub import_tooltip: String,
    #[serde(default)]
    pub export_tooltip: String,
    pub swatches: Vec<SwatchEntrySpec>,
}

/// One brush preset entry inside [`BrushesPanelSpec`] (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushPresetEntrySpec {
    pub id: String,
    pub name: String,
    pub size: f32,
    pub hardness: f32,
    pub opacity: f32,
    pub flow: f32,
    pub spacing: f32,
    #[serde(default)]
    pub tip_shape: String,
    #[serde(default)]
    pub roundness: f32,
    pub selected: bool,
    pub builtin: bool,
}

/// Active tab inside the Photoshop-style floating Brush Studio panel (`F5`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrushPanelTab {
    #[default]
    Settings,
    Presets,
}

/// Active left-column section inside the 2-column Photoshop-style Brush Settings tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrushSettingsSection {
    #[default]
    TipShape,
    Taper,
    ShapeDynamics,
    Scattering,
    ColorDynamics,
    Transfer,
    Smoothing,
    Material,
    Pressure,
}

impl BrushSettingsSection {
    pub const ALL: [Self; 9] = [
        Self::TipShape,
        Self::Taper,
        Self::ShapeDynamics,
        Self::Scattering,
        Self::ColorDynamics,
        Self::Transfer,
        Self::Smoothing,
        Self::Material,
        Self::Pressure,
    ];
}

/// Metadata only. Decoded images stay in the engine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrushMaterialSpec {
    pub section: String,
    pub pressure: String,
    pub images: [String; 3],
    pub load: String,
    pub sample: String,
    pub reset: String,
    pub amounts: [(String, f32); 3],
    pub curves: [(String, Option<[f32; 5]>); 4],
    pub curve_tip: String,
    pub loaded: [bool; 3],
}

/// Active brush tip & dynamics state + localized labels for the Brushes panel and right-click Picker (`L4`, zero GUI).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrushDynamicsUiSpec {
    #[serde(default)]
    pub material: BrushMaterialSpec,
    pub size: f32,
    pub hardness: f32,
    #[serde(default)]
    pub opacity: f32,
    #[serde(default)]
    pub flow: f32,
    pub spacing_pct: f32,
    pub tip_shape: String,
    pub tip_options: Vec<(String, String)>,
    pub angle_deg: f32,
    pub roundness_pct: f32,
    pub scatter: f32,
    pub scatter_count: u8,
    pub size_jitter: f32,
    pub opacity_jitter: f32,
    pub angle_jitter: f32,
    pub roundness_jitter: f32,
    pub follow_direction: bool,
    pub hue_jitter: f32,
    pub fg_bg_jitter: f32,
    pub catch_up: bool,
    /// Start-taper length in canvas px (Wave 1 engine taper).
    #[serde(default)]
    pub taper_start: f32,
    /// End-taper length in canvas px (Wave 1 engine taper).
    #[serde(default)]
    pub taper_end: f32,
    /// Minimum tip diameter at both tapered ends (`0..=100 %`).
    #[serde(default)]
    pub taper_tip_size_pct: f32,
    /// Whether both tapered ends also fade opacity.
    #[serde(default)]
    pub taper_opacity: bool,
    #[serde(default)]
    pub smoothing: f32,
    #[serde(default)]
    pub taper_enabled: bool,
    #[serde(default)]
    pub shape_dynamics_enabled: bool,
    #[serde(default)]
    pub scattering_enabled: bool,
    #[serde(default)]
    pub color_dynamics_enabled: bool,
    #[serde(default)]
    pub transfer_enabled: bool,
    #[serde(default)]
    pub smoothing_enabled: bool,
    #[serde(default)]
    pub sec_tip_label: String,
    #[serde(default)]
    pub sec_taper_label: String,
    #[serde(default)]
    pub sec_shape_label: String,
    #[serde(default)]
    pub sec_scatter_label: String,
    #[serde(default)]
    pub sec_color_label: String,
    #[serde(default)]
    pub sec_transfer_label: String,
    #[serde(default)]
    pub sec_smoothing_label: String,
    #[serde(default)]
    pub tab_settings_label: String,
    #[serde(default)]
    pub tab_presets_label: String,
    #[serde(default)]
    pub smoothing_label: String,
    pub size_label: String,
    pub hardness_label: String,
    #[serde(default)]
    pub opacity_label: String,
    #[serde(default)]
    pub flow_label: String,
    #[serde(default)]
    pub smudge_label: String,
    #[serde(default)]
    pub smudge: f32,
    pub tip_label: String,
    pub spacing_label: String,
    pub angle_label: String,
    pub roundness_label: String,
    pub scatter_label: String,
    pub scatter_count_label: String,
    pub size_jitter_label: String,
    pub opacity_jitter_label: String,
    pub angle_jitter_label: String,
    pub roundness_jitter_label: String,
    pub follow_dir_label: String,
    pub hue_jitter_label: String,
    pub fg_bg_jitter_label: String,
    pub catch_up_label: String,
    #[serde(default)]
    pub taper_start_label: String,
    #[serde(default)]
    pub taper_end_label: String,
    #[serde(default)]
    pub taper_tip_size_label: String,
    #[serde(default)]
    pub taper_opacity_label: String,
    #[serde(default)]
    pub section_tip_label: String,
    #[serde(default)]
    pub section_taper_label: String,
    #[serde(default)]
    pub section_shape_label: String,
    #[serde(default)]
    pub section_scatter_label: String,
    #[serde(default)]
    pub section_color_label: String,
    #[serde(default)]
    pub preview_label: String,
    pub duplicate_tooltip: String,
    pub builtin_label: String,
    pub custom_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrushWorkflowSpec {
    pub recent: Vec<(String, String, BrushTipPreviewSpec)>,
    pub slots: Vec<Option<String>>,
    pub remember: bool,
    pub save_tip: String,
    pub reset_tip: String,
    pub remember_tip: String,
    pub slot_tip: String,
    pub recent_tip: String,
    pub clear_tip: String,
    pub pad_tip: String,
}

/// View-model for an interactive Studio Brushes preset panel & canvas right-click Brush Picker (`L4`, zero GUI).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BrushesPanelSpec {
    #[serde(default)]
    pub workflow: BrushWorkflowSpec,
    pub add_tooltip: String,
    pub delete_tooltip: String,
    #[serde(default)]
    pub reset_tooltip: String,
    pub active_summary: String,
    #[serde(default)]
    pub dynamics: BrushDynamicsUiSpec,
    #[serde(default)]
    pub active_tag: String,
    #[serde(default)]
    pub tag_chips: Vec<(String, String)>,
    pub presets: Vec<BrushPresetEntrySpec>,
}

/// Flyout id of the right-sidebar Brushes panel opened by the Brush Popover's Settings shortcut.
pub const BRUSHES_FLYOUT_ID: &str = "brushes";

/// Flyout id of the dedicated Brush Settings (Style / Dynamics + Live Stroke Preview) panel.
pub const BRUSH_SETTINGS_FLYOUT_ID: &str = "brush_settings";

/// Pure view-model for the Options Toolbar Brush Popover (`L4`, zero GUI).
///
/// Preset rows and quick scalar labels come from [`BrushesPanelSpec`]; this spec only carries the
/// localized popover chrome (search, grouped headers, empty state, tooltips) plus the live filter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrushPopoverSpec {
    pub search_query: String,
    pub search_placeholder: String,
    pub group_builtin_label: String,
    pub group_custom_label: String,
    pub no_matches_label: String,
    pub settings_tooltip: String,
    pub picker_tooltip: String,
}

impl BrushPopoverSpec {
    /// Case-insensitive preset-name filter shared by grouped popover rows (`Built-in` / `Custom`).
    pub fn matches_preset(&self, name: &str) -> bool {
        let query = self.search_query.trim().to_lowercase();
        query.is_empty() || name.to_lowercase().contains(&query)
    }
}

/// One history state row inside [`HistoryPanelSpec`] (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntrySpec {
    pub index: usize,
    pub label: String,
    pub is_current: bool,
    pub is_future: bool,
}

/// One saved in-session Document Snapshot row inside [`HistoryPanelSpec`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotEntrySpec {
    pub id: u64,
    pub name: String,
    pub layer_count: usize,
    #[serde(default)]
    pub pinned: bool,
}

/// View-model for an interactive Studio History panel supporting direct Undo/Redo jump and Snapshots.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPanelSpec {
    pub empty_label: String,
    pub entries: Vec<HistoryEntrySpec>,
    #[serde(default)]
    pub has_doc: bool,
    #[serde(default)]
    pub snapshots_title: String,
    #[serde(default)]
    pub create_snapshot_tooltip: String,
    #[serde(default)]
    pub delete_snapshot_tooltip: String,
    #[serde(default)]
    pub restore_snapshot_tooltip: String,
    #[serde(default)]
    pub snapshots: Vec<SnapshotEntrySpec>,
}

/// Channel row category inside [`ChannelsPanelSpec`] (`L4`, zero GUI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelRowKind {
    Composite,
    Color,
    LayerMask,
    Alpha,
    QuickMask,
}

/// One channel row inside [`ChannelsPanelSpec`] (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelRowSpec {
    pub id: u64,
    pub key: String,
    pub kind: ChannelRowKind,
    pub alpha_id: Option<u64>,
    pub label: String,
    pub shortcut: String,
    pub visible: bool,
    pub active: bool,
    pub swatch: Rgba8,
    pub is_spot: bool,
}

/// View-model for an interactive PhotoCraft-style Studio Channels panel (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelsPanelSpec {
    pub has_doc: bool,
    pub has_selection: bool,
    pub has_active_alpha: bool,
    pub channels: Vec<ChannelRowSpec>,
    pub reset_tooltip: String,
    pub load_selection_tooltip: String,
    pub save_selection_tooltip: String,
    pub new_channel_tooltip: String,
    pub delete_channel_tooltip: String,
    pub options_tooltip: String,
    pub eye_tooltip: String,
}

/// One saved vector path row inside [`PathsPanelSpec`] (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathRowSpec {
    pub id: u64,
    pub name: String,
    pub visible: bool,
    pub active: bool,
    pub subpath_count: usize,
}

/// View-model for an interactive Studio Paths panel (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathsPanelSpec {
    pub has_doc: bool,
    pub empty_label: String,
    pub save_tooltip: String,
    pub fill_tooltip: String,
    pub stroke_tooltip: String,
    pub to_selection_tooltip: String,
    pub delete_tooltip: String,
    pub vis_tooltip: String,
    pub active_path_id: Option<u64>,
    pub rows: Vec<PathRowSpec>,
}

/// View-model for an interactive Studio Navigator minimap + zoom/pan panel (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavigatorPanelSpec {
    pub has_doc: bool,
    pub doc_width: u32,
    pub doc_height: u32,
    pub zoom: f32,
    pub zoom_label: String,
    pub pan: [f32; 2],
    pub zoom_in_tooltip: String,
    pub zoom_out_tooltip: String,
    pub zoom_fit_tooltip: String,
    pub zoom_actual_tooltip: String,
    pub center_tooltip: String,
}

/// One dock panel entry inside the Right Sidebar (`Layers`, `Color`, `Properties`, ...).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidebarPanelTab {
    pub id: String,
    pub label: String,
    pub icon: IconId,
    pub summary_lines: Vec<String>,
    #[serde(default)]
    pub histogram_bars: Vec<f32>,
    #[serde(default)]
    pub layers_panel: Option<LayersPanelSpec>,
    #[serde(default)]
    pub color_panel: Option<ColorPanelSpec>,
    #[serde(default)]
    pub swatches_panel: Option<SwatchesPanelSpec>,
    #[serde(default)]
    pub brushes_panel: Option<BrushesPanelSpec>,
    #[serde(default)]
    pub brush_settings_panel: Option<BrushDynamicsUiSpec>,
    #[serde(default)]
    pub history_panel: Option<HistoryPanelSpec>,
    #[serde(default)]
    pub channels_panel: Option<ChannelsPanelSpec>,
    #[serde(default)]
    pub paths_panel: Option<PathsPanelSpec>,
    #[serde(default)]
    pub navigator_panel: Option<NavigatorPanelSpec>,
    #[serde(default)]
    pub controls: Vec<OptionControlSpec>,
}

/// Stackable tab-group card in the expanded right dock column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidebarGroupSpec {
    pub group_id: String,
    pub tabs: Vec<SidebarPanelTab>,
    pub active_tab: usize,
}

/// Single favorite brush slot displayed in the Krita-style Pop-up Palette (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PopupPaletteSlotSpec {
    pub id: String,
    pub name: String,
    pub size_px: f32,
    pub active: bool,
}

/// Complete view-model for the Krita-style canvas Pop-up Palette (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PopupPaletteSpec {
    pub title: String,
    pub favorites_label: String,
    pub recent_label: String,
    pub size_label: String,
    pub opacity_label: String,
    pub swap_tooltip: String,
    pub picker_tooltip: String,
    pub fit_zoom_tooltip: String,
    pub rotate_left_tooltip: String,
    pub rotate_reset_tooltip: String,
    pub rotate_right_tooltip: String,
    pub mirror_h_tooltip: String,
    pub canvas_only_tooltip: String,
    pub fg_color: Rgba8,
    pub bg_color: Rgba8,
    pub recent_colors: Vec<Rgba8>,
    pub brush_size: f32,
    pub brush_opacity: f32,
    pub mirror_h: bool,
    pub canvas_only: bool,
    pub slots: Vec<PopupPaletteSlotSpec>,
}

impl Default for PopupPaletteSpec {
    fn default() -> Self {
        Self {
            title: String::new(),
            favorites_label: String::new(),
            recent_label: String::new(),
            size_label: String::new(),
            opacity_label: String::new(),
            swap_tooltip: String::new(),
            picker_tooltip: String::new(),
            fit_zoom_tooltip: String::new(),
            rotate_left_tooltip: String::new(),
            rotate_reset_tooltip: String::new(),
            rotate_right_tooltip: String::new(),
            mirror_h_tooltip: String::new(),
            canvas_only_tooltip: String::new(),
            fg_color: Rgba8::rgb(24, 24, 28),
            bg_color: Rgba8::rgb(255, 255, 255),
            recent_colors: Vec::new(),
            brush_size: 24.0,
            brush_opacity: 100.0,
            mirror_h: false,
            canvas_only: false,
            slots: Vec::new(),
        }
    }
}

/// Complete specification of PhotoCraft-style 2-column Right Sidebar (Collapsed Icon Strip + Expanded Dock).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RightSidebarSpec {
    pub visible: bool,
    pub workspace_label: String,
    pub expanded_groups: Vec<SidebarGroupSpec>,
    pub collapsed_icons: Vec<SidebarPanelTab>,
    pub active_flyout_id: Option<String>,
    #[serde(default)]
    pub floating: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub toggle_floating_tooltip: String,
    #[serde(default)]
    pub pin_tooltip: String,
}

/// Converts sRGB `Rgba8` to `[hue_deg (0..360), sat (0..=1), val (0..=1)]`.
pub fn rgb_to_hsv(color: Rgba8) -> [f32; 3] {
    let r = f32::from(color.r) / 255.0;
    let g = f32::from(color.g) / 255.0;
    let b = f32::from(color.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let sat = if max > 1e-6 { delta / max } else { 0.0 };
    let hue = if delta <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    [hue.rem_euclid(360.0), sat.clamp(0.0, 1.0), max.clamp(0.0, 1.0)]
}

/// Converts HSV (`hue_deg`, `sat`, `val`) + `alpha` to `Rgba8`.
pub fn hsv_to_rgb(hue_deg: f32, sat: f32, val: f32, alpha: u8) -> Rgba8 {
    let h = hue_deg.rem_euclid(360.0) / 60.0;
    let s = sat.clamp(0.0, 1.0);
    let v = val.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_u8 = |ch: f32| ((ch + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba8::rgba(to_u8(r1), to_u8(g1), to_u8(b1), alpha)
}

/// Formats `Rgba8` as upper-case `#RRGGBB`.
pub fn format_hex_rgb(c: Rgba8) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

/// Parses `#RRGGBB` or `#RRGGBBAA` hex color strings.
pub fn parse_hex_color(raw: &str) -> Option<Rgba8> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Rgba8::rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Rgba8::rgba(r, g, b, a))
        }
        _ => None,
    }
}

/// Truncates a filename to at most `max_chars` characters while preserving its `.ext` suffix
/// (e.g., `"very_long_screenshot_2026_final.png"` -> `"very_long_screens….png"`).
///
/// UTF-8 safe (counts Unicode scalar values) and treats dotfiles without an extra extension
/// (e.g., `".hidden_file"`) as extensionless names.
pub fn truncate_filename_preserving_ext(name: &str, max_chars: usize) -> String {
    let total = name.chars().count();
    if total <= max_chars || max_chars == 0 {
        return name.to_string();
    }
    if max_chars <= 2 {
        return name.chars().take(max_chars).collect();
    }
    if let Some(dot_byte) = name.rfind('.')
        && dot_byte > 0
    {
        let ext = &name[dot_byte + 1..];
        let valid_ext = !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric());
        if valid_ext {
            let ext_with_dot = &name[dot_byte..];
            let ext_chars = ext_with_dot.chars().count();
            if max_chars > ext_chars + 2 {
                let stem_keep = max_chars - ext_chars - 1;
                let stem_prefix: String = name[..dot_byte].chars().take(stem_keep).collect();
                return format!("{stem_prefix}…{ext_with_dot}");
            }
        }
    }
    let prefix: String = name.chars().take(max_chars - 1).collect();
    format!("{prefix}…")
}

/// Truncates a long file path in the middle while preserving start and end segments
/// (e.g., `"/home/user/…/project/photo.png"`).
pub fn truncate_path_middle(path: &str, max_chars: usize) -> String {
    let total = path.chars().count();
    if total <= max_chars || max_chars == 0 {
        return path.to_string();
    }
    if max_chars <= 3 {
        return path.chars().take(max_chars).collect();
    }
    let head_len = (max_chars - 1) / 3;
    let tail_len = max_chars - 1 - head_len;
    let head: String = path.chars().take(head_len).collect();
    let tail: String = path.chars().skip(total - tail_len).collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_ui::Rgba8;

    use super::{
        BrushPopoverSpec, BrushTipPreviewSpec, OptionControlSpec, ToolItemSpec, compute_toolbar_popover_origin,
        format_hex_rgb, hsv_to_rgb, parse_hex_color, rgb_to_hsv, truncate_filename_preserving_ext,
        truncate_path_middle,
    };

    #[test]
    fn truncates_long_filenames_preserving_extension_and_utf8() {
        assert_eq!(truncate_filename_preserving_ext("photo.png", 20), "photo.png");
        let short = truncate_filename_preserving_ext("my_very_long_screenshot_from_2026_final_v3.png", 22);
        assert!(short.ends_with("….png"), "got {short}");
        assert!(short.chars().count() <= 22);

        let vi = truncate_filename_preserving_ext("ảnh_chụp_màn_hình_siêu_dài_cần_chỉnh_sửa.webp", 20);
        assert!(vi.ends_with("….webp"), "got {vi}");
        assert!(vi.chars().count() <= 20);

        let no_ext = truncate_filename_preserving_ext("extremely_long_name_without_extension", 16);
        assert!(no_ext.ends_with('…'));
        assert_eq!(no_ext.chars().count(), 16);

        let dotfile = truncate_filename_preserving_ext(".hidden_super_long_config_name", 14);
        assert!(dotfile.ends_with('…'));
        assert_eq!(dotfile.chars().count(), 14);

        let mid = truncate_path_middle("/home/huynhat/Projects/photon-cz/assets/icons/photoncz-painter.png", 32);
        assert!(mid.contains('…'));
        assert!(mid.ends_with("photoncz-painter.png"));
        assert!(mid.chars().count() <= 32);
    }

    #[test]
    fn hsv_and_hex_color_math_roundtrips() {
        for &c in &[
            Rgba8::rgb(255, 0, 0),
            Rgba8::rgb(0, 220, 120),
            Rgba8::rgb(24, 96, 230),
            Rgba8::rgb(245, 245, 245),
            Rgba8::rgb(0, 0, 0),
        ] {
            let [h, s, v] = rgb_to_hsv(c);
            let back = hsv_to_rgb(h, s, v, c.a);
            assert!(c.r.abs_diff(back.r) <= 1);
            assert!(c.g.abs_diff(back.g) <= 1);
            assert!(c.b.abs_diff(back.b) <= 1);
            let hex = format_hex_rgb(c);
            assert_eq!(parse_hex_color(&hex), Some(c));
        }
    }

    #[test]
    fn tool_item_command_action_roundtrips_command_and_params() {
        let tool = ToolItemSpec::tool("move", "Move", "V", super::IconId::Move, None);
        assert!(!tool.is_command_action());
        assert_eq!(tool.flyout_command(), None);

        let action = ToolItemSpec::command_action(
            "move.skew",
            "Skew",
            "",
            super::IconId::TransformSkew,
            "painter.transform.begin",
            super::json!({ "mode": "skew" }),
        );
        assert!(action.is_command_action());
        assert_eq!(action.flyout_command(), Some(("painter.transform.begin", super::json!({ "mode": "skew" }))));

        let plain = ToolItemSpec::command_action(
            "move.free",
            "Free Transform",
            "Ctrl+T",
            super::IconId::FreeTransform,
            "painter.transform.begin",
            super::json!({}),
        );
        assert_eq!(plain.flyout_command(), Some(("painter.transform.begin", super::json!({}))));
    }

    #[test]
    fn toolbar_popover_anchors_directly_below_trigger() {
        let origin = compute_toolbar_popover_origin([120.0, 60.0], 24.0, [280.0, 200.0], [1280.0, 800.0]);
        assert_eq!(origin, [120.0, 86.0]);
    }

    #[test]
    fn toolbar_popover_clamps_to_left_and_right_viewport_edges() {
        let left = compute_toolbar_popover_origin([0.0, 60.0], 24.0, [280.0, 200.0], [1280.0, 800.0]);
        assert_eq!(left, [6.0, 86.0]);

        let right = compute_toolbar_popover_origin([1275.0, 60.0], 24.0, [280.0, 200.0], [1280.0, 800.0]);
        assert_eq!(right, [994.0, 86.0]);
    }

    #[test]
    fn toolbar_popover_flips_above_trigger_on_bottom_overflow() {
        let flipped = compute_toolbar_popover_origin([120.0, 700.0], 24.0, [280.0, 160.0], [1280.0, 800.0]);
        assert_eq!(flipped, [120.0, 538.0]);

        let no_room_above = compute_toolbar_popover_origin([120.0, 12.0], 24.0, [280.0, 160.0], [1280.0, 800.0]);
        assert_eq!(no_room_above, [120.0, 38.0]);
    }

    #[test]
    fn toolbar_popover_stays_inside_compact_640x420_window() {
        let origin = compute_toolbar_popover_origin([600.0, 380.0], 24.0, [300.0, 180.0], [640.0, 420.0]);
        assert_eq!(origin, [334.0, 198.0]);
        assert!(origin[0] + 300.0 <= 640.0 - 6.0);
        assert!(origin[1] + 180.0 <= 420.0 - 6.0);

        let oversized = compute_toolbar_popover_origin([300.0, 200.0], 24.0, [700.0, 800.0], [640.0, 420.0]);
        assert_eq!(oversized, [6.0, 6.0]);
    }

    #[test]
    fn toolbar_popover_trigger_spec_roundtrips_serde_with_optional_tip() {
        let spec = OptionControlSpec::PopoverTrigger {
            id: "brush.preset".to_string(),
            label: "Hard Round".to_string(),
            tooltip: "painter.brush.presetTip".to_string(),
            width: 150.0,
            open: true,
            enabled: false,
            brush_tip: Some(BrushTipPreviewSpec {
                tip_shape: "round".to_string(),
                hardness: 0.75,
                roundness: 1.0,
                angle_deg: 0.0,
                size_px: 24.0,
                is_eraser: true,
            }),
        };
        let json = serde_json::to_string(&spec);
        assert!(json.is_ok());
        if let Ok(json) = json {
            let decoded: Result<OptionControlSpec, _> = serde_json::from_str(&json);
            assert_eq!(decoded.ok(), Some(spec.clone()));
        }

        let legacy = super::json!({
            "kind": "popover_trigger",
            "id": "brush.preset",
            "label": "Brush",
            "tooltip": "painter.brush.presetTip",
            "width": 150.0,
            "open": false,
            "enabled": true
        });
        let decoded: Result<OptionControlSpec, _> = serde_json::from_value(legacy);
        assert!(matches!(decoded, Ok(OptionControlSpec::PopoverTrigger { brush_tip: None, .. })));
    }

    #[test]
    fn scrubber_preview_on_drag_defaults_false_and_roundtrips() {
        let legacy_json = super::json!({
            "kind": "scrubber",
            "id": "brush.size",
            "label": "Size",
            "value_text": "16 px",
            "value": 16.0,
            "min": 1.0,
            "max": 1000.0,
            "step": 1.0,
            "width": 92.0,
            "command_id": "painter.brush.set",
            "param_key": "size",
            "tooltip": "Size",
            "enabled": true
        });
        let parsed: Result<OptionControlSpec, _> = serde_json::from_value(legacy_json);
        assert!(matches!(parsed, Ok(OptionControlSpec::Scrubber { preview_on_drag: false, .. })));

        let live = OptionControlSpec::Scrubber {
            id: "transform.scale_x".to_string(),
            label: "W".to_string(),
            value_text: "100%".to_string(),
            value: 1.0,
            min: 0.05,
            max: 8.0,
            step: 0.05,
            width: 96.0,
            command_id: "painter.transform.update".to_string(),
            param_key: "scale_x".to_string(),
            tooltip: "W".to_string(),
            enabled: true,
            preview_on_drag: true,
        };
        let encoded = serde_json::to_string(&live);
        assert!(encoded.is_ok());
        if let Ok(encoded_json) = encoded {
            let decoded: Result<OptionControlSpec, _> = serde_json::from_str(&encoded_json);
            assert!(decoded.is_ok());
            if let Ok(decoded_spec) = decoded {
                assert_eq!(decoded_spec, live);
            }
        }
    }

    #[test]
    fn brush_popover_filter_is_case_insensitive_and_trims_query() {
        let mut spec = BrushPopoverSpec {
            search_query: String::new(),
            search_placeholder: "Filter brushes...".to_string(),
            group_builtin_label: "Built-in".to_string(),
            group_custom_label: "Custom".to_string(),
            no_matches_label: "No matching brushes".to_string(),
            settings_tooltip: "Brush Settings".to_string(),
            picker_tooltip: "Brush Tip & Presets".to_string(),
        };
        assert!(spec.matches_preset("Hard Round"));
        spec.search_query = "  HARD  ".to_string();
        assert!(spec.matches_preset("Hard Round"));
        assert!(!spec.matches_preset("Soft Star"));
        spec.search_query = "round".to_string();
        assert!(spec.matches_preset("hard ROUND"));
    }

    #[test]
    fn layer_context_menu_preserves_multi_selection_for_active_rows() {
        use super::{LayerContextLabels, LayerRowSpec, MenuNode, build_layer_row_context_menu};
        use photon_painter_engine_ui::IconId;

        let mut row = LayerRowSpec {
            id: 42,
            name: "L2".to_string(),
            kind_label: "Raster".to_string(),
            blend_label: "Normal".to_string(),
            opacity_pct: 100,
            visible: true,
            active: true,
            locked: false,
            lock_alpha: false,
            is_group: false,
            is_vector_layer: false,
            child_count: 0,
            expanded: true,
            depth: 0,
            has_mask: false,
            mask_enabled: true,
            mask_linked: true,
            editing_mask: false,
            clip_to_below: false,
            inherit_alpha: false,
            is_clipping_base: false,
            has_effects: false,
            label_color: None,
            fill_swatch: None,
            kind_icon: IconId::Layers,
            can_rasterize: false,
            can_merge_down: true,
        };
        let labels = LayerContextLabels::default();
        let active_menu = build_layer_row_context_menu(&row, true, false, &labels);
        let find_params = |nodes: &[MenuNode], mid: &str| {
            nodes.iter().find_map(|n| match n {
                MenuNode::Action { id, params, .. } if id == mid => Some(params.clone()),
                _ => None,
            })
        };
        assert_eq!(find_params(&active_menu, "layer.ctx.group"), Some(serde_json::json!({})));
        assert_eq!(find_params(&active_menu, "layer.ctx.duplicate"), Some(serde_json::json!({})));
        assert_eq!(find_params(&active_menu, "layer.ctx.delete"), Some(serde_json::json!({})));

        row.active = false;
        let inactive_menu = build_layer_row_context_menu(&row, true, false, &labels);
        assert_eq!(find_params(&inactive_menu, "layer.ctx.group"), Some(serde_json::json!({ "id": 42 })));
        assert_eq!(find_params(&inactive_menu, "layer.ctx.duplicate"), Some(serde_json::json!({ "id": 42 })));
        assert_eq!(find_params(&inactive_menu, "layer.ctx.delete"), Some(serde_json::json!({ "id": 42 })));
    }
}
