# Plan: Brush End-Taper Engine (Sliding-Window Re-Stamp), 2-Panel Brush Studio & Touchscreen Support

- **Status:** Active (In progress)
- **References:**
  - `crates/engine-painter/src/{paint.rs,tools.rs,paint_handlers.rs,commands/paint.rs,i18n.rs}`.
  - `crates/ui-kit/src/studio.rs` (`BrushesPanelSpec`, `BrushDynamicsUiSpec`, `RightSidebarSpec`).
  - `crates/ui-iced-kit/src/{studio.rs,brush_popover.rs,image_stage.rs}`.
  - `crates/ui-iced-painter/src/{sidebar_snapshot.rs,studio_handlers.rs,input.rs,menus.rs}`.

---

## Wave 1 — Engine Sliding-Window Brush Taper (Start & End) (`L2` `engine-painter`)
- **Mục tiêu:** Nâng cấp `ActiveStrokeSession` để hỗ trợ **bóp cả đầu lẫn đuôi nét** (`taper_start`, `taper_end`, `taper_tip_size`, `taper_opacity`) với **0 ms lag** lúc vẽ và **tile-bounded tail re-stamp** (< 1 ms) khi nhấc bút.
- **Thiết kế cốt lõi (`paint.rs`):**
  - Thêm các trường vào `BrushPreset`, `PainterState`, `BrushSpec` và command `painter.brush.set` (kèm `params_schema`, CLI/MCP parity, `serde(default)` tương thích ngược):
    - `taper_start: f32` (`0.0..=200.0` px — chiều dài bóp đầu nét)
    - `taper_end: f32` (`0.0..=200.0` px — chiều dài bóp đuôi nét)
    - `taper_tip_size: f32` (`0.0..=1.0`, mặc định `0.05` — tỷ lệ đường kính nhỏ nhất ở 2 đầu mút)
    - `taper_opacity: bool` (mặc định `false` — có đồng thời giảm opacity ở 2 đầu hay giữ nét mực sắc)
  - Cơ chế **Sliding-Window Tail Re-Stamp** trong `ActiveStrokeSession`:
    - Khi `taper_end > 0.0`, duy trì `committed_coverage: CoverageBuffer` (chốt vĩnh viễn các dab đã vượt qua cửa sổ `current_arc_len - taper_end`) + `tail_dabs: VecDeque<RecordedDab>` (lưu các dab trong cửa sổ `taper_end` cuối cùng kèm `arc_len`, `pressure`, và deterministic RNG seed).
    - Trong `push_points` / `push_points_to_coverage`: stamp live ngay lên `coverage` (áp `start_taper` + `pressure`, **0 ms lag**), đồng thời đẩy dab quá cửa sổ vào `committed_coverage`.
    - Trong `finish` / `finish_coverage`: khi biết `total_arc_len`, xác định tập tile `256×256` bị `tail_dabs` chạm vào, khôi phục riêng các tile đó của `coverage` từ `committed_coverage`, stamp lại `tail_dabs` với `min(start_scale, end_scale)` (smoothstep), và composite lại **chỉ các tile đuôi** từ `pre_tiles` lên `target`.
    - Hoạt động đồng nhất cho Brush, Eraser, Layer Mask & Quick Mask.
  - Bổ sung 1–2 preset dựng sẵn dùng Taper 2 đầu (ví dụ: `"Tapered Ink"` / `"Calligraphy Taper"`), thêm đủ i18n `En` + `Vi`.
- **DoD:** Headless unit tests trên `Session` kiểm chứng độ rộng pixel ở đầu nét & đuôi nét thực sự nhỏ hơn thân nét (kể cả nét dài & nét ngắn hơn `taper_start + taper_end`), không nhảy tile ngoài dirty rect, pass `cargo xtask ci`.

---

