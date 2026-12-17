# Plan 5 — Vector Completion & Auto-Save UI

> Goal: Complete core vector styling & text-to-path workflows (gradient fill/stroke + SVG `<defs>` round-trip, `painter.text.toPath`, direct Boolean/Align toolbar buttons) and wire periodic `.pcz` Auto-Save + Startup Crash Recovery Banner into `ui-iced-painter`.

## Phase 1: Vector Gradient Fill & Stroke + SVG `<defs>` Round-Trip (`L2` + `L6`)
- Add `VectorGradient` (`GradientKind` Linear/Radial, `objectBoundingBox` `x0/y0/x1/y1`, `stops: Vec<GradientStop>`) and optional `#[serde(default)] fill_gradient` / `stroke_gradient` fields on `VectorLayerData`.
- Rasterize gradient fills and gradient strokes in `VectorLayerData::rebuild_cache` and `rasterize_proxy_rgba` using scanline coverage + `sample_gradient_stops`, bounded to `render_bounds`.
- Export and import `<defs><linearGradient>` / `<radialGradient>` and `url(#id)` fill/stroke references in `crates/engine-painter/src/svg.rs` with round-trip unit tests.
- Register `painter.shape.setGradient` command (`L2`, undoable) and add compact gradient fill/stroke toggle controls on Shape/Pen Options Toolbar (`En`/`Vi` i18n).
- **DoD**: `cargo xtask ci` passes, headless tests verify gradient rasterization + SVG `<defs>` round-trip.

## Phase 2: Convert Text to Vector Path & Direct Boolean/Align Toolbar (`L2` + `L6`)
- Add `text_to_vector_path(...)` in `crates/engine-painter/src/text.rs` using `ttf_parser::OutlineBuilder` to produce true cubic Bézier `VectorPath` subpaths (zero new dependencies).
- Register `painter.text.toPath` (`L2`, undoable) converting active `LayerKind::Text` into `LayerKind::Vector` (preserving parent Vector Layer, name, blend mode, opacity, mask).
- Expose `Convert to Path` on Type Options Toolbar & `Layer` menu, and add direct `Ghost` icon buttons for Boolean ops (`Unite`, `Subtract`, `Intersect`, `Exclude`) and Align (`Left`, `Center H`, `Right`, `Top`, `Center V`, `Bottom`) on Vector Options Toolbar (`IconId` only, `En`/`Vi` i18n tooltips).
- **DoD**: `cargo xtask ci` passes, headless tests verify `painter.text.toPath` produces editable knots/subpaths and preserves Vector Layer nesting.

## Phase 3: Periodic UI Auto-Save Timer & Startup Crash Recovery Banner (`L6`)
- Wire periodic `60s` timer subscription in `ui-iced-painter` calling `painter.doc.autosave` when dirty documents exist and no active stroke/drag is in progress.
- Query `painter.doc.listRecovery` at startup and render a compact, non-blocking Recovery Banner (`Recover` / `Discard`) when recovery snapshots exist (`En`/`Vi` i18n, Dark/Light & `640×420` safe).
- **DoD**: `cargo xtask ci` passes, unit tests verify recovery banner state & i18n keys.

## Phase 4: Live GUI + Vision QA (`flash`) + Archive + Push
- Launch live `photon-painter --control-port` and capture screenshots covering:
  1. Vector Gradient Fill/Stroke + Boolean/Align toolbar buttons (Dark / En).
  2. Convert Text to Vector Path with visible Bézier contours/anchors (Dark / En).
  3. Startup Crash Recovery Banner (Light / Vi & Dark / En).
- Delegate Vision QA to `flash` subagent; fix every finding until 100% PASS, re-run `cargo xtask ci`, archive plan to `docs/plans/archive/vector-completion-and-polish.md`, commit, and push to `origin/main`.
