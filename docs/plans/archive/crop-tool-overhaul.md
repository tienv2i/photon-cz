# Plan: Sửa lỗi toàn diện & Nâng cấp Crop Tool

## 1. Kết quả kiểm tra trực tiếp & Phân tích lỗi hiện tại

Đã kiểm tra mã nguồn (`L2`–`L6`) và chạy test trực tiếp trên ứng dụng GUI (`photon-painter` + `photon-painter-cli --attach` + `ui.pointer.*` + `screenshot`). Tổng hợp **8 nhóm lỗi**:

1. **Không thể di chuyển hoặc resize khung crop (Lỗi nghiêm trọng — đã tái hiện trực tiếp)**:
   - `crates/ui-iced-painter/src/input.rs` (`on_stage_move_inner`, ~L1116): chỉ gọi `step_drag_box_move()` khi `self.drag_box.is_some()`.
   - Khi nhấn vào handle hoặc vùng bên trong khung crop, `try_begin_crop_drag()` set `self.crop_drag = Some(...)` và `return Task::none()` (không set `drag_box`). Do đó nhánh xử lý `self.crop_drag` trong `step_drag_box_move()` không bao giờ được gọi.
2. **Options Toolbar của Crop gần như trống**:
   - `crates/ui-iced-painter/src/options_snapshot.rs` (~L227): chỉ có duy nhất 1 dropdown `crop.ratio` với 6 preset cứng (`free`, `original`, `1:1`, `4:3`, `16:9`, `3:2`).
   - Thiếu hoàn toàn: checkbox cho phép crop ngoài canvas, `X/Y`, `Width` (`px/%` + lock), `Height` (`px/%` + lock), `Ratio` (nhập phân số/thập phân + lock).
   - Nút `Áp dụng` / `Hủy` luôn bật (`enabled: true`) ngay cả khi chưa có khung crop.
3. **Không hỗ trợ crop ra ngoài khung canvas (ở cả `L2`, `L4`, `L5`)**:
   - `crates/engine-painter/src/doc.rs` (`crop_to_with_options`, ~L1060): luôn giao với biên canvas cũ (`crop_rect.intersect(&PixelRect::from_size(self.size))`), nên tọa độ âm hoặc lớn hơn `width`/`height` đều bị cắt bỏ.
   - `crates/ui-kit/src/crop_overlay.rs`: `CropRect::from_xywh` / `from_corners` kẹp cứng về `[0..doc_w, 0..doc_h]`.
   - `crates/ui-iced-kit/src/image_stage.rs` (`draw_crop_overlay`, ~L2374): kẹp cứng UV `.clamp(0.0, 1.0)`, không thể vẽ khung/handle ngoài canvas; gây lệch giữa khung thực tế và khung hiển thị khi kéo từ ngoài vào.
4. **Click đơn tạo khung toàn canvas là dead code (đã tái hiện trực tiếp)**:
   - `crates/ui-iced-painter/src/input.rs` (~L2110): `finish_crop_drag_box()` chỉ được gọi khi `bw >= 2.0 || bh >= 2.0`, khiến nhánh `else if self.crop_draft.is_none()` bên trong không bao giờ chạy.
5. **Sai bán kính hit-test handle ở chế độ `Vừa khung` (Fit to View)**:
   - `input.rs` (~L889) và `lib.rs` (~L616) dùng `doc.zoom_override.unwrap_or(1.0)` thay vì zoom hiệu dụng (`compute_fit_zoom(stage_size)`), khiến handle rất khó bấm trên ảnh lớn (4K/8K) và quá lớn trên ảnh nhỏ.
6. **Đổi tỷ lệ không cập nhật khung đang có & không hỗ trợ phân số/thập phân tùy ý**:
   - `painter.crop.set` (`paint_handlers.rs` ~L628) chỉ chấp nhận 6 chuỗi cứng và không đồng bộ lại khung crop hiện tại.
7. **Lỗi vòng đời trạng thái khung crop (phím tắt / đổi tab / lưu trữ sai tầng)**:
   - Chuyển sang/rời Crop bằng phím tắt (`C`, `B`, `V`...) không gọi `enter_crop_tool()` và không dọn `crop_draft`.
   - `lib.rs` (~L679) vẽ `crop_overlay_uv` mà không kiểm tra `active_tool == PainterTool::Crop` → đổi sang Brush bằng phím `B` vẫn dính khung crop trên màn hình.
   - `crop_draft` nằm ở `L6` (`PainterApp`), không đồng bộ theo document và không điều khiển được từ CLI/MCP.
8. **Lỗi hiển thị trực quan của Crop Overlay**:
   - Lưới 1/3 và viền trắng tàng hình trên nền canvas trắng (cần nét kép tương phản tối + sáng).
   - Khi xoay view (`m.is_rotated()`), lớp phủ tối bên ngoài khung crop biến mất.
   - Chưa hỗ trợ double-click vào bên trong khung crop để commit nhanh.

---

## 2. Thiết kế bộ thông số & Quy tắc tương tác

