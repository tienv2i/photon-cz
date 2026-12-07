# PhotonCZ Painter — Technical Specification & Porting Roadmap

> Tài liệu đặc tả kiến trúc, các phân hệ đã triển khai và lộ trình port tiếp theo cho ứng dụng **`photoncz-painter`** trong workspace `photon-cz`.
> **Bản tham chiếu nguồn (`photocraft`)**: `photocraft v0.24.2` — commit `921d1e60721e083a208eed38a8dc457ba61dcc98` (`Merge pull request #21556`).
> **Quy ước commit**: Mọi commit port/tham chiếu từ `photocraft` ghi kèm `Based-on: photocraft v<ver> (<short-sha>)`.

---

## 1. Kiến trúc & Nguyên tắc Bắt buộc

- **Backend duy nhất**: **`iced + wgpu`** (`crates/ui-iced-painter` `L6` + `crates/ui-iced-kit` `L5`), **0%** phụ thuộc `egui`/`eframe`/`glow`/`wgpu-egui`.
- **Shared Layers First**:
  - `L0` (`engine-core`): `apischema` chuẩn hóa JSON Schema & parameter validation; `Session` giữ Snapshot Undo/Redo, Journal và DebugLog.
  - `L1` (`engine-ui`, `codecs`): `StartupWindowFit::Maximized`, `DesignTokens`, 43 Studio `IconId`, `I18nCatalog`; `codecs` chia sẻ giải mã `AVIF/HEIC/PNG/JPEG/WebP/TIFF/BMP/GIF/ICNS/ICO` & mip-pyramid.
  - `L2` (`engine-painter`): 100% logic nghiệp vụ vẽ, mặt nạ, vùng chọn, layer tree, compositor, OpenRaster `.ora` và command handlers (`0%` GUI).
  - `L3` (`engine`): `Session::painter()` & `Session::painter_desktop()`.
  - `L4` (`ui-kit`): `MenuBarModel`, `SplashSpec`, `ToolRailSpec`, `OptionsBarSpec` (có `Slider`), `LayersPanelSpec`, `ColorPanelSpec`, `SwatchesPanelSpec`, cùng phép chuyển đổi màu `rgb_to_hsv` / `hsv_to_rgb` / hex.
  - `L5` (`ui-iced-kit`): `InteractiveImageStage` + `StageCoordSpace` + `StageOverlay`, `color_picker` (SV Square + Hue Bar + RGB sliders + Swatches grid), `studio` (`themed_menubar`, `themed_options_bar`, `themed_tool_rail`, `themed_right_sidebar`, `splash_workspace_screen`).
  - `L6` (`ui-iced-painter`): Shell mỏng chỉ chiếu `PainterSnapshot`, vá GPU preview theo `dirty_rect` và đẩy thao tác chuột/phím qua `Session::execute_from`.
- **Chính sách Font khởi động (`0 ms` OS scan)**:
  - Lúc khởi động chỉ nạp duy nhất **`Noto Sans`** nhúng tĩnh (`assets/fonts/NotoSans-Regular.ttf`).
  - `LazyFontCatalog` chỉ gọi `fontdb::Database::load_system_fonts()` khi người dùng chọn công cụ `Type` hoặc chạy `painter.fonts.loadSystem`.

---

## 2. Trạng thái Triển khai Hiện tại (Đã hoàn thành & Pass CI)

