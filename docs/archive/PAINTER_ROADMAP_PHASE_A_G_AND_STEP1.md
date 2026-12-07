# Archive — PhotonCZ Painter Porting Roadmap (Giai đoạn A–G, Bước 0 & Bước 1)

> **Trạng thái**: **Hoàn thành & Lưu trữ (`Archived`)** — ngày `2026-12-07`.
> **Bản tham chiếu nguồn (`photocraft`)**: `photocraft v0.24.2` — commit `921d1e60721e083a208eed38a8dc457ba61dcc98`.
> **Kế hoạch hiện hành (Bước 2–5)**: Xem [docs/PAINTER_PLAN.md](../PAINTER_PLAN.md).
> **Đặc tả kỹ thuật hiện hành**: Xem [docs/PAINTER_SPEC_AND_ROADMAP.md](../PAINTER_SPEC_AND_ROADMAP.md).

---

## Tóm tắt các hạng mục đã hoàn tất trước khi lưu trữ

### 1. Giai đoạn A–G (Nền tảng Studio, Paint Engine, Vector/Text, Định dạng Đa lớp & GNOME Wayland)
- **Giai đoạn A — Studio Chrome, Splash, Shortcuts & I/O Nền**: Cửa sổ Studio `maximized`, Splash/Home + Canvas Presets + Recent Documents, Top MenuBar, Options Bar (`32px`), Left ToolRail (`1/2` cột + FG/BG + Quick Mask + Screen Mode), Right Sidebar 2 cột, `TiledSurface` thưa `256×256` RGBA8 CoW, CPU Multi-Layer Compositor (28 `BlendMode`), OpenRaster `.ora` & codec I/O (`AVIF/HEIC/PNG/JPEG/WebP/TIFF/BMP/GIF/ICNS/ICO`).
- **Giai đoạn B — Interactive Paint Engine**: `ActiveStrokeSession`, `DabWalker`, `CoverageBuffer` (`64×64`), sub-pixel `4×4` cho đầu cọ `< 3px`, `Eraser`, `FillBucket`, `Eyedropper`, 1-step Undo/Redo, `InteractiveImageStage` (`L5 ui-iced-kit`).
- **Giai đoạn C — Color Picker, Swatches & Brush Options Sliders**: `painter.colors.set` giữ ổn định `picker_hue_deg`, `24` swatch khởi tạo, Options Bar sliders (`Size`/`Hardness`/`Opacity`/`Flow`), panel Color & Swatches tái sử dụng ở `L4`/`L5`.
- **Giai đoạn D — Selection Mask, Move, Crop & Clipboard**: `SelectionMask` tile 8-bit `256×256` (`rect`, `lasso`, `all`, `invert`, `Replace/Add/Subtract`), `ClipboardBuffer`, `ActiveMoveSession`, `Image Size…` & `Canvas Size…`.
- **Giai đoạn E — Bộ lọc, Điều chỉnh Màu, Histogram & Live Preview**: `Brightness/Contrast`, `Levels`, `Hue/Saturation`, `Desaturate`, `Invert`, `Gaussian Blur`, `Sharpen` (Unsharp Mask), `RgbHistogram256`, `ActiveFilterSession` live preview không ghi Undo rác + commit 1 bước Undo.
- **Giai đoạn F — Vector Shapes, Pen & Text Rasterizer + CLI Auto-Screenshot**: Scanline `Rasterizer` exact area-coverage + boolean `PathOp`, 7 shape tham số, `Pen`, `ttf-parser` + `NotoSans-Regular.ttf` nhúng tĩnh (`0 ms` OS scan) + `LazyFontCatalog`, `photon-cz-cli --attach <addr> screenshot <path.png>`.
- **Giai đoạn G — Định dạng Đa lớp Mở rộng, Direct Selection, Gradient, Brushes & Desktop Polish**:
  - `.psd` v1 import/export đa lớp, `.svg` import/export đa lớp, `.pdf` 1.4 export.
  - `PathSelect` (`A`) chỉnh sửa trực tiếp điểm neo & tay cầm Bézier, `Gradient` (`G`/`Shift+G`), bảng `Brushes` preset.
  - `PainterHistoryStore` (`~/.config/photon-cz/painter_history.json`), rút gọn tên tệp dài giữ `.ext` (`truncate_filename_preserving_ext`), nút đóng `×` trên tab, Wayland `text-scaling-factor`, shared `window_titlebar`, `SettingsScope::Painter` (loại bỏ hoàn toàn `egui`/Viewer settings khỏi Painter).

### 2. Bước 0 — Tách Module Tránh Phình File (Zero Behavior Change)
- `crates/engine-painter/src/lib.rs`: `1.647 → 110` dòng (tách `commands.rs`, `tests.rs`).
- `crates/ui-iced-painter/src/lib.rs`: `2.178 → 725` dòng (tách `gpu_cache.rs`, `input.rs`, `shortcuts.rs`, `studio_handlers.rs`).
- `crates/ui-iced-painter/src/snapshot.rs`: `1.362 → 391` dòng (tách `sidebar_snapshot.rs`, `splash_snapshot.rs`).

### 3. Bước 1 — "Zero Dead Tools" + Quick Mask + Selection Modify + RotateView
- **Retouch Engine (`retouch.rs`, `retouch_handlers.rs`)**: `CloneStamp` (`S`, `Alt+Click` nguồn, `Aligned`, `Sample All`), `SpotHealing` (`J`, `ContentAware`/`ProximityMatch`/`CreateTexture`), `Blur`/`Sharpen`/`Smudge` (`Strength`, `Sample All`, `Finger Painting`), `Dodge`/`Burn` (`O`, `Shadows`/`Midtones`/`Highlights`, `Exposure`, `Protect Tones`, chống cộng dồn trong 1 nét). Tất cả tôn trọng `SelectionMask` và gom 1 bước Undo/Redo.
- **Selection, Quick Mask & View Rotation (`selection_wand.rs`, `selection_modify.rs`, `selection_ops.rs`, `quick_mask.rs`, `selection_extra_handlers.rs`)**: `SelectOp::Intersect`, `QuickSelect` (`W`) & `Magic Wand`, **Quick Mask (`Q`)** với lớp phủ rubylith đỏ 50% + vẽ/tẩy trực tiếp vào `doc.selection`, **Selection Modify** (`Feather`, `Expand`, `Contract`, `Smooth`, `Border` kèm dialog số), và **RotateView (`R`/`Esc`)** xoay khung nhìn không phá hủy pixel trên `InteractiveImageStage` (`L5`).
- **Xác minh**: `cargo xtask ci` xanh hoàn toàn (**104 passed, 0 failed**, 0 warnings, `0% egui` trên `photoncz-painter`).

---

## Mục tiêu chưa hoàn thành từ kế hoạch cũ (chuyển sang `docs/PAINTER_PLAN.md`)
- `LayerMask` không phá hủy & `Clipping Mask` → chuyển sang **Bước 2** trong [PAINTER_PLAN.md](../PAINTER_PLAN.md).
- `AdjustmentLayer` không phá hủy tương thích `.psd` → chuyển sang **Bước 2** trong [PAINTER_PLAN.md](../PAINTER_PLAN.md).
