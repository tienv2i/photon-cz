# Plan: Krita Drawing Core (Stabilizer, Canvas-Only, Symmetry Drag, Pop-up Palette)

> Priority: **P1** · Target: Krita-aligned painting ergonomics on top of `photon-painter` (`iced + wgpu`, 3-mode `CanvasControlScheme`).

## Goals
1. **Weighted Stabilizer (Krita-style)**: `None` / `Basic` (EMA) / `Weighted` (sample queue + deadzone delay radius) with live drag-circle + tether string overlay on `ImageStage`.
2. **Canvas-Only Mode (`Tab`)**: Toggle hiding MenuBar, Options Bar, ToolRail, Sidebar, Document Tabs, and StatusBar for distraction-free painting (with Escape/Tab restore and text/dialog focus protection).
3. **Interactive Symmetry Axis Drag**: Drag the symmetry center/axis handle directly on canvas (with lock + visibility toggles on the toolbar/commands).
4. **Krita Pop-up Palette**: Right-click radial quick-access palette on canvas (`Krita`/`Hybrid` modes + command/shortcut) with favorite brush slots, compact HSV color ring/swatches, FG/BG + recent colors, and quick canvas rotate/mirror/zoom actions.

---

## Phase 1: Weighted Stabilizer + Canvas Overlay
- **Engine (`L2` `engine-painter`)**:
  - `stabilizer.rs`: Add `StabilizerMode` (`None` | `Basic` | `Weighted`), `stabilizer_distance` (`10..=200 px`, Krita sample queue / drag radius), `stabilizer_delay` (`0..=100 px`, deadzone delay radius), and live `current_point()` + `last_raw_point()` getters for UI tether rendering.
  - `tools.rs`, `paint.rs`, `paint_handlers.rs`, `commands/paint.rs`, `i18n.rs`: Store `brush_stabilizer_mode`, `brush_stabilizer_distance`, `brush_stabilizer_delay` in `PainterWorkspace` & `BrushParams` (and presets), expose via `painter.brush.set` and `painter.brush.stroke.begin`, full `En` + `Vi` i18n keys.
- **UI (`L5` `ui-iced-kit`, `L6` `ui-iced-painter`)**:
  - `image_stage.rs`: Render subtle stabilizer drag-circle (delay radius) + tether line from smoothed brush tip to raw cursor during active `Weighted` stroke.
  - `options_snapshot.rs` & `snapshot.rs`: Add compact stabilizer mode selector (`Off` / `Basic` / `Weighted`) + Distance/Delay controls on Brush/Eraser Options Toolbar (or folded cleanly when `Weighted` is active, never overflowing `Vi`), plus update stabilizer overlay coords on hot-path without full `refresh_snapshot()`.
- **DoD**: Unit tests for `None`/`Basic`/`Weighted` (delay deadzone, weighted average smoothing, catch-up finish), `cargo xtask ci` green, committed.

## Phase 2: Canvas-Only Mode (`Tab`) + Interactive Symmetry Drag
- **Engine (`L2` `engine-painter`)**:
  - Add `canvas_only: bool` on `PainterWorkspace` + command `painter.view.canvasOnly` (toggle or explicit `enabled: bool`).
  - Add `symmetry_locked: bool` and `symmetry_visible: bool` on `PainterDocument` (default `false` / `true`, persisted in `.pcz` manifest) + extend `painter.symmetry.set` (`locked`, `visible`, `center_x`, `center_y`, `reset_center`).
- **UI (`L5` `ui-iced-kit`, `L6` `ui-iced-painter`)**:
  - `Tab` shortcut toggles `painter.view.canvasOnly` when no text input / inline text / modal dialog has focus (works across all 3 `CanvasControlScheme` modes); View menu entry (`painter.view.canvasOnly`).
  - When `canvas_only == true`, hide MenuBar, Options Bar, ToolRail, DocumentTabBar, Right Sidebar, and StatusBar, leaving pure full-window `ImageStage` (+ subtle exit hint pill on hover/corner if needed).
  - Symmetry handle hit-test & drag in `ui-iced-painter/src/input.rs`: clicking and dragging the symmetry center diamond (when `symmetry_visible && !symmetry_locked`) moves `doc.symmetry_center` live (hot-path GPU overlay update without full `refresh_snapshot()`, commits via `painter.symmetry.set` on release). Add compact Lock & Visibility ghost icon toggles next to Symmetry dropdown when symmetry is active.
- **DoD**: Headless tests for `painter.view.canvasOnly`, symmetry lock/visibility/center persistence, shortcut tests across all 3 schemes, `cargo xtask ci` green, committed.

## Phase 3: Krita Pop-up Palette
- **Engine (`L2` `engine-painter`)**:
  - Add `favorite_presets: Vec<String>` (defaulting to 8 curated built-in brush presets) and `recent_colors: Vec<[u8; 4]>` (ring buffer up to 8 recent FG colors updated on brush stroke / color set) in `PainterWorkspace`, plus commands `painter.palette.toggleFavorite` and `painter.palette.selectSlot`.
  - Add `En` + `Vi` i18n keys for Pop-up Palette tooltips/actions.
- **UI (`L5` `ui-iced-kit`, `L6` `ui-iced-painter`)**:
  - Build reusable `popup_palette` overlay component in `L5` (`crates/ui-iced-kit/src/popup_palette.rs`): radial layout with 8 favorite brush preset pills around the ring, compact HSV Hue/SV selector + FG/BG swap + recent color swatches in the center/inner ring, and quick canvas actions (Reset Zoom, Fit, Rotate −15°/+15°/Reset, Mirror H, Canvas-Only).
  - Trigger on clean canvas right-click (click-without-drag, respecting right-click isolation so it never paints/selects; `Krita`/`Hybrid` right-click when not Alt+Right brush resizing; plus `painter.view.popupPalette` command/menu/shortcut for all 3 schemes).
  - Clamp anchor cleanly inside viewport including compact `640×420` windows; click outside or `Esc` dismisses.
- **DoD**: Unit tests for favorite slots, recent colors, viewport clamping (`640×420`), 3-scheme trigger predicates, `cargo xtask ci` green, committed.

## Phase 4: Live GUI + Vision QA, Archive & Push
- Launch real `photon-painter --control-port <port>` and capture screenshots via `photon-painter-cli`:
  1. Weighted Stabilizer active on Brush toolbar + live stroke (`En` + `Vi`).
  2. Canvas-Only Mode (`Tab`) active and restored.
  3. Symmetry active + dragged center + Lock/Hide toggles.
  4. Pop-up Palette open on canvas (`Dark` + `Light`, `En` + `Vi`, normal + `640×420`).
- Delegate screenshot inspection to `research` subagent (`Model: "flash"`). Fix any visual/layout/logic defects found.
- Archive `docs/plans/krita-drawing-core.md` → `docs/plans/archive/krita-drawing-core.md`, run `cargo xtask ci`, commit & `git push origin main`.
