# `photon-cz-ui-kit`

Standalone, zero-GUI (`L4`) UI-Kit crate containing shared button, switch, segmented-control, modal dialog, toolbar, floating pill-bar, vector icon, and context-menu models/metrics for `photoncz-viewer`, `photon-cz-editor`, and any external application built on `photon-cz-engine-ui`.

## Modules

- `button`: `ButtonSize`, `ButtonModel`, `ButtonStyle`, `ButtonInteractState`, `SegmentEdge` (`segment_edge`), `ToggleSwitchMetrics`, `resolve_button_style`.
- `dialog`: `DialogMetrics` (including `clamp_size` & `clamp_offset`), `DialogViewModel`, `DialogFieldModel` (`is_inline_row`), `DialogButtonModel`.
- `toolbar`: `ToolbarMetrics`, `PillActionItem`, `PillBarSpec`, `PillBarMetrics`, `PillBarLayout` (`PillBarLayout::compute` locks pixel alignment across immediate-mode `egui` and flexbox `iced` shells).
- `icons`: Normalized `[0..1]` vector geometry (`IconPrimitive`, `icon_primitives`) and 4x4 SSAA RGBA8 rasterizer (`rasterize_icon_rgba`).
- `menu`: `ContextMenuEntry`, `ContextMenuMetrics`, and preset `build_canvas_context_menu`.
- Root (`lib`): `InputStyle`, `resolve_input_style`.

## Reusing in Another App

1. Depend on `photon-cz-ui-kit` (and optionally `photon-cz-ui-iced` or `photon-cz-ui-egui` as toolkit adapters).
2. Map `UiState` + `DesignTokens` from `photon-cz-engine-ui` into `DialogViewModel::from_active(&ui)`, `resolve_button_style(...)`, and `ToolbarMetrics` / `PillBarSpec` + `PillBarLayout::compute(...)`.
3. Keep all component views (`components/*`) strictly routed through `kit::*` / `pill::*` adapters so themes (`Dark`, `Light`, `HighContrast`), seamless `1 px` dividers, modal locking, and pixel metrics remain consistent across apps.
