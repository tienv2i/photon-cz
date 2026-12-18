# Plan: Krita Feature Parity & Painting Workflow

> **Status**: Waves 1–2 implemented. Waves 3–4 remain in the backlog.
> **Baseline**: `main` @ `3c6b1ec`.

## Baseline Already Implemented

- `CanvasControlScheme::Krita` (default), Pop-up Palette, Canvas-Only, painting-first ToolRail (`TOOL_SECTIONS_KRITA`), Eraser mode (`E`), Mirror (`M`), Wrap-Around (`W`), Alpha Inheritance (`α`), Navigator panel.
- Symmetry (`Vertical`, `Horizontal`, `DualAxes`, `Radial` — `crates/engine-painter/src/symmetry.rs`).
- Drawing Assistants (`Ruler`, `Parallel`, `Ellipse`, `VanishingPoint` — `crates/engine-painter/src/assistants.rs`).
- Reference Images (`crates/engine-painter/src/reference.rs`).
- Stabilizer (`None`, `Basic`, `Weighted` with delay circle — `crates/engine-painter/src/stabilizer.rs`), `brush_pressure_curve_gamma`.
- Gamut Mask, Recent Colors, basic CMYK soft-proof, `.ora` export, Outline Fill, Content-Aware Fill, Vector layers/brush + Copy SVG, Document Snapshots (`painter.snapshot.*` engine commands).

---

## Wave 1 — Lineart, Fill & Layer UX (implemented)

1. Paint Bucket accepts signed `grow_px` (−250 to 250) and `feather_px` (0 to 250) through `painter.fill.set` and `painter.tool.fill`. The bucket adjusts the region before clipping to the active selection.
2. Outline Fill → Enclose & Fill (`painter.tool.outlineFill`, `mode: "enclose"`) detects dark outlines across visible layers. Light or transparent areas connected to the lasso edge stay unfilled. Gaps in the lineart can let a region connect to the outside.
3. View → Pixel Grid appears automatically at 800% and higher. View → Isometric Grid adds vertical and ±30° guides. Use `painter.view.grid` with `pixel` and `isometric` for automation.
4. Alt+click a layer or group eye to isolate it. Repeat to restore visibility. Both operations support undo through `painter.layer.isolate`.
5. Drag a layer name onto another row to reorder it (`painter.layer.reorder` with `drop_at` and `drop_above`). Use the Layers search button to filter by color label (`painter.layer.filterLabel`).

**DoD** — Headless tests for bucket edges, enclose-fill, isolation and restore, layer order, label filtering and grids. EN/VI parity, `cargo xtask ci` green and one atomic commit.

---

## Wave 2 — Brush Workflow & Raster Geometry (implemented)

1. Ten Brushes — With Brush or Eraser active, use `Ctrl+Alt+1..0` to select and add Shift to assign the current preset. In F5 → Brushes, click a numbered slot to recall it or right-click to assign. Other tools retain channel shortcuts. `painter.brushes.slot` uses slots 1–10.
2. Presets — F5 → Brushes shows the eight most recent presets. Save, reset, or automatically remember temporary per-preset settings when switching. Slots, recent history and tweaks are session-local. `painter.brushes.tweaks` returns the current list and assignments.
3. Scratchpad — Draw in the F5 → Brush Settings preview strip and release to render the test stroke. Clear restores the sample preview. `painter.brush.scratchpad` supports stroke, clear and inspect without changing the document or its undo stack.
4. Brush geometry — Select a mode on the Brush toolbar. Drag to draw lines (`V` in Krita), rectangles and ellipses. Click polyline vertices and press Enter. Cubic Bézier takes four clicks in order, start, two handles and end. Esc cancels. `B` returns to freehand. `painter.brush.geometry` selects the mode and `painter.stroke.geometry` commits one undoable stroke.

**DoD** — Shortcut and gesture tests across Photoshop, Krita and Hybrid. EN/VI parity, compact and normal panel verification, `cargo xtask ci` green and one atomic commit.

---

## Wave 3 — Brush Realism (High/Medium ROI)

1. **Custom Image Brush Tips**: Sampled/PNG grayscale & RGBA brush tips cached in `L6`/`L2`.
2. **Brush Texture / Pattern Masking**: Optional tileable pattern masked onto dab alpha.
3. **Wet Edges**: Edge-darkening alpha/accumulation pass for watercolor feel.
4. **Dual Brush**: Secondary tip masking primary tip dab.
5. **Multi-point Pressure Curves**: Per-attribute (`Size`, `Opacity`, `Flow`, `Spacing`) curve editor replacing single `gamma` scalar.

**DoD**: Tile-boundary & dirty-rect invariant tests; performance check (no full-canvas scan); `cargo xtask ci` green; 1 atomic commit.

---

## Wave 4 — Color Mixing, Non-Destructive Masks & Assistants (Medium ROI)

1. **Color Mixing**: Pigment / Spectral (Kubelka-Munk) mixing option, Digital Colors Mixer dock, Minimal Shade Selector, Eyedropper blend-with-FG.
2. **Non-Destructive Layer/Mask Types**: Filter Mask, Transform Mask, Clone Layer, File Layer, Split Alpha, Split Layer by color.
3. **Assistants Expansion**: 4-point Perspective grid, 2-point helper, Spline, Fisheye, Concentric Ellipse.
4. **Multi-View / Split View**: Wire `split_view` in `workspace.rs` for viewing the same document at two zoom levels simultaneously.
5. **Colorize Mask**: Lazy-brush / stroke-guided auto-flatting for lineart.
6. **Utilities & Resource Import**: Snapshot Docker UI (wiring existing `painter.snapshot.*` commands), Recorder (timelapse) Docker, `.gpl` palette import/export, `.gbr`/`.abr`/`.gih` brush import.

**DoD**: Split into focused sub-waves when scheduled; each sub-wave passes `cargo xtask ci` and visual verification (`En`/`Vi`, `Dark`/`Light`).

---

## Out of Scope / Deferred

- 16-bit / 32-bit float full-engine pipeline.
- Full ICC / OCIO / LUT Docker color management.
- Native `.kra` format import/export (keep `.ora` for interchange).
- 2D Animation (Timeline, Onion Skins, Animation Curves, Audio) & Storyboard Docker.
- Instant Preview (LOD) and external brush engines (MyPaint / Bristle / Hatching / Particle).
