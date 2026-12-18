# Plan: Right Sidebar & Document Tab Bar UI/Behavior Fixes

> Follow-up to the focused Right Sidebar & Document Tab Bar audit.

---

## Phase 1 — Right Sidebar Layout, Floating Mode & Panels

- [x] **Fix Brush Studio overlap in Floating mode** (`floating_sidebar.rs`, `brush_panel.rs`, `workspace.rs`):
  - Skip `BRUSH_SETTINGS_FLYOUT_ID` / `BRUSHES_FLYOUT_ID` inside `floating_sidebar.rs` Floating card (matching Docked mode).
  - Add `floating_brush_panel_overlay_with_inset` in `brush_panel.rs` and offset by the floating strip width (`50px`) when `snap.right_sidebar.floating` is true.
- [x] **Fix `DocumentTabBar` overlap & Floating icon strip** (`workspace.rs`, `floating_sidebar.rs`, `handlers.rs`, `studio.rs`):
  - Apply `right_sidebar_overlay` + `floating_brush_panel_overlay` to `center_surface` (below `tab_bar`), not over `tab_bar`.
  - In Floating mode, emit all `expanded_groups` tabs (`Color`, `Swatches`, `Layers`, `Channels`, `Paths`), deduplicate `collapsed_icons` already in `expanded_groups`, and wrap `strip_col` in a vertical `scrollable` clamped to `window_size.height`.
  - Clear `docs.right_flyout` when switching to `RightSidebarMode::Docked` so no duplicate floating card remains.
  - Replace hardcoded `240px` height on Docked `top` group with responsive `FillPortion(2)` / `FillPortion(3)` so `640×420` preserves space for `Layers`.
- [x] **Wire `Pin` / auto-close on canvas press & `Escape`** (`input.rs`, `shortcuts.rs`):
  - Auto-close unpinned Floating flyouts when pressing on the canvas; allow `Escape` to close Docked flyouts too.
- [x] **Sync Layers filter/rename/BG popup across flyout & Floating + fix Navigator/Ghost buttons** (`layers_panel.rs`, `snapshot.rs`, `sidebar_panels.rs`):
  - Filter `layers.rows` non-destructively at render time in `layers_panel_body`; disable `filter_btn` when no doc is open.
  - Update both `expanded_groups` and `collapsed_icons` in `apply_layer_ui_state` and `apply_layer_context`.
  - Position Navigator `vp_box` using `nav.pan` and use `ButtonVariant::Ghost` for Paths footer & Navigator chrome buttons.

**DoD**: Unit tests for `apply_layer_ui_state` sync, Docked switch clearing `right_flyout`, and Navigator pan + `cargo xtask ci` passes + atomic commit.

---

## Phase 2 — Document Tab Bar Overflow, Shortcuts & Hot-Path Fixes

- [x] **Horizontal scrollable Document Tab Bar** (`crates/ui-iced-kit/src/studio.rs`):
  - Keep `[Home]` and `[+]` pinned while wrapping tabs in a clean horizontal `scrollable` so 8+ tabs never overflow off-screen; highlight full tab chip on hover.
- [x] **Unlock `Ctrl+Tab` / `Ctrl+Shift+Tab` & `Ctrl+W`/`Ctrl+Alt+W` on Home** (`crates/ui-iced-painter/src/shortcuts.rs`):
  - Allow switching back from Home to open documents via `Ctrl+Tab` and closing via `Ctrl+W` / `Ctrl+Alt+W` when tabs exist.
- [x] **Eliminate redundant `refresh_snapshot()` on context menus, Home click & sidebar sliders** (`crates/ui-iced-painter/src/studio_handlers.rs`, `snapshot.rs`):
  - Mutate `self.snapshot` directly on `OpenDocTabMenu`, `CloseTabContextMenu`, `OpenLayerContextMenu`, and skip `ShowHome` when already on Home.
  - Use hot-path updates for `SetLayerOpacity` and `SetColorRgba` slider drags instead of full snapshot rebuilds.

**DoD**: Unit tests for Home `Ctrl+Tab`, tab/layer context hot-path, and `SetLayerOpacity` sync + `cargo xtask ci` passes + atomic commit + archive plan.
