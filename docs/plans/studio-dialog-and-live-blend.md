# Plan: Canvas Studio Dialog (GPU Tiled) & Live Vector Blend Port

> Master plan hợp nhất 2 hạng mục lớn tiếp theo cho `photon-cz` Painter:
> 1. **Track A (`CanvasStudioDialog`)**: Pattern modal workspace 5 vùng có GPU Preview + Tiled Pixel (`256×256`), áp dụng làm nền cho **Liquify** và **Camera Raw**.
> 2. **Track B (`Live Vector Blend`)**: Nâng cấp Blend từ destructive group lên **Live Blend** port từ `../vectorcraft`.
>
> **Quy tắc chung**: Tuân thủ [AGENTS.md](../../AGENTS.md) (`edition = 2024`, `unsafe_code = "forbid"`, strict clippy, 100% i18n `En`+`Vi`, `Dark`+`Light`, responsive `640×420`, `cargo xtask ci` xanh + 1 commit nguyên tử sau mỗi Phase).

---

## Track A — `CanvasStudioDialog` + GPU Tiled Stage

### Phase 1: Core `CanvasStudioDialog` & `StudioDialogGpuCache` (`L1` / `L4` / `L5` / `L6`)
- **Mục tiêu**: Xây khung modal dialog 5 vùng dùng chung (Titlebar, Top Mask/Brush Toolbar, Left Sidebar 2 chế độ ToolRail/Panel, Center `InteractiveImageStage`, Right Accordion Sidebar, Footer `Reset / Preview / View / Zoom / Cancel / Apply`) với GPU preview và tiled pixel độc lập.
- **Phạm vi**:
  - `L1` (`engine-ui`): `StudioDialogSpec`, `StudioToolSpec`, `StudioSectionSpec`, `StudioViewMode` (`Result`, `Before`, `SplitH`, `SplitV`, `MaskOverlay`).
  - `L4` (`ui-kit`): `StudioDialogMetrics` (layout breakpoints, tự thu gọn sidebar ở `640×420`), `StudioDialogViewModel` (headless tests).
  - `L5` (`ui-iced-kit`):
    - `canvas_studio_dialog.rs`: widget 5 vùng chuẩn Button Taxonomy (`Ghost` `24×24`, `CompactScrubber`, `Segmented`, `opaque` backdrop).
    - Nâng cấp `InteractiveImageStage` hỗ trợ đường kéo **Split Before/After** trên GPU giữa `before_tiles` và `after_tiles` + phím `\` giữ xem Before.
  - `L6` (`ui-iced-painter`): `StudioDialogGpuCache` tách biệt với document chính (`before_tiles: TilePyramid`, `after_tiles: TilePyramid`, `mask_overlay: SparseTileOverlay`, Local Undo/Redo stack, hot-path không gọi `refresh_snapshot()`).
- **DoD**:
  - Headless unit tests cho `StudioDialogMetrics` (`640×420` + desktop), `StudioDialogViewModel`, `StudioDialogGpuCache` dirty-rect patch & zero-cost cancel.
  - Đủ key i18n `En` + `Vi`, pass `cargo xtask ci`.

### Phase 2: Pilot 1 — Liquify Studio (`L2` / `L5` / `L6`)
- **Mục tiêu**: Kiểm chứng `CanvasStudioDialog` với tác vụ biến dạng hình học GPU 60fps + vẽ Freeze/Thaw Mask.
- **Phạm vi**:
  - `L2` (`engine-painter`): `LiquifySession` (lưới displacement 2D `64×64`..`256×256`, `Freeze`/`Thaw` mask trên sparse tiles, local undo/redo, full-res tiled commit `256×256` ghi 1 bước `History`).
  - Tools bên Left Sidebar (ToolRail): `Forward Warp`, `Reconstruct`, `Twirl CW/CCW`, `Pucker`, `Bloat`, `Push Left`, `Freeze Mask`, `Thaw Mask`, `Hand`, `Zoom`.
  - Top Toolbar: Brush `Size`, `Density`, `Pressure`, `Rate`, Mask Overlay toggle/opacity.
  - Right Sidebar: `Brush Tool Options`, `Reconstruct` (slider + Restore All), `Mask Options` (Invert/Clear), `View Options` (Show Mesh, Show Mask, Backdrop).
  - GPU Preview (`L5`/`L6`): Tái sử dụng `WarpMeshBuffers` + `TransformQuadPipeline` ([image_stage.rs](../../crates/ui-iced-kit/src/image_stage.rs)) sample trực tiếp `before_tiles` ở 60fps.
- **DoD**:
  - Headless tests cho warp, reconstruct, freeze mask bảo vệ vùng khóa, local undo/redo, full-res commit & cancel rollback.
  - UI test mở/đóng Liquify ở `En`/`Vi`, `Dark`/`Light`, `640×420`, pass `cargo xtask ci`.

### Phase 3: Pilot 2 — Camera Raw / Raw Develop Studio (`L2` / `L5` / `L6`)
- **Mục tiêu**: Kiểm chứng `CanvasStudioDialog` với tác vụ chỉnh màu/ánh sáng thời gian thực trên GPU + Local Adjustment Masks.
- **Phạm vi**:
  - `L2` (`engine-painter`): `CameraRawSession` (non-destructive param stack: `Exposure`, `Contrast`, `Highlights`, `Shadows`, `Whites`, `Blacks`, `Temp`, `Tint`, `Vibrance`, `Saturation`, `Tone Curve`, `Sharpen/Noise`, `Vignette` + danh sách Local Masks: `Brush`, `Linear Gradient`, `Radial Gradient`).
  - `L5` (`ui-iced-kit`): Thêm `wgpu` fragment shader (`studio_tone.wgsl`) áp uniform + 1D LUT + `SparseTileOverlay` local mask trực tiếp lên các tile đang hiện trong viewport (60fps khi kéo slider).
  - UI 5 vùng: Left = Presets + Local Masks list; Top = Mask Brush (`+`/`-`/Feather/Flow), White Balance Eyedropper; Right = Live Histogram + Accordion (`Light`, `Color`, `Curve`, `Detail`, `Effects`).
- **DoD**:
  - Headless tests cho full-res tiled commit khớp màu với preview, local mask add/subtract/toggle, cancel rollback.
  - Pass `cargo xtask ci`.

---

## Track B — Live Vector Blend (Port từ `../vectorcraft`)

### Phase 4: Live `LayerKind::Blend` + Full Options & Commands (`L2`)
- **Mục tiêu**: Thay thế destructive blend tĩnh bằng `LayerKind::Blend(Box<BlendLayerData>)` sống, hỗ trợ đầy đủ options & bộ lệnh của `vectorcraft`.
- **Phạm vi**:
  - `L2` (`engine-painter`):
    - Thêm `LayerKind::Blend(Box<BlendLayerData>)` vào [doc.rs](../../crates/engine-painter/src/doc.rs) (`keys: Vec<LayerNode>` ≥ 2, `spec: BlendSpec`, lazy `cached_steps`).
    - Port `BlendSpec` từ `../vectorcraft/crates/doc/src/live/blend_spec.rs`: `BlendSpacing` (`SmoothColor` / `Steps(1..=1000)` / `Distance`), `BlendOrientation` (`AlignToPage` / `AlignToPath`), `BlendEase` (`In`/`Out`/`InOut`/`OutIn` + `ramp`), `color_shift` (`-100..=100`), `spine: Option<VectorPath>`, `key_anchors`, `starts`, `no_spine`.
    - Nâng cấp nội suy trong [vector_blend.rs](../../crates/engine-painter/src/vector_blend.rs): giữ nguyên **Cubic Bézier** (chia segment de Casteljau cân bằng số knot), hỗ trợ chuỗi `N ≥ 2` keys, đánh giá arc-length & tiếp tuyến dọc spine.
    - Tích hợp Compositor & Serialization (`.pcz` roundtrip) cho `LayerKind::Blend`.
    - Đủ lệnh `painter.path.blend.{make, options, expand, release, replaceSpine, reverseSpine, reverseFrontToBack}` + menu `Path → Blend`.
- **DoD**:
  - Headless tests cho cả 3 chế độ Spacing, 2 Orientation, Easing Ramp, Color Shift, Replace/Reverse Spine, Expand, Release, Undo/Redo, Compositor render.
  - Pass `cargo xtask ci`.

### Phase 5: Live Canvas & Layers Editing + Blend Options Dialog (`L5` / `L6`)
- **Mục tiêu**: Cho phép chỉnh sửa trực tiếp Key Objects, đường Spine và Blend Options với Live Preview.
- **Phạm vi**:
  - **Layers Panel**: Hiển thị `LayerKind::Blend` như container mở rộng được để chọn/sửa từng key object bên trong.
  - **Canvas Editing**:
    - Sửa knot / transform / fill-stroke của key object bằng `PathSelect` / `DirectSelect` → Blend tự rebuild `cached_steps` ngay.
    - Vẽ overlay đường **Spine** khi chọn Blend; dùng `DirectSelect` / `Pen` kéo anchor, bẻ handle, thêm/xóa điểm neo trên spine trực tiếp.
  - **Blend Options Dialog**: Nâng cấp dialog `painter.dialog.path.blend` với đủ Spacing (Smooth/Steps/Distance), Orientation (Align to Page/Path), Easing (Type + Ramp), Color Shift và Live Preview (`OK` = 1 Undo, `Cancel` = rollback).
- **DoD**:
  - Integration tests trong `ui-iced-painter` cho live edit key/spine và Blend Options dialog ở `En`/`Vi`, `Dark`/`Light`.
  - Pass `cargo xtask ci`.

### Phase 6: Blend Tool & On-Canvas Ramp/Shift Widget (`L5` / `L6`, tùy chọn)
- **Mục tiêu**: Trải nghiệm tương tác trực quan trên canvas tương đương `vectorcraft/crates/tools/src/{meshblend,blendwidget}.rs`.
- **Phạm vi**:
  - Click nối tuần tự 2+ vector object (hoặc click chính xác vào anchor để ghim `starts`) để tạo/mở rộng Blend.
  - Hiển thị 2 widget kéo trực tiếp ở giữa spine để chỉnh **Easing Ramp** và **Color Shift** (hỗ trợ phím mũi tên & `Esc`).
- **DoD**:
  - Unit/UI tests cho click-to-blend, anchor start pin, widget drag/cancel.
  - Pass `cargo xtask ci`.

---

## Thứ tự thực hiện khuyến nghị

```text
Phase 4 (Live Blend L2) ─► Phase 5 (Live Blend UI/Spine) ─► Phase 6 (Blend Tool, tùy chọn)
         hoặc
Phase 1 (CanvasStudioDialog + GPU Tiled) ─► Phase 2 (Liquify) ─► Phase 3 (Camera Raw)
```

> Cả 2 Track **độc lập hoàn toàn** với nhau nên có thể chạy Track nào trước tùy ưu tiên (Track B gọn hơn để ra kết quả nhanh; Track A mở khóa toàn bộ nhóm filter tương tác hạng nặng như Liquify & Camera Raw).