Bố cục Options Toolbar (1 hàng cuộn ngang, chiều cao control `24 px`, tuân thủ `docs/UI_GUIDELINES.md`):

```text
[Crop] | [ ] Ngoài canvas | X: [ 0 ] / Y: [ 0 ] | W: [ 800 ][px/%][🔒] | H: [ 600 ][px/%][🔒] | Ratio: [ 4:3 ][🔒]  ...  [✓ Áp dụng] [⊘ Hủy]
```

### Quy tắc toán học & tương tác giữa các ràng buộc

- **Allow Outside Canvas (`allow_outside: bool`, mặc định `false`)**:
  - `false`: kẹp `X ∈ [0, doc_w - W]`, `Y ∈ [0, doc_h - H]`, `W ∈ [1, doc_w]`, `H ∈ [1, doc_h]`. Khi chuyển từ `true -> false`, tự động kẹp khung hiện tại vào trong canvas.
  - `true`: cho phép `X, Y` âm và `X + W > doc_w`, `Y + H > doc_h` (giới hạn `W, H ∈ [1, MAX_CANVAS_SIDE]`). Khi commit, vùng mở rộng là nền trong suốt, nội dung cũ dịch đúng theo `(-x0, -y0)`.
- **X / Y (`px`)**: `CompactScrubber` (kéo nhanh hoặc click nhập số). Chỉnh `X`/`Y` sẽ tịnh tiến khung crop, giữ nguyên `W`, `H`.
- **Width / Height (`px` hoặc `%` độc lập) + Lock (`lock_width`, `lock_height`)**:
  - Đổi đơn vị `px <-> %` quy đổi theo `doc.width` / `doc.height` mà không làm thay đổi khung thực tế.
  - Khi `lock_width = true`: kéo handle không đổi được bề rộng; đổi `Height` hoặc `Ratio` giữ cố định `Width`.
  - Khi `lock_height = true`: tương tự cho chiều cao.
  - Khi cả `lock_width` và `lock_height` đều bật: khung có kích thước cố định (chỉ di chuyển được, không resize được); tự động tắt `lock_ratio` để tránh mâu thuẫn `W / H = R`.
- **Ratio (hỗ trợ phân số `a:b`, `a/b` hoặc thập phân `1.5`, `1.777`, `free`, `original`) + Lock (`lock_ratio`)**:
  - Chấp nhận `16:9`, `16/9`, `2.39:1`, `1.5`, `1,5`, `0.75`, `original`, `free`/rỗng; từ chối `<= 0`, chia `0`, `NaN`/rỗng sai định dạng (`EngineError::InvalidParams`).
  - Nhập tỷ lệ hợp lệ → tự bật `lock_ratio = true` và cập nhật lại khung crop hiện tại quanh tâm (tôn trọng `allow_outside` và `lock_width`/`lock_height`).
  - Khi `lock_ratio = true`: chỉnh `W` tự tính `H = W / R`, chỉnh `H` tự tính `W = H * R`, kéo handle giữ đúng tỷ lệ `R`. Nếu trước đó cả `lock_width` và `lock_height` đang bật, bật `lock_ratio` sẽ mở khóa `lock_height`.
  - Khi `lock_ratio = false`: ô `Ratio` hiển thị tỷ lệ hiện hành của khung (rút gọn phân số chuẩn nếu khớp, hoặc 2 chữ số thập phân) để người dùng có thể bấm `Lock` khóa ngay.

---

## 3. Kế hoạch triển khai theo từng Phase

### Phase 1 — Engine Core (`L2` `engine-painter`) & CLI/MCP Parity
- **Files**: `crates/engine-painter/src/tools.rs`, `doc.rs`, `paint_handlers.rs`, `selection_handlers.rs`, `commands/paint.rs`, `commands/doc.rs`, `i18n.rs`.
- **Công việc**:
  1. Thêm `CropUnit` (`Px`, `Percent`), `parse_crop_ratio()`, `format_crop_ratio()` và mở rộng trạng thái crop trong `PainterState` (`crop_allow_outside`, `crop_width_unit`, `crop_height_unit`, `crop_lock_width`, `crop_lock_height`, `crop_lock_ratio`, `crop_ratio`, `crop_rect: Option<[f64; 4]>` theo doc/session).
  2. Mở rộng `PainterDocument::crop_to_with_options(rect, preserve_pixels, allow_outside)` hỗ trợ cắt mở rộng ngoài biên canvas (tọa độ âm / lớn hơn kích thước gốc, giữ nguyên `preserve_pixels`, cập nhật đúng layers, masks, alpha channels, guides, selection).
  3. Cập nhật schema & handler cho `painter.crop.set` (nhận `allow_outside`, `x`, `y`, `width`, `height`, `width_unit`, `height_unit`, `lock_width`, `lock_height`, `ratio`, `lock_ratio`, `preserve_pixels`) và `painter.doc.crop` (thêm `allow_outside`). Đảm bảo validate chặt chẽ (`EngineError::InvalidParams`).
  4. Bổ sung đầy đủ i18n `En` + `Vi` cho toàn bộ nhãn/tooltip mới trong `i18n.rs`.
