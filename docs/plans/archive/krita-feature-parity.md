# Plan: Krita Feature Parity & Painting Workflow

> **Status**: **Completed & Archived** (Waves 1–3 and Wave 4A–4L implemented).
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

## Wave 3 — Brush Realism (implemented)

1. **Custom image tips** — F5 → Brush material → Grayscale tip or RGBA tip. Use the folder to load PNG or the eyedropper to sample the active raster layer inside the selection (whole layer extent when unselected). Black deposits foreground ink in grayscale mode, white leaves a gap. RGBA preserves color and alpha. The two tips are mutually exclusive. Reset returns to the procedural tip.
2. **Texture** — The pattern row uses the same sources. It tiles in document coordinates. A built-in crosshatch is available when no image is loaded. PNG input is limited to 16 MiB and 4096 pixels per side. Both sampled and imported resources are cached with a maximum side of 256 pixels.
3. **Wet edges** — Accumulate a lighter wash in the interior, keeping pigment at the rim even across overlapping dabs.
4. **Dual brush** — Blend in a second offset oval mask. F5 offers 0, 25, 50, 75 and 100% strengths for texture, wet edges and dual brush. Commands accept continuous strengths from 0 to 1.
5. **Pressure curves** — F5 → Pressure curves has independent Size, Opacity, Flow and Spacing graphs. Drag a knot at 0, 25, 50, 75 or 100% input pressure. Release to apply. Gray graphs are inactive linear templates. Reset restores legacy defaults including gamma. Pointer events without pressure retain their previous behavior.

Use the existing F5 scratchpad for a test stroke. Clear it to see the synthetic pressure sweep. Saving a custom preset includes the material and curves. The following CLI batch assumes a nonempty active raster layer and a local `ink.png`. MCP can run the same commands via `execute` in one session.

```json
[
  {"id":"painter.brush.image","params":{"target":"tip","source":"png","path":"ink.png","mode":"rgba"}},
  {"id":"painter.brush.image","params":{"target":"pattern","source":"sample"}},
  {"id":"painter.brush.material","params":{"wet":0.65,"dual":0.3,"texture":0.4}},
  {"id":"painter.brush.material","params":{"attribute":"size","curve":[0.1,0.2,0.5,0.85,1]}}
]
```

Pass `{}` to `painter.brush.material` to inspect the current settings. Pass `null` for a curve to reset it. Use `source: "clear"` with a target to remove its image.

**DoD**: Tile-boundary & dirty-rect invariant tests; performance check (no full-canvas scan); `cargo xtask ci` green; 1 atomic commit.

---

## Wave 4 — Color Mixing, Non-Destructive Masks & Assistants (Medium ROI)

### Implemented Sub-Waves

- **Wave 4A — Assistants Expansion** (`6b2771f`): Added `ConcentricEllipse`, `Fisheye`, `TwoPoint`, 4-point `Perspective` grid, and cubic Bézier `Spline` in `assistants.rs`, `painter.assistant.add` schema/handler, EN/VI i18n, and `View → Assistants` menu.
- **Wave 4B — GPL Palette Import/Export** (`f5936ec`): Added `gpl.rs`, `painter.swatches.import` / `painter.swatches.export`, EN/VI i18n, and Ghost import/export buttons in the Swatches panel. *(Snapshot `create`/`restore`/`delete` UI is already wired inside the History panel in `sidebar_panels.rs`.)*
- **Wave 4C — Color Mixing** (`b06cdc8`): Added `color_mix.rs` (RGB & Kubelka-Munk pigment mixing, minimal shade selector, digital mixer ramp), `painter.colors.mix`, Eyedropper `blend` (0–100%) and `mix_mode` (`rgb`/`pigment`) options, and clickable Shades + Mixer strips in the Color panel.
- **Wave 4D — Split Alpha & Split Layer by Color** (`9583091`): Added tile-bounded `layer_split.rs`, undoable `painter.layer.splitAlpha` and `painter.layer.splitByColor`, EN/VI i18n, and `Layer → Split` submenu.
- **Wave 4E — Multi-View / Split View** (`4c87207`): Added `split_view*` camera state on `PainterState`, `painter.view.splitView` command (toggle/enable, vertical/horizontal orientation, zoom/pan/rotation, reset), shared `kit::v_divider`, dual `InteractiveImageStage` rendering sharing the GPU tile cache, hot-path `input/split_view.rs` respecting all 3 `CanvasControlScheme`s, EN/VI i18n, and `View → Split View` submenu.
- **Wave 4F — `.gbr`/`.gih` Brush Import & Snapshot Rename** (`18cc1f9`): Added safe bounded `.gbr` (v1/v2, 1-bpp/4-bpp) and `.gih` cell parsers in `crates/codecs/src/brush.rs` (`load_stamp_image`), wired into `painter.brush.image` (`source`: `png`/`gbr`/`gih`/`file`) and the brush image open dialog filter, plus `painter.snapshot.rename` command.
- **Wave 4G — `.abr` Brush Import** (`cdcb409`): Added safe bounded `.abr` (v1/v2 and v6+ `8BIMsamp`, raw & PackBits RLE, 8/16-bit) parser in `crates/codecs/src/abr.rs`, wired into `load_stamp_image`, `painter.brush.image`, and the open file dialog filter.
- **Wave 4H — Timelapse Recorder** (`78e10ac`): Added session-local `RecorderState` slot, `painter.recorder.{start,stop,capture,status}` commands (numbered `frame_000001.png` with `downsample_2x_rgba8` scaling to `max_side`), and zero-cost-when-idle `on_stroke_committed` hook on `painter.stroke.end`.
- **Wave 4I — Clone Layer & File Layer** (`decf14a`): Added `LayerKind::Clone { source_id }` (with recursion depth guard and `would_create_clone_cycle`) and `LayerKind::File(FileLayerData)` (persisted in `.pcz`), compositor evaluation, `painter.layer.{addClone,addFile,reloadFile}`, sidebar icons, EN/VI i18n, and `Layer → New → Clone Layer`.
- **Wave 4J — Filter Mask & Transform Mask** (`f1e3ef2`): Added non-destructive `FilterMask` (reusing `AdjustmentData`) and `TransformMask` (dirty-rect bounded inverse bilinear map) on `LayerNode`, evaluated in `compose.rs`, `painter.mask.{filter,transform}.{set,remove}`, EN/VI i18n, and `Layer → Layer Mask` actions.
- **Wave 4K — Colorize Mask** (`fc12fe1`): Added `colorize_mask.rs` (multi-label geodesic shortest-path auto-flatting with `gap_close` and `transparent_color`), async background `ColorizeWorker` slot, `painter.colorizeMask.{create,solve,status,apply}`, EN/VI i18n, and `Layer → Layer Mask` actions.
- **Wave 4L — Recorder & File Layer Menu Dialogs** (`d300569`): Extracted `try_intercept_file_dialog_command`, wired `View → Timelapse Recorder` (`PickFolder`) and `Layer → New → File Layer…` (`OpenFile`) with EN/VI i18n.

**DoD**: Split into focused sub-waves when scheduled; each sub-wave passes `cargo xtask ci` and visual verification (`En`/`Vi`, `Dark`/`Light`).

---

## Out of Scope / Deferred

- 16-bit / 32-bit float full-engine pipeline.
- Full ICC / OCIO / LUT Docker color management.
- Native `.kra` format import/export (keep `.ora` for interchange).
- 2D Animation (Timeline, Onion Skins, Animation Curves, Audio) & Storyboard Docker.
- Instant Preview (LOD) and external brush engines (MyPaint / Bristle / Hatching / Particle).