### Giai đoạn A — Studio Chrome, Splash, Shortcuts & I/O Nền (Bootstrap + Bước 1 + Bước 3)
- Cửa sổ Studio `maximized` mặc định, Splash/Home (Canvas Presets + Recent files + Font policy status), Top MenuBar 9 menu, Options Toolbar (`32px`), Left ToolRail (`1/2` cột + FG/BG Swatches + Quick Mask + Screen Mode), Right Sidebar 2 cột (Icon strip + Flyout + Dock tabs).
- `TiledSurface` thưa **`256×256` RGBA8 (`Arc<Vec<u8>>` Copy-on-Write)**: không cấp phát tile cho vùng trong suốt.
- **CPU Multi-Layer Compositor (`color.rs` + `compose.rs`)**: 28 `BlendMode` (W3C/Photoshop separable & non-separable + `Dissolve` + `PassThrough`), `Raster`, `SolidFill`, `Group` lồng nhau, và `build_document_composite` / `flatten_document_region`.
- **OpenRaster `.ora` & Codec I/O (`io.rs`)**: Đọc/ghi `.ora` đa lớp (`mimetype`, `stack.xml`, `data/*.png`, `mergedimage.png`, `Thumbnails/thumbnail.png`, mapping `svg:*` + `krita:*`) và xuất/nhập ảnh phẳng PNG/JPEG/WebP/BMP/TIFF/AVIF/HEIC/ICNS/ICO.
- **GPU Stage & Interactive Layers (`workspace.rs` + `studio.rs`)**: Hiển thị checkerboard chỉ trên preview GPU, zoom wheel / Fit / 100%, pan chuột giữa / Hand, thêm/xóa/chọn/ẩn-hiện/đổi blend/chỉnh opacity layer.

### Giai đoạn B — Interactive Paint Engine (Ưu tiên 1)
- `TiledSurface::tile_mut()` (`Arc::make_mut` CoW per-tile), `prune_if_empty()`, `write_pixel()`.
- `ActiveStrokeSession`: `DabWalker` theo `spacing`, `CoverageBuffer` (`64×64`) tích lũy Flow/Opacity, sub-pixel `4×4` sampling cho đầu cọ `< 3px`, `Eraser` trừ alpha & thu gọn tile rỗng, `painter.stroke.begin/move` (`undoable: false`) + `painter.stroke.end` (`undoable: true`) **gom 1 nét kéo chuột thành đúng 1 bước Undo/Redo**.
- Iterative Scanline Flood Fill (`FillBucket`, `painter.tool.fill`) & Single-Pixel Composite Sampling (`Eyedropper`, `painter.tool.eyedrop`).
- `InteractiveImageStage` (`L5 ui-iced-kit`) ánh xạ chính xác tọa độ widget sang pixel tài liệu; vá vùng GPU preview theo `last_dirty_rect`.

### Giai đoạn C — Color Picker, Swatches & Brush Options Sliders (Ưu tiên 2)
- `painter.colors.set` (RGB/RGBA/Hex, giữ `picker_hue_deg` ổn định khi kéo qua vùng trắng/đen/xám) và `painter.swatches.add` (`24` swatch khởi tạo).
- Thanh trượt **Size (`1..200px`)**, **Hardness (`0..100%`)**, **Opacity (`1..100%`)**, **Flow (`1..100%`)** ngay trên Options Bar.
- Panel **Color** (SV Square + Hue Rainbow Bar + RGB sliders + FG/BG Swap + Hex) và panel **Swatches** (lưới chip bấm chọn màu + nút lưu FG) tái sử dụng ở `L4`/`L5`.

### Giai đoạn D — Selection Mask, Move, Crop & Clipboard (Ưu tiên 3)
- `SelectionMask` (`selection.rs`): tile 8-bit `256×256`, `rect()`, scanline `polygon()` (Lasso), `select_all()`, `invert()`, `SelectOp::{Replace, Add, Subtract}`, lưu trong `PainterDocument` để đồng bộ Undo/Redo, và `build_outline_rgba8()` render viền chọn qua `StageOverlay` (`L5`).
- Toàn bộ `Brush`, `Eraser` và `FillBucket` đều cắt & nhân độ phủ theo `SelectionMask`.
- `ClipboardBuffer` & `ActiveMoveSession`: `painter.select.{all, deselect, invert, rect, lasso, delete}`, `painter.edit.{copy, cut, paste}`, `painter.layer.{move, moveBegin, moveStep, moveEnd, moveCancel}` (1 bước Undo khi thả chuột) và `painter.doc.crop`.

