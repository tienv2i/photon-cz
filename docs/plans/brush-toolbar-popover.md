# Plan: Toolbar Popover (Photoshop-style) & Brush Toolbar Standardization

- **Status:** Active (Plan mode — pending execution)
- **References:**
  - `../photon-painter`: `crates/gui/src/app/toolbar.rs` (Brush Studio 3-surface toolbar), `crates/ui-components/src/brush_studio.rs` (`brush_preset_dropdown`), `crates/ui-components/src/brush_ui.rs` (`paint_brush_tip_preview`, `brush_preset_picker`), `crates/ui-components/src/options_toolbar_ui.rs` (`render_brush_scalars_and_symmetry_bar`).
  - `../photocraft` `v0.24.4 (e90d70d04a)`: `#17657` (hiển thị tiêu đề nhóm khi lọc preset), `#17650/#17655` (phím `Delete` không xoá nhầm preset, double-click đổi tên tại chỗ), `#17659` (nút Brush Settings đặt ngay cạnh Size/Brush Picker).
  - `photon-cz`: `crates/ui-kit/src/studio.rs` (`OptionControlSpec`, `OptionsBarSpec`), `crates/ui-iced-kit/src/{studio.rs,tool_flyout.rs,lib.rs}`, `crates/ui-iced-painter/src/{options_snapshot.rs,components/workspace.rs,studio_handlers.rs,shortcuts.rs}`.

---

## Mục tiêu & Quyết định đã chốt

1. **Primitive Popover "nửa menu – nửa dialog" dùng chung cho Options Toolbar (`ui-iced-kit`, `L5`)**:
   - **Bật/tắt kiểu Menu / Dropdown**:
     - Click vào nút trigger trên Options Toolbar để mở; neo ngay bên dưới trigger và tự kẹp (clamp) trong biên viewport để không tràn cửa sổ.
     - **Không có titlebar, không có nút đóng `×`, không có nút OK/Cancel**.
     - **Tự đóng** khi click ra ngoài vùng popover (transparent backdrop), nhấn `Esc`, click lại chính nút trigger, hoặc mở một menu/popover khác.
     - **Không tự đóng khi tương tác bên trong**: kéo `CompactScrubber`/slider, gõ ô lọc/search, bấm toggle/checkbox bên trong vẫn giữ popover mở để chỉnh liên tục (live preview trên canvas).
   - **Nội dung tự do kiểu Dialog / Options Panel**:
     - Bề mặt nổi (`surface` + viền `1 px` + bo góc mềm từ `DesignTokens` + đổ bóng nhẹ), kích thước lớn hơn dropdown thường (`~260–340 px`, hỗ trợ scroll dọc khi cần).
     - Cho phép bố cục widget tự do (scrubber, preview đầu cọ, ô tìm kiếm, danh sách/lưới preset phân nhóm, nút hành động phụ…) thay vì chỉ là `pick_list` chữ thuần.
   - Thiết kế tổng quát để sau Brush có thể tái sử dụng ngay cho Gradient, Shape, Fill/Stroke, Symmetry, v.v.

2. **Chuẩn hoá lại Brush Toolbar (`ui-iced-painter`, học `../photon-painter`, giữ 100% chức năng hiện có)**:
   - Thay `pick_list` chữ thuần của `brush.preset` bằng **Brush Picker Trigger** hiển thị **[preview đầu cọ + tên preset + mũi tên `▼`]**.
   - Click trigger mở **Brush Popover** lớn:
     - Chỉnh nhanh thông số đầu cọ (`Size`, `Hardness`, tùy mở rộng `Spacing`/`Roundness`/`Angle`) + lối tắt mở Brush Settings / Manage Presets.
     - Ô lọc nhanh + danh sách preset phân nhóm (Built-in / Custom) có **thumbnail preview đầu cọ** trực quan và đánh dấu preset đang chọn.
   - Giữ đủ 100% chức năng hiện có trên thanh Options Toolbar 1 dòng (`24 px`), đúng chuẩn `DesignTokens` / Ghost button / `CompactScrubber` / i18n `En`+`Vi` / Menu parity:
     - `Brush Picker Trigger` (Popover) + `Brush Settings` (icon Ghost) + `Eraser` toggle (icon Ghost) `|` `Blend Mode` (khi ở `Brush`) `|` `Size`, `Hardness`, `Opacity`, `Flow`, `Smoothing` `|` `Symmetry` (`Mode` + `N` khi `Radial` + `Reset center` khi đang bật).

3. **Điểm tinh chỉnh trước khi code (mặc định khuyến nghị)**:
   - *Size & Hardness*: Mặc định giữ scrubber ngoài thanh **và** có thêm trong Brush Popover (giữ thao tác nhanh kiểu `photon-painter` + đồng bộ kiểu Photoshop); có thể chuyển sang gộp hẳn vào Popover nếu muốn thanh gọn tối đa.
   - *Phạm vi Popover đợt đầu*: Áp dụng trước cho **Brush Preset / Tip Picker**; các cụm khác (`Brush Settings/Dynamics`, `Symmetry`, `Gradient`, `Shape`) mở rộng ở Wave sau trên cùng primitive.

---

## Kiến trúc theo Layer

### `L2` `engine-painter` (i18n)
- Bổ sung key i18n `En` + `Vi` (không hardcode string ở `L5`/`L6`) cho Brush Popover: placeholder tìm kiếm preset, nhãn nhóm (`Built-in` / `Custom`), tooltip trigger và các nút tắt trong popover.
- Giữ nguyên toàn bộ command hiện có (`painter.brushes.select`, `painter.brush.set`, `painter.tool.select`, `painter.symmetry.set`, `painter.view.toggleSidebarFlyout`); không đổi hành vi engine.

