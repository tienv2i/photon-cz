# Plan: Hoàn thiện Bộ Công cụ Pen / Curve / Shape & Chỉnh sửa Đường dẫn Vector

- **Status:** Active (Waves 1–2 complete; Wave 3 pending)
- **Related Plan:** [vector-object-and-path-menus.md](vector-object-and-path-menus.md) (Menu `Object` & `Path`).
- **References:**
  - `crates/engine-painter/src/{shapes.rs,vector.rs,vector_handlers.rs,path_edit_handlers.rs,commands/vector.rs,tools.rs,i18n.rs}`.
  - `crates/ui-iced-kit/src/image_stage.rs` (canvas vector overlay rendering).
  - `crates/ui-iced-painter/src/{input.rs,shortcuts.rs,options_snapshot.rs,menus.rs}`.

---

## Wave 1 — Open Path Chuẩn, Pen Bézier Nâng cao & Curvature Tool (`L2` + `L5` + `L6`)
- **Mục tiêu:** Sửa triệt để cơ chế ép đóng path và nâng cấp cảm giác vẽ Pen/Curve ngang chuẩn Photoshop / Illustrator / Affinity.
- **Công việc:**
  1. **Open Path là hành vi mặc định khi kết thúc không nối đầu–cuối**:
     - **`Enter`**, **Double-click điểm cuối**, hoặc nút **`Finish Open Path`** trên Options Bar → kết thúc **đường hở** (`closed: false`, tự đảm bảo stroke hiển thị rõ).
     - Chỉ **đóng kín (`closed: true`)** khi click trực tiếp vào điểm neo đầu tiên (hiển thị dấu hiệu vòng tròn đóng path) hoặc bấm nút **`Close Path`** / `Shift+Enter`.
     - Cho phép dùng `Pen` / `Curve` click vào đầu mút của một Open Path đang chọn để **vẽ nối tiếp**.
  2. **Pen Bézier chuyên nghiệp (`P`)**:
     - **Rubber-band live curve preview**: hiển thị đường cong dự báo bám theo con trỏ từ `last.out_ctrl → cursor` trước khi đặt điểm tiếp theo (toggle được trên Options Bar).
     - **Modifier chuẩn khi đang vẽ**:
       - `Alt+Drag`: bẻ gãy đối xứng tay đòn (cusp/corner handle); `Alt+Click` điểm neo cuối: thu gọn `out_ctrl`.
       - `Shift`: khoá góc đặt điểm / kéo tay đòn theo bội `45°`.
       - `Space+Drag`: di chuyển vị trí điểm neo ngay trong lúc đang kéo tay đòn.
     - **Smart Add/Delete Anchor (de Casteljau split)**: rê chuột lên đoạn cong có sẵn để chèn điểm neo giữ nguyên 100% hình dạng đường cong; click vào điểm neo để xoá/chuyển đổi.
  3. **Curvature / Curve Tool (sub-tool trong nhóm `Pen`)**:
     - Click từng điểm trên canvas → tự động nội suy đường cong cubic Bézier mượt (Catmull-Rom / cubic spline), không cần kéo tay đòn thủ công.
     - Double-click điểm neo để chuyển mượt ↔ góc nhọn; kéo điểm hoặc đoạn để uốn trực tiếp.
  4. **i18n `En` + `Vi` & Menu/CLI/MCP parity** cho toàn bộ command mới (`painter.pen.finishOpen`, `painter.path.insertAnchorOnSegment`, `painter.tool.curvature_pen`).
- **DoD:** Headless tests trên `Session` cho Open Path vs Closed Path, tiếp tục vẽ từ đầu mút mở, de Casteljau split giữ đúng toạ độ điểm giữa, Curvature spline; kiểm tra cả 3 `CanvasControlScheme`; pass `cargo xtask ci`.

---

