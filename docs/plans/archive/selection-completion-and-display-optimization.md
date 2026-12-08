# Plan: Selection System Completion & Display/GPU Optimization (`photon-cz`)

- **Status:** Completed
- **References:**
  - `photocraft` (`v0.24.3`, `bb1eebce58` — `algo/src/selection*.rs`, `algo/src/magnetic.rs`, `algo/src/matting*.rs`, `algo/src/segment/*`, `engine-core/src/cmd/{selection_cmds,smartselect_cmds,select_extra_cmds,magnetic_cmds}.rs`, `engine-core/src/{doc_state,damage}.rs`, `engine-paint/src/cmd/selection_brush_cmds.rs`, `ui-egui/src/{canvas/tools/selection,tools/object_finder,tools/selection_brush_preview,dialogs/select_mask_ui,dialogs/color_range_ui}.rs`)
  - `photon-painter` (`9b2d8ce` — `core/src/engine/{selection,smart_select,stroke_selection,preview_worker,layer_effects}.rs`, `gui/src/app/{compositor,canvas_view,history_ops,edit_ops}.rs`, `ui-components/src/{brush_ui,selection_modify_ui,stroke_selection_ui,color_range_ui}.rs`)
- **Hard Rules for Execution (Codex):**
  1. **Layer Rules (`cargo xtask layers`)**: Strict downward deps (`L0 < L1 < L2 < L3 < L4 < L5 < L6`). **0% GUI crates** (`iced`, `wgpu`, `rfd`) in `L0`–`L4`, `photon-cz-cli`, and `xtask`.
  2. **File Size & Clippy**: Split every module exceeding ~300 LOC into focused submodules (`mod.rs` + helpers). Zero `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, `unreachable!()`, wildcard imports, or high `cognitive_complexity` / `too_many_arguments`.
  3. **100% Parity**: Every new action/setting/command MUST work identically via `photon-cz-cli --profile painter`, `crates/mcp` (`search`+`execute`), Top Menu Bar (`menus.rs`), and EN+VI `crates/engine-painter/src/i18n.rs` (using `IconId` only; zero hardcoded UI strings in `L5`/`L6`).
  4. **Mandatory Gate & Phase Commits**: Run `cargo xtask ci` after **every Phase**. Commit 1 atomic commit per Phase immediately upon green CI. Every commit referencing/porting `photocraft` MUST include trailer:
     ```text
     Based-on: photocraft v0.24.3 (bb1eebce58)
     ```
  5. **Archive on Completion**: After Phase 6 passes `cargo xtask ci` and is committed, move this file to `docs/plans/archive/selection-completion-and-display-optimization.md`.

---

## Current Baseline & Gaps (`photon-cz`)

- **Already implemented (`L2`–`L6`)**:
  - Sparse `256×256` `u8` `SelectionMask` (`crates/engine-painter/src/selection.rs`), `SelectOp::{Replace, Add, Subtract, Intersect}`.
  - `Rect`, `Ellipse` (4×4 AA), `Polygon` (hard scanline), `Modify` (`Feather`, `Expand`, `Contract`, `Smooth`, `Border` in `selection_modify.rs`), `magic_wand_mask` + `quick_select_mask` (`selection_wand.rs`), `Quick Mask` (`Q`, `quick_mask.rs` via `ActiveStrokeSession`), `Float/Drop/Nudge/OutlineDrag` (`float_selection.rs`), `Transform Selection` (including `4×4 Warp` via `TransformTarget::SelectionOnly`), `AlphaChannels` (`Save/Load Selection`, `Ctrl+Alt+2` luminosity), `Layer Mask <- Selection`, `Path <-> Selection`.
- **Known bugs & missing gaps addressed by this plan**:
  1. `ui-iced-painter/src/input.rs`: `MarqueeRect` (`L617-623`) & `Lasso` (`L320-323, 635-638`) do **not** pass `mode` (`add`/`subtract`/`intersect`/`replace`); `finish_quick_select` (`L770-779`) does **not** pass `ws.brush_size` (always defaults to `15.0` px); `QuickSelect` click runs `magic_wand_mask` with no separated tool mode or live stroke preview.
  2. `options_snapshot.rs`: `Marquee`/`Lasso`/`QuickSelect` bars omit `SelectOp` selector, `Feather`, `Anti-alias`, Marquee style (`Normal`/`Fixed Ratio`/`Fixed Size`), and `QuickSelect` Brush Size.
  3. `SelectionMask::polygon` lacks 4×4 AA; missing `Reselect` (`Ctrl+Shift+D`), `Show Edges` (`Ctrl+H`), `Grow`/`Similar`, `Fill Selection`/`Stroke Selection`, `Magnetic Lasso`, `Color Range…`, `Selection Brush`, `Object Selection`/`Select Subject`, `Select & Mask…`, and `keeps_clean` history hygiene.
  4. **Display bottlenecks (`gpu_cache.rs` & `image_stage.rs`)**:
     - `gpu_cache.rs:579` skips populating `tile_handles` when `composed.pyramid.is_some()` (`> 4096 px` / `> 64 MiB`), causing `patch_cached_gpu_doc` (`L427`) to fall back to `make_sync_handle` (`<= 512 px` blur) during stroke/move on `> 4K` documents.
     - `build_quick_mask_handle` (`gpu_cache.rs:560-563`) reallocates full-canvas RGBA per dab (and downsamples `> 1.5 MB` to `512 px`).
     - `image_stage.rs:989-1059` draws **static** marching ants via CPU `fill_quad`/`dot()` loops and falls back to `build_outline_rgba8` if `> 8_192` runs.

---

## Phase 1 — Selection UX Fixes, Boolean Modes, Polygon AA/Feather & History Hygiene (`L1`, `L2`, `L4`–`L6`)

### 1.1 Engine (`L2`: `crates/engine-painter`)
- **`tools.rs` (`PainterState`)**:
  - Add `selection_op: SelectOp` (default `Replace`), `selection_feather_px: f32` (default `0.0`, `0.0..=250.0`), `selection_anti_alias: bool` (default `true`), `marquee_style: MarqueeStyle` (`Normal`, `FixedRatio`, `FixedSize`), `marquee_ratio_w: f32`, `marquee_ratio_h: f32`, `marquee_fixed_w: u32`, `marquee_fixed_h: u32`, `wand_mode: WandToolMode` (`QuickSelect`, `MagicWand`).
  - Add `show_selection_edges: bool` (default `true`).
  - Persist selection options via `painter.select.options.set` (`selection_extra_handlers.rs` + schema in `commands/selection.rs`).
- **`selection.rs` & `selection_handlers.rs`**:
  - Upgrade `SelectionMask::polygon_ex(points, size, anti_alias: bool)` to support 4×4 sub-row supersampled scanline AA (keeping `polygon` delegating with `true` or explicit `anti_alias` param).
  - Support optional `"feather": number` (`> 0.0`) and `"anti_alias": bool` in `painter.select.rect` (`handle_select_rect`) and `painter.select.lasso` (`handle_select_lasso`), reading defaults from `PainterState` when omitted.
  - Add `"warning": "No pixels are selected."` (localized key) when a selection command collapses to empty due to outside-bounds/intersect-empty, matching `handle_select_magic_wand`.
- **Clean-Document History Hygiene (`doc.rs`, `commands/selection.rs`)**:
  - Track `doc.pixel_revision: u64` (or `selection_only` flag on `CommandSpec` / `doc.mark_selection_dirty()`) so selection-only edits/undo/redo on an otherwise clean document do **not** trigger the unsaved-changes dirty indicator (`doc.dirty` remains `false` when `pixel_revision == saved_pixel_revision`), matching PhotoCraft `DocState::keeps_clean`.
- **View Command (`commands/selection.rs` or `commands/view.rs`, `handlers.rs`)**:
  - Add `painter.view.toggleSelectionEdges` (`undoable: false`) toggling `PainterState.show_selection_edges`.

### 1.2 UI & Input (`L1`, `L4`–`L6`)
- **`crates/engine-ui` (`IconId`) & `crates/engine-painter/src/i18n.rs`**:
  - Add `IconId` variants for `SelectReplace`, `SelectAdd`, `SelectSubtract`, `SelectIntersect`, `LassoMagnetic` (if not already present — reuse/extend `ui-iced-kit::icons` vector paths cleanly).
  - Add EN + VI translations for all new Options Bar labels, tooltips, Wand sub-tools, `Show Selection Edges`, and `Select` menu items.
- **`crates/ui-iced-painter/src/input.rs` & `shortcuts.rs`**:
  - Helper `effective_select_op(ws_op: SelectOp, shift: bool, alt: bool) -> SelectOp` (`Shift+Alt` = `Intersect`, `Shift` = `Add`, `Alt` = `Subtract`, else `ws_op`).
  - Wire `effective_select_op` into `MarqueeRect` (`painter.select.rect`), `Lasso` freehand & polygonal (`painter.select.lasso`), and `finish_quick_select` (`painter.select.magic_wand` / `painter.select.quick`).
  - Fix `finish_quick_select`: pass `"size": self.snapshot.brush_size` (or `ws.brush_size`) to `painter.select.quick`. When `ws.wand_mode == WandToolMode::MagicWand`, click/release invokes `painter.select.magic_wand`; when `WandToolMode::QuickSelect`, even a single click invokes `painter.select.quick` with `[pt]` at `ws.brush_size` (and live stroke preview draws a dashed/brush circle trail via `StageOverlay`).
  - Support `Alt`-drag from center in `MarqueeRect` (`constrain_marquee_box` handling `Shift` 1:1 + `Alt` center-out + `FixedRatio` / `FixedSize` styles).
  - Shortcuts: `Ctrl+H` → `painter.view.toggleSelectionEdges`; `Shift+M` cycles `MarqueeMode`; `Shift+L` cycles `LassoMode`; `Shift+W` cycles `WandToolMode`.
- **`crates/ui-iced-painter/src/sidebar_snapshot.rs`, `options_snapshot.rs`, `menus.rs`**:
  - Add `Magic Wand` (`WandToolMode::MagicWand`) and `Quick Selection` (`WandToolMode::QuickSelect`) flyout items on slot `W`.
  - Add compact `SelectOp` segmented/icon group (`Replace`, `Add`, `Subtract`, `Intersect`), `Feather` (`CompactScrubber`), `Anti-alias` toggle, Marquee `Style` dropdown (`Normal`/`Fixed Ratio`/`Fixed Size` + W/H scrubbers), and `QuickSelect` Brush `Size` scrubber (`1..500 px`) + `Anti-alias` toggle + `Inverse` action.
  - Add `View -> Show -> Selection Edges` (`Ctrl+H`) in `menus.rs`.
  - Respect `show_selection_edges` in `snapshot.rs` / `gpu_cache.rs` (hide outline when `false`, except during active drag preview).

### 1.3 Phase 1 DoD
- Headless tests (`engine-painter`): polygon 4×4 AA coverage (`1..254` edge bytes), feathered rect/lasso, `QuickSelect` custom `size` vs default, `painter.view.toggleSelectionEdges`, clean-document flag preserved across selection-only edits.
- UI tests (`ui-iced-painter`): `Marquee` + `Shift`/`Alt` passing `mode`, `QuickSelect` passing `brush_size`, `Shift+M`/`Shift+L`/`Shift+W`/`Ctrl+H` shortcuts, EN+VI i18n coverage.
- `cargo xtask ci` green → **Commit Phase 1** (`Based-on: photocraft v0.24.3 (bb1eebce58)`).

---

## Phase 2 — Studio Selection Commands: `Reselect`, `Grow`/`Similar`, `Fill Selection` & `Stroke Selection` (`L2`, `L4`–`L6`)

### 2.1 `Reselect`, `Grow` & `Similar` (`L2`)
- **`doc.rs` & `selection_handlers.rs`**:
  - Add `pub last_selection: Option<SelectionMask>` on `PainterDocument` (updated whenever a non-empty `doc.selection` is cleared by `deselect` or overwritten by `Replace`).
  - Add `painter.select.reselect` (`Ctrl+Shift+D`, `enabled` when `doc.last_selection.is_some()` and `doc.selection.is_none()` or restores prior selection cleanly with 1 Undo step).
- **`selection_wand.rs` & `selection_extra_handlers.rs`**:
  - Add `grow_selection_mask(buf: &SampleBuffer, current: &SelectionMask, tolerance: u8, anti_alias: bool) -> SelectionMask` (4-connected frontier flood seeded from all pixels with coverage `>= 128`, matching against boundary seed colors within `tolerance`).
  - Add `similar_selection_mask(buf: &SampleBuffer, current: &SelectionMask, tolerance: u8, anti_alias: bool) -> SelectionMask` (full-canvas color match against sampled colors of `current` — quantize distinct RGB colors into a compact `HashSet`/`BTreeSet` or 4D bounds check capped safely so O(W×H) remains fast).
  - Register `painter.select.grow` & `painter.select.similar` (respecting `QuickSelect` `tolerance`, `anti_alias`, `sample_all_layers`).

### 2.2 `Edit -> Fill Selection…` & `Edit -> Stroke Selection…` (`L2`, `L4`–`L6`)
- **Create `crates/engine-painter/src/selection_stroke_fill.rs`** (`<= 300 LOC`, ported from `photon-painter/crates/core/src/engine/stroke_selection.rs` & `selection_modify.rs`):
  - **Fill (`painter.edit.fill` / `painter.dialog.edit.fill`)**:
    - Params: `contents` (`"foreground" | "background" | "color" | "pattern"`), `color` (`Rgba8`), `opacity` (`1..=100%`), `blend_mode` (`BrushBlendMode`), `preserve_transparency: bool`.
    - Operates on active unlocked visible `Raster` layer or targeted `LayerMask` (`LayerEditTarget::Mask`), clipped strictly to `doc.selection` (or whole layer if no selection), recording `dirty_rect` + 1 Undo step.
  - **Stroke (`painter.edit.stroke` / `painter.dialog.edit.stroke`)**:
    - Params: `width` (`1..=250 px`), `location` (`"inside" | "center" | "outside"`), `mode` (`"line" | "brush"`), `color` (`Rgba8`, default FG), `opacity` (`1..=100%`), `blend_mode` (`BrushBlendMode`), `preserve_transparency: bool`.
    - **`line` mode**: Dual Felzenszwalb–Huttenlocher EDT (`edt_sq` reused from `selection_modify.rs`) on padded selection bounds `region` to compute exact `Inside` / `Center` / `Outside` coverage band with 1px AA, then composite onto target surface.
    - **`brush` mode**: Extract closed contour boundary loops (`extract_contour_loops` chaining `extract_outline_runs` into closed polylines including interior holes) and stamp via `ActiveStrokeSession` using current brush preset/size/dynamics!
- **Menus, Dialogs, Shortcuts & i18n (`L4`–`L6`)**:
  - `Select` menu: add `Reselect` (`Ctrl+Shift+D`), `Grow`, `Similar`.
  - `Edit` menu: add `Fill…` (`Shift+F5`, `painter.dialog.edit.fill`), `Stroke…` (`painter.dialog.edit.stroke`, enabled when `has_selection`).
  - Add EN+VI translations + unit tests.

### 2.3 Phase 2 DoD
- Headless tests: `reselect` round-trip, `grow` contiguous vs `similar` non-contiguous, `edit.fill` (FG/BG/Color + `preserve_transparency` + selection clip), `edit.stroke` (`inside`/`center`/`outside` EDT accuracy + `brush` contour loop mode).
- `cargo xtask ci` green → **Commit Phase 2**.

---

## Phase 3 — `Magnetic Lasso` & `Color Range…` (`L2`, `L4`–`L6`)

### 3.1 `Magnetic Lasso` (`crates/engine-painter/src/selection_magnetic.rs`, `<= 300 LOC`)
- Port classical Mortensen–Barrett livewire edge snapping from `photocraft` (`crates/algo/src/magnetic.rs`) + `photon-painter` (`smart_select.rs`):
  - **Lazy Edge Cache (`MagneticEdgeMap`)**: `128×128` block-cached Sobel gradient magnitude + direction + parabolic sub-pixel non-maximum suppression (NMS) ridge map over `SampleBuffer` (cached on `PainterState` keyed by `(doc.id, doc.revision, sample_all_layers)`).
  - **Livewire Dijkstra (`trace_magnetic_segment`)**: 8-connected shortest path inside a corridor of `width_px + 2` around cursor guide (`width_px` in `4..=64`, default `10`), weighted by gradient strength, zero-crossing/ridge center, gradient direction, path length, and guide penalty; simplified via Ramer–Douglas–Peucker (`eps = 0.6`).
  - **Engine state & commands (`LassoMode::Magnetic`)**:
    - Extend `LassoMode` (`tools.rs`) with `Magnetic`, plus `magnetic_width_px: f32`, `magnetic_contrast: f32` (`0.0..=1.0`), `magnetic_frequency: u8` (`0..=100`).
    - Add `painter.select.magnetic.trace` (stateless/session helper returning snapped polyline for a guide segment so `L6` live preview & CLI/MCP share the exact same livewire path!) and wire final closed path through `painter.select.lasso` (`SelectOp` + `feather` + `anti_alias`).
  - **UI (`L6`)**:
    - ToolRail flyout `Lasso`: `Freehand`, `Polygonal`, `Magnetic`.
    - Options Bar: `Width`, `Contrast`, `Frequency`, `Feather`, `Anti-alias`, `SelectOp`.
    - Canvas interactions (`input.rs`): click places anchor, move traces livewire curve in real time, auto-drops intermediate anchors by distance/frequency, `Backspace` pops last anchor, `Alt+Click/Drag` switches temporarily to straight polygonal segment, `[` / `]` adjusts `magnetic_width_px`, `Enter`/double-click/click-near-start closes & commits, `Esc`/Right-click cancels.

### 3.2 `Color Range…` (`crates/engine-painter/src/selection_color_range.rs`, `<= 300 LOC`)
- Port CIE D50 Lab Color Range from `photocraft` (`crates/algo/src/selection.rs::LabRange`, `color_range_lab`, `hue_range`, `skin_tones`, `tone_range`):
  - **Presets**: `SampledColors`, `Reds`, `Yellows`, `Greens`, `Cyans`, `Blues`, `Magentas`, `Highlights`, `Midtones`, `Shadows`, `SkinTones`.
  - **Parameters**: `samples: Vec<[u8; 3]>` (or Lab), `exclude_samples: Vec<[u8; 3]>`, `fuzziness: u8` (`0..=200`, default `40`), `localized: bool`, `range_px: f32` (`1..=500`), `sample_points: Vec<[f32; 2]>`, `invert: bool`, `op: SelectOp`.
  - **Command**: `painter.select.colorRange` (headless, undoable) + `painter.select.colorRange.preview` (fast mask/RGBA preview on downsampled `<= 1024 px` proxy buffer) + `painter.dialog.select.colorRange`.
  - **UI (`L4`–`L6`)**:
    - Non-dimmed modal/floating panel (`Select -> Color Range…`) allowing live canvas click (`Sample`), `Shift+Click` (`+` Add sample), `Alt+Click` (`-` Subtract sample), live grayscale/overlay preview on proxy canvas + thumbnail, and `OK`/`Cancel` with zero dirty state on Cancel.

### 3.3 Phase 3 DoD
- Headless tests: Sobel + livewire snapping along high-contrast synthetic edge, straight `Alt` segment fallback, CIE Lab `ColorRange` multi-sample `+`/`-`, `Highlights`/`Shadows`/`SkinTones` presets, `localized` falloff, `invert`.
- UI tests: `Magnetic` lasso anchor/backspace/commit flow, `Color Range` dialog live canvas pick & commit.
- `cargo xtask ci` green → **Commit Phase 3** (`Based-on: photocraft v0.24.3 (bb1eebce58)`).

---

## Phase 4 — Display & GPU Optimization: `> 4K` LOD Tiles, Tile Quick Mask, GPU Animated Marching Ants & Async Preview Worker (`L1`, `L2`, `L4`–`L6`)

### 4.1 Fix `> 4K` (`> 4096 px`) LOD Tile Pipeline (`crates/ui-iced-painter/src/gpu_cache.rs`, `crates/codecs/src/decode.rs`)
- **Problem**: `gpu_cache.rs:579` leaves `tile_handles` empty whenever `composed.pyramid.is_some()`, and `patch_cached_gpu_doc:427` downgrades `overview` via `make_sync_handle` (`<= 512 px`) during strokes.
- **Fix**:
  - When `composed.pyramid` is `Some(levels)`, slice visible/all mip levels using `codecs::slice_padded_tile` (`512×512` `TILE_SIZE_PX`, `1 px` guard border) or `256×256` tiles into `c.tile_handles` keyed by `(level, tx, ty)` with `blend_checker_channel_region` applied per tile (skipping `overview` full-buffer cloning).
  - During `patch_cached_gpu_doc` with `rebuild_thumbs == false` (active stroke/move), compute `dirty_tiles_for_rect(rect, doc.size)` on `level = 0`, re-composite only those `256×256` tiles into `c.flat_rgba`, and update **only** the affected `(0, tx, ty)` `tile_handles` + downsample affected LOD parent tiles incrementally (never call `make_sync_handle` on full `c.flat_rgba`!).
  - On `stroke.end` (`rebuild_thumbs == true`), refresh only dirty LOD tiles in `c.mip_levels` instead of cloning/rebuilding the entire pyramid from scratch.

### 4.2 Sparse Tile Quick Mask Overlay (`gpu_cache.rs`, `image_stage.rs`)
- Replace full-canvas `build_quick_mask_handle` (`gpu_cache.rs:560-563`) with a sparse `BTreeMap<(i32, i32), Handle>` of `256×256` rubylith tiles (`quick_mask_tiles`) on `CachedGpuDocument` + `StageOverlay`:
  - Only tiles overlapping `doc.selection` (or non-zero masked regions) are allocated/uploaded; `sync_stroke_canvas_only` patches only tiles intersecting `ws_dirty`.
  - When `doc.selection.is_none()` and `!select`, render a single `1×1` uniform `[255, 0, 0, 128]` quad instead of a full-doc RGBA allocation.
  - Eliminates the `MAX_SYNC_HANDLE_BYTES` `512 px` downscale bug on large canvases in Quick Mask mode.

### 4.3 GPU `wgpu` Animated Marching Ants Shader (`crates/ui-iced-kit/src/image_stage.rs`)
- Replace CPU `fill_quad` / `dot()` loop in `draw_selection_edge` (`image_stage.rs:989-1059`) with a dedicated `MarchingAntsProgram` (`iced::widget::shader::Shader` / `wgpu::RenderPipeline` sharing the stage coordinate transform):
  - Upload coalesced boundary segments (`selection_edges_uv` or up to e.g. `128_000` segments without the `8_192` CPU cap) as a persistent vertex buffer keyed by `(doc_id, selection_revision)` — zero per-frame vertex rebuild when selection doesn't change!
  - Fragment shader computes cumulative/screen-space distance along each edge and alternates crisp dark/light 5 px dashes shifted by a `time_sec` uniform (`phase = time_sec * 18.0`), working natively at any zoom, pan, `RotateView` angle, and `mirror_h` with minimal GPU cost.
  - Add a lightweight stage-only tick subscription (`~50–60 ms` only when `has_selection && show_selection_edges && window_focused`) that requests redraw of the stage without rebuilding `PainterSnapshot` or `gpu_cache`.
  - Add `revision: u64` (or `contour_cache: OnceCell`/cached runs) on `SelectionMask` (`L2`) so `extract_outline_runs` is only recomputed when the mask actually mutates.

### 4.4 `LatestWinsWorker` (`L4` or `L2`-safe helper)
- Add a reusable `LatestWinsWorker<Req, Res>` (ported from `photon-painter/crates/core/src/engine/preview_worker.rs`) with `AtomicU64` generation token & cancellation check so heavy selection previews (`Color Range`, `Object/Subject`, `Select & Mask`) run off the UI thread and discard stale frames automatically.

### 4.5 Phase 4 DoD
- Benchmarks/unit tests (`ui-iced-painter` & `engine-painter`):
  - `5000×5000` canvas brush stroke keeps `tile_handles` populated at LOD 0 (`cw/ch == 256` or `512`), never falls back to 512px `overview` downsample, and updates only dirty tile IDs.
  - Quick Mask stroke on `4096×4096` updates only dirty `256×256` rubylith tiles.
  - Marching ants shader compiles cleanly on `wgpu`, animates phase, and stays active without triggering `sync_snapshot_with_cache`.
- `cargo xtask ci` green → **Commit Phase 4**.

---

## Phase 5 — Classical Smart Selection: `Selection Brush`, `Object Selection` & `Select Subject` (`L2`–`L6`)

### 5.1 `Selection Brush` (`crates/engine-painter/src/selection_brush.rs`, `<= 300 LOC`)
- Port `photocraft` `crates/engine-paint/src/cmd/selection_brush_cmds.rs`:
  - Add `PainterTool::SelectionBrush` (or slot `W` / `M` flyout entry with dedicated shortcut/UI) + `selection_brush_tint_color` (`13` Studio preset colors + opacity).
  - Route strokes through `ActiveStrokeSession` (round/elliptical tip, spacing, dynamics, stabilizer) writing into `SelectionMask` via Screen (`Add`: `old + a*(1-old)`) or Multiply (`Subtract`: `old*(1-a)`).
  - In `Add` mode, auto-fill closed stroke loops (`closes` endpoint proximity check + `SelectionMask::polygon_ex`).
  - Render translucent `SelectionTint` overlay (`140/255` alpha in chosen tint color) instead of marching ants while `SelectionBrush` is active; patch only dirty `256×256` tiles during live stroke.

### 5.2 Classical CV Segmentation (`crates/engine-painter/src/selection_segment/`)
Split cleanly into submodules (`<= 300 LOC` each), ported from `photocraft` `crates/algo/src/segment/*`:
- `maxflow.rs`: Cancellable Boykov–Kolmogorov / Goldberg–Tarjan grid min-cut (`grid_cut_bk_cancellable`, sparse indexing when free pixels `< 1/8`).
- `gmm.rs`: 5-component full-covariance RGB GMM via k-means++ initialization & EM (`BgFgGmm`).
- `grabcut.rs`: Iterated GrabCut (`object_select_rect`, `object_select_point`, `refine_band` full-res boundary cut + 3×3 AA) + `ObjectFinderCache` (keyed by `(doc.id, doc.revision, sample_all_layers)`).
- `subject.rs`: SLIC superpixels + boundary-connectivity & frequency-tuned saliency + Otsu trimap + GrabCut + hole-fill (`select_subject`).
- Commands (`commands/selection.rs`):
  - `painter.select.object` (`{ x0, y0, x1, y1 }` or `{ x, y }`, `mode: "rect" | "lasso" | "point"`, `hard_edge: bool`, `sample_all_layers: bool`, `op`).
  - `painter.select.subject` (`{ sample_all_layers: bool, op }`).
  - `painter.select.objectFinder.scan` (background `LatestWinsWorker` pre-scanning objects for hover highlight).
- **UI (`L4`–`L6`)**:
  - Add `Object Selection` sub-tool to slot `W` (`Shift+W` cycles `QuickSelect` / `MagicWand` / `ObjectSelection`), plus `Select Subject` action button on selection Options Bars & `Select -> Subject` menu item.
  - Hovering with `Object Selection` (when Object Finder toggle is enabled) shows debounced (`120 ms`) `HoverMask` tint; `N` key toggles "Show All Objects".

### 5.3 Phase 5 DoD
- Headless tests: `SelectionBrush` add/subtract + closed-loop auto-fill; `object_select_rect` / `object_select_point` and `select_subject` cleanly isolating synthetic foreground shape over textured background within tight IoU threshold.
- UI tests: `SelectionBrush` tint overlay + `ObjectSelection` rect/point selection + menu/i18n parity.
- `cargo xtask ci` green → **Commit Phase 5** (`Based-on: photocraft v0.24.3 (bb1eebce58)`).

---

## Phase 6 — `Select & Mask…` (`Refine Edge` Workspace) & Project Persistence (`L2`–`L6`)

### 6.1 Matting & Refine Engine (`crates/engine-painter/src/selection_matting/`, `<= 300 LOC` per file)
Ported from `photocraft` `crates/algo/src/matting.rs` & `matting/brush.rs`:
- `guided.rs`: Color Guided Filter (`guided_filter_color`, 3×3 covariance solve) + `smart_radius` local edge-width estimation; processes only boundary-adjacent `256×256` tiles (skipping uniform `0`/`255` tiles).
- `edge_brush.rs`: Sparse `BTreeMap<(i32, i32), Vec<i8>>` refine-edge brush strokes using Levin color-line projection over 2× brush box.
- `refine.rs`: Full `RefineParams` pipeline:
  - `radius: f32`, `smart_radius: bool`, `smooth: f32`, `feather: f32`, `contrast: f32`, `shift_edge: f32` (`-100..=100`, log-odds `49^(shift/100)`), `invert: bool`, `decontaminate: bool`, `decontaminate_amount: f32` (`0..=100%`), `output: RefineOutput` (`Selection`, `LayerMask`, `NewLayer`, `NewLayerWithMask`).
  - `decontaminate_surface`: replaces fringe (`0.02..0.98`) RGB colors using normalized box convolution of nearby opaque (`>= 0.98`) pixels.
- **Commands**:
  - `painter.select.refineEdge` (applies full-resolution refinement + brush/lasso/quick edits list, writes output mode as 1 atomic Undo step; `decontaminate: true` auto-upgrades `Selection`/`LayerMask` to `NewLayerWithMask` to stay non-destructive).
  - `painter.dialog.select.refineEdge` (opens `Select & Mask…` mode/panel).

### 6.2 `Select & Mask…` UI & Proxy Preview (`L4`–`L6`)
- **Menus & Shortcuts**: `Select -> Select and Mask…` (`Ctrl+Alt+R`), plus `Select and Mask…` button on Marquee / Lasso / QuickSelect / MagicWand / ObjectSelect Options Bars.
- **Workspace / Overlay (`L6`)**:
  - Async preview computed via `LatestWinsWorker` on a `1600 px` max-edge proxy (`BaseCache` of tool edits cached separately from slider/edge-brush params for instant slider scrubbing).
  - Tool rail inside mode: `Quick Select`, `Refine Edge Brush` (`[`, `]`), `Brush`, `Lasso`, `Pan`, `Zoom`.
  - View modes (`F` cycles): `Marching Ants`, `Overlay`, `On Black`, `On White`, `Black & White`, `On Layers`, `Onion Skin`, plus `Show Edge` (`J`) and `Show Original` (`P`) toggles + `Opacity` scrubber.
  - Properties panel: Edge Detection (`Radius`, `Smart Radius`), Global Refinements (`Smooth`, `Feather`, `Contrast`, `Shift Edge`), Output Settings (`Decontaminate Colors` + Amount, `Output To` dropdown), `OK` / `Cancel`.

### 6.3 Optional Persistence & Final Polish
- Verify `.ora` (`io.rs`) and `.psd` (`psd.rs`) alpha channel / saved-selection round-trip compatibility (`Selection` saved to Alpha Channel persists cleanly across `.psd`/`.ora`).
- Verify every `tr("...")` key across `En` and `Vi` has zero clipping in `OptionsBar` and `Select & Mask` Properties panel.

### 6.4 Phase 6 DoD
- Headless tests: Guided Filter matting on soft hair/fringe test buffer, `Shift Edge` expand/contract log-odds, `Decontaminate Colors`, all 4 `RefineOutput` targets (`Selection`, `LayerMask`, `NewLayer`, `NewLayerWithMask`) with Undo/Redo verification.
- UI tests: `Select & Mask` open/slider preview/OK/Cancel, `Ctrl+Alt+R` shortcut, EN+VI i18n parity.
- `cargo xtask ci` green → **Commit Phase 6** (`Based-on: photocraft v0.24.3 (bb1eebce58)`) → **Archive this plan to `docs/plans/archive/`**.
