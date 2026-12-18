# Plan: ToolRail Feature Completion & Hot-Path Performance Hygiene

> Follow-up to `audit-p0-fixes.md`.
> Scope: Complete partial ToolRail tools (`Crop`, `Eyedropper`, `FillBucket`, `Zoom`, `Sponge`) and eliminate hot-path snapshot/memory regressions.

---

## Phase 1 — Complete Partial ToolRail Tools (`Crop`, `Eyedropper`, `FillBucket`, `Zoom`, `Sponge`)

- [x] **`FillBucket` options & engine support** (`tools.rs`, `paint.rs`, `paint_handlers.rs`, `commands/paint.rs`, `options_snapshot.rs`, `i18n.rs`):
  - Add `fill_tolerance` (`0..=255`, default `24`), `fill_contiguous` (default `true`), `fill_anti_alias` (default `true`), `fill_sample_all_layers` (default `false`) to `PainterState` and `painter.fill.set`.
  - Wire `handle_tool_fill` to respect tolerance, contiguous vs global color-key fill, anti-alias edge feathering, and sample-all-layers composite.
  - Expose all 4 controls on `FillBucket` Options Bar (`En` + `Vi`).
- [x] **`Eyedropper` options & N×N average sampling** (`tools.rs`, `paint.rs`, `paint_handlers.rs`, `commands/paint.rs`, `options_snapshot.rs`, `i18n.rs`):
  - Add `eyedrop_sample_size` (`1`, `3`, `5`) and `eyedrop_sample_all_layers` (default `true`) to `PainterState` and `painter.eyedrop.set`.
  - Support `N×N` pixel averaging in `handle_tool_eyedrop`.
  - Expose Sample Size (`1×1`, `3×3`, `5×5`) + Sample All Layers on `Eyedropper` Options Bar (`En` + `Vi`).
- [x] **`Zoom` tool `Alt+Click` zoom-out & cursor** (`input.rs`, `workspace.rs`):
  - `Alt+Left-Click` zooms out (`1 / 1.25`) instead of zooming in.
  - Show `ZoomIn` cursor on canvas when `PainterTool::Zoom` is active.
- [x] **`Sponge` `Saturate` / `Desaturate` mode** (`retouch.rs`, `retouch_handlers.rs`, `options_snapshot.rs`, `i18n.rs`):
  - Add `SpongeMode` (`Desaturate` | `Saturate`) to `RetouchState`, implement saturation boost in `dab_tone`, and expose mode selector on `Dodge`/`Sponge` Options Bar (`En` + `Vi`).
- [x] **`Crop` Options Bar, aspect ratios & `Shift` 1:1** (`tools.rs`, `handlers.rs`, `commands/doc.rs`, `options_snapshot.rs`, `input.rs`, `i18n.rs`):
  - Add `crop_ratio` (`free`, `1:1`, `4:3`, `16:9`, `3:2`) to `PainterState` + `painter.crop.set`.
  - Expose Ratio dropdown on `Crop` Options Bar and constrain drag box to selected ratio (or `1:1` when `Shift` is held).
  - Raise retouch brush size scrubber cap from `200 px` to `1000 px` to match `Brush`.

**DoD**: Unit tests for FillBucket options, Eyedropper averaging, Sponge Saturate/Desaturate, and Crop ratio + `cargo xtask ci` passes + atomic commit.

---

## Phase 2 — Hot-Path Performance & Cache Hygiene

- [x] **Deduplicate `build_brushes_spec()`** (`snapshot.rs`, `sidebar_snapshot.rs`):
  - Build once per snapshot instead of 3×.
- [x] **Cache Reference Image GPU handles in `L6`** (`gpu_cache.rs`, `snapshot.rs`):
  - Avoid cloning full RGBA buffers on every `refresh_snapshot()`.
- [x] **Avoid full `refresh_snapshot()` on pure UI chrome toggles** (`studio_handlers.rs`):
  - Mutate `self.snapshot` directly for `ToggleMenu`, `CloseMenu`, `ToggleToolFlyout`, `ToggleLayerFilter`, `LayerFilterChanged`, `LayerRenameChanged`.
- [x] **Color Smudge COW tile mutation** (`crates/engine-painter/src/paint.rs`):
  - Use `target.tile_mut(...)` instead of cloning 256 KB tiles on every dab.

**DoD**: `cargo xtask ci` passes + atomic commit + archive plan to `docs/plans/archive/`.