- **DoD**:
  - Unit test headless trên `Session` cho: parser phân số/thập phân/invalid, các tổ hợp lock `W`/`H`/`Ratio`, chuyển đổi `px/%`, `painter.doc.crop` với `allow_outside: true/false` (tọa độ âm, mở rộng lớn hơn canvas, kiểm tra dịch chuyển pixel/guides/selection), kiểm tra i18n `En`+`Vi` và `params_schema`.
  - Pass `cargo xtask ci`.

### Phase 2 — Pure Geometry (`L4` `ui-kit`) & Shared Widgets (`L1`/`L4`/`L5`)
- **Files**: `crates/engine-ui/src/lib.rs`, `crates/ui-kit/src/icons.rs`, `crates/ui-kit/src/crop_overlay.rs`, `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/studio.rs`, `crates/ui-iced-kit/src/image_stage.rs`.
- **Công việc**:
  1. Thêm `IconId::Unlock` (`L1` + SVG path trong `L4` `icons.rs`) để nút khóa hiển thị rõ trạng thái khóa / mở khóa.
  2. Nâng cấp `crates/ui-kit/src/crop_overlay.rs`: thêm `CropConstraints { allow_outside, lock_width, lock_height, locked_ratio }`, bỏ kẹp cứng khi `allow_outside == true`, cập nhật `apply_crop_handle_drag()` xử lý đủ 8 handles + `Move` dưới các ràng buộc lock, tính đúng `outside_shade_rects` khi khung vượt biên.
  3. Thêm `OptionControlSpec::TextInput` trong `L4` (`ui-kit/src/studio.rs`) và widget tương ứng (`24 px`, `surface_alt`, `1 px` border, submit on Enter/blur) trong `L5` (`ui-iced-kit/src/studio.rs`).
  4. Nâng cấp `draw_crop_overlay()` trong `L5` (`image_stage.rs`):
     - Bỏ `.clamp(0.0, 1.0)` cho khung, lưới 1/3 và 8 handles (chỉ clamp phần shade vào vùng canvas `[0..1]`).
     - Vẽ viền & lưới 1/3 có độ tương phản kép (tối + sáng) nhìn rõ trên mọi nền.
     - Hiển thị rõ phần khung nằm ngoài canvas.
- **DoD**:
  - Unit test trong `ui-kit` cho `CropRect` ngoài biên, drag 8 handles + `Move` với mọi tổ hợp `lock_width`/`lock_height`/`lock_ratio`/`allow_outside`, và test render `OptionControlSpec::TextInput`.
  - Pass `cargo xtask ci`.

### Phase 3 — Painter Shell Integration & Interaction Fixes (`L6` `ui-iced-painter`)
- **Files**: `crates/ui-iced-painter/src/input.rs`, `options_snapshot.rs`, `studio_handlers.rs`, `shortcuts.rs`, `lib.rs`.
- **Công việc**:
  1. **Sửa lỗi move & resize**: trong `on_stage_move_inner`, gọi `step_drag_box_move` khi `self.crop_drag.is_some() || self.drag_box.is_some()`. Giữ hot-path mượt (không gọi `refresh_snapshot()` mỗi frame kéo; cập nhật toolbar khi thả chuột).
  2. **Sửa click đơn & double-click**: gọi `finish_crop_drag_box` cho mọi lần thả chuột của `PainterTool::Crop` (click đơn tạo khung toàn canvas); double-click trong khung crop sẽ commit.
  3. **Sửa hit-test zoom**: truyền `effective_zoom` (`doc.zoom_override.unwrap_or_else(|| compute_fit_zoom(stage_size))`) vào `try_begin_crop_drag` và cursor hover trong `lib.rs`.
  4. **Sửa lifecycle**: đồng bộ vào/ra Crop tool cho mọi nguồn (ToolRail, phím tắt `C`/`B`/`V`..., đổi tab document), chỉ render `crop_overlay_uv` khi `active_tool == PainterTool::Crop`.
  5. **Xây dựng đầy đủ Options Toolbar Crop** trong `options_snapshot.rs`: `[ ] Ngoài canvas`, `X / Y`, `Width [px/%][lock]`, `Height [px/%][lock]`, `Ratio [input][lock]`, và bật/tắt `Áp dụng`/`Hủy` theo trạng thái có khung crop. Đảm bảo độ rộng control không cắt chữ ở cả `En` và `Vi`.
- **DoD**:
  - Unit test trong `ui-iced-painter` phủ: kéo tạo khung, click đơn tạo khung toàn canvas, di chuyển khung, resize 8 handles, khóa W/H/Ratio, nhập thông số trên toolbar, crop ngoài canvas, đổi tool bằng phím tắt (`C` -> `B`), đổi tab, chế độ Fit to View.
  - Test trực tiếp trên GUI (`photon-painter --new-window --control-port ...` + `ui.pointer.*` + `screenshot`) kiểm chứng cả `En` + `Vi`, `Dark` + `Light`, và xác nhận toàn bộ 8 lỗi đều đã hết.
  - Pass `cargo xtask ci`.
