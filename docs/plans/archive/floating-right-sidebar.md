# Plan: Floating Right Sidebar & Non-Reflowing Flyout Overlay

- **Status:** Active (Pending execution)
- **References:**
  - `crates/ui-iced-painter/src/components/workspace.rs` (`row![tool_rail, center_pane, right_dock]`).
  - `crates/ui-iced-kit/src/studio.rs` (`themed_right_sidebar_with_panel_thumbs`, `flyout_panel_card`, `sidebar_group_card`).
  - `crates/ui-kit/src/studio.rs` (`StudioChromeMetrics`, `RightSidebarSpec`).
  - `crates/engine-painter/src/{commands/view.rs,i18n.rs}` (và `photocraft-v0244-sync.md` Wave 3 — FullScreen edge-reveal overlay).

---

## Phân tích hiện trạng

Hiện tại trong `workspace.rs`:

```rust
let body = column![
    options_bar,
    row![tool_rail, center_pane, right_dock]
];
```

Và bên trong `themed_right_sidebar_with_panel_thumbs` (`studio.rs`):

```rust
// [flyout (248px)] | [icon_strip (36px)] | [main_dock (280px)]
```

Điều này gây ra **2 vấn đề trực tiếp cho trải nghiệm vẽ**:
1. **Đẩy & co giật Canvas (Layout Reflow)**: Toàn bộ `right_dock` (gồm cả `flyout` `248 px` lẫn `main_dock` `280 px` + `icon_strip` `36 px` = tối đa **`564 px`**) đang nằm inline trong `row!`. Mỗi lần mở/đóng `Navigator`, `History`, `Brushes`, `Brush Settings` hoặc ẩn/hiện Sidebar, vùng `center_pane` (Canvas) bị ép co lại hoặc giãn ra ngay lập tức, làm dịch tâm ảnh và giật viewport.
2. **Không có chế độ Floating (phủ nổi không đẩy Canvas)**: Người dùng màn hình vừa/nhỏ hoặc muốn tối đa diện tích vẽ không có lựa chọn cho thanh phải (hoặc flyout) nổi đè lên mép phải của canvas thay vì ăn vào layout chính.
3. **Tab chuyển panel & Icon Strip đang có ngoại hình kiểu button nền xanh nổi**: `sidebar_group_card` (`Color | Swatches`, `Layers | Channels | Paths`) và `icon_strip` đang dùng `flat_tab_style` với nền active `surface_selected` (`rgb(58, 92, 148)`) + bo góc `22 px` nổi lơ lửng giữa header, trông như nút bấm thay vì tab phẳng ăn liền thân panel như `DocumentTabBar`.

---

## Mục tiêu & Kiến trúc đề xuất

Thêm chế độ **Sidebar Layout Mode** (`RightSidebarMode`) ở tầng Engine (`L2`) + View-Model (`L4`) + Overlay (`L5`/`L6`), **giữ nguyên 100% chế độ Docked cũ** và bổ sung chế độ **Floating (Overlay)**:

1. **Hai chế độ rõ ràng (`RightSidebarMode`)**:
   - **`Docked` (mặc định cũ, tương thích ngược)**: `icon_strip` + `main_dock` neo cố định bên phải như hiện tại; tuy nhiên **`flyout` (Navigator / History / Brushes / Info / Paths / Brush Settings) luôn nổi đè (overlay)** ngay bên trái `icon_strip` thay vì đẩy Canvas khi bật/tắt.
   - **`Floating` (mới — không đẩy Canvas)**:
     - `center_pane` (TabBar + Canvas) chiếm **100% chiều rộng còn lại** ngay sau `tool_rail` — hoàn toàn không bao giờ bị reflow khi mở/đóng panel bên phải.
     - Một **dải icon nổi gọn (`floating icon strip`)** neo sát mép phải của vùng canvas (nổi nhẹ với bo góc mềm `DesignTokens`, viền `1 px`, đổ bóng).
     - Khi bật một panel (Layers / Color / Navigator / History / Brushes / ...), thẻ panel **nổi đè (floating card)** ngay sát bên trái dải icon, có `opaque` để chặn click vẽ xuyên xuống canvas, hỗ trợ nút **Ghim (`Pin` / giữ mở khi vẽ)** hoặc **Tự ẩn khi click ra canvas (`Auto-dismiss`)**, và có thể chuyển nhanh qua lại giữa `Docked` ↔ `Floating` bằng nút icon `Ghost` trên header Sidebar + Top Menu Bar (`View` → `Right Sidebar Mode`).
2. **Tương thích với FullScreen Edge-Reveal**:
   - Dùng chung primitive overlay `right_sidebar_overlay` ở `L5` (`ui-iced-kit`) để Wave 3 của [photocraft-v0244-sync.md](photocraft-v0244-sync.md) (FullScreen edge-reveal phủ nổi) tái sử dụng trực tiếp mà không viết 2 cơ chế khác nhau.
3. **Chuẩn hoá Tab chuyển panel & Icon Strip (De-Buttonize)**:
   - **Sidebar group tabs (`Color`, `Swatches`, `Layers`, `Channels`, `Paths`)**: bỏ kiểu pill button nền xanh `surface_selected` → chuyển sang tab phẳng `height: Fill` ăn liền với thân panel (active dùng nền `surface` trùng thân panel + vạch gạch chân mảnh `2 px` màu `accent` & chữ `text`; inactive trong suốt + chữ `text_muted`; hover chỉ tô nhẹ `surface_hover`).
   - **Icon strip dọc (cả `Docked` lẫn `Floating`)**: bỏ ô vuông nền xanh đặc → active dùng vạch chỉ báo dọc `2 px` ở mép + icon màu `accent`/`text` + nền trung tính nhẹ `surface_hover`.
