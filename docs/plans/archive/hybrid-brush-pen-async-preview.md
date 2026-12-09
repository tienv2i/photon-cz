# Plan: Hybrid Brush+Pen Toolset, Async Remove Background & Debounced Slider Previews

> Active multi-track plan (`photoncz-painter`). Each Phase/Wave ends with `cargo xtask ci` and 1 atomic commit.

---

## Wave 1: Debounced Live Preview for Slider Drags (All Heavy Dialogs)

**Goal**: Stop firing heavy live previews (`Filter`, `Adjustment`, `Refine Edge`, `Color Range`, `Remove Background`, `Layer Style`) on every single mouse-move tick while dragging a dialog slider; instead, update the numeric readout/thumb immediately at 60+ FPS and dispatch `preview_command` after a short debounce window (`120–150 ms`) of inactivity (or immediately on slider release / Enter).

### Design
- **`L1` (`engine-ui`)**: Add optional `skip_preview: bool` parameter on `ui.dialog.setField` (default `false` so headless/CLI/existing tests remain 100% unchanged) + `ui.dialog.triggerPreview` (or `setField` with `skip_preview: false` on flush).
- **`L5` (`ui-iced-kit`)**: Ensure `DialogFieldChanged` / `CompactScrubber` / `slider` distinguishes continuous drag ticks vs release/commit (`is_dragging: bool` or `DialogFieldCommitted`).
- **`L6` (`ui-iced-painter`)**:
  - Maintain `pending_dialog_preview: Option<(u64, Instant, u64)>` (`dialog_id`, `due_at = now + 135ms`, `seq`).
  - On slider drag tick: execute `ui.dialog.setField { skip_preview: true }` (updates dialog UI state instantly, 0 heavy work) and schedule a one-shot async timer `Task::perform(sleep(135ms), PainterMsg::DialogPreviewDebounceTick(seq))`.
  - When `DialogPreviewDebounceTick(seq)` fires and `seq` matches the latest pending sequence (no newer drag arrived): trigger the dialog's `preview_command` once.
  - On slider release / Enter / OK / Cancel: cancel pending debounce timer and flush immediately (for release/OK) or discard (for Cancel).

### DoD
- Dragging any slider across `Filter`, `Adjustment`, `Color Range`, `Refine Edge`, `Remove Background`, `Layer Style` never stalls the UI thread mid-drag; preview fires once ~135 ms after pause or immediately on release.
- Unit tests verify: rapid drag ticks skip intermediate `preview_command` calls, debounce tick fires once for the latest value, Cancel drops pending preview.
- `cargo xtask ci` passes.

---

## Wave 2: Async Non-Blocking Remove Background + Progress & Cancellation

**Goal**: Move Remove Background's heavy GrabCut (`select_subject_with`) + guided edge matting (`refine_subject_mask`) completely off the UI thread so the main window stays responsive, shows live progress (`Finding subject…` → `Refining edges…`), and supports instant `Cancel` (`Esc`).

### Analysis: Why & What Form?
- **Current bottleneck**: `painter.dialog.removeBackground` and `painter.layer.removeBackground` currently run `select_subject_with` + `refine_subject_mask` synchronously while holding `Mutex<Session>` on the UI thread (can freeze UI for 0.5–3 s on 4K images).
- **Recommended form**: **Keep the interactive Dialog + Async Background Worker Job (`LatestWinsWorker` + cooperative `AtomicBool` cancel + `AtomicU8` progress percent + stage i18n key)**:
  1. **Zero UI lock**: On dialog open or `sample_all_layers` / slider change (after Wave 1 debounce), clone the immutable target layer surface (or proxy-downscaled copy `<= 1024 px` for live preview!) and submit a job to `RemoveBgWorker` (`crates/engine-painter/src/remove_background/worker.rs`).
  2. **Progress reporting (`L1` / `L2` → `L6`)**:
     - Worker updates `Arc<RemoveBgProgress>` (`stage: AtomicU8` -> `Idle | FindingSubject | RefiningEdges | Done`, `percent: AtomicU8` `0..=100`, `cancel: AtomicBool`) and calls `preview_worker::notify_preview_ready()`.
     - Cooperative `Interrupt { cancel }` is checked inside GrabCut min-cut & matting passes (just like PhotoCraft `cutout_cmds.rs`), so pressing `Esc` or moving a slider aborts stale work within milliseconds.
     - Dialog footer/header displays a compact progress bar + localized stage label (`Finding subject… 40%` / `Đang tìm chủ thể… 40%`, `Refining edges… 80%` / `Đang tinh chỉnh viền… 80%`) while busy, disabling `OK` until ready (while keeping `Cancel` always clickable).
  3. **Proxy preview, full-res commit**:
     - Live preview runs on a `<= 1024 px` proxy (or full-res if smaller) → finishes in ~50–150 ms.
     - Clicking `OK` runs full-resolution refinement on the worker (with progress bar) if the document is larger than proxy, then commits the final `LayerMask` in 1 atomic Undo step on `PainterMsg::PreviewReady`.
  4. **Quick Action parity**: Expose a one-click `"Remove Background"` button in Properties Panel (when a raster layer is active) that opens the dialog or triggers the async job cleanly.

