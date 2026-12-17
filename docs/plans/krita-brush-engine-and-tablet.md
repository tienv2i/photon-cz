# Plan: Krita Brush Engine & Tablet (Stylus Pressure/Tilt, Color Smudge, Brush Tags)

> Priority: **P1** · Target: Krita-aligned expressive painting with Stylus Pressure Curve + Tilt dynamics, Wet Color Smudge brush engine, and Tag-based Brush Preset organization.

## Goals
1. **Stylus Pressure Curve & Tilt Dynamics**: Extend `StrokePoint` with `tilt_x` / `tilt_y`, add configurable Pressure Curve gamma (`0.25..=4.0`, Soft / Linear / Firm presets) + Pressure→Size / Pressure→Opacity / Tilt→Angle & Roundness toggles.
2. **Color Smudge / Wet Mixing Brush Engine**: Add Krita-style `smudge_length` (`0..=100%`) and `smudge_color_rate` (`0..=100%`) dirty-rect-bounded wet color mixing directly inside `ActiveStrokeSession`, plus built-in `Wet Oil Smudge` and `Soft Blender` presets.
3. **Tag-based Brush Presets**: Add `tags: Vec<String>` to `BrushPreset`, curate tags (`sketch`, `ink`, `paint`, `smudge`, `eraser`), add `painter.brushes.setTagFilter` / `painter.brushes.setTags`, and render localized filter chips (`All` | `Favorites` | `Sketch` | `Ink` | `Paint` | `Smudge` | `Eraser`) on the Brushes panel & Brush popover.

---

## Phase 1: Stylus Pressure / Tilt & Pressure Curve
- **Engine (`L2` `engine-painter`)**:
  - Extend `StrokePoint` (`paint.rs`) with `#[serde(default)] pub tilt_x: f32` and `#[serde(default)] pub tilt_y: f32`, interpolated cleanly in `DabWalker` and `StrokeStabilizer`.
  - Add `pressure_curve_gamma: f32` (default `1.0`, clamped `0.25..=4.0`), `pressure_size: bool` (default `true`), `pressure_opacity: bool` (default `false`), `tilt_angle: bool` (default `true`) on `BrushParams` & `PainterState`.
  - Evaluate `eval_pressure_curve(raw_pressure, gamma)` (`raw.clamp(0.0, 1.0).powf(gamma)`) for both size & opacity dynamics, and apply stylus tilt azimuth/elevation (`tilt_x`, `tilt_y`) to tip angle & roundness in `stamp_with_dynamics_and_symmetry`.
  - Parse optional `tilt_x` / `tilt_y` in `parse_point_value` (`paint_handlers.rs`) and expose `pressure_curve_gamma`, `pressure_size`, `pressure_opacity`, `tilt_angle` in `painter.brush.set` (`commands/paint.rs`, `paint_handlers.rs`).
- **DoD**: Headless tests verifying Soft vs Firm pressure curve gamma, pressure→opacity, tilt angle & roundness shaping; `cargo xtask ci` green, committed.

## Phase 2: Color Smudge / Wet Mixing Brush Engine
- **Engine (`L2` `engine-painter`)**:
  - Add `#[serde(default)] pub smudge_length: f32` (`0..=100%`) and `#[serde(default = "default_smudge_color_rate")] pub smudge_color_rate: f32` (`0..=100%`, default `50%`) to `BrushParams`, `BrushPreset`, `PainterState`, and `painter.brush.set`.
  - Implement dirty-rect/tile-bounded wet color sampling & carry mixing in `ActiveStrokeSession::push_points` when `smudge_length > 0.0`: sample average RGBA under each dab from `target`, blend with `smudge_carry` + FG color (`color_rate`), and stamp directly onto touched tiles without full-canvas scans.
  - Add 2 curated built-in Krita presets (`wet_oil_smudge`, `soft_blender`) and `En` + `Vi` i18n keys.
- **UI (`L6` `ui-iced-painter`)**:
  - Surface `Smudge` scrubber on Brush Options toolbar (or when smudge preset active) and Brush Settings panel.
- **DoD**: Headless tests verifying wet color pickup & drag mixing across two colored halves of a canvas (zero full-canvas scan, dirty-rect bounded), `cargo xtask ci` green, committed.

## Phase 3: Tag-based Brush Presets & Filter Chips
- **Engine (`L2` `engine-painter`)**:
  - Add `#[serde(default)] pub tags: Vec<String>` to `BrushPreset` and tag all built-in presets (`sketch`, `ink`, `paint`, `smudge`, `eraser`).
  - Add `brush_tag_filter: Option<String>` on `PainterState` + commands `painter.brushes.setTagFilter` and `painter.brushes.setTags`.
  - Add `En` + `Vi` i18n keys for tag filter chips (`All`, `Favorites`, `Sketch`, `Ink`, `Paint`, `Smudge`, `Eraser`).
- **UI (`L4` `ui-kit`, `L5` `ui-iced-kit`, `L6` `ui-iced-painter`)**:
  - Add `active_tag: Option<String>` and `tag_chips: Vec<(String, String)>` to `BrushesPanelSpec`.
  - Render compact horizontal filter chips in Brushes panel & Brush popover (`ui-iced-kit/src/brush_popover.rs`, `studio.rs`) so users can filter presets by tag or Favorites in 1 click.
- **DoD**: Unit tests for tag filtering (`all`, `favorites`, `sketch`, `smudge`, etc.), `cargo xtask ci` green, committed.

## Phase 4: Live GUI + Vision QA, Archive & Push
- Launch real `photon-painter --control-port <port>` and capture screenshots verifying:
  1. Pressure-curve + tilt stroke rendering (varying pressure & tilt points via CLI).
  2. Wet Color Smudge brush dragging red into blue smoothly on canvas.
  3. Brushes Popover / Panel showing Tag filter chips (`En` + `Vi`, `Dark` + `Light`) with zero clipping or raw keys.
- Delegate screenshot inspection to `research` subagent (`Model: "flash"`). Fix any defects found.
- Archive `docs/plans/krita-brush-engine-and-tablet.md` → `docs/plans/archive/krita-brush-engine-and-tablet.md`, run `cargo xtask ci`, commit & `git push origin main`.
