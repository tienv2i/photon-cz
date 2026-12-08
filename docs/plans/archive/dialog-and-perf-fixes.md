# Plan: Dialog §2.5 & Performance §5 Bug Fixes

- **Status:** Completed (Archived)
- **Goal:** Fix all verified Dialog/Popover/Menu §2.5 bugs first (Wave 1), then high-impact Performance & Large-Image Invariants §5 bugs (Wave 2).

## Wave 1 — Dialog, Popover & Menu §2.5 Fixes (DONE — `cargo xtask ci` passed)
- [x] **1A (`ui-iced-kit` + `workspace.rs`)**
- [x] **1B (`ui-egui` + `ui-iced`)**
- [x] **1C (Engine i18n `L1`/`L2` + `ui-kit`/`ui-egui` `LocalizedSelect` inline)**
- [x] **Gate**: `cargo xtask ci` passed 100%.

## Wave 2 — High-Impact Performance §5 Fixes
- [x] **2A (`ui-iced-painter/src/{snapshot.rs,sidebar_snapshot.rs,gpu_cache.rs}`)**: Zero slot cloning in `from_session`, cached Histogram on mip/overview, cached `color_range_handles`, skip `painter.colorPicker.preview` when closed.
- [x] **2B (`engine-painter/src/compose.rs`)**: Tile/region-bounded allocations for `LayerKind::Group` (`compute_layer_region_alpha`, `composite_single_layer`, `rasterize_layer_to_local`) + pixel-for-pixel regression test.
- [x] **2C (Hot-Path separation & Proxy LOD)**: Separated Pan/Zoom/Rotate/HoverMenu from full `refresh_snapshot()` (Painter & Viewer); added Proxy LOD (`<= 1024px`) + selection dirty-rect for Filter Live Previews; added draggable titlebar + bottom-right resize grip to `New Document` dialog.
- [x] **Gate (Full Wave 1 + Wave 2)**: `cargo xtask ci` passed 100%.
