# Plan: Hard-Locked Background Layer, Background Color Picker, Clone Background & `photon-painter` Layers Footer

- **Status:** Active (Pending execution)
- **References:**
  - `../photon-painter`: `crates/ui-components/src/sidebar.rs` (`render_background_layer_row_and_popup`, `render_layers_bottom_bar`), `crates/ui-components/src/chrome.rs` (`background_layer_row`), `crates/core/src/lib.rs` (`SetDocumentBackground`, `CloneBackgroundToLayer`).
  - `photon-cz`: `crates/engine-painter/src/{doc.rs,compose.rs,commands/layer.rs,layer_ops.rs,handlers.rs,i18n.rs}`, `crates/ui-kit/src/studio.rs` (`LayersPanelSpec`), `crates/ui-iced-kit/src/{layers_panel.rs,studio.rs}`, `crates/ui-iced-painter/src/{sidebar_snapshot.rs,studio_handlers.rs,components/workspace.rs,menus.rs}`.

---

## Mục tiêu & Hành vi cốt lõi

1. **Hard-Locked Background Layer (lớp nền cố định đáy stack)**:
   - Mỗi `PainterDocument` có thuộc tính `background_rgba: [u8; 4]` (khởi tạo từ `New Document`: Transparent `[0,0,0,0]`, White `[255,255,255,255]`, Black `[0,0,0,255]`, hoặc màu tùy chọn).
   - Lớp Background **không phải là raster layer thường**: luôn nằm cố định dưới cùng của stack, **khoá cứng hoàn toàn** (không vẽ đè trực tiếp, không xoá, không kéo lên trên layer khác, không đổi tên).
   - Compositor (`compose.rs`) luôn dựng nền `background_rgba` trước rồi composite toàn bộ user layers lên trên (khi `a == 0`, hiển thị checkerboard trong suốt).
2. **Chọn màu Background trực tiếp từ dòng Background (Popover)**:
   - Dòng **Background** cố định ngay dưới danh sách layer cuộn và ngay trên thanh công cụ đáy của `LayersPanel` (`32 px`, icon khoá `IconId::Lock`, ô swatch màu / checkerboard, nhãn `Background` / `Nền`, tag màu `Transparent` / `White` / `Black` / `#RRGGBB`).
   - Click chuột trái vào dòng Background mở **Background Color Popover** (dùng chung quy tắc Smart Scroll / Viewport Clamp / `En`+`Vi` / `Dark`+`Light`):
     - Preset nhanh: `Transparent`, `White`, `Black`, `Use Foreground Color`.
     - Chọn màu tuỳ chỉnh: SV/Hue mini picker + ô nhập `#RRGGBB` (cập nhật live, tách hot-path theo quy tắc Performance §5).
     - Hành động: **`Clone Background to Layer`**.
   - Click chuột phải vào dòng Background mở context menu nền (`New Layer`, `Clone Background to Layer`, `Merge Visible`, `Flatten Image`).
3. **Clone Background Layer (`painter.doc.cloneBackgroundToLayer`)**:
   - Tạo một **raster layer chỉnh sửa được** mới (`"Background Layer"`, tự đánh số `"Background Layer 2"`, ...) phủ đầy `background_rgba` hiện tại, đặt làm active layer, **giữ nguyên** `doc.background_rgba` khoá cứng phía dưới, hỗ trợ đầy đủ Undo/Redo và Menu/CLI/MCP parity.
4. **Sắp xếp lại thanh công cụ đáy Layers Panel giống `photon-painter`**:
   - Thay thứ tự hiện tại (`[fx] [Mask] [Clip] [Adj] [Group] [New Layer] ... [Trash]`) sang thứ tự ưu tiên thao tác của `photon-painter`:
     - **`[+ New Layer] [▾ Add Layer Kind] [New Group] [Add Mask] | [Clipping Mask] [fx] ... [Trash]`**
     - Menu `[▾]` cho phép tạo nhanh: `Paint Layer`, `Vector/Shape Layer`, `Group`, `Adjustment Layer` (`Brightness/Contrast`, `Levels`, `Hue/Saturation`), `Layer Mask`, `Clone Background to Layer`.
     - Giữ 100% tính năng hiện có, nút `Ghost` `24×24 px`, tooltip đầy đủ `En`+`Vi`, `Trash` luôn ở mép phải và tự disable khi chỉ còn 1 layer cuối cùng hoặc không thể xoá.

