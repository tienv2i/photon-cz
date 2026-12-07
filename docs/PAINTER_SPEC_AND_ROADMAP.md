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
  - `L3` (`engine`): `Session::painter()` & `Session::painter_desktop()` (tự nạp `settings.json` và `painter_history.json`).
  - `L4` (`ui-kit`): `MenuBarModel`, `SplashSpec`, `ToolRailSpec`, `OptionsBarSpec` (có `Slider`), `LayersPanelSpec`, `ColorPanelSpec`, `SwatchesPanelSpec`, `WindowChromeConfig` / Wayland font scale (`desktop.rs`), `truncate_filename_preserving_ext` / `truncate_path_middle`, cùng phép chuyển đổi màu `rgb_to_hsv` / `hsv_to_rgb` / hex.
  - `L5` (`ui-iced-kit`): `InteractiveImageStage` + `StageCoordSpace` + `StageOverlay`, `titlebar` (`window_titlebar` + 8-direction resize cho GNOME Wayland), `app_window_icon`, `color_picker` (SV Square + Hue Bar + RGB sliders + Swatches grid), `studio` (`themed_menubar`, `themed_options_bar`, `themed_tool_rail`, `themed_right_sidebar`, `splash_workspace_screen`).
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

- **Giai đoạn D — Selection Mask, Move, Crop & Clipboard (Ưu tiên 3)**
  - `SelectionMask` (`selection.rs`): tile 8-bit `256×256`, `rect()`, scanline `polygon()` (Lasso), `select_all()`, `invert()`, `SelectOp::{Replace, Add, Subtract}`, lưu trong `PainterDocument` để đồng bộ Undo/Redo, và `build_outline_rgba8()` render viền chọn qua `StageOverlay` (`L5`).
  - Toàn bộ `Brush`, `Eraser` và `FillBucket` đều cắt & nhân độ phủ theo `SelectionMask`.
  - `ClipboardBuffer` & `ActiveMoveSession`: `painter.select.{all, deselect, invert, rect, lasso, delete}`, `painter.edit.{copy, cut, paste}`, `painter.layer.{move, moveBegin, moveStep, moveEnd, moveCancel}` (1 bước Undo khi thả chuột), `painter.doc.resize` (`Image Size…`) và `painter.doc.canvasSize` (`Canvas Size…`).

### Giai đoạn E — Bộ lọc, Điều chỉnh Màu, Histogram & Live Preview (Ưu tiên 4)
- **Color Adjustments (`adjustments.rs`)**: `Brightness / Contrast`, `Levels` (`black_in`, `gamma`, `white_in`), `Hue / Saturation`, `Desaturate`, `Invert` chạy thuần CPU trên `TiledSurface`, tôn trọng `SelectionMask` và giữ nguyên alpha.
- **Filters & Histogram (`filters.rs`)**: `Gaussian Blur` (kernel hiệu chuẩn phương sai + tách hai pass premultiplied), `Sharpen` (Unsharp Mask), và `RgbHistogram256` (`painter.panel.histogram` + biểu đồ cột 32-bar vector trong flyout `Histogram`).
- **Live Preview Session & Single Undo (`filter_handlers.rs`)**: `ActiveFilterSession` giữ `base_surface`; `painter.filter.preview` cập nhật trực tiếp không ghi Undo, bật/tắt công tắc `Live Preview` hoặc `Cancel` khôi phục sạch `base_surface`, còn `OK` khôi phục `base_surface` trước khi gọi `painter.filter.applyCommit` để `Ctrl+Z` hoàn tác trọn vẹn 1 bước.

### Giai đoạn F — Vector Shapes, Pen & Text Rasterizer + CLI Auto-Screenshot (Ưu tiên 5)
- **Vector Rasterizer & Parametric Shapes (`vector.rs`, `shapes.rs`)**: Port scanline `Rasterizer` exact area-coverage (`FillRule::{NonZero, EvenOdd}` + boolean `PathOp::{Combine, Subtract, Intersect, Exclude}`), làm phẳng Bézier (`flatten_cubic`), mở rộng stroke polygon cùng chiều kim đồng hồ (`ensure_cw` tránh khử winding tại góc nối), và 7 shape tham số (`Rectangle`, `RoundedRect`, `Ellipse`, `Polygon`, `Star`, `Triangle`, `Line`) + `Pen` tool (`ActivePenSession`) vào `LayerKind::Vector(VectorLayerData)`.
- **Text Engine & Glyph Rasterizer (`text.rs`)**: Dùng `ttf-parser` + `NotoSans-Regular.ttf` nhúng tĩnh (`0 ms` quét OS khi khởi động) và nạp lười font hệ thống qua `LazyFontCatalog` khi chọn công cụ `Type`, trích outline từng glyph (`OutlineBuilder`) qua `Rasterizer` xuống `LayerKind::Text(TextLayerData)` (`TextAlign::{Left, Center, Right}`).
- **Integrations**: Hỗ trợ compose, `Move`, `Crop`/`Resize`, xuất `.ora`, chuyển path thành vùng chọn (`painter.path.toSelection`), `Rasterize Layer` (`painter.layer.rasterize`), modal `Add Text Layer...` (`pick_list` cho danh sách font dài), và tự động chụp framebuffer GUI qua CLI (`photon-cz-cli --attach <addr> screenshot <path.png>` thông qua `ui.debug.screenshot` + `ui-iced-kit::capture_window_screenshot_task`).

