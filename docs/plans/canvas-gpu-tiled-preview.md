# Plan: Shared Canvas GPU Preview & Tiled Pixel Pipeline (`canvas_gpu`)

> Active multi-wave plan (`L5` `ui-iced-kit` + `L6` `ui-iced-painter`). Mỗi Wave kết thúc với `cargo xtask ci` và 1 commit atomic.

---

## Wave 1: Shared `L5` `canvas_gpu` Core (`crates/ui-iced-kit/src/canvas_gpu/`)

**Goal**: Xây dựng tầng `L5` thuần `iced` (domain-free, dùng chung cho Painter & Viewer) thống nhất quản lý tiled pixel pyramid, sparse tile overlays, split backdrops và cổng live preview duy nhất.

### Scope
- `tile_pyramid.rs`: `TilePyramid` — quản lý tile `(lod, tx, ty) -> GpuTile { w, h, handle, last_used }`, hỗ trợ `rebuild_from_rgba`, `patch_dirty_rect`, cập nhật parent LOD, viewport culling, và LRU eviction theo `max_tiles` budget.
- `sparse_overlay.rs`: `SparseTileOverlay` — bản đồ tile thưa `BTreeMap<(i32, i32), SparseGpuTile>` cho Quick Mask, Selection Brush Tint, Color Range, Refine Edge, và Levels Alt-Clipping.
- `mod.rs`: `SplitBackdrop` (`below_overview`, `below_tiles`, `above_quads`), `ActiveGpuPreview` (`OffsetQuads`, `QuadTransform`, `ProxyLayer`, `OverlayMask`), và `CanvasRenderFrame`.
- Unit tests thuần trong `ui-iced-kit` cho dirty-rect tile patching, LRU eviction, và sparse tile overlay CRUD.

### DoD
- `cargo xtask ci` xanh + 1 atomic commit.

---

## Wave 2: Wire `SplitBackdrop` & `ActiveGpuPreview` into `ImageStage` & `ui-iced-painter`

**Goal**: Nối `ActiveGpuPreview` vào `ImageStage` (`L5`) và hợp nhất `MoveGpuPreview`, `TransformGpuPreview`, `VectorEditGpuPreview`, `gradient_preview_quad` sang `SplitBackdrop` + `ActiveGpuPreview` (zero regression).

### Scope
- Cho phép `ImageStage` render `OverlayMask` (full-canvas proxy overlay dùng cho Levels Alt-Clipping / Color Range / Refine Edge) trực tiếp trên cùng không bị layer trên che.
- Migrate `MoveGpuPreview`, `TransformGpuPreview`, `VectorEditGpuPreview` sang dùng chung `SplitBackdrop` từ `L5` `ui-iced-kit::canvas_gpu`.

### DoD
- Toàn bộ 90+ UI & GPU tests pass 100%, `cargo xtask ci` xanh + 1 atomic commit.

---

## Wave 3: Zero-Mutation GPU Proxy Preview cho Levels, Curves & Alt-Clipping (`L6`)

**Goal**: Khắc phục triệt để 4 lỗi lệch GPU preview ở Levels & Curves: không mutate `doc.raster_surface` khi kéo, không flatten lại document $O(W \times H)$, không upsample proxy trên CPU, và Alt-Clipping phủ bằng GPU Overlay trên cùng.

### Scope
- Thêm `ToneGpuPreview` trong `ui-iced-painter/src/gpu_cache.rs` (`SplitBackdrop` + `proxy_base: Vec<u8>` `<= 1024 px` + `proxy_size` + `selection_mask_proxy`).
- Khi mở **Levels** hoặc **Curves**: dựng `SplitBackdrop` + `proxy_base` **1 lần duy nhất**.
- Trên mỗi tick kéo handle/điểm/scrubber/TAT: áp `[[u8; 256]; 3]` LUT thẳng lên `proxy_base` (`< 0.5 ms`) → tạo **1 `Handle` duy nhất** đẩy vào `ActiveGpuPreview::ProxyLayer` (`0` lần đụng `doc.raster_surface`, `0` lần flatten!).
- Khi giữ `Alt` kéo Levels Black/White: render mặt nạ clipping từ `proxy_base` đẩy vào `ActiveGpuPreview::OverlayMask` phủ trên cùng (không bị layer trên che!).
- `Cancel` / tắt `Live Preview`: chỉ xóa `tone_preview` (`0 ms`); `OK`: commit full-res 1 lần duy nhất (1 bước Undo).

### DoD
- Unit test chứng minh: kéo Levels/Curves không tăng `doc.revision` / không mutate `doc.raster_surface` cho tới khi bấm `OK`; `Cancel` giữ nguyên `doc.revision`; Alt-clipping không mutate surface và dựng GPU overlay.
- `cargo xtask ci` xanh + 1 atomic commit.

---

## Wave 4: Shared Proxy Preview cho Filters/Adjustments & Modularize `gpu_cache.rs`

**Goal**: Mở rộng `ToneGpuPreview` / `ProxyLayer` dùng chung cho Brightness/Contrast, Hue/Saturation, Vibrance và tách gọn các submodule của `gpu_cache.rs`, archive plan.

### Scope
- Tách `tone_preview.rs` (submodule của `gpu_cache`) dùng chung cho Levels, Curves, Brightness/Contrast, Hue/Saturation, Vibrance.
- Archive plan vào `docs/plans/archive/canvas-gpu-tiled-preview.md`.

### DoD
- `cargo xtask ci` xanh + 1 atomic commit.