## Wave 2 — Direct Segment Bending & Multi-Node Editing (`L2` + `L5` + `L6`)
- **Mục tiêu:** Biến `PathSelect (A)` thành công cụ chỉnh sửa path trực quan, không cần chỉnh từng handle thủ công cho mọi thao tác.
- **Công việc:**
  1. **Direct Segment Bending**: Kéo trực tiếp vào thân bất kỳ đoạn cong Bézier nào để uốn cong mượt theo vị trí con trỏ (tự cập nhật `out_ctrl` của điểm đầu & `in_ctrl` của điểm cuối theo tham số `t`, chạy GPU overlay hot-path trong lúc kéo và commit raster khi nhả chuột).
  2. **Multi-Node Selection**:
     - Hỗ trợ `Shift+Click` thêm/bớt điểm neo vào tập chọn và kéo khung marquee chọn nhiều điểm neo cùng lúc.
     - Kéo di chuyển, phím mũi tên dịch chuyển, `Delete` xoá, hoặc đổi Smooth/Corner đồng loạt cho toàn bộ các node đang chọn.
  3. **Trực quan hoá Node & Segment trên Canvas (`image_stage.rs`)**:
     - Phân biệt rõ **Corner node (hình vuông)** vs **Smooth node (hình tròn)**, highlight hover segment, hiện tay đòn gọn gàng cho các node đang chọn.
     - Hỗ trợ `Alt+Drag` trực tiếp trên node có sẵn để kéo tách/chuyển đổi handle tại chỗ.
- **DoD:** Unit tests cho segment bending math, multi-node move/delete + Undo/Redo; không gọi `refresh_snapshot()` trong lúc kéo node/segment; pass `cargo xtask ci`.

---

## Wave 3 — Live Parametric Shape & Stroke/Fill Styles (`L2` + `L4` + `L5` + `L6`)
- **Mục tiêu:** Hoàn thiện `Shape (U)` và hệ thống Stroke/Fill của mọi đối tượng vector.
- **Công việc:**
  1. **Modifier chuẩn khi vẽ Shape (`U`)**:
     - `Shift` khoá tỷ lệ `1:1` (vuông/tròn đều), `Alt` vẽ bung từ tâm, `Space` dịch chuyển hình ngay khi đang kéo.
     - Live vector preview đúng hình dáng thực (`Rectangle`, `RoundedRect`, `Ellipse`, `Polygon`, `Star`, `Triangle`, `Line`) qua GPU/vector overlay (chỉ rasterize CPU khi nhả chuột).
  2. **Live Parametric Shape Editing**:
     - Lưu `Option<LiveShapeSpec>` (`kind`, `bounds`, `corner_radius`, `sides`, `star_inner_ratio`) trên `VectorLayerData` (tương thích ngược `#[serde(default)]`).
     - Chỉnh lại `corner_radius` / `sides` / `star_inner_ratio` live trên Options Bar hoặc kéo tay cầm bo góc trực tiếp trên canvas cho tới khi người dùng chuyển sang path tự do (`Convert to Path`).
  3. **Stroke & Fill nâng cao (`vector.rs` + `shapes.rs` + Options Bar)**:
     - Bổ sung **Stroke Cap** (`Butt` / `Round` / `Square`), **Stroke Join** (`Miter` / `Round` / `Bevel`), **Stroke Alignment** (`Center` / `Inside` / `Outside`), **Dash Pattern** (nét liền / nét đứt / chấm gạch), và **Arrowhead** cho `Line`.
     - Bổ sung nút bật/tắt nhanh `No Fill` / `No Stroke` và `Swap Fill ↔ Stroke` trên Options Bar của cả `Pen`, `Curve`, `Shape`, `PathSelect`.
- **DoD:** Headless tests cho Stroke Cap/Join/Align/Dash rasterization, LiveShapeSpec re-generation + Undo/Redo, đầy đủ i18n `En` + `Vi` & Menu/CLI/MCP parity; pass `cargo xtask ci`.
