# Plan: Nâng cấp Toàn diện Công cụ Gradient, Options Toolbar & Live Gradient Widget

- **Status:** Active (Pending execution)
- **References:**
  - `photon-cz`: `crates/engine-painter/src/{gradient.rs,paint_handlers.rs,tools.rs,mask.rs,commands/paint.rs,i18n.rs}`, `crates/ui-kit/src/{studio.rs,icons.rs}`, `crates/ui-iced-kit/src/{studio.rs,image_stage.rs}`, `crates/ui-iced-painter/src/{options_snapshot.rs,input.rs,lib.rs,menus.rs}`.
  - `../photon-painter`: `crates/ui-components/src/gradient_ui.rs` (`UiGradientStop`, `gradient_preset_dropdown`, `show_gradient_editor_dialog`, `show_gradient_manager_dialog`, `paint_gradient_swatch`, `sample_gradient`).
  - `../photocraft`: `crates/ui-egui/src/tools/gradient_ui/{bar.rs,editor.rs,live_overlay.rs,stops.rs,tool.rs}`, `crates/compose/src/gradient_fill.rs`, `crates/engine-core/src/presets/gradients.rs`.
- **Attribution trailer:** Các commit tham khảo/port từ `photocraft` kèm trailer `Based-on: photocraft v0.24.4 (e90d70d04a)`.

---

## 1. Phân tích hiện trạng vs chuẩn Photoshop / `photon-painter` / `photocraft`

### Đã có ở `photon-cz`
- 5 hình dạng cơ bản (`Linear`, `Radial`, `Reflected`, `Angle`, `Diamond`) trong `gradient.rs` và `mask.rs`.
- 4 preset cố định (`FgToBg`, `FgToTransparent`, `BlackToWhite`, `Rainbow`), `Reverse`, `Opacity`, 2 ô màu `FG`/`BG`, kéo `Shift` khoá góc `45°`, `Space` dịch chuyển vector.

### Những thiếu sót cốt lõi cần hoàn thiện
1. **Mô hình dữ liệu Multi-Stop & Interpolation**:
   - Chưa hỗ trợ danh sách **Color Stops** & **Opacity Stops** tuỳ ý (`pos: 0.0..=1.0`, `color`, `midpoint: 0.05..=0.95`), chưa có **Custom Gradient Presets** lưu trữ bền vững.
   - Chưa có **Dither** (nhiễu chống banding trên ảnh 8-bit) và chưa có lựa chọn không gian nội suy **Method** (`Perceptual` / Oklab, `Linear`, `Classic` sRGB).
   - Chưa có **Blend Mode** (gồm cả `Behind`, tự động làm mờ các chế độ màu khi vẽ trên Layer Mask như `photocraft #18634`) và tuỳ chọn **Transparency** (bật/tắt kênh alpha của gradient).
2. **Options Toolbar chưa trực quan chuẩn Photoshop / `photocraft`**:
   - Đang dùng 2 dropdown chữ (`Linear ▾` + `FG → BG ▾`) thay vì **dải màu Gradient Swatch thực tế** (vẽ trên nền checkerboard) + mũi tên `▾` mở **Preset Popover** và **5 nút icon Segmented** cho 5 kiểu (`Linear`, `Radial`, `Angle`, `Reflected`, `Diamond`).
   - Chưa có nút **Gradient Editor** (click thẳng vào dải màu swatch để chỉnh từng stop màu/alpha).
3. **Chưa có Live Non-Destructive Gradient & On-Canvas Interactive Stops**:
   - Hiện tại kéo Gradient luôn rasterize chết xuống pixel khi nhả chuột (`Classic`), chưa có chế độ **`Gradient` (Live Fill Layer)** cho phép kéo chỉnh trực tiếp điểm đầu/cuối, thêm/kéo/xoá từng Color Stop & Midpoint ngay trên canvas bằng GPU preview mượt 60 FPS, rồi `Enter` chốt hoặc giữ nguyên non-destructive.

---

## 2. Thiết kế Bố cục Options Toolbar Mục tiêu (Chuẩn `UI_GUIDELINES.md` §2 & §4)

Thanh Options 1 hàng cao `32 px`, mọi control cao `24 px`, bọc trong horizontal `scrollable` (không tràn ở `640×420` đến `4K`, đủ độ rộng cho `En` + `Vi`):

```text
[Gradient] | [Mode: Gradient / Classic ▾] | [██████ Gradient Swatch][▾] | [Lin|Rad|Ang|Ref|Dia] | [Blend Mode ▾] | [Opacity 100%] | [⇄] [Dither] [Transparency] | [Method ▾] | [FG ■] [BG ■]
```