### Giai đoạn G — Định dạng Đa lớp Mở rộng (`.psd`, `.svg`, `PDF`), Direct Selection, Gradient & Brushes (Ưu tiên 6)
- **Adobe Photoshop `.psd` (`psd.rs`)**: Import/export `.psd` v1 đa lớp bảo toàn `Group` (`lsct`), 28 `BlendMode`, opacity, visibility, `locked` (`lspf`), Unicode layer name (`luni`), DPI (`1005`), PackBits RLE & ZIP decode/encode và merged composite.
- **Scalable Vector Graphics `.svg` (`svg.rs`)**: Import/export `.svg` đa lớp bảo toàn ngữ nghĩa `Vector` (cubic Bézier `M/L/C/Z` + `fill-rule` + `stroke`), `Text` (`<text>/<tspan>`), `SolidFill`, `Raster` (PNG data-URI nhúng) và `Group` lồng nhau + CSS `mix-blend-mode`.
- **PDF 1.4 Export (`pdf.rs`)**: Xuất `.pdf` theo DPI tài liệu với FlateDecode RGB + alpha `/SMask` khi có vùng trong suốt.
- **Direct Selection (`PathSelect` `A`, `path_edit_handlers.rs`)**: Hit-test & kéo chỉnh sửa trực tiếp điểm neo + tay cầm Bézier (`in_ctrl`/`out_ctrl`) kèm overlay trên `InteractiveImageStage`, chuyển đổi corner/smooth (`painter.path.toggleSmooth`), xóa điểm neo (`painter.path.deleteNode` / `Del`) và gom 1 bước Undo/Redo.
- **Gradient Tool (`Gradient` `G` / `Shift+G`, `gradient.rs`)**: 5 kiểu tô (`Linear`, `Radial`, `Angle`, `Reflected`, `Diamond`), 3 preset (`FG→BG`, `FG→Clear`, `B→W`), `Reverse`, `Opacity`, preview đường vector trên stage và cắt theo `SelectionMask`.
- **Brushes Preset Panel (`Brushes`)**: 10 đầu cọ dựng sẵn + lưu/xóa preset người dùng (`painter.brushes.{select, add, delete}`) với `BrushesPanelSpec` (`L4`/`L5`).
- **Persistent Open History, Long Filename Elision & GNOME Wayland Polish**:
  - `PainterHistoryStore` (`doc.rs`) lưu atomic `recent_files` (tối đa `12` mục, chuẩn hoá đường dẫn & chống mở trùng tab), `recent_presets` và `user_presets` tại `$XDG_CONFIG_HOME/photon-cz/painter_history.json` (`PHOTON_CZ_PAINTER_HISTORY`), đồng bộ 2 chiều giữa Home **Recent Documents** (tự cuộn khi > 6 mục) và menu **File → Open Recent**.
  - Tên tệp dài ở **File → Open Recent**, **Window → Open Documents**, Home **Recent Documents** và **Document Tab Bar** được rút gọn qua `truncate_filename_preserving_ext` giữ nguyên đuôi `.ext` (kèm tooltip đầy đủ), đảm bảo nút đóng `×` trên mọi tab luôn hiển thị rõ ràng.
  - Hỗ trợ thuần Wayland trên GNOME với system `text-scaling-factor`, shared `window_titlebar` (đọc `button-layout`, 8 cạnh resize), icon ứng dụng riêng (`assets/icons/photoncz-painter.{svg,png}`) và tab **Settings → Debug** để kiểm thử IME.