### DoD
- UI thread never blocks during `Remove Background` on 4K images (`Mutex<Session>` lock < 2 ms).
- Live progress bar + localized stage text (`En` + `Vi`) updates smoothly; `Cancel` / `Esc` aborts in-flight worker job and restores original mask cleanly.
- Headless tests verify async completion, stale-generation discard, cancellation rollback, and 1-step Undo.
- `cargo xtask ci` passes.

---

## Wave 2.5: Complete Multi-Select Object / Layer + GPU-First Multi-Move Preview

**Goal**: Complete multi-layer / multi-object selection across both Layers Panel and Canvas (`Move` tool), make all bulk layer commands respect `doc.move_layer_ids()`, and eliminate CPU stalls during multi-layer drags via GPU quad compositing.

### Scope
- **Selection Mechanics (`L2` + `L6`)**:
  - `painter.layer.select` gains `mode: "replace" | "toggle" | "range"` (Ctrl+Click toggles layer in/out of `move_layer_selection`; Shift+Click selects contiguous visible range in Layers Panel).
  - `painter.layer.pickAt` gains `toggle: bool` (Shift+Click on canvas toggles clicked layer/object in/out of selection without clearing existing selection).
  - `painter.layer.selectRect` gains `add: bool` (Shift+Marquee drag adds intersecting layers into existing selection).
- **Bulk Layer Commands (`L2`)**:
  - `painter.layer.group` (`Ctrl+G`): defaults to all `doc.move_layer_ids()` when `ids` not explicitly supplied.
  - `painter.layer.duplicate` (`Ctrl+J`): duplicates all selected layers in 1 atomic Undo step and selects the duplicates.
  - `painter.layer.delete`: deletes all unlocked selected layers in 1 atomic Undo step.
  - `painter.layer.setVisibility`, `painter.layer.setOpacity`, `painter.layer.setBlendMode`, `painter.layer.toggleLock`: apply across all selected layers when `id` is omitted.
- **GPU-First Preview & Tool Interactions (`L2` + `L6`)**:
  - Extend `build_move_gpu_preview` (`gpu_cache.rs`) from `mv.layers.len() == 1` to **any number of moving layers** (`mv.layers.len() >= 1`): composite all moving layers into one GPU quad (`layer_quad`) and static layers into `below_overview` / `above_overview` → 120+ FPS GPU offset drag for multi-object moves, CPU commit once on release.
  - Compute union bounding box for `move_show_transform_box_uv` when multiple layers are selected.
  - Ensure single-layer pixel tools (`Brush`, `Eraser`, `Fill`, `Gradient`, `Remove Background`) operate cleanly on primary `active_layer_id` without corrupting secondary selected layers.

### DoD
- Ctrl+Click / Shift+Click in Layers Panel and Shift+Click / Shift+Marquee on Canvas work cleanly across all 3 `CanvasControlScheme` modes.
- Bulk Group, Duplicate, Delete, Visibility, Opacity, Blend Mode, Lock, Move, Align, Distribute, Boolean all operate on multi-selected layers in 1 Undo step.
- Multi-layer Move uses GPU quad preview during drag (`0` full composite rebuilds mid-drag).
- Headless + UI regression tests pass and `cargo xtask ci` is green.

---

## Wave 2.6: Shape Flyout on ToolRail & Per-Corner Rounding Mode

**Goal**: Expose all Shape sub-tools (`Rectangle`, `Rounded Rect`, `Ellipse`, `Triangle`, `Polygon`, `Star`, `Line`) as a ToolRail flyout (`U` / `Shift+U`) and support independent per-corner radii `[TL, TR, BR, BL]` with a Linked/Unlinked toggle.

### Scope
- **Engine (`L2` `shapes.rs`, `tools.rs`, `vector_handlers.rs`)**:
  - Extend `LiveShapeSpec`, `ShapeBuildSpec`, and `PainterState` with `corner_radii: [f64; 4]` (`[TL, TR, BR, BL]`, backwards-compatible serde default from `corner_radius`) and `shape_corners_linked: bool` (default `true`).
  - Implement `build_rounded_rect_corners(x, y, w, h, radii, op)` with proportional CSS-spec clamping so adjacent radii never overlap.
  - Support updating `corner_radii` & `corners_linked` live on both tool state and active `LiveShapeSpec` vector layer (single Undo on commit; GPU polyline preview during drag).
- **UI (`L5`/`L6` `sidebar_snapshot.rs`, `options_snapshot.rs`, `shortcuts.rs`, `i18n.rs`)**:
  - Add `PainterTool::Shape` flyout group in `build_tool_slot` containing all 7 shape kinds (`sub_mode` dispatch + `Shift+U` cycling + active shape icon on ToolRail).
  - Add `Link Corners` toggle + per-corner scrubbers (`TL`, `TR`, `BR`, `BL` when unlinked, single `Radius` when linked) in Shape Options Bar for `Rectangle` / `RoundedRect` with full En/Vi i18n.