Chi tiết từng cụm:
1. **Chế độ (`Mode`)**: Dropdown gọn `Gradient` (Live non-destructive) / `Classic` (vẽ thẳng vào raster/mask). Khi đang chọn một Live Gradient Layer, hiển thị `Gradient` và khoá gọn (giống `photocraft/bar.rs`).
2. **Split Gradient Swatch Trigger (`~112×24 px`)**:
   - **Thân trái (`92 px`)**: Vẽ dải màu multi-stop thực tế trên nền checkerboard (tự đảo chiều khi `Reverse` bật, phản ánh `FG`/`BG` live). Click mở **Gradient Editor Dialog**.
   - **Nút mũi tên phải (`20 px`, `ChevronDown`)**: Mở **Gradient Preset Popover** (dùng chung `ToolbarPopover` với clamp viewport, nhóm `Basics` / `Warm` / `Cool` / `Pastel` / `Custom`, ô tìm kiếm, preview từng preset, nút `New Preset` & `Manage`).
3. **5 nút kiểu Gradient dạng Segmented (`5 × 24 px`, `spacing = 0`, chung viền `1 px`)**:
   - `Linear`, `Radial`, `Angle`, `Reflected`, `Diamond` — dùng 5 `IconId` riêng + tooltip `En`/`Vi` (1-click chuyển kiểu ngay).
4. **Blend Mode + Opacity**:
   - `Blend Mode ▾` (hiển thị khi ở `Classic` hoặc đang vẽ lên Mask; tự disable `Hue`/`Saturation`/`Color`/`Luminosity`/`DarkerColor`/`LighterColor`/`Behind` khi mục tiêu là Mask/Channel).
   - `CompactScrubber` `Opacity` (`1..100%`, rộng `96 px` cho `En`/`Vi`).
5. **Toggles & Method**:
   - `Reverse` (`IconAction` `Ghost` `24×24` toggle có active state), `Dither` (`Toggle` hoặc `IconAction` toggle), `Transparency` (`Toggle`), và `Method ▾` (`Perceptual` / `Classic` / `Linear`).
6. **Quick Color Swatches**:
   - Giữ cặp `FG [■]` và `BG [■]` (`OptionControlSpec::ColorSwatch`) để đổi màu nhanh cho các preset phụ thuộc `FG`/`BG`.

---

## 3. Kế hoạch Thực thi theo Wave / Phase

### Wave 1 — Multi-Stop Engine, Dither, Method, Blend Mode & Presets (`L2` `engine-painter`)
- **Files:** `crates/engine-painter/src/{gradient.rs,gradient_presets.rs,paint_handlers.rs,tools.rs,mask.rs,commands/paint.rs,i18n.rs}` (mỗi file ≤ ~300 LOC)
- **Công việc:**
  - Nâng cấp `gradient.rs`: thêm `GradientStop { pos: f32, color: StopColor, midpoint: f32 }` (`StopColor::Fixed(Rgba8) | Foreground | Background`), `AlphaStop { pos: f32, alpha: f32, midpoint: f32 }`, `GradientMethod { Perceptual, Linear, Classic }`, `dither: bool`, `transparency: bool`, `blend_mode: BrushBlendMode`.
  - Bổ sung bộ mẫu `sample_gradient_stops(stops, alpha_stops, fg, bg, t, method, transparency)` + triangular dithering cho 8-bit.
  - Tạo `gradient_presets.rs` với bộ preset tích hợp phân nhóm (`Basics`, `Sky`, `Warm`, `Neon`, `Monochrome`) + CRUD Custom Presets (`painter.gradient.preset.save` / `delete` / `rename`).
  - Cập nhật `painter.gradient.set` và `painter.tool.gradient` hỗ trợ đầy đủ `stops`, `alpha_stops`, `dither`, `transparency`, `method`, `blend_mode` (tôn trọng giới hạn Mask/Selection/LockAlpha/ChannelMask) + i18n `En`/`Vi`.
- **DoD:** Headless tests cho nội suy multi-stop (có midpoint + `FG`/`BG` dynamic stops), Perceptual vs Classic, Dither, Blend Mode trên Raster & Mask, CRUD Custom Presets + Undo/Redo; pass `cargo xtask ci`.