### `L4` `ui-kit` (`0%` GUI)
- Mở rộng `OptionControlSpec` (`crates/ui-kit/src/studio.rs`): thêm variant `PopoverTrigger` (hoặc `BrushPresetTrigger`) mang `id`, nhãn, tooltip, trạng thái `open`/`enabled`, và dữ liệu preview thuần (`BrushTipPreviewSpec`: `is_square`, `hardness`, `roundness`, `angle_deg`, `is_eraser`).
- Định nghĩa `BrushPopoverSpec` thuần dữ liệu (active preset, danh sách preset phân nhóm kèm `BrushTipPreviewSpec`, giá trị quick scalars, chuỗi i18n đã `tr()`).

### `L5` `ui-iced-kit`
- **`toolbar_popover.rs`** (≤ ~300 LOC):
  - Primitive `toolbar_popover_overlay` dùng chung: nhận `anchor_rect` (hoặc `(x, y)`), kích thước khung, `content: Element`, callback `on_dismiss`.
  - Hỗ trợ: auto-clamp theo viewport, backdrop trong suốt đóng khi click ngoài, chặn event click xuyên xuống canvas/toolbar khi thao tác bên trong khung popover.
- **`brush_popover.rs`** (≤ ~300 LOC):
  - Renderer vector `brush_tip_preview` (round/square, hardness halo, roundness, angle — tham khảo `paint_brush_tip_preview` của `../photon-painter`).
  - Layout nội dung Brush Popover: quick scrubbers (`Size`, `Hardness`), ô tìm kiếm/filter, danh sách preset phân nhóm có thumbnail preview đầu cọ và thanh cuộn dọc.
- **`studio.rs`**:
  - Render `PopoverTrigger` trên Options Bar (`24 px`, `surface_alt` + `1 px` border + chevron + preview đầu cọ), đo/báo vị trí neo để mở popover đúng dưới trigger.

### `L6` `ui-iced-painter`
- **`options_snapshot.rs`**: cập nhật `build_brush_options` dùng `PopoverTrigger` thay cho `Dropdown` chữ thuần ở `brush.preset`; giữ nguyên đủ chức năng và độ rộng an toàn cho cả `En` và `Vi`.
- **State & input (`lib.rs`, `studio_handlers.rs`, `shortcuts.rs`, `components/workspace.rs`)**:
  - Lưu `active_toolbar_popover: Option<String>` + `brush_preset_filter: String` + anchor bounds trong UI state (không nhét vào `Mutex<Session>`).
  - Mount `toolbar_popover_overlay` trong `workspace.rs`.
  - Tự đóng popover khi nhấn `Esc`, click ngoài, đổi tool, mở top menu hoặc mở modal dialog.

---

## Phases & Definition of Done

### Phase 1 — Shared `ToolbarPopover` primitive (`L4` + `L5`)
- **Files:** `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/{toolbar_popover.rs,studio.rs,lib.rs}`.
- **DoD:**
  - `toolbar_popover_overlay` hoạt động độc lập: neo dưới trigger, tự clamp trong viewport, không có nút tắt/titlebar, đóng khi click ngoài hoặc `Esc`, giữ mở khi kéo scrubber / nhập text bên trong.
  - Unit tests cho tính toán clamp vị trí popover (cạnh trái/phải/dưới viewport) và layer check sạch (`cargo xtask ci`).

### Phase 2 — Brush Tip Preview & `BrushPopover` content (`L2` i18n + `L4` + `L5`)
- **Files:** `crates/engine-painter/src/**/i18n.rs`, `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/{brush_popover.rs,lib.rs}`.
- **DoD:**
  - Render được preview đầu cọ vector (round/square, hardness, roundness, angle) trên cả trigger `24 px` lẫn từng dòng preset trong popover.
  - Popover chứa quick scrubbers (`Size`, `Hardness`), ô lọc preset, danh sách phân nhóm Built-in / Custom, lối tắt Brush Settings.
  - 100% nhãn qua `tr()` với đủ `En` + `Vi`, không clip chữ, có unit test kiểm tra i18n keys.
  - Pass `cargo xtask ci`.

### Phase 3 — Chuẩn hoá Brush Toolbar & tích hợp vào `ui-iced-painter` (`L6`)
- **Files:** `crates/ui-iced-painter/src/{options_snapshot.rs,snapshot.rs,studio_handlers.rs,shortcuts.rs,components/workspace.rs,lib.rs}`.
- **DoD:**
  - Thay `brush.preset` dropdown thuần bằng `Brush Picker Trigger` + `BrushPopover`.
  - Giữ đủ 100% chức năng hiện có (`Brush Settings`, `Eraser`, `Blend Mode`, `Size`, `Hardness`, `Opacity`, `Flow`, `Smoothing`, `Symmetry` + `Radial N` + `Reset center`).
  - Đóng popover tự động khi bấm `Esc`, click ngoài, đổi tool, mở menu hoặc mở dialog; không rò rỉ click vẽ xuống canvas khi click ra ngoài để đóng.
  - Kiểm tra hiển thị cả `En` và `Vi`; pass `cargo xtask ci`.

### Phase 4 — (Tuỳ chọn / Mở rộng) Áp dụng `ToolbarPopover` cho các cụm khác
- Mở rộng cùng primitive cho `Symmetry` options / `Brush Dynamics` quick popover hoặc các tool khác (`Gradient`, `Shape`) mà không phải viết lại cơ chế overlay.
