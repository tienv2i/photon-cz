# Plan: Vector Layer Container (Group-like Vector Layer, Krita-aligned)

> **Status:** Active — Ready for execution  
> **Scope:** `L2` (`engine-painter`), `L4` (`ui-kit`), `L5` (`ui-iced-kit`), `L6` (`ui-iced-painter`)

---

## 1. Quy tắc thiết kế đã chốt

1. **Vector Layer = Group-like Container**:
   - Biểu diễn bằng `LayerKind::Group { children: Vec<LayerNode>, pass_through: bool, #[serde(default)] vector_layer: bool }` (kèm helper `is_vector_container()`), tận dụng toàn bộ hạ tầng Group sẵn có (visibility, lock, opacity, blend, mask, effects, z-order, expand/collapse, multi-select, Move/Transform).
   - Chứa các child hợp lệ thuộc hệ vector: `LayerKind::Vector`, `LayerKind::Text`, `LayerKind::Blend`, hoặc sub-VectorGroup. Chặn kéo thả Raster / Adjustment / SolidFill / GradientFill / Group thường vào trong Vector Layer.
2. **Auto-routing cho công cụ Vector (`Shape`, `Pen`, `CurvaturePen`, `VectorBrush`)**:
   - Đang ở **Raster / Adjustment / Group thường / trống** → tự tạo **1 Vector Layer mới** (mặc định `expanded: false`) ngay phía trên, đặt object mới vào trong.
   - Đang ở **Vector Layer** (không bị lock) → thêm trực tiếp object mới làm child trên cùng trong chính Vector Layer đó.
   - Đang ở **object con bên trong Vector Layer** → thêm object mới làm sibling ngay phía trên object đang chọn trong **cùng Vector Layer cha** (trừ khi đang dùng `PathOp` Combine/Subtract/Intersect/Exclude hoặc công cụ sửa node/width thì tác động trực tiếp lên object đó).
   - Đang ở **Vector Layer bị lock** → từ chối chỉnh sửa (trả lỗi rõ ràng, không tạo layer ngoài ý muốn).
3. **`Text` (`Type` tool) thống nhất theo quy tắc Vector Layer**:
   - Đang ở **Vector Layer** (hoặc object con bên trong nó, không bị lock) → tạo mới `LayerKind::Text` object **trực tiếp bên trong chính Vector Layer đang active**, không tạo layer mới bên ngoài.
   - Đang ở **Raster / ngoài Vector Layer** → tự tạo **1 Vector Layer mới** chứa `LayerKind::Text` object đó (giống hệt `Shape` / `Pen` / `VectorBrush`).
4. **Không cho vẽ Raster lên Vector Layer**:
   - Khi đang active ở Vector Layer hoặc object con của nó mà dùng công cụ Raster (`Brush`, `Eraser`, `FillBucket`, `CloneStamp`, `SpotHealing`, `Blur`, `Dodge`) → chặn thao tác và báo thông báo nhẹ (không tự tạo Raster Layer mới; vẫn cho vẽ bình thường khi đang edit Layer Mask).
5. **`VectorBrush` gom nét + có nút tách**:
   - Trong cùng 1 Vector Layer, `VectorBrush` mặc định gom các nét vẽ cùng kiểu vào chung 1 object `Brush Strokes` (khi `add_to_active` bật và object đang active/trên cùng là `VectorBrush` cùng thuộc tính).
   - Tái sử dụng & nâng cấp lệnh sẵn có **`painter.path.breakApart`** (gắn nút **`Split Strokes / Break Apart`** trên Options Toolbar của `VectorBrush` / `PathSelect` / `DirectSelect`) để tách từng subpath/nét thành từng object con riêng biệt ngay trong cùng Vector Layer.

---

## 2. Phases & Definition of Done

### Phase 1 — Engine Container Model & Auto-routing (`L2` `engine-painter`)
- Thêm `#[serde(default)] pub vector_layer: bool` vào `LayerKind::Group` trong `crates/engine-painter/src/doc.rs` (tương thích ngược serde 100%).
- Cập nhật `painter.layer.addVector` (`handle_layer_add_vector`) tạo 1 `LayerKind::Group { children: Vec::new(), pass_through: false, vector_layer: true }` (mặc định `expanded: false`).
- Xây helper dùng chung `resolve_vector_insert_target(doc)` trong `doc.rs`:
  - Trả về `(vector_layer_id, insert_index)` nếu active là Vector Layer hoặc child bên trong Vector Layer; trả `None` nếu ngoài Vector Layer; trả `Err` nếu Vector Layer đang bị lock.
