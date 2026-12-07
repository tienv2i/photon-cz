//! Shared domain-agnostic Studio chrome models & layout specs (`L4`, zero GUI).
//!
//! Defines pure-data specifications for Splash/Home landing cards, Contextual Options Toolbar,
//! Collapsible Left ToolRail (1-col / 2-col + FG/BG Swatches + Quick Mask + Screen Mode), and
//! PhotoCraft-style 2-column Dockable Right Sidebar (Main Tabbed Groups + Collapsed Icon Strip + Flyout).

use photon_cz_engine_ui::{IconId, Rgba8};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Document preset card displayed on the Splash / Start screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplashPresetSpec {
    pub id: String,
    pub title: String,
    pub dimensions_label: String,
    pub width: u32,
    pub height: u32,
}

/// Recent document entry shown in Splash / Home screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentFileItem {
    pub path: String,
    pub file_name: String,
}

/// Pure view-model driving the Splash / Start screen before opening a workspace document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplashSpec {
    pub app_title: String,
    pub subtitle: String,
    pub new_doc_label: String,
    pub open_file_label: String,
    pub presets_heading: String,
    pub recent_heading: String,
    pub empty_recent_label: String,
    pub font_status_label: String,
    pub presets: Vec<SplashPresetSpec>,
    pub recent: Vec<RecentFileItem>,
}

/// Geometry metrics for left vertical ToolRail and right Dock Sidebar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudioChromeMetrics {
    pub options_bar_height: f32,
    pub tool_rail_1col_width: f32,
    pub tool_rail_2col_width: f32,
    pub tool_button_size: f32,
    pub right_icon_strip_width: f32,
    pub right_panel_width: f32,
    pub right_flyout_width: f32,
    pub right_tab_height: f32,
}

impl Default for StudioChromeMetrics {
    fn default() -> Self {
        Self {
            options_bar_height: 32.0,
            tool_rail_1col_width: 40.0,
            tool_rail_2col_width: 72.0,
            tool_button_size: 28.0,
            right_icon_strip_width: 40.0,
            right_panel_width: 268.0,
            right_flyout_width: 244.0,
            right_tab_height: 26.0,
        }
    }
}

/// Single interactive entry inside a tool slot (supports primary click + flyout alternatives).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolItemSpec {
    pub id: String,
    pub label: String,
    pub shortcut: String,
    pub icon: IconId,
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
    pub quick_mask_active: bool,
    pub quick_mask_label: String,
    pub screen_mode_label: String,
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
    Divider,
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
}

/// Pure view-model for a Photoshop/PhotoCraft-style Layers inspector panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayersPanelSpec {
    pub add_label: String,
    pub delete_label: String,
    pub active_blend_label: String,
    pub active_opacity_pct: u8,
    pub active_layer_id: Option<u64>,
    pub can_delete: bool,
    pub rows: Vec<LayerRowSpec>,
}

/// View-model for an interactive HSV/RGB Color Picker sidebar panel (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorPanelSpec {
    pub fg_color: Rgba8,
    pub bg_color: Rgba8,
    pub hue_deg: f32,
    pub sat: f32,
    pub val: f32,
    pub hex_label: String,
    pub fg_label: String,
    pub bg_label: String,
    pub swap_label: String,
}

/// One color chip inside [`SwatchesPanelSpec`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwatchEntrySpec {
    pub name: String,
    pub color: Rgba8,
}

/// View-model for an interactive Studio Swatches palette panel (`L4`, zero GUI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwatchesPanelSpec {
    pub active_fg: Rgba8,
    pub add_current_label: String,
    pub swatches: Vec<SwatchEntrySpec>,
}

/// One dock panel entry inside the Right Sidebar (`Layers`, `Color`, `Properties`, ...).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidebarPanelTab {
    pub id: String,
    pub label: String,
    pub icon: IconId,
    pub summary_lines: Vec<String>,
    #[serde(default)]
    pub layers_panel: Option<LayersPanelSpec>,
    #[serde(default)]
    pub color_panel: Option<ColorPanelSpec>,
    #[serde(default)]
    pub swatches_panel: Option<SwatchesPanelSpec>,
}

/// Stackable tab-group card in the expanded right dock column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidebarGroupSpec {
    pub group_id: String,
    pub tabs: Vec<SidebarPanelTab>,
    pub active_tab: usize,
}

/// Complete specification of PhotoCraft-style 2-column Right Sidebar (Collapsed Icon Strip + Expanded Dock).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RightSidebarSpec {
    pub visible: bool,
    pub workspace_label: String,
    pub expanded_groups: Vec<SidebarGroupSpec>,
    pub collapsed_icons: Vec<SidebarPanelTab>,
    pub active_flyout_id: Option<String>,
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

#[cfg(test)]
mod tests {
    use photon_cz_engine_ui::Rgba8;

    use super::{format_hex_rgb, hsv_to_rgb, parse_hex_color, rgb_to_hsv};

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
}
