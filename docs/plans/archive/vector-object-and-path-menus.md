# Plan: Thêm 2 Menu `Object` & `Path` cho Quy trình Xử lý Vector

- **Status:** Active (Pending execution — core vector/node/fill/stroke commands already landed; menu wiring & Boolean/Geometry ops remaining)
- **Completed Prerequisites:** `painter.shape.swapFillStroke`, `painter.shape.convertToPath`, `painter.shape.recolor`, `painter.shape.updateLive`, `painter.path.setNodeMode` (`sharp`/`cusp`/`smooth`/`symmetric`), `painter.path.subdivide`, `painter.path.cutAtNode`, `painter.path.breakSegment`, `painter.path.joinNodes` (`Ctrl+J`), `painter.path.reverse`, `painter.path.strokeWithBrush`, `painter.path.fillToRaster`, Photoshop `Pen` 5-tool flyout & `PathSelect`/`DirectSelect` split.
- **References:**
  - `crates/engine-painter/src/{vector.rs,vector_handlers.rs,path_edit_handlers.rs,shapes.rs,svg.rs,commands/vector.rs,i18n.rs}`.
  - `crates/ui-iced-painter/src/menus.rs` (hiện có: `File | Edit | Image | Layer | Type | Select | Filter | View | Window | Help`).
  - `docs/plans/dynamic-menu-widths.md` (đảm bảo menu `Object`/`Path` không bị bóp width khi dịch `Vi`).

---

## Mục tiêu & Bố cục Menu Bar

Bổ sung 2 top-level menu chuyên biệt cho vector ngay sau `Layer` (theo chuẩn Inkscape / Illustrator kết hợp Photoshop):

> **`File | Edit | Image | Layer | Object | Path | Type | Select | Filter | View | Window | Help`**

Tách bạch rõ trách nhiệm giữa 2 menu:

### 1. Menu `Object` (`Đối tượng`) — Cấp đối tượng & thuộc tính hiển thị
- **Nhóm Transform & Arrange**:
  - `Transform` (submenu: `Free Transform`, `Flip Horizontal`, `Flip Vertical`, `Rotate 90° CW`, `Rotate 90° CCW`, `Reset Transform`)
  - `Arrange` (submenu: `Bring to Front`, `Bring Forward`, `Send Backward`, `Send to Back`)
  - `Align & Distribute` (submenu: `Align Left/Center/Right`, `Align Top/Middle/Bottom`, `Distribute Horizontally/Vertically`)
- **Nhóm Cấu trúc**:
  - `Group` (`Ctrl+G`), `Ungroup` (`Ctrl+Shift+G`)
  - `Lock / Unlock Object`, `Hide / Show Object`
  - `Make / Release Clipping Mask`
- **Nhóm Fill & Stroke (Vector Appearance)**:
  - `Swap Fill & Stroke` (`Shift+X` khi đang ở tool Vector/Shape/Pen)
  - `Toggle Fill`, `Toggle Stroke`
  - `Convert Shape to Editable Path` (chuyển shape cơ bản thành Bezier subpath tự do)
  - `Rasterize Vector Object` (chuyển sang raster layer)

### 2. Menu `Path` (`Đường dẫn`) — Cấp hình học, Boolean & Điểm neo (Anchor)
- **Nhóm Boolean Operations (áp dụng trực tiếp lên các subpath / vector layers đang chọn)**:
  - `Union / Combine` (`painter.path.boolean` `op: "combine"`)
  - `Subtract / Difference` (`op: "subtract"`)
  - `Intersect` (`op: "intersect"`)
  - `Exclude / XOR` (`op: "exclude"`)
- **Nhóm Compound & Winding**:
  - `Combine Subpaths` / `Break Apart` (gộp nhiều vector layer thành 1 compound path hoặc tách từng subpath thành layer riêng)
  - `Reverse Path Direction`
  - `Fill Rule` (submenu: `Non-Zero`, `Even-Odd` — có dấu check trạng thái hiện tại)
- **Nhóm Biến đổi Đường dẫn (Geometry Ops)**:
  - `Stroke to Path` (chuyển viền stroke thành hình đóng bằng polyline/cubic offsetter trong `vector.rs`)
  - `Simplify Path` (giảm điểm neo dư thừa theo ngưỡng sai số)
  - `Offset Path...` (nới rộng / thu hẹp đường dẫn theo bán kính px)
  - `Close / Open Path`
