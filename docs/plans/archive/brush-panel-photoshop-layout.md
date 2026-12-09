# Plan: Nâng cấp Brush Studio sang Floating Panel 2 Cột chuẩn Photoshop / PhotoCraft (`F5`)

- **Status:** Active (Pending execution)
- **References:**
  - `../photocraft`: `crates/ui-egui/src/panels/{brush_panel.rs,brush_settings.rs,brush_sections.rs,brush_preview.rs}`.
  - `photon-cz`: `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/{brush_settings.rs,brush_settings_preview.rs,brush_settings_controls.rs,studio.rs}`, `crates/ui-iced-painter/src/{components/workspace.rs,sidebar_snapshot.rs,studio_handlers.rs,shortcuts.rs,menus.rs}`.
  - Liên quan: [floating-right-sidebar.md](floating-right-sidebar.md) (dùng chung nguyên tắc overlay không đẩy canvas).

---

## Vấn đề hiện tại

- `Brush Settings` và `Brushes` đang bị nhét vào cột flyout dọc `248 px` inline (đẩy/co canvas mỗi khi mở).
- Bề rộng `248 px` quá hẹp: 2 thanh scrubber phải chen chúc nhau, nhãn tiếng Việt chật, dải **Live Stroke Preview** quá ngắn khó nhìn rõ độ bóp 2 đầu & scatter.
- Toàn bộ 5 nhóm Dynamics bị dàn phẳng 1 cột cuộn dọc dài thay vì tách danh sách mục (có checkbox bật/tắt) bên trái + chi tiết bên phải như Photoshop / PhotoCraft.

---

## Kiến trúc & Bố cục Mục tiêu (Chuẩn Photoshop `F5` / PhotoCraft)

1. **Floating / Non-Reflowing Panel (`~480×440 px`, tự clamp trên `640×420`)**:
   - **Không phải Modal Dialog** (không chặn canvas — người dùng vừa kéo slider vừa vẽ thử trực tiếp trên canvas ngay lập tức).
   - **Phủ nổi (Overlay) sát bên trái Right Sidebar** (không đẩy/co canvas), kéo di chuyển được theo header (tuỳ chọn) hoặc neo gọn bên phải, đóng bằng `F5` / nút `×` / `Esc`.
   - Phím tắt chuẩn **`F5`** bật/tắt nhanh panel + nút `Brush Settings` trên Brush Toolbar & Brush Popover + Menu `Window > Brush Settings` / `Window > Brushes`.
2. **Header 2 Tab phẳng ăn liền thân panel**:
   - **`[ Brush Settings | Brushes ]`** (tab phẳng, không dùng button nền xanh nổi `surface_selected`, active dùng nền `surface` + vạch mảnh `2 px` màu `accent`).
   - Nút đóng `×` (`Ghost`) ở góc phải header.
3. **Tab 1 — `Brush Settings` (Bố cục 2 cột + Dải Stroke Preview đáy full-width)**:
   - **Cột trái (`~156 px`) — Danh sách Section có checkbox bật/tắt nhanh**:
     1. `Brush Tip Shape` (luôn bật — chọn để chỉnh `Tip`, `Size`, `Hardness`, `Spacing`, `Angle`, `Roundness`, `Follow Direction`).
     2. `[✓] Taper` (bật/tắt nhanh Taper 2 đầu — chỉnh `Start Taper`, `End Taper`, `Tip Size`, `Fade Opacity`).
     3. `[✓] Shape Dynamics` (bật/tắt nhanh — chỉnh `Size Jitter`, `Angle Jitter`, `Roundness Jitter`).
     4. `[✓] Scattering` (bật/tắt nhanh — chỉnh `Scatter`, `Count`).
     5. `[✓] Color Dynamics` (bật/tắt nhanh — chỉnh `FG/BG Jitter`, `Hue Jitter`).
     6. `[✓] Transfer` (bật/tắt nhanh — chỉnh `Opacity Jitter`, `Flow`).
     7. `[✓] Smoothing` (bật/tắt nhanh — chỉnh `Smoothing`, `Catch Up`).
   - **Cột phải (`~308 px`) — Chi tiết đúng 1 Section đang chọn**:
     - Slider/scrubber 1 cột rộng rãi (`Length::Fill`), hiển thị trọn vẹn nhãn `En` + `Vi` và giá trị rõ ràng, không phải cuộn dài ngoằng.
   - **Dải đáy full-width (`~464 × 68 px`) — Live Stroke Preview**:
     - Vẽ thử sóng sin mượt toàn chiều rộng panel, cập nhật tức thì (0 ms lag, hot-path) khi kéo bất kỳ slider hay bật/tắt checkbox section nào.
