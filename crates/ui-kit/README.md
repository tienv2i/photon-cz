# `photon-cz-ui-kit`

Standalone, zero-GUI (`L4`) UI-Kit crate containing shared button, switch, segmented-control, modal dialog, toolbar, floating pill-bar, vector icon, and context-menu models/metrics for `photoncz-viewer`, `photon-cz-editor`, and any external application built on `photon-cz-engine-ui`.

## Modules

- `button`: `ButtonSize`, `ButtonModel`, `ButtonStyle`, `ButtonInteractState`, `SegmentEdge` (`segment_edge`), `ToggleSwitchMetrics`, `resolve_button_style`.
- `desktop`: `WindowChromeConfig`, `WindowChromeMetrics`, `WindowButtonLayout`, `TitlebarDoubleClickAction`, `WindowResizeEdge`, `detect_window_chrome_config`, `effective_ui_scale_multiplier`, `spawn_wayland_font_scale_watcher` (Wayland `text-scaling-factor` / `GDK_DPI_SCALE` + GNOME `button-layout` CSD config).
- `dialog`: `DialogMetrics` (including `clamp_size` & `clamp_offset`), `DialogViewModel`, `DialogTabModel`, `DialogFieldModel` (`is_inline_row`), `DialogButtonModel`.
- `toolbar`: `ToolbarMetrics`, `PillActionItem`, `PillBarSpec`, `PillBarMetrics`, `PillBarLayout` (`PillBarLayout::compute` locks pixel alignment across immediate-mode `egui` and flexbox `iced` shells).
- `icons`: Normalized `[0..1]` vector geometry (`IconPrimitive`, `icon_primitives`) and 4x4 SSAA RGBA8 rasterizer (`rasterize_icon_rgba`).
- `menu` / `menu_bar`: `ContextMenuEntry`, `ContextMenuMetrics`, `build_canvas_context_menu`, `MenuBarModel`, `MenuNode`, `TopMenuSpec`.
- `shortcuts`: Viewer keyboard shortcut mapping (`ShortcutAction`, `ShortcutKey`, `ShortcutModifiers`, `resolve_viewer_shortcut`).
- `studio`: Studio layout specs, HSV/Hex color helpers, `build_tab_context_menu`, `truncate_filename_preserving_ext`, and `truncate_path_middle`.
- Root (`lib`): `InputStyle`, `resolve_input_style`.

## Reusing in Another App

1. Depend on `photon-cz-ui-kit` (and optionally `photon-cz-ui-iced` or `photon-cz-ui-egui` as toolkit adapters).
2. Map `UiState` + `DesignTokens` from `photon-cz-engine-ui` into `DialogViewModel::from_active(&ui)`, `resolve_button_style(...)`, and `ToolbarMetrics` / `PillBarSpec` + `PillBarLayout::compute(...)`.
3. Keep all component views (`components/*`) strictly routed through `kit::*` / `pill::*` adapters so themes (`Dark`, `Light`, `HighContrast`), seamless `1 px` dividers, modal locking, and pixel metrics remain consistent across apps.
