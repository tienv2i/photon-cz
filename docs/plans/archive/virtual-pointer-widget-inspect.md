# Tự nhận diện nút giao diện (Widget Inspect) cho Virtual Pointer — Zero-Screenshot Agent Automation

**Trạng thái** — Đã hoàn tất cả 4 Wave, kiểm chứng bằng unit/E2E tests và live GUI QA (59 targets, 0 duplicate IDs, 0 screenshot). Đã lưu trữ vào `docs/plans/archive/`.

## Mục tiêu

Hoàn thiện khả năng **tự nhận diện vị trí và trạng thái các thành phần UI từ cây layout thật của `iced 0.14.0`** để agent (qua `photon-painter-cli` và MCP Code Mode) có thể quan sát, chọn công cụ, chỉnh tham số, thao tác menu/dialog và vẽ trên canvas chính xác **mà không cần đọc screenshot**, không chiếm chuột hệ điều hành, và không phụ thuộc OS Accessibility / Cua Driver.

## Hiện trạng nền (V1 đã có)

- `L1` (`crates/engine-ui/src/virtual_pointer.rs`): `VirtualPointerSlot`, 7 lệnh `ui.pointer.*`, struct `PointerInspectTarget`, kiểm tra `stale_layout`, idempotency, write lease.
- `L5` (`crates/ui-iced-kit/src/virtual_pointer.rs`): `VirtualPointerHost`, `VirtualPointerBridge`, `resolve_inspect_target_point()`.
- `L6` (`crates/ui-iced-painter/src/virtual_pointer_host.rs`): đồng bộ `inspect_targets` từ bridge vào `VirtualPointerSlot`.
- **Điểm khuyết**: chưa có bộ thu thập `inspect_targets` thật từ `Layout`/`Tree` (`set_inspect_targets()` chưa được gọi), `layout_rev` mới chỉ tăng khi resize, `ui.pointer.inspect` chưa có bộ lọc, và `ui.pointer.dispatch` chưa hỗ trợ `target_id`.

## Nguyên tắc kiến trúc & hiệu năng