4. **Tôn trọng Invariants (`AGENTS.md`)**:
   - Tách hot-path: kéo slider/màu trong floating panel không rebuild toàn bộ snapshot.
   - Không rò rỉ pointer/scroll/right-click xuyên qua floating panel xuống canvas (`opaque` + chặn wheel).
   - 100% Menu parity (`View` → `Floating Right Sidebar` / `Docked Right Sidebar`), CLI/MCP command parity, i18n `En` + `Vi`, test ở cửa sổ `640×420` (floating panel tự clamp chiều cao & scroll nội bộ).

---

## Phases & Definition of Done

### Phase 1 — Engine State, Commands & i18n (`L2` `engine-painter`)
- **Files:** `crates/engine-painter/src/{state.rs,commands/view.rs,i18n.rs,tests.rs}` (theo cấu trúc module hiện có)
- **Công việc:**
  - Thêm enum `RightSidebarMode { Docked, Floating }` (mặc định `Docked`, có thể lưu preference) và flag `floating_sidebar_pinned: bool`.
  - Thêm command chuẩn (`params_schema` đầy đủ, `undoable: false`, `journal: false`):
    - `painter.view.setSidebarMode` (`{ "mode": "docked" | "floating" }`)
    - `painter.view.toggleSidebarFloating` (`{}`)
    - `painter.view.toggleSidebarPinned` (`{}`)
  - Thêm đầy đủ i18n `En` + `Vi` cho Menu `View`, tooltip nút chuyển Docked/Floating, tooltip nút Pin/Unpin.
- **DoD:** Unit tests headless trên `Session` cho chuyển đổi mode, toggle pin, i18n `En`+`Vi`; pass `cargo xtask ci`.

### Phase 2 — Tách Flyout Overlay & Shared Floating Sidebar Primitive (`L4` `ui-kit` + `L5` `ui-iced-kit`)
- **Files:** `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/{studio.rs,floating_sidebar.rs,lib.rs}`
- **Công việc:**
  - Mở rộng `RightSidebarSpec` (`L4`): thêm `mode: RightSidebarMode`, `pinned: bool`, `toggle_mode_tooltip`, `pin_tooltip`.
  - Tách `flyout_panel_card` ra khỏi `row!` inline của `themed_right_sidebar_with_panel_thumbs` → render qua overlay nổi bên trái `icon_strip` để mở/đóng `Navigator`/`History`/`Brushes` **không bao giờ đẩy Canvas** ngay cả ở mode `Docked`.
  - Chuẩn hoá lại style tab trong `sidebar_group_card` và nút icon trong `icon_strip` (thay `flat_tab_style` nền xanh `surface_selected` bằng tab phẳng ăn liền `surface` + vạch chỉ báo `2 px` `accent`, dùng chung cho cả `Docked` và `Floating`).
  - Tạo module mới `crates/ui-iced-kit/src/floating_sidebar.rs` (≤ ~300 LOC):
    - Render `floating_right_sidebar_overlay` (đặt trên `stack![base, overlay]` của vùng canvas): gồm floating icon strip bên phải + floating panel card (hỗ trợ cả `expanded_groups` như Color/Layers lẫn `collapsed_icons` như Navigator/History/Brushes).
    - Tự clamp chiều cao & chiều rộng theo `window_size`, có `opaque` chặn click xuyên xuống canvas, hỗ trợ nút toggle `Docked ↔ Floating` và nút `Pin`.
- **DoD:** Unit tests tính toán hình học/clamp overlay ở `L4`/`L5` (bao gồm cửa sổ `640×420`); pass `cargo xtask ci`.

### Phase 3 — Tích hợp `ui-iced-painter` & Menu/Shortcut Parity (`L6` `ui-iced-painter`)
- **Files:** `crates/ui-iced-painter/src/{components/workspace.rs,sidebar_snapshot.rs,studio_handlers.rs,menus.rs,shortcuts.rs}`
- **Công việc:**
  - Trong `workspace.rs`:
    - Ở mode `Docked`: `row![tool_rail, center_pane, docked_right_bar]` + overlay `flyout` nổi trên `center_pane` (không reflow canvas).
    - Ở mode `Floating`: `row![tool_rail, center_pane]` (`center_pane` ăn trọn chiều rộng) + `floating_right_sidebar_overlay` phủ nổi mép phải trên `center_pane`.
  - Khi ở mode `Floating` và `!pinned`, click bắt đầu nét vẽ trên canvas hoặc nhấn `Esc` tự thu gọn panel đang mở (giữ lại dải icon nhỏ sát mép phải).
  - Bổ sung mục vào Top Menu Bar (`View`) và kiểm tra tương thích với tất cả 3 `CanvasControlScheme` (`Photoshop` / `Krita` / `Hybrid`).
- **DoD:** Canvas giữ nguyên kích thước & tâm zoom (0 px reflow) khi bật/tắt flyout ở `Docked` và khi bật/tắt mọi panel ở `Floating`; kiểm tra `En`+`Vi`, `Dark`+`Light`, `640×420`; pass `cargo xtask ci`.
