//! Shared button models, sizing metrics, and state color resolution (`L4`, zero GUI).

use photon_cz_engine_ui::{ButtonVariant, ControlStatus, DesignTokens, IconId, Rgba8, UiThemeMode};

/// Standardized button density presets shared between `ui-iced` and `ui-egui`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    #[default]
    Compact,
    Standard,
    Icon,
}

impl ButtonSize {
    pub const fn padding(self) -> [f32; 2] {
        match self {
            Self::Compact => [10.0, 5.0],
            Self::Standard => [14.0, 6.0],
            Self::Icon => [6.0, 4.0],
        }
    }

    pub const fn font_size(self, tokens: &DesignTokens) -> f32 {
        match self {
            Self::Compact | Self::Icon => tokens.font_size_sm,
            Self::Standard => tokens.font_size_md,
        }
    }

    pub const fn min_height(self) -> f32 {
        match self {
            Self::Compact | Self::Icon => 26.0,
            Self::Standard => 30.0,
        }
    }
}

/// Position of a button inside a seamless horizontal segmented toggle `[A | B | C]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentEdge {
    Single,
    First,
    Middle,
    Last,
}

impl SegmentEdge {
    /// Returns `[top_left, top_right, bottom_right, bottom_left]` radii for seamless joined borders.
    pub const fn corners(self, r: f32) -> [f32; 4] {
        match self {
            Self::Single => [r, r, r, r],
            Self::First => [r, 0.0, 0.0, r],
            Self::Middle => [0.0, 0.0, 0.0, 0.0],
            Self::Last => [0.0, r, r, 0.0],
        }
    }
}

pub const fn segment_edge(index: usize, count: usize) -> SegmentEdge {
    if count <= 1 {
        SegmentEdge::Single
    } else if index == 0 {
        SegmentEdge::First
    } else if index + 1 >= count {
        SegmentEdge::Last
    } else {
        SegmentEdge::Middle
    }
}

/// Standardized pill `[on/off]` switch geometry shared across UI adapters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToggleSwitchMetrics {
    pub track_width: f32,
    pub track_height: f32,
    pub knob_radius: f32,
    pub gap: f32,
}

impl Default for ToggleSwitchMetrics {
    fn default() -> Self {
        Self { track_width: 34.0, track_height: 18.0, knob_radius: 6.5, gap: 8.0 }
    }
}

impl ToggleSwitchMetrics {
    pub const fn default_label(checked: bool) -> &'static str {
        if checked { "ON" } else { "OFF" }
    }
}

/// Interactive visual state of a button widget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonInteractState {
    Normal,
    Hovered,
    Pressed,
    Disabled,
}

/// Resolved RGBA8 colors & geometry for rendering an identical button in any toolkit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonStyle {
    pub background: Rgba8,
    pub text_color: Rgba8,
    pub border_color: Rgba8,
    pub border_width: f32,
    pub radius: f32,
}

/// Toolkit-agnostic button view model built from engine `ControlStatus` or direct spec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonModel {
    pub id: String,
    pub label: String,
    pub tooltip: Option<String>,
    pub icon: Option<IconId>,
    pub variant: ButtonVariant,
    pub active: bool,
    pub enabled: bool,
}

impl ButtonModel {
    pub fn from_control(status: Option<&ControlStatus>, fallback_id: &str, active: bool) -> Self {
        match status {
            Some(c) => Self {
                id: c.control_id.clone(),
                label: c.label.clone(),
                tooltip: c.tooltip.clone(),
                icon: c.icon,
                variant: c.variant,
                active,
                enabled: c.enabled,
            },
            None => Self {
                id: fallback_id.to_string(),
                label: fallback_id.to_string(),
                tooltip: None,
                icon: None,
                variant: ButtonVariant::Secondary,
                active,
                enabled: false,
            },
        }
    }
}

/// Resolves exact button colors, border, and corner radius identically across `ui-iced` and `ui-egui`.
pub const fn resolve_button_style(
    tokens: &DesignTokens,
    variant: ButtonVariant,
    active: bool,
    state: ButtonInteractState,
) -> ButtonStyle {
    let effective = if active { ButtonVariant::Primary } else { variant };
    let base_bg = match effective {
        ButtonVariant::Primary => tokens.accent,
        ButtonVariant::Secondary => tokens.surface_alt,
        ButtonVariant::Ghost => Rgba8::rgba(0, 0, 0, 0),
        ButtonVariant::Danger => tokens.danger,
    };
    let text_active = match effective {
        ButtonVariant::Primary if matches!(tokens.mode, UiThemeMode::HighContrast) => Rgba8::rgb(0, 0, 0),
        ButtonVariant::Primary | ButtonVariant::Danger => Rgba8::rgb(255, 255, 255),
        ButtonVariant::Secondary | ButtonVariant::Ghost => tokens.text,
    };
    let base_border = match effective {
        ButtonVariant::Primary => tokens.accent,
        ButtonVariant::Danger => tokens.danger,
        ButtonVariant::Ghost => Rgba8::rgba(0, 0, 0, 0),
        ButtonVariant::Secondary => tokens.border,
    };

    match state {
        ButtonInteractState::Disabled => ButtonStyle {
            background: rgba_with_alpha(tokens.surface_alt, 90),
            text_color: tokens.text_muted,
            border_color: rgba_with_alpha(tokens.border, 120),
            border_width: tokens.border_width,
            radius: tokens.radius_sm,
        },
        ButtonInteractState::Normal => ButtonStyle {
            background: base_bg,
            text_color: text_active,
            border_color: base_border,
            border_width: tokens.border_width,
            radius: tokens.radius_sm,
        },
        ButtonInteractState::Hovered => {
            let background = match effective {
                ButtonVariant::Ghost => tokens.surface_alt,
                _ => rgba_with_alpha(base_bg, 224),
            };
            let border_color = match effective {
                ButtonVariant::Danger => tokens.danger,
                ButtonVariant::Ghost => tokens.border,
                ButtonVariant::Primary | ButtonVariant::Secondary => tokens.accent,
            };
            ButtonStyle {
                background,
                text_color: text_active,
                border_color,
                border_width: tokens.border_width,
                radius: tokens.radius_sm,
            }
        }
        ButtonInteractState::Pressed => {
            let pressed_bg = match effective {
                ButtonVariant::Danger => rgba_with_alpha(tokens.danger, 190),
                _ => rgba_with_alpha(tokens.accent, 195),
            };
            let pressed_fg = if matches!(effective, ButtonVariant::Danger) {
                Rgba8::rgb(255, 255, 255)
            } else if matches!(tokens.mode, UiThemeMode::HighContrast) {
                Rgba8::rgb(0, 0, 0)
            } else {
                Rgba8::rgb(255, 255, 255)
            };
            let border_color = match effective {
                ButtonVariant::Danger => tokens.danger,
                _ => tokens.accent,
            };
            ButtonStyle {
                background: pressed_bg,
                text_color: pressed_fg,
                border_color,
                border_width: tokens.border_width,
                radius: tokens.radius_sm,
            }
        }
    }
}

const fn rgba_with_alpha(c: Rgba8, alpha: u8) -> Rgba8 {
    Rgba8 { r: c.r, g: c.g, b: c.b, a: alpha }
}