1. **Đúng phân tầng `L1`–`L6`**: Schema/validation/protocol ở `L1` (`0%` GUI); widget bọc ngữ nghĩa + `Operation` traversal ở `L5` (`ui-iced-kit`); gắn tag đặc thù app ở `L6` (`ui-iced-painter`).
2. **Độc lập hoàn toàn với i18n (`En`/`Vi`)**: Mọi target dùng `id` ổn định (`tool.brush`, `toolbar.brush.size`, `menu.file`, `dialog.size.ok`, `canvas.stage`), không bao giờ dựa vào chuỗi dịch hay OCR.
3. **Zero-cost trên hot-path (Performance Invariant #1)**: Không thu thập/clone `inspect_targets` mỗi frame 60fps hay trong lúc vẽ nét. Chỉ duyệt cây theo cơ chế **on-demand** khi có yêu cầu `ui.pointer.inspect` hoặc `dispatch` cần resolve `target_id`.
4. **Không click mù**: Mọi target bị che bởi Modal/Menu/Popover hoặc bị cắt ngoài khung `Scrollable` phải đánh dấu `visible: false` (hoặc `occluded: true`) và từ chối thay vì đoán tọa độ.

---

## Wave 1 — Bộ thu thập `InspectTarget` & `Operation` tại `L5`

- [x] Tạo module `crates/ui-iced-kit/src/inspect.rs` (tách nhỏ, không nhồi `virtual_pointer.rs`):
  - Widget bọc siêu nhẹ `InspectTarget` (helper `inspect_target(meta, content)`) gắn `id`, `role`, `enabled`, `layer`, `value` vào mọi `Element` của `iced`.
  - Struct `CollectInspectTargets` triển khai `iced::advanced::widget::Operation`: đọc trực tiếp `layout.bounds()` theo logical px, duy trì stack `clip_rect` khi đi qua `Scrollable`/container cắt vùng nhìn, tính `effective_bounds = bounds.intersection(clip_rect)`.
  - Xử lý **Z-order & Occlusion**: duyệt cả `content.overlay(...)` để thu thập target ở lớp `modal` / `menu` / `popover` và vùng che phủ; đánh dấu `visible: false` cho các target ở lớp thấp hơn bị backdrop modal hoặc overlay che tâm hit-test.
- [x] Nâng cấp `VirtualPointerBridge` & `VirtualPointerHost`:
  - Thêm cờ `inspect_requested` (on-demand) để `VirtualPointerHost` chỉ chạy `CollectInspectTargets` đúng 1 lần trên frame `RedrawRequested` kế tiếp rồi gọi `update_inspect_targets(...)`.
  - Cập nhật `layout_rev` chính xác theo hash của tập `(id, rounded_bounds, layer, visible, enabled)` thay vì chỉ tăng khi resize cửa sổ.
- [x] Viết unit test `L5` chứng minh:
  - Thu thập đúng tọa độ logical px trên stock widget, `Scrollable` bị cắt ngoài khung (`visible: false`), và overlay/modal che nút bên dưới (`visible: false`).
  - Không chạy `Operation` khi `inspect_requested == false`.

**DoD Wave 1** — `VirtualPointerHost` thu thập được `PointerInspectTarget` thật từ cây widget đang sống, xử lý đúng clipping & occlusion, 0 chi phí khi không inspect, xanh `cargo xtask ci`, commit riêng Wave 1.

---

## Wave 2 — Gắn ID ngữ nghĩa tập trung vào `ui-iced-kit` (`L5`) & `ui-iced-painter` (`L6`)

- [x] Gắn `InspectTarget` vào các factory dùng chung ở `L5` để phủ diện rộng mà không trùng lặp mã:
  - `kit.rs` (`modal_overlay` occluder + `dialog_button` target).
  - `studio.rs` (`themed_menubar_with_chrome`, `menubar_dropdown_overlay` + occluder, `themed_document_tab_bar_with_tooltips`, `themed_options_bar_with_tooltips` với mọi `OptionControlSpec` gồm `CompactScrubber` trả `role: "scrubber"` + `value`, `themed_tool_rail_with_tooltips`, `themed_right_sidebar_with_panel_thumbs`).
  - `layers_panel.rs` (`layer.<idx>.row`), `toolbar_popover.rs` (`popover.surface` occluder).
- [x] Gắn các ID đặc thù ứng dụng ở `L6` (`workspace.rs` `canvas.stage`, `size_dialog.rs` `dialog.size.{ok,apply,cancel,reset}`) theo quy ước tên thống nhất:
  - `menu.<group>` / `menu.<group>.<item>`
  - `tool.<tool_id>` / `toolbar.<param>`
  - `tab.home` / `tab.doc.<index>` / `tab.new`
  - `sidebar.tab.<id>` / `sidebar.flyout.<id>` / `layer.<index>.row`
  - `dialog.<dialog_id>.<control>`
  - `canvas.stage`
- [x] Kiểm tra không trùng ID mơ hồ (`ambiguous_target`) trong cùng một trạng thái hiển thị.

**DoD Wave 2** — `ui.pointer.inspect` trên cửa sổ Painter sống trả về đầy đủ target cho MenuBar, ToolRail, Options Toolbar, DocumentTabBar, Sidebar/Layers, Dialog nội bộ và `canvas.stage` ở cả `En` và `Vi`, xanh `cargo xtask ci`, commit riêng Wave 2.

---

## Wave 3 — Nâng cấp giao thức `ui.pointer.*` (`L1`) cho Zero-Screenshot Workflow

- [x] Mở rộng `ui.pointer.inspect` (`crates/engine-ui/src/virtual_pointer.rs`):
  - Thêm tham số lọc tường minh trong `params_schema`: `layer` (`base` | `menu` | `popover` | `modal`), `role`, `id_prefix`, `visible_only` (bool), `include_canvas_transform` (bool) và validate unknown `layer` trả `InvalidParams`.
  - Khi `include_canvas_transform: true`, trả kèm `CanvasTransformInfo` của `canvas.stage` (`bounds`, `doc_size`, `zoom`, `pan`, `rotation_deg`, `mirror_h`).
- [x] Mở rộng `PointerAction` trong `ui.pointer.dispatch`:
  - Hỗ trợ `target_id` và `offset: [dx, dy]` thay cho `(x, y)` thô ở các action `move`, `down`, `up`, `click`, `double_click`, `right_click`, `wheel`.
  - Validate nghiêm ngặt trong `params_schema`; từ chối `stale_layout`, `target_not_found`, `ambiguous_target`, `target_hidden`, `target_disabled` với mã lỗi tường minh.
- [x] Bổ sung phản hồi hậu điều kiện nhẹ trong `PointerDispatchResult` / `ui.pointer.status` / `ui.pointer.inspect`:
  - Trả kèm `layout_rev`, `frame_id`, `active_tool`, `doc_revision`, `open_overlay` (không kèm buffer ảnh).
- [x] Đảm bảo 100% parity trên cả `photon-painter-cli` (`run` / `batch`) và MCP Code Mode (`search` + `execute`).

**DoD Wave 3** — Agent có thể gọi `ui.pointer.inspect` có lọc và `ui.pointer.dispatch` theo `target_id` qua cả CLI và MCP với đầy đủ validation & headless tests, xanh `cargo xtask ci`, commit riêng Wave 3.

---

## Wave 4 — Kiểm chứng E2E Zero-Screenshot & Nghiệm thu

- [x] Viết test tích hợp E2E chạy trọn kịch bản **0 lần đọc screenshot** (`wave4_zero_screenshot_e2e_workflow_and_matrix` tại `crates/ui-iced-painter/src/virtual_pointer_host.rs`):
  1. `ui.pointer.inspect` (lọc `id_prefix: "tool."`) → tìm `tool.brush` → `dispatch` click theo `target_id`.
  2. `ui.pointer.inspect` (lọc `id_prefix: "toolbar."`) → kéo `CompactScrubber` size theo `target_id` + `offset`.
  3. `ui.pointer.inspect` (`include_canvas_transform: true`) → xác nhận `CanvasTransformInfo` → vẽ nét qua biên tile 256 px → kiểm tra `doc_revision`.
  4. Modal mở → `inspect` (`layer: "modal"`) xác nhận các nút `base` bị đánh dấu `visible: false` và từ chối `target_hidden` → bấm nút Cancel trên modal bằng `target_id`.
- [x] Chạy kiểm chứng matrix: `En` / `Vi` × `Dark` / `Light` × `1200×800` / `640×420`.
- [x] Chạy live QA với GUI thật (`--new-window --control-port 7892`): thu thập 59 target hiển thị (10 `menu.*`, 22 `tool.*`, 10 `toolbar.*`, 3 `tab.*`, 12 `sidebar.*`, 1 `layer.*`, 1 `canvas.stage`), 0 trùng ID, click `tool.eraser` bằng `target_id` → `status=presented, active_tool=eraser`, click `menu.file` → thu thập 10 target lớp `menu`. Không đụng chuột OS.
- [x] Chuyển kế hoạch vào `docs/plans/archive/virtual-pointer-widget-inspect.md` sau khi pass `cargo xtask ci`.

## Nhật ký bàn giao

| Wave | Kết quả | CI | Commit |
| :--- | :--- | :--- | :--- |
| Wave 1 | Pass — `InspectTarget`, `CollectInspectTargets` (`Operation` + clipping + occlusion), on-demand `inspect_requested` & hash `layout_rev` | Pass (`cargo xtask ci`) | `9da8ed1` |
| Wave 2 | Pass — Semantic `InspectTarget` / `inspect_occluder` tagging across L5 (`studio`, `kit`, `layers_panel`, `toolbar_popover`) & L6 (`workspace`, `size_dialog`) | Pass (`cargo xtask ci`) | `7986e8a` |
| Wave 3 | Pass — Filtered `ui.pointer.inspect`, `CanvasTransformInfo`, `target_id` + `offset` dispatch, lightweight postconditions (`active_tool`, `doc_revision`, `open_overlay`) | Pass (`cargo xtask ci`) | `cc7933d` |
| Wave 4 | Pass — E2E zero-screenshot matrix test (`En/Vi × Dark/Light × 1200×800/640×420`) + live GUI QA (59 targets, 0 dups, `target_id` click `tool.eraser` & `menu.file`), archived plan | Pass (`cargo xtask ci`) | committed |
