# Plan: Đồng bộ các cải tiến từ `photocraft` `v0.24.4` (`e90d70d04a`)

- **Status:** Active (Pending execution)
- **Baseline:** `photocraft v0.24.3 (bb1eebce58)` → `photocraft v0.24.4 (e90d70d04a)` (121 PRs merged)
- **Attribution trailer:** Mỗi commit port/tham chiếu từ kế hoạch này phải kèm trailer `Based-on: photocraft v0.24.4 (e90d70d04a)`.

---

## 1. Phân loại các thay đổi mới từ `photocraft v0.24.4`

Sau khi lọc bỏ các PR đặc thù hạ tầng riêng của `photocraft` (pin `craft-libs`/egui, cache CI Windows, `.kys`, v.v.), các cải tiến có giá trị trực tiếp cho `photon-cz` chia thành 3 Wave:

---

## 2. Kế hoạch thực thi theo Wave / Phase

### Wave 1 — Sửa nhanh Engine & Tương tác Canvas cốt lõi (`L2` + `L5` + `L6`)
- **Phạm vi:**
  1. **Edit → Paste căn giữa theo vùng chọn (`#21540`, `5192baefd5`)** — `crates/engine-painter/src/selection_handlers.rs`:
     - Khi `doc.selection` đang tồn tại, `handle_edit_paste` căn giữa buffer dán theo tâm `selection.bounds()` (thay vì giữ nguyên `clip.offset_x/y`). Khi không có vùng chọn, giữ hành vi hiện tại.
  2. **Brush Cursor đầu cọ siêu nhỏ `< 3 px` (`#13602`, `cef331baa6`)** — `crates/ui-iced-kit/src/image_stage.rs`:
     - Trong `draw_brush_cursor`, khi đường kính hiển thị trên màn hình `< 4 px` (bán kính `< 2 px`), vẽ thêm tâm chữ thập (crosshair chừa khoảng trống ở giữa) để người dùng thấy rõ vị trí nét mảnh 1–3 px.
  3. **Transform → Scale khoá không xoay ngoài khung (`#21650`, `26553f755e`)** — `crates/ui-iced-painter/src/input/transform_input.rs` & `input.rs`:
     - Ở chế độ `TransformMode::Scale`, không chuyển sang xoay khi kéo ngoài khung biến đổi.
  4. **Scrubby Zoom có vùng đệm khởi động (`#18681`, `888ed19894`) & Shift+Release Fill View (`#17922`, `ece265d18d`)** — `crates/ui-iced-painter/src/input.rs`:
     - Bỏ qua rung tay ban đầu (`12 px` deadzone) trước khi bắt đầu kéo Scrubby Zoom và tính hệ số zoom từ mốc vượt deadzone.
- **DoD:** Unit tests headless cho `Paste` vào vùng chọn + `TransformMode::Scale` + deadzone Scrubby Zoom; pass `cargo xtask ci`; commit atomic kèm trailer `Based-on: photocraft v0.24.4 (e90d70d04a)`.

### Wave 2 — Cải tiến Layers, Brushes Panel & Selection Cursors (`L2` + `L5` + `L6`)
- **Phạm vi:**
  1. **Double-click dòng Layer mở Layer Style (`#21727`, `4ec88707d3`)** — `crates/ui-iced-kit/src/layers_panel.rs`, `crates/ui-iced-painter/src/studio_handlers.rs`:
     - Double-click vùng trống bên cạnh tên layer (không đè lên ô tên đang rename) mở thẳng hộp thoại `Layer Style (fx)`.
  2. **Brushes Panel an toàn phím `Delete` & đổi tên tại chỗ (`#17650`, `#17655`, `#17657`)** — đồng bộ cùng kế hoạch [brush-panel-photoshop-layout.md](brush-panel-photoshop-layout.md) (và [archive/brush-toolbar-popover.md](archive/brush-toolbar-popover.md)):
     - Phím `Delete` không tự xoá brush preset khi focus ở panel; tìm kiếm preset giữ tiêu đề nhóm khớp; double-click đổi tên preset tuỳ chỉnh tại chỗ.
  3. **Brush HUD kéo trục độc lập (`#17614`, `78b8df048a`) & Spacebar tạm thời Hand từ mọi panel (`#21595`, `a9913f588b`)** — `crates/ui-iced-painter/src/{input.rs,shortcuts.rs}`.
  4. **Con trỏ ngữ cảnh Selection & Lasso (`#19884`, `#19882`, `#19895`)**:
     - Mũi tên khi kéo viền vùng chọn; con trỏ Move khi giữ `Ctrl` ngoài vùng chọn; dấu hiệu đóng vòng khi rê gần điểm đầu Magnetic Lasso.
- **DoD:** Kiểm thử cả `En` + `Vi`, `Dark` + `Light`; pass `cargo xtask ci`; commit atomic.

### Wave 3 — Bộ lọc màu, Eyedropper & Screen Mode Overlay (`L2` + `L5` + `L6`)
- **Phạm vi:**
  1. **Adjustment Vibrance bổ sung Temperature & Tint (`#18836`, `bb2c038c43`)** — `crates/engine-painter/src/adjustments.rs`, `filter_handlers.rs`, `i18n.rs`.
  2. **Layer Style Color Picker lấy mẫu trực tiếp trên canvas (`#21597`, `124db03fce`)** — tái sử dụng cơ chế `painter.colorPicker.sample` vừa hoàn thiện ở Pattern C Color Picker.
  3. **Screen Mode FullScreen edge-reveal phủ nổi (`#19877`, `#19876`)** — panel lộ ra khi rê sát cạnh màn hình sẽ phủ đè (overlay) thay vì đẩy/reflow vùng canvas.
- **DoD:** Đủ i18n `En` + `Vi`, Menu/CLI/MCP parity, kiểm chứng live preview proxy/viewport theo `AGENTS.md` §5; pass `cargo xtask ci`; commit atomic.
