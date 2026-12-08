# Plan: Sửa lỗi Pen Tool không tạo được đường cong Bézier

- **Status:** Active (Pending execution)
- **Severity:** High (Pen tool hiện chỉ tạo đa giác đoạn thẳng, không thể click-and-drag rút tay cầm Bézier bậc 3 như Photoshop / Illustrator / PhotoCraft)
- **References:**
  - `crates/engine-painter/src/{tools.rs,shapes.rs,vector_handlers.rs,commands/vector.rs}`
  - `crates/ui-iced-painter/src/{input.rs,dialog_handlers.rs,snapshot.rs,lib.rs}`

---

## 1. Phân tích nguyên nhân gốc (4 mắt xích bị đứt)

Lõi vector của engine (`VectorKnot { anchor, in_ctrl, out_ctrl, smooth }`, `VectorSubpath`, `VectorPath`, `compile_fill_rasterizer` / `compile_stroke_rasterizer`) **đã hỗ trợ đầy đủ đường cong Bézier bậc 3**, nhưng luồng Pen Tool đang dừng ở mức đa giác thẳng:

1. **`ActivePenSession` chỉ lưu mảng tọa độ thẳng** ([`crates/engine-painter/src/tools.rs`](../../crates/engine-painter/src/tools.rs)):
   - `pub struct ActivePenSession { pub doc_id: u64, pub points: Vec<[f64; 2]> }` — hoàn toàn không lưu `in_ctrl`, `out_ctrl`, hay cờ `smooth`.
2. **`handle_pen_close` ép cứng mọi điểm thành góc nhọn** ([`crates/engine-painter/src/vector_handlers.rs`](../../crates/engine-painter/src/vector_handlers.rs)):
   - Dùng `pen_pts.into_iter().map(|[x, y]| VectorKnot::corner(x, y))` nên mọi đường tạo từ Pen Tool đều mất hoàn toàn tay cầm cong.
3. **`input.rs` bỏ qua thao tác click-and-drag rút tay cầm** ([`crates/ui-iced-painter/src/input.rs`](../../crates/ui-iced-painter/src/input.rs)):
   - Nhánh `PainterTool::Pen` chỉ chạy ở `on_stage_press` (`painter.pen.addPoint`), hoàn toàn không có nhánh `on_stage_move` (kéo tay cầm đối xứng, hoặc giữ `Alt` để bẻ góc độc lập) và `on_stage_release`.
4. **Canvas overlay preview chỉ nối đoạn thẳng** ([`crates/ui-iced-painter/src/lib.rs`](../../crates/ui-iced-painter/src/lib.rs)):
   - `snapshot.pen_points` chỉ được đẩy sang `preview_poly_uv` (polyline gấp khúc), không flatten đường cong Bézier live, không vẽ 2 tay cầm `in_ctrl`/`out_ctrl`, và không có đường rubber-band preview nối từ knot cuối tới vị trí con trỏ chuột.

---

## 2. Kế hoạch sửa chữa (tuân thủ `AGENTS.md` §5 Performance Invariants)

### Phase 1 — Nâng cấp `ActivePenSession` & Engine Commands (`L2` `engine-painter`)
- **Files:** `crates/engine-painter/src/{tools.rs,vector_handlers.rs,commands/vector.rs}`
- **Công việc:**
  - Nâng cấp `ActivePenSession` sang lưu `knots: Vec<VectorKnot>` (vẫn giữ hàm/trường tương thích ngược cho `painter.pen.close` khi CLI/test truyền mảng `points: [[x, y], ...]`).
  - Mở rộng `painter.pen.addPoint` nhận thêm tham số tuỳ chọn `in_ctrl`, `out_ctrl`, `smooth` (mặc định tạo `VectorKnot::corner(x, y)` khi chỉ click không kéo).
  - Thêm command `painter.pen.dragHandle` (`{ "x": f64, "y": f64, "break_smooth": bool }`):
    - Cập nhật knot cuối cùng của `active_pen`: đặt `out_ctrl = [x, y]`; nếu `!break_smooth`, đặt `in_ctrl = [2*anchor.x - x, 2*anchor.y - y]` và `smooth = true`; nếu `break_smooth` (giữ `Alt`), chỉ đổi `out_ctrl` và đặt `smooth = false`.
  - Cập nhật `handle_pen_close`: dùng trực tiếp `pen.knots` khi dựng `VectorSubpath`, ghi `ws.record_dirty(...)` theo bounding box của subpath.
- **DoD:** Unit tests headless trên `Session` cho `addPoint` → `dragHandle` (cả smooth lẫn `Alt` break_smooth) → `close`, kiểm chứng đường cong rasterized có pixel đúng dọc cung Bézier và hỗ trợ Undo/Redo; pass `cargo xtask ci`.

### Phase 2 — Tương tác Click-and-Drag & Live GPU Bézier Overlay (`L6` `ui-iced-painter`)
- **Files:** `crates/ui-iced-painter/src/{lib.rs,snapshot.rs,dialog_handlers.rs,input.rs}`
- **Công việc:**
  - Thêm trạng thái `dragging_pen_handle: bool` trên `PainterApp`:
    - `Pressed` (chuột trái ở `Pen`): nếu click gần knot đầu (`>= 3` knots) → đóng path (`painter.pen.close`); ngược lại → gọi hot-path `exec_pen_add_point` và bật `self.dragging_pen_handle = true`.
    - `Moved` khi `self.dragging_pen_handle == true`: gọi hot-path `exec_pen_drag_handle` (`painter.pen.dragHandle`, không gọi `refresh_snapshot()`), cập nhật trực tiếp `snapshot.vector_knots` (hiện anchor + 2 tay cầm tròn) và `snapshot.vector_wire_segments` (flatten đường cong Bézier mượt trên GPU).
    - `Released`: tắt `self.dragging_pen_handle = false`.
  - Cập nhật `project_vector_overlay` (`snapshot.rs`) để project cả `ws.active_pen` (đường cong Bézier đã flatten + các anchor + tay cầm `in_ctrl`/`out_ctrl` của knot cuối).
  - Bổ sung tuỳ chọn `Backspace` xoá knot cuối khi đang vẽ Pen, `Enter` đóng path mở/kín, `Esc` huỷ session.
- **DoD:** Kéo rút tay cầm mượt 60–120 FPS (hot-path 0 `refresh_snapshot()`), tạo đường cong thật có thể chỉnh tiếp bằng `PathSelect`; pass `cargo xtask ci`.