---

## Kiến trúc & Phases

### Phase 1 — Engine Document Background & Commands (`L2` `engine-painter` + `L3` `engine`)
- **Files:** `crates/engine-painter/src/{doc.rs,compose.rs,commands/layer.rs,layer_ops.rs,i18n.rs,tests.rs}`
- **Công việc:**
  - Chuẩn hoá `PainterDocument::background_rgba: [u8; 4]` (đồng bộ với `New Document` và `psd`/export/flatten).
  - Cập nhật `compose.rs` để khởi tạo backdrop từ `doc.background_rgba` (tôn trọng tile-bounded dirty-rect, không cấp phát thừa $O(W \times H)$).
  - Thêm 2 command chuẩn (`undoable: true`, `journal: true`, `params_schema` đầy đủ):
    - `painter.doc.setBackground` (`{ "rgba": [r, g, b, a] }`)
    - `painter.doc.cloneBackgroundToLayer` (`{}`) — tạo raster layer mới phủ `background_rgba`, tự đánh số `"Background Layer [N]"`, giữ nguyên `background_rgba`.
  - Bổ sung i18n `En` + `Vi` đầy đủ cho nhãn dòng Background, preset màu, hex input, tooltip nút đáy, và menu `Layer` / `Document`.
- **DoD:** Unit tests headless trên `Session` cho `setBackground`, `cloneBackgroundToLayer` (bao gồm auto-numbering + Undo/Redo), composite với nền trong suốt/đặc; pass `cargo xtask ci`.

### Phase 2 — View-Model & Shared `iced` Widgets (`L4` `ui-kit` + `L5` `ui-iced-kit`)
- **Files:** `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/{layers_panel.rs,studio.rs,lib.rs}`
- **Công việc:**
  - Mở rộng `LayersPanelSpec` (`L4`): thêm `background_rgba: [u8; 4]`, `background_label`, `background_tag`, `bg_popup_labels` (đã `tr()`), `add_kind_tooltip`, v.v.
  - Render dòng **Background** cố định (có `IconId::Lock`, swatch màu / checkerboard, tag màu) ngay dưới `scrollable(rows_col)` và trên `layers_footer`.
  - Xây dựng **Background Color Popover** (dùng chung primitive popover clamp viewport, không scrollbar thừa, đóng khi click ngoài/`Esc`, giữ mở khi kéo màu hoặc gõ `#RRGGBB`).
  - Sắp xếp lại `layers_footer` theo thứ tự `photon-painter`: `[+ New Layer] [▾ Kind Popover] [New Group] [Add Mask] | [Clip] [fx] ... [Trash]`.
- **DoD:** Unit tests kiểm tra view-model & clamp popover; tuân thủ `docs/UI_GUIDELINES.md` §1.5 & §2.5; pass `cargo xtask ci`.

### Phase 3 — Tích hợp `ui-iced-painter` & Menu/CLI/MCP Parity (`L6` `ui-iced-painter`)
- **Files:** `crates/ui-iced-painter/src/{sidebar_snapshot.rs,studio_handlers.rs,menus.rs,components/workspace.rs,lib.rs}`
- **Công việc:**
  - Project `background_rgba` và chuỗi i18n vào `LayersPanelSpec`.
  - Wire sự kiện mở/đóng Background Popover, chọn preset/màu tuỳ chỉnh (`SetDocumentBackground`), `CloneBackgroundToLayer`, và menu `[▾ Add Layer Kind]`.
  - Đưa `Clone Background to Layer` và `Background Color...` vào Top Menu Bar (`Layer`) để đảm bảo 100% Menu parity.
  - Đảm bảo kéo màu trong Background Popover tách hot-path (không rebuild toàn bộ menu/thumbnails trên từng frame kéo).
- **DoD:** Kiểm tra trực quan cả `En` + `Vi`, `Dark` + `Light`, cửa sổ `640×420`; pass `cargo xtask ci`.