---

## 3. Danh mục Lệnh & Phím tắt Chữ cái / Tổ hợp

### Lệnh `painter.*` (đều chạy qua `photon-cz-cli --profile painter`)
- Document: `painter.doc.new`, `painter.doc.open`, `painter.doc.export`, `painter.doc.composite`, `painter.doc.crop`, `painter.doc.close`, `painter.doc.openSplash`
- Layer: `painter.layer.{add, select, setVisibility, setOpacity, setBlend, delete, move, moveBegin, moveStep, moveEnd, moveCancel}`
- Paint & Tool: `painter.tool.{select, toggleTwoColumn, fill, eyedrop}`, `painter.brush.set`, `painter.stroke.{begin, move, end, cancel, apply}`
- Selection & Clipboard: `painter.select.{all, deselect, invert, rect, lasso, delete}`, `painter.edit.{copy, cut, paste}`
- Color & View: `painter.colors.{swap, reset, set}`, `painter.swatches.add`, `painter.view.{zoomStep, zoomSet, zoomReset, pan, toggleQuickMask, cycleScreenMode, toggleSidebar, selectSidebarTab, toggleSidebarFlyout}`, `painter.fonts.loadSystem`

### Phím tắt Shell (`ui-iced-painter`)
- `Ctrl+Z` / `Ctrl+Y` (`Ctrl+Shift+Z`): Undo / Redo
- `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S`: New / Open / Save / Export
- `Ctrl+A` / `Ctrl+D` / `Ctrl+Shift+I` / `Del`: Select All / Deselect / Invert / Clear Selection
- `Ctrl+C` / `Ctrl+X` / `Ctrl+V`: Copy / Cut / Paste
- `Ctrl++` / `Ctrl+-` / `Ctrl+0` / `Ctrl+1`: Zoom In / Out / Fit / 100%
- `Enter` / `Esc`: Áp dụng Crop hoặc Hủy thao tác đang kéo (`stroke` / `move` / `marquee` / `crop`)
- `[` / `]`, `X`, `D`: Đổi nhanh cỡ cọ ±4px, Swap FG/BG, Reset B/W
- Tool hotkeys: `V` Move, `M` Marquee, `L` Lasso, `C` Crop, `B` Brush, `E` Eraser, `G` Fill Bucket, `I` Eyedropper, `H` Hand, `Z` Zoom

---

## 4. Kế hoạch Port Tiếp theo (Next Milestones)

### Ưu tiên 4 — Bộ lọc & Điều chỉnh Màu (`photocraft/crates/algo` → `L2 engine-painter`)
- Port theo từng module độc lập thuần CPU trên tile/selection:
  1. Adjustments: **Brightness / Contrast**, **Levels**, **Hue / Saturation**, **Desaturate / Invert**.
  2. Filters: **Gaussian Blur**, **Unsharp Mask / Sharpen**, **Histogram** (`painter.panel.histogram` đọc dữ liệu thực).
- Dựng modal điều chỉnh từ `DialogFieldSpec` (`L1 engine-ui`) với **Live Preview** trên `PainterDocument` + `Cancel` khôi phục tile cũ.

### Ưu tiên 5 — Vector Shapes & Text Rasterizer (`photocraft/crates/vector`, `photocraft/crates/text`)
- Port rasterizer quét path (`Shape` tool, `Pen` tool, boolean vector ops) vào `LayerKind::Vector`.
- Kích hoạt công cụ **`Type`** kết hợp `LazyFontCatalog` (chỉ nạp font hệ thống khi dùng `Type` lần đầu) để layout & rasterize chữ trực tiếp xuống layer `LayerKind::Text`.

### Ưu tiên 6 — Định dạng Đa lớp Mở rộng (`.psd`, `.svg`, `PDF`)
- Mở rộng `io.rs` hỗ trợ import/export `.psd` và `.svg` sau khi các nhánh Layer/Adjustment/Vector/Text ổn định để tránh sửa parser nhiều lần.
