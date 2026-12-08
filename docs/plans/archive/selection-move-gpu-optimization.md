# Plan: Non-Basic Selection Move & Marching Ants GPU Optimization (`photon-cz`)

- **Status:** Completed
- **References:**
  - `photocraft` (`v0.24.3`, `bb1eebce58` — `crates/ui-egui/src/canvas/{document_display,outline,move_ui}.rs`, `crates/ui-egui/src/canvas/tools/selection.rs`, `crates/engine-core/src/cmd/float_cmds.rs`)
- **Hard Rules for Execution:**
  1. **Layer Rules (`cargo xtask layers`)**: Strict downward deps (`L0 < L1 < L2 < L3 < L4 < L5 < L6`). `0%` GUI crates in `L0`–`L4`.
  2. **File Size & Clippy**: Keep submodules `<= ~300 LOC`. Zero `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, `unreachable!()`, wildcard imports, or high `cognitive_complexity` / `too_many_arguments`.
  3. **Headless & UI Parity**: Keep `painter.select.outlineMove*`, `painter.select.float`, `painter.select.drop`, `painter.select.floatCancel`, CLI, and MCP commands 100% consistent.
  4. **Mandatory CI Gate & Commits**: Pass `cargo xtask ci` after each phase, commit 1 atomic commit per phase with `Based-on: photocraft v0.24.3 (bb1eebce58)` when referencing `photocraft`, and move this plan to `docs/plans/archive/` when finished.

---

## Root-Cause Analysis (Current Bottlenecks in `photon-cz`)

Moving a complex/organic selection (Lasso, Magic Wand, Color Range, Select Subject, feathered masks) stutters and lags in both **Outline Move** (`Marquee`/`Lasso` inside selection) and **Floating Pixel Move** (`Move` tool / `Ctrl+Drag`) because CPU work and GPU buffer uploads scale with selection area/perimeter on **every pointer move**:

1. **`SelectionMask::outline_runs` (`crates/engine-painter/src/selection.rs:343-419`) & Marching Ants Buffer Rebuild (`crates/ui-iced-kit/src/image_stage/marching_ants.rs:136-147`)**:
   - Every 1 px drag calls `SelectionMask::translated(...)`, which clears `contour: OnceLock` (`selection.rs:235`).
   - `gpu_cache::selection_preview(doc)` (`gpu_cache.rs:636-639`) then runs `outline_runs` from scratch on the UI thread:
     - Scans `bounds` twice (`y × x`, then `x × y`), doing **6 `BTreeMap<(i32, i32), _>::get()` lookups per pixel** (`byte_at` for center + 4 neighbors across two passes). On a `1500×1500` irregular selection, that is ~13.5M `BTreeMap` lookups per 1 px step.
     - Irregular/feathered edges generate tens/hundreds of thousands of short segments (vs `4` for a rectangle).
   - Because `outline_uv` returns a fresh `Arc<Vec<_>>`, `AntsPipeline::prepare` (`marching_ants.rs:136`) fails `Arc::ptr_eq`, reallocates `Vec`, serializes all segments to bytes, and calls `device.create_buffer_init` on **every 1 px step**.

2. **Outline Drag (`handle_selection_outline_drag` in `crates/ui-iced-painter/src/input.rs:932-970`) Rebuilds Full UI Snapshot**:
   - Calls `self.exec(...)` (`dialog_handlers.rs:291`) → `self.refresh_snapshot()` → `PainterSnapshot::from_session(...)` on **every `Moved` event**, even sub-pixel moves where `(ix, iy)` and `doc.revision` did not change.
   - Rebuilds `menu_bar` (i18n), `options_bar`, `tool_rail`, `right_sidebar` (Layers/History/Channels/Colors), and `doc_tabs` every mouse move, while also running `SelectionMask::translated` + `clip_sel_tile` (`64 KiB` per tile allocation + tight-bounds scan).

3. **Floating Pixel Move (`FloatingSelection::place_at` in `crates/engine-painter/src/float_selection.rs:254-278`) Runs 100% CPU Composite**:
   - Unlike normal layer moves (`active_move` → `MoveGpuPreview` with `below_overview`, `moving_quads`, `above_quads`, `offset_px`), `active_float` has **no GPU preview**.
   - Every pointer move (`move_input.rs:154-161` → `painter.select.float`) runs synchronously on CPU:
     1. `piece.translated(dx, dy, None)` (allocates & blits all piece tiles),
     2. `composite_surface_over(rest, &shifted)` (CPU pixel-by-pixel blending into layer),
     3. `outline_selection.translated(dx, dy, doc.size)` (allocates mask tiles + resets `OnceLock`),
     4. `sync_stroke_canvas_only` → `patch_cached_gpu_doc` (`gpu_cache.rs:416-442`) recomposites dirty document tiles into `flat_rgba`/`checker_rgba`, re-uploads overview/tile textures, and re-runs `outline_runs` + GPU vertex buffer creation.

---

## Solution & Implementation Plan

### Phase 1 — Zero-Rebuild GPU Offset for Marching Ants & Fast Tile-Based `outline_runs` (`L2`, `L5`, `L6`)

1. **GPU Uniform Offset on `MarchingAntsProgram` (`crates/ui-iced-kit/src/image_stage/marching_ants.rs` & `marching_ants.wgsl`)**:
   - Add `selection_offset_uv: [f32; 2]` to `StageOverlay` (`image_stage.rs:315`) and `MarchingAntsProgram` (stored in `Uniforms`, e.g., `viewport_size.zw` or a dedicated `vec4`).
   - In `marching_ants.wgsl`, add `u.offset_uv` to `start` and `end` before `stage_position(...)` (or clip cleanly to canvas `[0..1]` UV bounds if needed in fragment/vertex shader).
   - Keep `overlay.selection_edges_uv` pointing to the **unchanged** `Arc` of the base selection during drag (`Arc::ptr_eq` stays `true` → **zero CPU serialization and zero `create_buffer_init` allocations during drag**).

2. **Optimize `SelectionMask::outline_runs` (`crates/engine-painter/src/selection.rs`)**:
   - Replace per-pixel `self.byte_at(...)` (`6` `BTreeMap` lookups/pixel) with a tile-local pass:
     - Iterate over `self.tiles` (or tile grid intersecting `bounds`), borrow `cur_tile` once and its 4 neighbor tiles (`left`, `right`, `top`, `bottom`) once per `256×256` tile.
     - Scan contiguous `u8` row slices directly (`> 0` bit/bool tests), eliminating all inner-loop `BTreeMap` lookups (`10×–30×` faster initial extraction on large organic selections).
   - Keep `extract_outline_runs` & `outline_uv` behavior and results bit-for-bit identical (verified by existing + benchmarked tests).

3. **Phase 1 DoD**:
   - Headless tests (`engine-painter`): tile-based `outline_runs` matches reference output across rects, triangles, multi-tile masks, interior holes, and canvas-edge clipping.
   - GPU shader test (`ui-iced-kit`): `wgpu_validates_the_marching_ants_pipeline` passes with the offset uniform.
   - `cargo xtask ci` green → **Commit Phase 1**.

---

### Phase 2 — Deferred / Zero-CPU Outline Drag (`outlineMove*`) (`L2`, `L6`)

1. **Defer Mask Translation to `outlineMoveEnd` (or Cache Base Contours During Drag)**:
   - Option A (cleanest, matches `photocraft` `tools/selection.rs`):
     - In `ActiveSelectionMove` (`float_selection.rs:42`), store `deferred: bool` (set `true` for interactive GUI drags via `painter.select.outlineMoveBegin { "preview": true }`, `false` for headless/scripted calls so existing headless tests checking `doc.selection` mid-step stay green).
     - When `deferred == true`:
       - `outlineMoveStep` updates `mv.last_ix` / `mv.last_iy` (with guide snapping) **without** calling `SelectionMask::translated` or mutating `doc.selection` on every 1 px step.
       - `outlineMoveEnd` calls `start_selection.translated(mv.last_ix, mv.last_iy, doc.size)` **once** on mouse release.
   - In `ui-iced-painter`:
     - Replace `self.exec(...)` in `handle_selection_outline_drag` (`input.rs:932-970`) with a lightweight fast-path (`exec_selection_outline_step`) that skips `PainterSnapshot::from_session` and only updates `snap.selection_offset_uv = [ix as f32 / w, iy as f32 / h]` + guide snap indicators when `(ix, iy)` actually changes.
     - Note Quick Mask / `SelectionBrush` fallback: if `quick_mask_active`, either offset `quick_mask_tiles` on stage or patch only when needed; if outline goes past canvas edges (`clipped`), `MarchingAntsProgram` can clip segments to `[0.0..1.0]` UV in shader (`discard` outside `[0..1]`).

2. **Phase 2 DoD**:
   - Dragging a complex selection outline across a `4K` canvas executes `0` `SelectionMask::translated`, `0` `outline_runs`, `0` GPU buffer reallocations, and `0` full snapshot rebuilds per move event.
   - Headless + UI tests verify guide snapping, `Escape` cancel, click-inside deselect, and final `doc.selection` position on release.
   - `cargo xtask ci` green → **Commit Phase 2**.

---

### Phase 3 — GPU Preview for Floating Selections (`FloatingSelection` / `Move` + `Ctrl+Drag`) (`L2`, `L6`)

1. **Deferred Mode on `FloatingSelection` (`crates/engine-painter/src/float_selection.rs`)**:
   - Add `deferred: bool` to `FloatingSelection` (`true` when started from GUI drag via `painter.select.float { ..., "preview": true }`).
   - On `begin_from_doc`:
     - Split `(rest_surface, piece_surface, outline_selection)` **once** (consider `rayon` or tile-level `Arc` sharing for 100%-selected tiles as in `photocraft/crates/engine-core/src/cmd/float_cmds.rs:149-200`, and avoid allocating a full-canvas `Vec<f32>` `outline_cov` in `split_raster_by_selection` — construct sparse `SelectionMask` directly over `bounds`!).
   - While `deferred == true`:
     - `place_at(doc, dx, dy)` only updates `offset_x = dx`, `offset_y = dy`, and `last_bounds` — skipping `piece.translated(...)`, `composite_surface_over(...)`, and `outline_selection.translated(...)`!
     - On `painter.select.drop` / `commit_active_float` / non-move command (or `flush` at release if desired): materialize `composite_surface_over(rest, &piece.translated(dx, dy))` + `outline_selection.translated(dx, dy, doc.size)` **once**.
     - On `painter.select.floatCancel` / Undo: restore `original_surface` / `base_selection` cleanly.

2. **GPU Quad Preview in `gpu_cache.rs` (Reuse `MoveGpuPreview` Pipeline)**:
   - Extend `build_move_gpu_preview` / `sync_stroke_canvas_only` in `crates/ui-iced-painter/src/gpu_cache.rs` to handle `active_float` (when `deferred && !mask_only` and active layer is raster):
     - Build `below_overview` + `below_tiles` with the active layer rendered from `fl.rest_surface` (hole left behind),
     - Build `moving_quads` once from `fl.piece_surface` (`Piece` pixels only, capped at tile/bounds quads),
     - Build `above_quads` once for layers above `fl.layer_id`,
     - Keep `c.selection_edges_uv` from `fl.outline_selection.outline_uv(doc.size)` (calculated **once** at drag start!),
     - On every move step: update **only** `mp.offset_px = [fl.offset_x, fl.offset_y]` and `snap.selection_offset_uv = [fl.offset_x as f32 / w, fl.offset_y as f32 / h]`!
   - When `fl.mask_only == true` (floating a layer mask) or `can_gpu_move_preview` is `false`, keep the existing CPU fallback (`preview: false`).

3. **Phase 3 DoD**:
   - Headless tests (`engine-painter`): `select.float` with `preview: true` followed by `select.drop` / `select.floatCancel` / `Undo` / `Redo` produces identical pixel & mask results to non-deferred `select.float`.
   - UI tests (`ui-iced-painter`): dragging a complex Lasso/Magic Wand selection with `Move` tool or `Ctrl+Drag` populates `MoveGpuPreview` + `selection_offset_uv`, updates only `offset_px` / `selection_offset_uv` per move event, and commits cleanly on drop/release.
   - `cargo xtask ci` green → **Commit Phase 3** (`Based-on: photocraft v0.24.3 (bb1eebce58)`) → **Archive this plan to `docs/plans/archive/`**.