## Wave 2 — Tách 2 Bảng Brush Studio (`Brushes` + `Brush Settings`) & Live Stroke Preview (`L2` + `L4` + `L5` + `L6`)
- **Mục tiêu:** Tách 1 bảng gộp hiện tại thành **2 bảng/tab độc lập** theo chuẩn Photoshop/Krita:
  1. **`Brushes` (Brush Presets)**: duyệt, tìm kiếm/lọc, nhóm `Built-in` / `Custom`, tạo mới, nhân bản, xoá, reset, preview nét vẽ.
  2. **`Brush Settings` (Brush Style / Dynamics)**:
     - **Live Stroke Preview** (vẽ nét sóng sin trực tiếp bằng vector/preview phản ánh `Size`, `Hardness`, `Spacing`, `Roundness`, `Angle`, `Scatter`, `Size/Opacity/Angle Jitter`, và **`Taper Start` / `Taper End` bóp 2 đầu** ngay khi kéo slider!).
     - Phân nhóm rõ ràng: **Tip Shape** (`Tip`, `Spacing`, `Angle`, `Roundness`, `Follow Direction`), **Taper** (`Start`, `End`, `Tip Size`, `Fade Opacity`), **Shape Dynamics** (`Size Jitter`, `Angle Jitter`, `Roundness Jitter`), **Scattering** (`Scatter`, `Count`), **Color & Transfer** (`Opacity Jitter`, `Hue Jitter`, `FG/BG Jitter`, `Catch Up`).
- **Kiến trúc:**
  - `L2`: thêm i18n `En` + `Vi` cho panel `Brush Settings`, các tiêu đề nhóm và các thông số Taper.
  - `L4` (`ui-kit`): bổ sung `BrushSettingsPanelSpec` / cập nhật `BrushDynamicsUiSpec` thêm trường Taper & nhãn nhóm; thêm flyout/tab `brush_settings` độc lập với `brushes`.
  - `L5` (`ui-iced-kit`): tạo module mới `brush_settings.rs` (≤ ~300 LOC) chứa `brush_stroke_preview` (live sine-wave stroke preview) + giao diện phân nhóm gọn, dùng `CompactScrubber` `Length::Fill` (tách khỏi `studio.rs` đang lớn).
  - `L6` (`ui-iced-painter`): nối 2 icon/flyout `Brushes` và `Brush Settings` trên Sidebar + Menu `Window` (100% Menu parity); nút `Brush Settings` trên Brush Toolbar & Brush Popover mở thẳng bảng `Brush Settings`.
- **DoD:** Kiểm chứng `En` + `Vi`, `Dark` + `Light`, `640×420`; hot-path slider mượt; pass `cargo xtask ci`.

---

## Wave 3 — Vẽ trên Màn Cảm Ứng & Thao Tác 2 Ngón (`L5` `ui-iced-kit` + `L6` `ui-iced-painter`)
- **Mục tiêu:** Hỗ trợ đầy đủ màn hình cảm ứng trong `ImageStage` (`image_stage.rs`) và `ui-iced-painter/src/input.rs` mà không xung đột chuột hay 3 chế độ `CanvasControlScheme`:
  - **1 ngón tay (Single-finger touch)**:
    - Chạm & kéo trên canvas → vẽ nét (kết hợp mượt với Brush Taper 2 đầu & Stabilizer), dùng tool hiện tại (Brush/Eraser/Selection/Move/Shape/Smudge...).
    - Hỗ trợ ngưỡng trễ nhẹ / huỷ nét sạch (`StrokeCancel` / rollback `pre_tiles`) nếu ngón thứ 2 chạm xuống trong `< 80 ms` (chuyển sang cử chỉ 2 ngón mà không để lại chấm mực thừa trên canvas!).
  - **2 ngón tay (Multi-touch gesture)**:
    - **Pinch-to-zoom** (neo đúng tâm giữa 2 ngón tay).
    - **2-finger drag → Pan** canvas mượt (GPU transform hot-path, không `refresh_snapshot()`).
    - **2-finger twist → Rotate** canvas (có ngưỡng góc khởi động ~`8°` để không xoay nhầm khi chỉ muốn zoom/pan).
- **DoD:** Unit tests cho state machine cảm ứng (`TouchGestureTracker`: 1-finger draw, 2nd-finger-cancels-stroke-and-enters-pinch, pinch zoom/pan/rotate math, finger lost cleanup); tương thích cả 3 `CanvasControlScheme`; pass `cargo xtask ci`.