### DoD
- Shape ToolRail slot opens flyout with all 7 shapes and `Shift+U` cycles shapes cleanly.
- Per-corner radii `[TL, TR, BR, BL]` clamp cleanly and render accurately in both GPU preview and rasterized vector cache.
- Headless + UI tests pass and `cargo xtask ci` is green.

---

## Wave 3: Hybrid Brush + Pen Toolset — Phase 1 (`Vector Brush` + Live Brush Stroke)

**Goal**: Unify Brush feel with Pen editability on `LayerKind::Vector` without bloating ToolRail slots.

### ToolRail Flyout Grouping
- **Slot `Brush` (`B` / `Shift+B`)**: `[Brush (B), Vector Brush (Shift+B), Eraser (E)]` *(or split `Eraser` to its own slot if preferred, leaving `[Brush, Vector Brush]`)*
- **Slot `Pen` (`P` / `Shift+P`)**: `[Pen (P), Curvature Pen (Shift+P), Width / Taper, Add Anchor, Delete Anchor, Convert Point]`
- **Slot `Path Select` (`A` / `Shift+A`)**: `[Path Select (A), Direct Select (Shift+A)]` (edits both `Pen` and `Vector Brush` paths)

### Scope (Phase 1)
- **Data model (`L2`)**:
  - Extend `VectorKnot` / `VectorSubpath` with optional per-knot `width_scale: f32` (default `1.0`, backwards-compatible serde default).
  - Add `LiveBrushStroke` style (`brush_preset_id` / `BrushParams`, `taper_start`, `taper_end`) to `VectorLayerData` so both `Pen` and `Vector Brush` paths can render live textured brush strokes via `ActiveStrokeSession` into the layer's tile cache.
- **Curve fitting (`L2`)**:
  - Implement `fit_cubic_bezier` (Ramer–Douglas–Peucker + Schneider cubic Bezier fitter) converting freehand stroke points + pressure into smooth editable Bezier knots with width profile.
- **Interactive tool (`L6`)**:
  - `PainterTool::VectorBrush` (`Shift+B`): streams fast live stroke preview during drag, fits Bezier on pointer release, commits 1 atomic Undo step onto active (or auto-created) `Vector` layer.
  - Editing any knot/handle with `Direct Select` re-renders the live brush stroke automatically.

### GPU-First Preview & Performance Invariants (Waves 3–4)
- **Zero CPU rasterize during drag**: `Vector Brush` drawing, `Width / Taper` pinching, `Direct Select` handle bending, and `QuickShape` snapping MUST render live via GPU vector polyline/ribbon overlays (`ImageStage` overlay primitives) with zero `refresh_snapshot()` and zero full-canvas CPU rebuilds mid-drag.
- **Dirty-rect & tile-bounded commit (`256×256`)**: Releasing the pointer rasterizes `LiveBrushStroke` strictly over the stroke's dirty bounding box / touched tiles (not full `W × H`), updating only dirty GPU tiles via `sync_stroke_canvas_only`.
- **Throttled/viewport-bounded live re-render**: Changing brush preset/size/taper sliders on a `Vector` layer uses Wave 1 debouncing + dirty-bounds tile rebuild; `Eraser` intersection checks use Bezier AABB spatial culling (`O(nearby segments)`).

### DoD
- Freehand drawing with `Vector Brush` produces smooth editable Bezier curves with live brush texture.
- Switching presets / size / color / dragging handles updates the stroke non-destructively.
- All 3 `CanvasControlScheme` modes (`Photoshop` / `Krita` / `Hybrid`) and En/Vi i18n verified with unit tests.
- `cargo xtask ci` passes.

---

## Wave 4: Hybrid Brush + Pen — Phase 2 (`Width / Taper Tool`) & Phase 3 (`Intersection Eraser` + `QuickShape`)

### Phase 2: Width / Taper Tool
- Drag directly on any `Pen` or `Vector Brush` segment to pinch/bulge local `width_scale` with live GPU curve preview; Options Bar exposes `Taper Start` / `Taper End` scrubbers.

### Phase 3: Context-Aware Vector Eraser & QuickShape
- **Vector Eraser (inside `Eraser` tool when active layer is `Vector`)**: Options Bar switches to 3 modes: `Segment` (cut touched span), `Up to Intersection` (CSP-style bezier-bezier intersection trim), `Whole Stroke`.
- **QuickShape**: Hold pointer steady (~400 ms) at end of a freehand `Brush` or `Vector Brush` stroke to snap into a clean Line / Arc / Ellipse / Polygon with live handle adjustment before release.

### DoD
- Headless engine tests for width interpolation, bezier-bezier intersection trimming, and QuickShape geometric classification.
- `cargo xtask ci` passes.