### Wave 2 — Gradient Swatch Widget, Segmented Style Bar & Preset Popover (`L1` + `L4` + `L5` + `L6`)
- **Files:** `crates/engine-ui/src/lib.rs`, `crates/ui-kit/src/{icons.rs,studio.rs}`, `crates/ui-iced-kit/src/{studio.rs,gradient_swatch.rs,gradient_popover.rs}`, `crates/ui-iced-painter/src/{options_snapshot.rs,snapshot.rs,studio_handlers.rs}`
- **Công việc:**
  - Thêm 5 icon kiểu gradient (`GradientLinear`, `GradientRadial`, `GradientAngle`, `GradientReflected`, `GradientDiamond`) ở `L1`/`L4`.
  - Thêm `OptionControlSpec::GradientSwatchTrigger` (`stops`, `reverse`, `open`, `tooltip`) và `OptionControlSpec::SegmentedIcons` ở `L4` (`ui-kit`).
  - Xây widget `gradient_swatch` (vẽ dải màu multi-stop mượt trên nền checkerboard bằng quad/shader) và `gradient_preset_popover` (`L5` `ui-iced-kit`, clamp gọn trên `640×420`, zero spurious scrollbar, ô tìm kiếm, phân nhóm, preview từng preset).
  - Nâng cấp `build_gradient_options` trong `options_snapshot.rs` theo đúng bố cục §2; đồng bộ Menu `Layer` / `Edit` parity.
- **DoD:** Unit tests tính toán clamp popover + render swatch + `En`/`Vi` + `Dark`/`Light` + `640×420`; pass `cargo xtask ci`.

### Wave 3 — Gradient Editor Dialog (`Pattern C`) & Preset Manager (`L2` + `L4` + `L5` + `L6`)
- **Files:** `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/gradient_editor.rs`, `crates/ui-iced-painter/src/{dialog_handlers.rs,studio_handlers.rs,lib.rs}`
- **Công việc:**
  - Xây dựng **Gradient Editor Dialog** (dùng chuẩn `Pattern C` top-left anchored, không nhảy header khi resize, hoạt động tốt trên `640×420`, hỗ trợ cả chuột & cảm ứng `Event::Touch`):
    - Thanh Ramp tương tác: **Opacity Stops** ở cạnh trên, **Color Stops** ở cạnh dưới, **Midpoint diamonds** ở giữa 2 stop liền kề.
    - Click vào cạnh trống để thêm stop mới (lấy màu nội suy tại vị trí click); kéo stop ngang để đổi `Location (0–100%)`; kéo dọc ra khỏi thanh (hoặc bấm `Delete`) để xoá stop (giữ tối thiểu 2 stop).
    - Cụm chi tiết stop đang chọn: `ColorSwatch` (mở Color Picker), `Hex`, `Opacity %`, `Location %`, `Midpoint %`, nút `Reverse`, `Save as Preset`.
  - Nối click vào thân Gradient Swatch trên Options Toolbar và nút `Manage...` trong Preset Popover để mở Dialog.
- **DoD:** Unit tests cho thêm/kéo/xoá/sort stop, lưu preset mới, `OK`/`Cancel` rollback sạch; pass `cargo xtask ci`.

### Wave 4 — Live Non-Destructive Gradient Fill Layer & On-Canvas Interactive Widget (`L2` + `L5` + `L6`)
- **Files:** `crates/engine-painter/src/{doc.rs,compose.rs,gradient_layer.rs}`, `crates/ui-iced-kit/src/image_stage.rs`, `crates/ui-iced-painter/src/{input.rs,lib.rs,menus.rs}`
- **Công việc:**
  - Thêm `LayerKind::GradientFill(GradientLayerData)` (lưu `kind`, `start`, `end`, `stops`, `alpha_stops`, `reverse`, `dither`, `method`, `scale`, kèm `TiledSurface` cache + `Rasterize` hỗ trợ chuyển sang Raster layer).
  - Vẽ **On-Canvas Live Gradient Widget** trên `InteractiveImageStage` (`L5`):
    - Thanh trục gradient + 2 điểm mút kéo được + các điểm tròn **Color Stop** hiển thị đúng màu thực + chấm **Midpoint**.
    - Kéo điểm đầu/cuối hoặc kéo stop chạy **hot-path live preview** (proxy/viewport theo `AGENTS.md` §5, không gọi `refresh_snapshot()` mỗi frame!), commit full-res khi nhả chuột.
    - Click lên trục để thêm stop mới ngay trên canvas; double-click stop mở Color Picker; kéo stop ra xa trục để xoá; `Shift` khoá góc `45°`; `Space+Drag` di chuyển cả trục gradient; `Enter` chốt / `Esc` huỷ.
  - Bổ sung `Layer > New Fill Layer > Gradient...` vào Top Menu Bar (100% Menu/CLI/MCP parity).
- **DoD:** Headless tests cho `GradientFill` layer compose/translate/rasterize + Undo/Redo, test tương tác canvas widget (kéo endpoint, kéo stop, thêm/xoá stop, `Shift`/`Space`); kiểm tra trực quan `En`+`Vi`, `Dark`+`Light`; pass `cargo xtask ci`.
