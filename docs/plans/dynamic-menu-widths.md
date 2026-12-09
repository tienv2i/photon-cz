# Plan: Dynamic Content-Fitted Widths for Dropdowns, Menus & Flyouts

- **Status:** Active (Pending execution)
- **Scope:** Shared `L4` (`ui-kit`) + `L5` (`ui-iced-kit`) + `L6` (`ui-iced-painter`, `ui-iced`, `ui-egui` parity).
- **References:**
  - `crates/ui-kit/src/{menu_bar.rs,menu.rs}` (`MenuBarMetrics`, `ContextMenuMetrics`).
  - `crates/ui-iced-kit/src/{studio.rs,kit.rs,tool_flyout.rs,menu_pin.rs}`.
  - `docs/UI_GUIDELINES.md` §2.5 (Dialog, Menu & Popover Contract).

---

## Vấn đề hiện tại

Toàn bộ menu xổ xuống và flyout đang dùng `Length::Fixed(...)` cứng, không tự giãn theo độ dài nhãn (nhất là bản dịch tiếng Việt + phím tắt dài như `Ctrl+Shift+Alt+...`):

- **Top MenuBar dropdown**: cứng `248 px` (`MenuBarMetrics::dropdown_width`), submenu bị bóp còn `236 px`.
- **Context menu (Painter/Studio)**: cứng `212 px` (`studio.rs::context_menu_overlay`).
- **Context menu (Viewer / `kit.rs`)**: cứng `236 px` (`ContextMenuMetrics::width`).
- **Tool flyout**: cứng `228 px` (`tool_flyout.rs`).
- **`pick_list` trên Options Toolbar**: cứng theo `width` nút trigger (`studio.rs`), làm menu xổ xuống của `iced::pick_list` bị khoá hẹp theo nút.

---

## Mục tiêu & Thiết kế

1. **Hàm tính width động thuần dữ liệu tại `L4` (`ui-kit`, `0%` GUI)**:
   - Thêm helper đo ước lượng chiều rộng hàng menu từ nội dung thực tế (`gutter + label + min_gap + shortcut/arrow + horizontal_padding`, có tính ký tự Unicode/tiếng Việt có dấu & font size từ `DesignTokens`).
   - Kẹp trong khoảng an toàn `[min_width, max_width]` (mặc định `min = 180 px`, `max = 420 px`) và luôn clamp theo `(window_size.width - margin)` để không tràn cửa sổ nhỏ (`640×420`).
   - Áp dụng thống nhất cho:
     - Top MenuBar dropdown & Submenu (tự tính theo từng menu/submenu thay vì dùng chung `248 px` / `236 px`).
     - Studio & Viewer Context Menu (và submenu bên trong).
     - Tool Flyout (`tool_flyout.rs`).
2. **Định vị thông minh (`menu_pin.rs` & submenu flip)**:
   - Truyền `menu_w` và `sub_w` đã tính động vào `MenuPin` và logic flip trái/phải của submenu để submenu không bị che hoặc tràn mép phải khi menu chính rộng hơn `248 px`.
3. **Options Toolbar `pick_list` (nếu cần width an toàn `En`+`Vi`)**:
   - Đảm bảo các `OptionControlSpec::Dropdown` dùng min-width tính từ nhãn dài nhất (các dropdown giàu nội dung như Brush Preset đã chuyển sang `ToolbarPopover` theo [archive/brush-toolbar-popover.md](archive/brush-toolbar-popover.md)).

---

## Phases & Definition of Done

### Phase 1 — Pure Dynamic Menu Width Calculator (`L4` `ui-kit`)
- **Files:** `crates/ui-kit/src/{menu_bar.rs,menu.rs}`
- **Công việc:**
  - Thêm `compute_menu_nodes_width(nodes: &[MenuNode], min_w: f32, max_w: f32, window_w: f32) -> f32` và `compute_context_entries_width(...)`.
  - Hỗ trợ đo nhãn + shortcut + check gutter + submenu chevron + padding, tôn trọng viewport clamp cho cửa sổ `640×420`.
- **DoD:** Unit tests cho nhãn ngắn (`En`), nhãn dài có dấu (`Vi`), shortcut dài (`Ctrl+Shift+Alt+S`), và cửa sổ hẹp `640×420`; pass `cargo xtask ci`.

### Phase 2 — Áp dụng vào `ui-iced-kit` (`L5`) & `MenuPin`
- **Files:** `crates/ui-iced-kit/src/{studio.rs,kit.rs,tool_flyout.rs,menu_pin.rs}`
- **Công việc:**
  - Thay fixed `248 / 236 / 212 / 228 px` bằng width động từ `L4` cho `menubar_dropdown_overlay`, `build_submenu_card`, `studio::context_menu_overlay`, `kit::context_menu_overlay`, và `tool_flyout_overlay`.
  - Cập nhật `MenuPin` nhận `main_w` / `sub_w` thực tế để flip trái/phải chuẩn xác.
  - Giữ nguyên quy tắc `Wrapping::None`, zero spurious scrollbar, và smart vertical scroll khi chiều cao bị giới hạn.
- **DoD:** Unit tests layout/clamp ở `L5`; kiểm tra trực quan `En` + `Vi`, `Dark` + `Light`, `640×420`; pass `cargo xtask ci`.

### Phase 3 — Đồng bộ `ui-egui` (Viewer parity) & Options Dropdown Audit (`L6`)
- **Files:** `crates/ui-egui/src/**`, `crates/ui-iced-painter/src/options_snapshot.rs`
- **Công việc:**
  - Đảm bảo context menu / dropdown ở `ui-egui` dùng chung công thức `L4` (không bị hẹp hơn `ui-iced`).
  - Rà soát độ rộng `OptionControlSpec::Dropdown` trong `options_snapshot.rs` với bộ dịch `Vi` để không cắt chữ.
- **DoD:** Parity `ui-iced` & `ui-egui`, không cắt chữ ở cả `En` và `Vi`; pass `cargo xtask ci`.
