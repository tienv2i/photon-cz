//! Shared pure UI-Kit models, tokens, button styles, and modal dialog specs (`L4`, zero GUI).
//!
//! Consumed identically by `ui-iced` (Viewer iced+wgpu & future Editor) and `ui-egui` (Viewer egui+glow)
//! so buttons, inputs, toolbars, and modal dialogs share unified visuals and layout rules.

pub mod brush_overlay;
pub mod button;
pub mod canvas_scrollbar;
pub mod color_wheel;
pub mod crop_overlay;
pub mod desktop;
pub mod dialog;
pub mod icons;
pub mod inline_text_overlay;
pub mod menu;
pub mod menu_bar;
pub mod shortcuts;
pub mod studio;
pub mod studio_dialog;
pub mod tone_graph;
pub mod toolbar;
pub mod transform_overlay;

use photon_painter_engine_ui::{DesignTokens, Rgba8};

pub use brush_overlay::BrushCursorSpec;
pub use button::{
    ButtonInteractState, ButtonModel, ButtonSize, ButtonStyle, SegmentEdge, ToggleSwitchMetrics, resolve_button_style,
    segment_edge,
};
pub use canvas_scrollbar::{
    CANVAS_SCROLLBAR_INSET, CANVAS_SCROLLBAR_THICKNESS, CanvasScrollbarAxis, CanvasScrollbarsLayout,
};
pub use color_wheel::{ColorSelectorMode, GamutMaskPreset, angular_distance_deg};
pub use crop_overlay::{
    CropAspectMode, CropConstraints, CropCursor, CropHandle, CropRect, apply_crop_handle_drag,
    apply_crop_handle_drag_constrained, cursor_for_crop_handle, hit_test_crop_handle,
};
pub use desktop::{
    DesktopEnv, DesktopSessionEnv, FontScaleWatcher, MAX_FONT_SCALE, MIN_FONT_SCALE, TitlebarDoubleClickAction,
    WindowButtonLayout, WindowChromeConfig, WindowChromeMetrics, WindowControlButton, WindowResizeEdge,
    classify_desktop_env, detect_desktop_env, detect_system_font_scale, detect_window_chrome_config,
    effective_ui_scale_multiplier, is_wayland_session, parse_kcmfonts_dpi_scale, resolve_ui_scale,
    spawn_wayland_font_scale_watcher,
};
pub use dialog::{DialogButtonModel, DialogFieldModel, DialogMetrics, DialogTabModel, DialogViewModel};
pub use icons::{ALL_ICONS, IconPrimitive, icon_primitives, rasterize_icon_rgba};
pub use inline_text_overlay::InlineTextOverlaySpec;
pub use menu::{ContextMenuEntry, ContextMenuMetrics, build_canvas_context_menu, compute_context_entries_width};
pub use menu_bar::{
    MENU_VIEWPORT_MARGIN_PX, MENU_WIDTH_MAX_PX, MENU_WIDTH_MIN_PX, MenuBarMetrics, MenuBarModel, MenuNode, TopMenuSpec,
    compute_menu_nodes_width, compute_menu_rows_width, estimate_menu_text_width,
};
pub use shortcuts::{ShortcutAction, ShortcutKey, ShortcutModifiers, resolve_viewer_shortcut};
pub use studio::{
    BRUSH_SETTINGS_FLYOUT_ID, BRUSHES_FLYOUT_ID, BrushDynamicsUiSpec, BrushMaterialSpec, BrushPanelTab,
    BrushPopoverSpec, BrushPresetEntrySpec, BrushSettingsSection, BrushTipPreviewSpec, BrushWorkflowSpec,
    BrushesPanelSpec, ChannelRowKind, ChannelRowSpec, ChannelsPanelSpec, ColorPanelSpec, ColorPickerChannel,
    ColorPickerLabels, ColorPickerModelChoice, ColorPickerSpec, DocumentTabBarSpec, DocumentTabSpec,
    GradientEditorAlphaStopSpec, GradientEditorSpec, GradientPopoverSpec, GradientPresetItemSpec,
    GradientSwatchStopSpec, HistoryEntrySpec, HistoryPanelSpec, LayerContextLabels, LayerRowSpec, LayersPanelSpec,
    NavigatorPanelSpec, NewDocumentDialogSpec, OptionControlSpec, OptionsBarSpec, PathRowSpec, PathsPanelSpec,
    PopupPaletteSlotSpec, PopupPaletteSpec, PresetCardSpec, PresetCategoryChipSpec, RecentFileItem, RightSidebarSpec,
    SegmentedIconItemSpec, SessionExtraActionSpec, SidebarGroupSpec, SidebarPanelTab, SnapshotEntrySpec, SplashSpec,
    StudioChoiceSpec, StudioChromeMetrics, SwatchEntrySpec, SwatchesPanelSpec, TOOLBAR_POPOVER_GAP_PX,
    TOOLBAR_POPOVER_MARGIN_PX, TabContextLabels, ToolItemSpec, ToolRailSpec, ToolSectionSpec, ToolSlotSpec,
    build_layer_row_context_menu, build_tab_context_menu, compute_toolbar_popover_origin, format_hex_rgb, hsv_to_rgb,
    parse_hex_color, rgb_to_hsv, truncate_filename_preserving_ext, truncate_path_middle,
};
pub use studio_dialog::{
    STUDIO_COMPACT_BREAKPOINT_W, STUDIO_MEDIUM_BREAKPOINT_W, STUDIO_MIN_CANVAS_W, StudioDialogChromeLabels,
    StudioDialogLayout, StudioDialogMetrics, StudioDialogViewModel, StudioSectionModel, StudioToolModel,
};
pub use tone_graph::{
    CurvesGraphSpec, LevelsGraphSpec, LevelsHandle, ToneChannel, clamp_levels_input_drag, hit_test_curve_point,
    hit_test_levels_input_handle, hit_test_levels_output_handle, insert_or_select_curve_point,
    levels_gamma_from_pos_norm, levels_gamma_pos_norm, move_curve_point, nudge_curve_point, paint_pencil_curve,
    remove_curve_point,
};
pub use toolbar::{PillActionItem, PillBarLayout, PillBarMetrics, PillBarSpec, ToolbarMetrics, ViewerPillMetrics};
pub use transform_overlay::{TransformHandle, TransformOverlaySpec, hit_test_transform_handle};

