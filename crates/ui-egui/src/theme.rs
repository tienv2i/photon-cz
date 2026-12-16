//! Custom theme wrapper adapted from `engine-ui`'s `DesignTokens` and single embedded Noto Sans font setup for `egui`.

use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, ThemePreference, Visuals,
};
use photon_cz_engine::{DesignTokens, Rgba8, UiAppearance, UiFontFamily, UiThemeMode};
use photon_cz_ui_kit::resolve_input_style;

/// Embedded Noto Sans Regular font (`NotoSans-Regular.ttf`) — identical across all GUIs.
pub const NOTO_SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");
/// Embedded Adwaita Sans Regular font (`AdwaitaSans-Regular.ttf`).
pub const ADWAITA_SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/AdwaitaSans-Regular.ttf");
/// Embedded Noto Serif Regular font (`NotoSerif-Regular.ttf`).
pub const NOTO_SERIF_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NotoSerif-Regular.ttf");

/// Converts toolkit-agnostic [`Rgba8`] into an unmultiplied `egui::Color32` (matching `iced::Color`).
pub fn to_color32(c: Rgba8) -> Color32 {
    if c.a == 255 { Color32::from_rgb(c.r, c.g, c.b) } else { Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a) }
}

/// Shared visual tokens mapped from [`DesignTokens`] so all GUIs render identically across OS themes.
#[derive(Clone, Copy, Debug)]
pub struct ThemeTokens {
    pub raw: DesignTokens,
    pub mode: UiThemeMode,
    pub background: Color32,
    pub surface: Color32,
    pub surface_alt: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub backdrop: Color32,
}

impl ThemeTokens {
    pub fn from_mode(mode: UiThemeMode) -> Self {
        Self::from_appearance(mode, UiAppearance::default())
    }

    pub fn from_appearance(mode: UiThemeMode, appearance: UiAppearance) -> Self {
        let resolved = mode.resolve();
        let raw = DesignTokens::from_appearance(resolved, appearance);
        Self {
            raw,
            mode: resolved,
            background: to_color32(raw.background),
            surface: to_color32(raw.surface),
            surface_alt: to_color32(raw.surface_alt),
            border: to_color32(raw.border),
            text: to_color32(raw.text),
            text_muted: to_color32(raw.text_muted),
            accent: to_color32(raw.accent),
            danger: to_color32(raw.danger),
            success: to_color32(raw.success),
            backdrop: to_color32(raw.backdrop),
        }
    }

    pub fn apply(self, ctx: &egui::Context) {
        let mut visuals = match self.mode.resolve() {
            UiThemeMode::Light => Visuals::light(),
            UiThemeMode::Dark | UiThemeMode::HighContrast | UiThemeMode::System => Visuals::dark(),
        };
        let input_idle = resolve_input_style(&self.raw, false);
        let input_focus = resolve_input_style(&self.raw, true);
        let radius = CornerRadius::same(self.raw.radius_sm as u8);

        visuals.panel_fill = self.background;
        visuals.window_fill = self.surface_alt;
        visuals.extreme_bg_color = to_color32(input_idle.background);
        visuals.faint_bg_color = self.surface;
        visuals.override_text_color = Some(self.text);
        visuals.selection.bg_fill = self.accent.gamma_multiply(0.35);
        visuals.selection.stroke = Stroke::new(input_focus.border_width, to_color32(input_focus.border_color));
        visuals.widgets.noninteractive.bg_fill = self.surface;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(self.raw.border_width, self.border);
        visuals.widgets.inactive.bg_fill = self.surface_alt;
        visuals.widgets.inactive.bg_stroke = Stroke::new(input_idle.border_width, to_color32(input_idle.border_color));
        visuals.widgets.inactive.corner_radius = radius;
        visuals.widgets.hovered.bg_fill = self.surface_alt;
        visuals.widgets.hovered.bg_stroke = Stroke::new(input_focus.border_width, to_color32(input_focus.border_color));
        visuals.widgets.hovered.corner_radius = radius;
        visuals.widgets.active.bg_fill = self.accent;
        visuals.widgets.active.corner_radius = radius;

        let theme_pref = match self.mode.resolve() {
            UiThemeMode::Light => ThemePreference::Light,
            UiThemeMode::Dark | UiThemeMode::HighContrast | UiThemeMode::System => ThemePreference::Dark,
        };
        let active_theme = match theme_pref {
            ThemePreference::Light => egui::Theme::Light,
            _ => egui::Theme::Dark,
        };
        ctx.options_mut(|o| o.theme_preference = theme_pref);
        ctx.style_mut_of(active_theme, |s| {
            s.spacing.item_spacing = egui::Vec2::splat(self.raw.button_spacing);
            s.text_styles.insert(TextStyle::Small, FontId::proportional(self.raw.font_size_sm));
            s.text_styles.insert(TextStyle::Body, FontId::proportional(self.raw.font_size_md));
            s.text_styles.insert(TextStyle::Button, FontId::proportional(self.raw.font_size_md));
            s.text_styles.insert(TextStyle::Heading, FontId::proportional(self.raw.font_size_lg));
            s.visuals = visuals.clone();
        });
        ctx.set_visuals(visuals);
    }
}

/// Installs our bundled UI fonts into `egui` with `selected` prioritized first (0 ms OS scan).
pub fn install_ui_fonts(ctx: &egui::Context, selected: UiFontFamily) {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert("noto_sans".to_owned(), Arc::new(FontData::from_static(NOTO_SANS_REGULAR)));
    fonts.font_data.insert("adwaita_sans".to_owned(), Arc::new(FontData::from_static(ADWAITA_SANS_REGULAR)));
    fonts.font_data.insert("noto_serif".to_owned(), Arc::new(FontData::from_static(NOTO_SERIF_REGULAR)));
    let order: [&str; 3] = match selected {
        UiFontFamily::NotoSans => ["noto_sans", "adwaita_sans", "noto_serif"],
        UiFontFamily::AdwaitaSans => ["adwaita_sans", "noto_sans", "noto_serif"],
        UiFontFamily::NotoSerif => ["noto_serif", "noto_sans", "adwaita_sans"],
    };
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    for name in order {
        prop.push(name.to_owned());
    }
    fonts.families.entry(FontFamily::Monospace).or_default().push("noto_sans".to_owned());
    ctx.set_fonts(fonts);
}

/// Installs ONLY our embedded `NotoSans-Regular.ttf` as primary font into `egui`.
pub fn install_noto_sans_only(ctx: &egui::Context) {
    install_ui_fonts(ctx, UiFontFamily::NotoSans);
}