### Giai đoạn H — Tách Module (Bước 0) & "Zero Dead Tools" (Bước 1)
- **Tách Module (`Bước 0`, zero behavior change)**:
  - `engine-painter/src/lib.rs` tách gọn còn ~110 dòng (`commands.rs`, `tests.rs`).
  - `ui-iced-painter/src/lib.rs` tách thành `gpu_cache.rs`, `input.rs`, `shortcuts.rs`, `studio_handlers.rs`; `snapshot.rs` tách thêm `sidebar_snapshot.rs`, `splash_snapshot.rs`.
- **Retouch Engine (`retouch.rs`, `retouch_handlers.rs`)**:
  - **`CloneStamp` (`S`)**: `Alt+Click` đặt nguồn sao chép (hiển thị crosshair reticle trên `InteractiveImageStage`), `Aligned` / non-aligned, `Sample All`.
  - **`SpotHealing` (`J`)**: chế độ `ContentAware` / `ProximityMatch` / `CreateTexture`, `Sample All`.
  - **`Blur` / `Sharpen` / `Smudge` Brush**: `Strength`, `Sample All`, `Finger Painting` (tính toán premultiplied alpha).
  - **`Dodge` / `Burn` (`O`)**: chọn dải `Shadows` / `Midtones` / `Highlights`, `Exposure`, `Protect Tones` (Rec.601 luma), giới hạn chống cộng dồn trong cùng 1 nét.
  - Toàn bộ công cụ retouch hỗ trợ cắt theo `SelectionMask` và gom **1 bước Undo/Redo** qua `pre_tiles` copy-on-write.
- **Selection Nâng cao, Quick Mask & RotateView (`selection_wand.rs`, `selection_modify.rs`, `selection_ops.rs`, `quick_mask.rs`, `selection_extra_handlers.rs`)**:
  - **`QuickSelect` (`W`) & `Magic Wand`**: chọn theo `tolerance` / `contiguous` / `anti_alias` / `sample_all_layers`, bổ sung đầy đủ `SelectOp::{Replace, Add, Subtract, Intersect}`.
  - **Quick Mask (`Q`)**: chế độ chỉnh sửa vùng chọn bằng `Brush`/`Eraser` trực tiếp vào `doc.selection` kèm lớp phủ đỏ rubylith 50% (`quick_mask_overlay_rgba8`) và 1 bước Undo/Redo.
  - **Selection Modify**: `Feather`, `Expand`, `Contract`, `Smooth`, `Border` (kèm các hộp thoại số `Select → Modify → …`).
  - **Non-Destructive `RotateView` (`R`)**: xoay góc nhìn canvas trên `InteractiveImageStage` (`UvMap` xoay cả HD tiles & overlays), đặt lại `0°` bằng `Esc` hoặc `View → Reset View Rotation`.

---

## 3. Danh mục Lệnh & Phím tắt Chữ cái / Tổ hợp

### Lệnh `painter.*` (đều chạy qua `photon-cz-cli --profile painter`)
- Document: `painter.doc.{new, newFromClipboard, open, export, composite, crop, resize, canvasSize, setColorMode, select, close, closeOthers, closeRight, closeSaved, closeAll, removeRecent, clearRecent, openSplash}`, `painter.newDocDialog.{open, close, reset, selectCategory, selectPreset, update, savePreset, deletePreset, confirm}`
- Layer: `painter.layer.{add, select, setVisibility, setOpacity, setBlend, delete, move, moveBegin, moveStep, moveEnd, moveCancel, rasterize}`
- Adjustments & Filters: `painter.dialog.{brightnessContrast, levels, hueSaturation, gaussianBlur, sharpen, imageSize, canvasSize, type, about}`, `painter.adjust.{brightnessContrast, levels, hueSaturation, desaturate, invert}`, `painter.filter.{gaussianBlur, sharpen, preview, cancel, commit, applyCommit}`, `painter.panel.histogram`
- Vector, Pen & Type: `painter.shape.{set, create}`, `painter.pen.{begin, addPoint, close, cancel}`, `painter.path.{toSelection, selectNode, moveNodeBegin, moveNodeStep, moveNodeEnd, commitNodeEdit, moveNodeCancel, deleteNode, toggleSmooth}`, `painter.text.{setStyle, create}`
- Paint, Retouch, Gradient & Brushes: `painter.tool.{select, toggleTwoColumn, fill, eyedrop, gradient}`, `painter.brush.set`, `painter.brushes.{select, add, delete, reset}`, `painter.gradient.set`, `painter.stroke.{begin, move, end, cancel, apply}`, `painter.retouch.{set_source, options.set, begin, move, end, cancel}`
- Selection, Quick Mask & Clipboard: `painter.select.{all, deselect, invert, rect, lasso, delete, magic_wand, quick, options.set, quick_mask.toggle}`, `painter.select.modify.{feather, expand, contract, smooth, border}`, `painter.dialog.select.{feather, expand, contract, smooth, border}`, `painter.edit.{copy, cut, paste}`
- Color, View & Debug: `painter.colors.{swap, reset, set}`, `painter.swatches.add`, `painter.view.{zoomStep, zoomSet, zoomReset, pan, rotate, rotate.reset, toggleQuickMask, cycleScreenMode, toggleSidebar, selectSidebarTab, toggleSidebarFlyout}`, `painter.fonts.loadSystem`, `ui.debug.screenshot` (`photon-cz-cli --attach <addr> screenshot <path.png>`)