- **Nhóm Điểm neo (Anchor / Node)**:
  - `Subdivide / Add Anchor` (chèn điểm giữa đoạn đang chọn)
  - `Toggle Smooth / Corner Anchor` (đã có `painter.path.toggleSmooth`)
  - `Delete Anchor` (đã có `painter.path.deleteNode`)
  - `Join Endpoints` (nối 2 đầu hở gần nhau)
- **Nhóm Cầu nối Raster / Selection**:
  - `Path to Selection` (đã có `painter.path.toSelection`)
  - `Selection to Path` (trace biên vùng chọn hiện tại thành vector subpath)
  - `Fill Path`, `Stroke Path` (rasterize fill/stroke vào active raster layer)

---

## Kiến trúc & Phases

### Phase 1 — Bố trí 2 Menu `Object` & `Path` + Kết nối các Command Đã Có (`L2` + `L6`)
- **Files:** `crates/engine-painter/src/{commands/vector.rs,vector_handlers.rs,i18n.rs}`, `crates/ui-iced-painter/src/menus.rs`
- **Công việc:**
  - Thêm i18n `En` + `Vi` đầy đủ cho 2 top-level menu `Object` (`Đối tượng`) & `Path` (`Đường dẫn`) và các mục cơ bản.
  - Bổ sung các command còn thiếu (`undoable: true`, `journal: true`, `enabled` predicate chính xác):
    - `painter.path.setFillRule` (`{ "rule": "non_zero" | "even_odd" }`) và `painter.path.toggleClosed`.
    - *(Đã có sẵn: `painter.shape.swapFillStroke`, `painter.shape.convertToPath`, `painter.shape.recolor`, `painter.path.setNodeMode`, `painter.path.subdivide`, `painter.path.cutAtNode`, `painter.path.breakSegment`, `painter.path.joinNodes`, `painter.path.reverse`, `painter.path.strokeWithBrush`, `painter.path.fillToRaster`.)*
  - Dựng 2 `TopMenuSpec` (`"object"` và `"path"`) trong `menus.rs`, gom các lệnh vector/path đang nằm trong `Layer` về đúng 2 menu `Object` và `Path` (tránh lặp menu không cần thiết).
- **DoD:** Unit tests headless trên `Session` cho các command mới + i18n `En`/`Vi` completeness test + `MenuBar` snapshot test; pass `cargo xtask ci`.

### Phase 2 — Vector Boolean & Compound Path Ops (`L2` `engine-painter` + `L6` `menus.rs`)
- **Files:** `crates/engine-painter/src/{vector_ops.rs,commands/vector.rs,i18n.rs}`, `crates/ui-iced-painter/src/menus.rs` (giữ mỗi file ≤ ~300 LOC)
- **Công việc:**
  - Implement lệnh Boolean trực tiếp trên vector layers/subpaths đang chọn: `painter.path.boolean` (`combine` | `subtract` | `intersect` | `exclude`) — gộp vào 1 vector layer kết quả với đầy đủ Undo/Redo và dirty-rect rasterize.
  - Implement `painter.path.breakApart` (tách các subpath ra từng vector layer riêng) và `painter.path.combineLayers` (gộp các vector layer đang chọn thành compound path).
  - Wire toàn bộ vào menu `Path` + CLI/MCP parity.
- **DoD:** Headless tests cho cả 4 phép Boolean, Break Apart, Combine + Undo/Redo; pass `cargo xtask ci`.

### Phase 3 — Geometry Ops Nâng cao & Selection ↔ Path Bridge (`L2` `engine-painter` + `L6` `menus.rs`)
- **Files:** `crates/engine-painter/src/{vector_geom_ops.rs,vector_handlers.rs,commands/vector.rs,i18n.rs}`, `crates/ui-iced-painter/src/menus.rs`
- **Công việc:**
  - Implement `painter.path.strokeToPath` (tái sử dụng stroke offsetter trong `vector.rs` để xuất subpath đóng).
  - Implement `painter.path.simplify` (`{ "tolerance": f32 }`) và `painter.path.offset` (`{ "distance": f32 }`, kèm dialog đơn giản hoặc quick preset).
  - Implement `painter.path.fromSelection` (trace contour từ `doc.selection` sang vector layer) và `painter.path.fill` / `painter.path.stroke` lên raster layer.
  - Đảm bảo kiểm tra trực quan menu `Object` & `Path` trên cả `En` + `Vi`, `Dark` + `Light`, cửa sổ `640×420` (không tràn/cắt chữ).
- **DoD:** Headless tests cho `strokeToPath`, `simplify`, `offset`, `fromSelection`, `fill`/`stroke`; đủ CLI/MCP/Menu parity; pass `cargo xtask ci`.