/// Resolved text input colors shared across UI kits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputStyle {
    pub background: Rgba8,
    pub text_color: Rgba8,
    pub placeholder_color: Rgba8,
    pub border_color: Rgba8,
    pub border_width: f32,
    pub radius: f32,
}

pub const fn resolve_input_style(tokens: &DesignTokens, focused: bool) -> InputStyle {
    InputStyle {
        background: tokens.background,
        text_color: tokens.text,
        placeholder_color: tokens.text_muted,
        border_color: if focused { tokens.accent } else { tokens.border },
        border_width: tokens.border_width,
        radius: tokens.radius_sm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_painter_engine_ui::{ButtonVariant, UiThemeMode};

    #[test]
    fn primary_button_uses_accessible_contrast_on_all_themes() {
        for mode in [UiThemeMode::Dark, UiThemeMode::Light, UiThemeMode::HighContrast] {
            let tokens = DesignTokens::from_mode(mode);
            let style = resolve_button_style(&tokens, ButtonVariant::Primary, false, ButtonInteractState::Normal);
            assert_ne!(style.background, style.text_color);
            assert_eq!(style.border_color, tokens.accent);
        }
    }

    #[test]
    fn all_icons_rasterize_non_empty_coverage() {
        for &icon in ALL_ICONS {
            let rgba = rasterize_icon_rgba(icon, 24, Rgba8::rgb(240, 244, 248));
            assert_eq!(rgba.len(), 24 * 24 * 4);
            assert!(rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0), "icon {icon:?} produced blank bitmap");
        }
    }
}