### Phím tắt Shell (`ui-iced-painter`)
- `Ctrl+Z` / `Ctrl+Y` (`Ctrl+Shift+Z`): Undo / Redo
- `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` / `Ctrl+W` / `Ctrl+Alt+W`: New / Open / Save / Export / Close Tab / Close All
- `Ctrl+Shift+N` / `Ctrl+K` / `F7`: New Layer / Settings / Toggle Right Sidebar
- `Ctrl+A` / `Ctrl+D` / `Ctrl+Shift+I` / `Del`: Select All / Deselect / Invert / Clear Selection (hoặc xóa Path Anchor)
- `Ctrl+C` / `Ctrl+X` / `Ctrl+V`: Copy / Cut / Paste
- `Ctrl+L` / `Ctrl+U` / `Ctrl+Shift+U` / `Ctrl+I` / `Ctrl+Alt+I` / `Ctrl+Alt+C`: Levels / Hue-Saturation / Desaturate / Invert / Image Size / Canvas Size
- `Ctrl++` / `Ctrl+-` / `Ctrl+0` / `Ctrl+1`: Zoom In / Out / Fit / 100%
- `Enter` / `Esc`: Áp dụng Crop / Pen hoặc Hủy thao tác đang kéo (`stroke` / `retouch` / `move` / `path_node` / `marquee` / `quick_select` / `crop` / `pen`) / Reset góc xoay khi dùng `RotateView`
- `[` / `]`, `X`, `D`, `Q`, `F`: Đổi nhanh cỡ cọ ±4px, Swap FG/BG, Reset B/W, bật/tắt Quick Mask, đổi Screen Mode
- Tool hotkeys (100% ToolRail): `V` Move, `M` Marquee, `L` Lasso, `W` Quick Select / Magic Wand, `C` Crop, `J` Spot Healing, `B` Brush, `S` Clone Stamp (`Alt+Click` lấy nguồn), `E` Eraser, `G` Fill Bucket (`Shift+G` Gradient), `O` Dodge / Burn, `I` Eyedropper, `P` Pen, `T` Type, `A` Path Select, `U` Shape, `H` Hand, `R` Rotate View, `Z` Zoom

---

## 4. Kế hoạch Port Tiếp theo & Lưu trữ Lộ trình

- **Kế hoạch cũ đã hoàn thành & lưu trữ (Giai đoạn A–G, Bước 0 & Bước 1)**: [docs/archive/PAINTER_ROADMAP_PHASE_A_G_AND_STEP1.md](archive/PAINTER_ROADMAP_PHASE_A_G_AND_STEP1.md).
- **Kế hoạch triển khai hiện hành (Bước 2 → Bước 5)**: xem chi tiết tại **[docs/PAINTER_PLAN.md](PAINTER_PLAN.md)**:
  - **Bước 2**: `LayerMask`, `Clipping Mask`, `AdjustmentLayer` (tương thích `.psd`) và `Layer Effects` cơ bản.
  - **Bước 3**: `Free Transform` (`Ctrl+T`), quản lý Layer đầy đủ (kéo thả, `Duplicate`/`Merge`/`Flatten`/`Lock`) và biến các tab Sidebar (`History`, `Channels`, `Paths`, `Navigator`, `Rulers/Guides + Snap`) thành tương tác thật.
  - **Bước 4**: Nâng cấp Brush Engine (Stabilizer, Dynamics, Brush Cursor Preview, Symmetry Painting) và Inline Text Editing có IME trực tiếp trên canvas.
  - **Bước 5**: Tối ưu hiệu năng ảnh `4K–16K` (dirty-tile GPU compositing, undo memory spill), 16-bit/32f, ICC & RAW import.
