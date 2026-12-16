# Plan: Nâng cấp Adjustment Levels & Port Curves từ PhotoCraft (`v0.24.6`)

> Active multi-wave plan (`photoncz-painter`). Mỗi Wave kết thúc với `cargo xtask ci` và 1 commit atomic kèm trailer `Based-on: photocraft v0.24.6 (965b4970a0)`.

---

## Wave 1: Core Engine `L2` — Per-Channel Levels/Curves Math, Auto Levels & Commands (`engine-painter`)

**Goal**: Nâng cấp toán học & mô hình dữ liệu Levels/Curves lên chuẩn per-channel (`RGB/R/G/B`), bổ sung Auto Tone/Contrast/Color & Eyedropper, đăng ký lệnh `painter.adjust.curves`, `painter.dialog.curves`, `painter.adjust.auto*` đồng bộ CLI/MCP.

### Scope
- **Levels (`L2` `adjustments.rs`, `adjustment_layer.rs`)**:
  - Thêm `LevelsChannel` (`in_black`, `gamma`, `in_white`, `out_black`, `out_white`) & `LevelsParams` (`master`, `red`, `green`, `blue`; tương thích ngược serde với `black_in`/`gamma`/`white_in`/`black_out`/`white_out`).
  - Port `levels_gamma` (shadow toe `LEVELS_TOE_POWER = 2.2`) & 3-step `levels_q` từ `photocraft/crates/compose/src/adjust/tone.rs`.
- **Curves (`L2` `adjustments.rs`, `adjustment_layer.rs`)**:
  - Thêm `CurvesChannel` (`points: Vec<[f32; 2]>`, `pencil: bool`) & `CurvesParams` (`master`, `red`, `green`, `blue`; tương thích ngược serde với `points`).
  - Port **Natural Cubic Spline** (`build_natural_curve_lut`) & **Pencil piecewise-linear** (`build_pencil_curve_lut`) + `smooth_pencil_curve()`.
  - Built-in Curves presets (`default`, `darker`, `lighter`, `linear_contrast`, `medium_contrast`, `strong_contrast`, `cross_process`, `negative`, `color_negative`).
- **Auto Levels & Eyedropper (`L2` `adjustments.rs`)**:
  - Port `auto_levels_analyze` (`Tone` / `Contrast` / `Color` cắt `0.1%` histogram, bỏ qua pixel trong suốt) từ `photocraft/crates/algo/src/tone/auto_levels.rs`.
  - Hỗ trợ tính Black / Gray / White Eyedropper cho Levels & Curves.
- **Compositor & Commands (`L2` `adjustment_layer.rs`, `filter_handlers.rs`, `commands/filter.rs`, `i18n.rs`)**:
  - Mở rộng `CompiledAdjustment` với `LutRgb(Box<[[u8; 256]; 3]>)` (áp dụng kênh riêng trước → kênh Master sau).
  - Thêm `ActiveFilterOp::Curves`, `painter.adjust.curves`, `painter.dialog.curves`, `painter.adjust.autoTone`, `painter.adjust.autoContrast`, `painter.adjust.autoColor`, mở rộng `painter.adjust.levels` & `painter.layer.updateAdjustment`.

### DoD
- 100% tương thích ngược serde với Adjustment Layers cũ.
- Headless unit tests kiểm tra `levels_gamma` shadow toe, per-channel Levels/Curves LUT composition, Natural Cubic Spline, Pencil mode, Auto Tone/Contrast/Color, và full `Session` commands (preview/commit/cancel/undo).
- `cargo xtask ci` xanh + 1 atomic commit.

---

## Wave 2: Shared Interactive Widgets `L4` (`ui-kit`) + `L5` (`ui-iced-kit`)

**Goal**: Xây dựng bộ widget dùng chung cho cả Modal Dialog và Properties Panel.

### Scope
- **`L4` (`crates/ui-kit/src/tone_graph.rs`)**:
  - Pure view-model & hit-test: `ToneChannel` (`Rgb | Red | Green | Blue`), `LevelsGraphState`, `CurvesGraphState`, `hit_test_levels_handle`, `hit_test_curve_point`, `clamp_levels_handles`, `move_curve_point_key`.
- **`L5` (`crates/ui-iced-kit/src/tone_graph.rs`)**:
  - `LevelsGraph`: vẽ Histogram theo kênh, dải màu Input + 3 tam giác (Black / Gamma / White, báo trạng thái `Alt` clipping), dải Output + 2 tam giác.
  - `CurvesGraph`: lưới 4×4 (hỗ trợ 10×10), Histogram nền, đường chéo, đường cong spline/pencil theo màu kênh, click thêm điểm, kéo điểm, kéo ra ngoài / `Delete` xoá điểm, phím mũi tên tinh chỉnh (`±1` / `Shift ±10`), chế độ Pencil vẽ trực tiếp.

### DoD
- Unit tests thuần trong `ui-kit` cho hit-test, clamp, xóa điểm, và bước phím mũi tên.
- `cargo xtask ci` xanh + 1 atomic commit.

---

## Wave 3: Nâng cấp Levels Dialog (`Ctrl+L`) & Properties Panel (`L6` `ui-iced-painter`)

**Goal**: Chuyển Levels Dialog sang **Pattern C** với Histogram, 5 tay nắm, kênh `RGB/R/G/B`, Auto, 3 Eyedroppers, Alt-drag Clipping Preview, và nhúng `LevelsGraph` vào Properties Panel.

### Scope
- Pattern C Levels Editor Dialog (`dim_backdrop = false`), giữ nguyên hot-path & debounced preview.
- Alt-drag Clipping Preview trên canvas khi kéo Black/White handle.
- Nâng cấp Properties Panel cho `Adjustment Layer: Levels`.
- Đủ 100% i18n `En` + `Vi`, kiểm thử `Dark`/`Light` và `640×420`.

### DoD
- Unit tests UI cho Levels dialog (channel switch, Auto, Eyedropper, Alt-clipping, hot-path, En/Vi).
- `cargo xtask ci` xanh + 1 atomic commit.

---

## Wave 4: Port Curves Dialog (`Ctrl+M`), Presets, On-Image TAT & Properties Panel (`L2` + `L6`)

**Goal**: Hoàn thiện `Image → Adjustments → Curves...` (`Ctrl+M`), Built-in & Custom Presets, On-Image Target Adjustment Tool (TAT), và đồ thị Curves trong Properties Panel.

### Scope
- Menu `Image → Adjustments → Curves...` (`Ctrl+M`) + shortcut `Ctrl+M`.
- Pattern C Curves Editor Dialog (`dim_backdrop = false`): Preset dropdown (Built-in + Save/Delete custom preset vào `painter_history.json`), Channel selector, `CurvesGraph`, `Point/Pencil` + `Smooth`, `Auto`, 3 Eyedroppers, **On-Image TAT** (click-drag trên canvas tạo/kéo điểm theo độ sáng pixel), ô số `Input`/`Output`.
- Tích hợp `CurvesGraph` vào Properties Panel cho `Adjustment Layer: Curves`.
- Đủ 100% i18n `En` + `Vi`, kiểm thử `Dark`/`Light` và `640×420`.
- Archive plan vào `docs/plans/archive/levels-upgrade-and-curves-port.md`.

### DoD
- Unit tests UI & headless cho Curves dialog, Presets CRUD, TAT canvas drag, Properties Panel, En/Vi.
- `cargo xtask ci` xanh + 1 atomic commit.