4. **Tab 2 — `Brushes` (Thư viện Preset thoáng rộng)**:
   - Ô tìm kiếm nhanh + nút `New Preset`, `Duplicate`, `Reset` ở góc trên.
   - Danh sách/lưới phân nhóm `Built-in` / `Custom` với preview đầu cọ / nét cọ rõ ràng, không còn phải chia diện tích với 11 thanh kéo dynamics.
   - Hỗ trợ đổi tên preset tuỳ chỉnh tại chỗ (double-click) và bảo vệ phím `Delete` không xoá nhầm preset (`photocraft #17650/#17655/#17657`).

---

## Phases & Definition of Done

### Phase 1 — Engine Section Enable Flags & State (`L2` `engine-painter` + `L4` `ui-kit`)
- **Files:** `crates/engine-painter/src/{tools.rs,paint_handlers.rs,commands/paint.rs,i18n.rs}`, `crates/ui-kit/src/studio.rs`
- **Công việc:**
  - Thêm trạng thái bật/tắt nhanh theo section (hoặc map trực tiếp lên giá trị/cờ enable không làm mất giá trị slider cũ khi tạm tắt checkbox: `taper_enabled`, `shape_dynamics_enabled`, `scattering_enabled`, `color_dynamics_enabled`, `transfer_enabled`, `smoothing_enabled`, mặc định `true` khi có thông số > 0, `#[serde(default)]` tương thích ngược).
  - Thêm `BrushPanelTab { Settings, Presets }` và `BrushSettingsSection` (`TipShape`, `Taper`, `ShapeDynamics`, `Scattering`, `ColorDynamics`, `Transfer`, `Smoothing`) ở `L4` (`ui-kit`, `0%` GUI).
  - Đủ i18n `En` + `Vi` cho 7 tên mục section và 2 tab.
- **DoD:** Headless tests kiểm tra bật/tắt checkbox section bảo toàn giá trị slider và phản ánh đúng khi vẽ nét; pass `cargo xtask ci`.

### Phase 2 — Widget Floating Brush Panel 2 Cột (`L5` `ui-iced-kit`)
- **Files:** `crates/ui-iced-kit/src/{brush_panel.rs,brush_settings.rs,brush_settings_preview.rs,brush_settings_controls.rs,lib.rs}` (mỗi file ≤ ~300 LOC)
- **Công việc:**
  - Xây dựng `floating_brush_panel_overlay` (`~480×440 px`, tự clamp gọn gàng trên cửa sổ `640×420`, `opaque` chặn click xuyên xuống canvas nhưng **không có backdrop khoá canvas** để vừa kéo slider vừa vẽ thử ngay!).
  - Dựng header 2 tab phẳng `[Brush Settings | Brushes]` + nút đóng `×`.
  - Dựng bố cục 2 cột trong `Brush Settings` (cột trái `156 px` danh sách 7 section + checkbox; cột phải `308 px` chi tiết section đang chọn) + dải đáy full-width `Live Stroke Preview` (`68 px`).
  - Dựng tab `Brushes` với ô lọc, phân nhóm `Built-in`/`Custom`, nút tạo/nhân bản/reset.
- **DoD:** Unit tests tính toán clamp vị trí/kích thước trên `1080p` và `640×420`; zero spurious scrollbar khi đủ chỗ; pass `cargo xtask ci`.

### Phase 3 — Tích hợp `ui-iced-painter`, Phím tắt `F5` & Dọn Flyout Cũ (`L6`)
- **Files:** `crates/ui-iced-painter/src/{lib.rs,snapshot.rs,components/workspace.rs,studio_handlers.rs,shortcuts.rs,sidebar_snapshot.rs,options_snapshot.rs,menus.rs}`
- **Công việc:**
  - Gắn `floating_brush_panel_overlay` trong `workspace.rs` (mở không đẩy canvas, vẽ thử được ngay trên canvas khi panel đang mở!).
  - Gắn phím tắt **`F5`** bật/tắt panel (`shortcuts.rs`, kiểm tra không xung đột 3 `CanvasControlScheme`).
  - Kết nối nút `Brush Settings` trên Brush Toolbar, nút Settings trong Brush Popover, icon Brushes/Brush Settings trên Sidebar phải, và Menu `Window > Brush Settings` / `Window > Brushes` cùng mở đúng tab tương ứng của Floating Brush Panel.
  - Đảm bảo kéo slider / bấm checkbox section chạy hot-path mượt, không rebuild menu/thumbnails.
- **DoD:** Kiểm chứng trực quan `En` + `Vi`, `Dark` + `Light`, `640×420`; vẽ thử trực tiếp trên canvas khi panel đang mở; pass `cargo xtask ci`.
