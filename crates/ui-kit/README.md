# `photon-painter-ui-kit`

Standalone, zero-GUI (`L4`) UI-Kit crate containing shared button, switch, segmented-control, modal dialog, studio-dialog, toolbar, floating pill-bar, vector icon, overlay, color-wheel, tone-graph, and context-menu models/metrics for `photon-painter` and any external application built on `photon-painter-engine-ui`.

## Modules

- `brush_overlay`: Pure brush cursor/outline geometry.
- `button`: `ButtonSize`, `ButtonModel`, `ButtonStyle`, `ButtonInteractState`, `SegmentEdge` (`segment_edge`), `ToggleSwitchMetrics`, `resolve_button_style`.
- `canvas_scrollbar`: Pure canvas scrollbar metrics and thumb math.
- `color_wheel`: Color wheel / SV-box geometry and gamut-mask helpers.
- `desktop`: `WindowChromeConfig`, `WindowChromeMetrics`, `WindowButtonLayout`, `TitlebarDoubleClickAction`, `WindowResizeEdge`, `detect_window_chrome_config`, `effective_ui_scale_multiplier`, `spawn_wayland_font_scale_watcher` (Wayland `text-scaling-factor` / `GDK_DPI_SCALE` + GNOME `button-layout` CSD config).
- `dialog`: `DialogMetrics` (including `clamp_size` & `clamp_offset`), `DialogViewModel` (with localized `toggle_on_label` / `toggle_off_label`), `DialogTabModel`, `DialogFieldModel` (`is_inline_row`), `DialogButtonModel`.
- `icons`: Normalized `[0..1]` vector geometry (`IconPrimitive`, `icon_primitives`) and 4x4 SSAA RGBA8 rasterizer (`rasterize_icon_rgba`).
- `inline_text_overlay`: Caret/selection geometry for inline canvas text editing.
- `menu` / `menu_bar`: `ContextMenuEntry`, `ContextMenuMetrics`, `build_canvas_context_menu`, `MenuBarModel`, `MenuNode`, `TopMenuSpec`.
- `shortcuts`: Keyboard shortcut mapping (`ShortcutAction`, `ShortcutKey`, `ShortcutModifiers`).
- `studio`: Studio layout specs, HSV/Hex color helpers, `build_tab_context_menu`, `build_layer_context_menu`, `truncate_filename_preserving_ext`, and `truncate_path_middle`.
- `studio_dialog`: Layout and view-models for full-canvas studio dialogs (Liquify, Camera Raw, scoped `Filter > AI` tools).
- `tone_graph`: Levels/Curves tone graph math and hit-testing.
- `toolbar`: `ToolbarMetrics`, `PillActionItem`, `PillBarSpec`, `PillBarMetrics`, `PillBarLayout`.
- `transform_overlay`: Free Transform / Warp / Perspective handle hit-testing and overlay geometry.
- Root (`lib`): `InputStyle`, `resolve_input_style`.

## Reusing in Another App

1. Depend on `photon-painter-ui-kit` (and optionally `photon-painter-ui-iced-kit` as the `iced` toolkit adapter).
2. Map `UiState` + `DesignTokens` from `photon-painter-engine-ui` into `DialogViewModel::from_active(&ui)`, `resolve_button_style(...)`, and `ToolbarMetrics` / `PillBarSpec` + `PillBarLayout::compute(...)`.
3. Keep all component views (`components/*`) strictly routed through `kit::*` / `pill::*` adapters so themes (`Dark`, `Light`, `HighContrast`), seamless `1 px` dividers, modal locking, and pixel metrics remain consistent across apps.
