# Plan: Sharp 1:1 Live Preview (`Curves` / `Levels`, `Adjustments / Filters`, `Move`)

> **Goal**: Eliminate live-preview blurriness during `Curves`/`Levels`, `Adjustments`/`Filters`, and `Move` interactions by replacing whole-canvas downsampled proxies with viewport-clipped / tile-bounded `1:1` previews while preserving smooth interactive frame rates (`AGENTS.md` §5).

---

## Phase 1 — `Curves` / `Levels` Tile-Bounded `1:1` Preview
**Root cause**: `ToneProxyBackdrop::build` ([`tone_preview.rs`](../../crates/ui-iced-painter/src/gpu_cache/tone_preview.rs)) compresses the entire edited layer into a single `<= 1.5 MB` (`MAX_SYNC_HANDLE_BYTES`) RGBA8 texture (`sync_proxy_scale`), forcing `scale >= 2` even on `1000×1200` images, while `build_below_above_preview_for_ids` drops `below_tiles` whenever `w > 2048 || h > 2048`.

- **Changes**:
  - Replace the single whole-doc `StageLayerQuad` in `ToneProxyBackdrop` / `ActiveGpuPreview::ProxyLayer` with **viewport-visible `512×512` GPU tiles** (`GPU_TILE_PX`) evaluated at `1:1` (`scale = 1`) via the tone LUT.
  - Keep `below_tiles` active in `build_below_above_preview_for_ids` regardless of document size (tile-backed for visible tiles, `below_overview` only as fallback).
  - Reuse cached tile handles for untouched tiles and only recompute/upload visible tiles intersecting the viewport when curve/level parameters change.
- **DoD**:
  - Opening `Curves` or `Levels` on `1000×1200`, `1920×1080`, and `4K` documents renders the active layer and surrounding layers at crisp `1:1` detail within the viewport.
  - `cargo xtask ci` passes.

---

## Phase 2 — `Adjustments / Filters` Viewport-Clipped `1:1` Preview
**Root cause**: `eval_filter_preview_cached` ([`filter_handlers.rs`](../../crates/engine-painter/src/filter_handlers.rs)) downsamples the full `target_region` whenever its longest edge exceeds `PREVIEW_PROXY_MAX_EDGE = 1024` (`filters.rs`) and bilinearly upsamples back to full-res (`upsample_region_into_surface`).

- **Changes**:
  - Pass the current **viewport document-space `PixelRect`** (with convolution padding for blur/sharpen radius) into the live filter preview path.
  - When the padded viewport rect fits within a reasonable pixel budget (e.g., `<= 2048×2048` / `~4 MP`), evaluate the filter at **`scale = 1` (`1:1`)** directly on that viewport-clipped rect instead of downsampling the whole document.
  - Retain `preview_proxy_scale` only as a fallback when zoomed far out so the visible viewport itself exceeds the pixel budget; `OK` / `Commit` still processes the full `target_region` at `1:1`.
- **DoD**:
  - Zoomed-in (`>= 50%` / `100%`) live previews for Brightness/Contrast, Hue/Saturation, Gaussian Blur, and Unsharp Mask match the final `OK` output pixel-for-pixel inside the viewport.
  - Headless tests verify both viewport-clipped `1:1` and zoomed-out proxy fallback paths; `cargo xtask ci` passes.

---

## Phase 3 — `Move` Full-Resolution Tiled Preview
**Root cause**: `build_move_gpu_preview_multi` and `build_below_above_preview_for_ids` ([`gpu_cache.rs`](../../crates/ui-iced-painter/src/gpu_cache.rs)) downsample `moving_rgba`, `below_rgba`, and `above_rgba` to `MAX_LIVE_PREVIEW_EDGE = 2048` and disable `below_tiles` when `w > 2048 || h > 2048`.

- **Changes**:
  - Keep `below_tiles` (`512×512` `GPU_TILE_PX` slices) enabled for documents `> 2048 px` (lazy/visible-tile priority so upload stays fast).
  - Build `moving_quads` as `512×512` `1:1` tiles (respecting `MAX_SYNC_HANDLE_BYTES` per tile: `512×512×4 = 1.05 MB < 1.5 MB`) directly from the moving layer/float surface rather than downsampling to `2048 px` first.
  - Apply the same `512×512` tiled approach to `above_quads` where needed so overlapping layers stay sharp during drag.
- **DoD**:
  - Dragging with `Move` on `> 2048 px` canvases or at `>= 100%` zoom shows zero resolution drop before/during/after drag.
  - `cargo xtask ci` passes.