- Chặn reparent/drop các layer không phải vector (`Raster`, `Adjustment`, `SolidFill`, `GradientFill`, `Group` thường) vào bên trong Vector Layer trong `layer_ops_handlers.rs` (cho phép `Vector`, `Text`, `Blend`, sub-VectorGroup).
- Cập nhật `handle_shape_create`, `handle_pen_close` / `handle_pen_finish_open`, `handle_text_create` (`vector_handlers.rs`) và `handle_vector_brush_commit` (`vector_brush.rs`) dùng `resolve_vector_insert_target`:
  - `Shape` & `Pen`: thêm object mới vào Vector Layer hiện tại, hoặc tự tạo Vector Layer mới nếu đang ở Raster/non-vector.
  - `Text`: thêm Text object trực tiếp vào Vector Layer đang active (nếu đang ở trong Vector Layer), hoặc tạo Text layer riêng nếu đang ngoài Vector Layer.
  - `VectorBrush`: mặc định gom nét vào active/topmost brush object cùng style trong Vector Layer; nếu khác style hoặc tắt gom thì tạo brush object mới trong cùng Vector Layer.
- **DoD**: Headless unit tests trên `Session` phủ đủ mọi trường hợp (Raster → tạo Vector Layer; Vector Layer → thêm child; child → thêm sibling; Text trong Vector Layer → thêm child; Text ngoài Vector Layer → tạo riêng; lock → báo lỗi; reparent Raster vào Vector Layer → bị chặn). `cargo xtask ci` xanh.

### Phase 2 — Raster Paint Guard & Nâng cấp `painter.path.breakApart` (`L2` `engine-painter`)
- Rà soát toàn bộ raster paint/retouch/fill entrypoints (`paint_handlers.rs`, `retouch_handlers.rs`, `handlers.rs`): khi active layer là Vector Layer hoặc child của Vector Layer (không ở chế độ edit Layer Mask) → trả lỗi thân thiện, không tạo layer mới và không sửa pixel.
- Nâng cấp `painter.path.breakApart` (`vector_ops.rs` / `commands/vector.rs`):
  - Khi object vector nằm trong Vector Layer và có `subpaths.len() > 1`, tách từng subpath thành từng child `LayerNode` riêng biệt ngay tại vị trí cũ bên trong **cùng Vector Layer** (1 bước Undo duy nhất), giữ nguyên `LiveBrushStroke` / fill / stroke style.
- **DoD**: Headless tests cho guard raster trên Vector Layer + mask vẫn vẽ được bình thường; tests cho `breakApart` bên trong Vector Layer + Undo/Redo. `cargo xtask ci` xanh.

### Phase 3 — SVG Round-trip & Compositor / Transform Polish (`L2` `engine-painter`)
- Cập nhật `crates/engine-painter/src/svg.rs`:
  - Export Vector Layer thành `<g data-vector-layer="true" ...>` chứa toàn bộ child `<path>` / `<text>`.
  - Import `<g data-vector-layer="true">` phục hồi đúng `vector_layer: true`.
- Kiểm tra & bổ sung tests cho `compose.rs`, `transform.rs`, `float_selection.rs` khi Move/Transform/Rasterize cả Vector Layer cha lẫn từng object con (kể cả Text object con).
- **DoD**: SVG round-trip test giữ nguyên Vector Layer và các object con; Transform/Rasterize tests xanh; `cargo xtask ci` xanh.

### Phase 4 — Layers Panel UI, Options Toolbar & Canvas Selection (`L4` `ui-kit`, `L5` `ui-iced-kit`, `L6` `ui-iced-painter`)
- **`ui-kit` & `ui-iced-kit`**:
  - Thêm `is_vector_layer: bool` và `child_count: usize` vào `LayerRowSpec`.
  - Hiển thị icon riêng cho Vector Layer trên `layers_panel.rs` (phân biệt rõ với Group thường), kèm badge số object khi thu gọn (`expanded: false`).
  - Giữ mũi tên `▸`/`▾` để bung/thu gọn danh sách object con.
- **`ui-iced-painter`**:
  - Gắn nút **`Break Apart / Split Strokes`** (`painter.path.breakApart`, icon-first + tooltip i18n `En`/`Vi`, enabled khi active vector object có `> 1` subpath) trên Options Toolbar của `VectorBrush` / `PathSelect` / `DirectSelect`.
  - Đảm bảo click chọn object trên canvas bằng `PathSelect` / `DirectSelect` chọn đúng child object bên trong Vector Layer; kéo bằng `Move` khi chọn Vector Layer cha di chuyển toàn bộ object con.
  - Kiểm tra `En` + `Vi`, `Dark` + `Light` và `640×420` không tràn/cắt chữ.
- **DoD**: `cargo xtask ci` xanh (bao gồm toàn bộ i18n parity tests và UI snapshot tests).

---

## 3. Ghi chú sau hoàn thành
- Commit nguyên tử sau mỗi Phase khi `cargo xtask ci` xanh.
- Khi hoàn tất Phase 4, chuyển file này vào `docs/plans/archive/vector-layer-container.md`.
