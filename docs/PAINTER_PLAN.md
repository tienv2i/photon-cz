# PhotonCZ Painter — Kế hoạch Triển khai Hiện hành (Bước 2 → Bước 5)

> **Ngày cập nhật**: `2026-12-08`
> **Bản tham chiếu nguồn (`photocraft`)**: `photocraft v0.24.2` — commit `921d1e60721e083a208eed38a8dc457ba61dcc98`
> **Quy ước commit**: Mọi commit port/tham chiếu từ `photocraft` bắt buộc ghi trailer `Based-on: photocraft v0.24.2 (921d1e60721e)`.
> **Kế hoạch cũ đã hoàn thành (A–G, Bước 0 & Bước 1)**: [docs/archive/PAINTER_ROADMAP_PHASE_A_G_AND_STEP1.md](archive/PAINTER_ROADMAP_PHASE_A_G_AND_STEP1.md).
> **Đặc tả kỹ thuật hiện hành**: [docs/PAINTER_SPEC_AND_ROADMAP.md](PAINTER_SPEC_AND_ROADMAP.md).

---

## Nguyên tắc Bắt buộc Cho Mọi Bước
1. **`iced + wgpu` duy nhất**: `0%` phụ thuộc `egui`/`eframe`/`glow` trên `photoncz-painter` và `ui-iced-painter`.
2. **Engine-first & CLI Parity**: Toàn bộ state/nghiệp vụ đặt ở `L0`–`L3` (`engine-painter`), kiểm thử headless 100% và chạy được qua `photon-cz-cli --profile painter`.
3. **100% Menu & i18n Parity**: Mọi hành động mới đều có mục tương ứng trên Top Menu Bar, đủ bản dịch `En` + `Vi`, tuân thủ Icon-First + Tooltip-Only.
4. **Cổng kiểm tra bắt buộc**: `cargo xtask ci` (fmt + layers + clippy `-D warnings` + toàn bộ unit/integration tests) phải xanh 100% trước khi kết thúc từng bước.

---

## Bước 2 — Chỉnh sửa Không phá hủy: Layer Mask, Clipping Mask, Adjustment Layer & Layer Effects ✅ *(Hoàn thành — `3e783e3`)*

**Mục tiêu**: Nâng `photoncz-painter` từ ứng dụng vẽ đa lớp thành trình chỉnh sửa ảnh không phá hủy thực thụ.
**Tham chiếu `photocraft`**: `crates/doc/src/{layer_tree.rs, adjust.rs, effects.rs}`, `crates/psd`.

### Hạng mục
1. **`LayerMask` (Mặt nạ Lớp 8-bit không phá hủy)**
   - Cấu trúc `LayerMask` dựa trên tile 8-bit `256×256` (`enabled`, `inverted`, `density`, `linked`) gắn trên `LayerNode`.
   - Chế độ chọn mục tiêu chỉnh sửa trên layer đang chọn: vẽ/tẩy/tô/gradient trực tiếp vào **Layer Content** hay **Layer Mask** (kèm khung focus rõ ràng trên panel `Layers`).
   - Lệnh Engine (`painter.mask.{add, remove, apply, invert, toggle, setTarget, fromSelection}`) + UI trong panel `Layers` và menu `Layer → Layer Mask`.
   - Đồng bộ đọc/ghi `.psd` (channel `-2`) và `.ora`.
2. **`Clipping Mask`**
   - Cờ `clip_to_below` trên `LayerNode`, xử lý trong CPU compositor (`compose.rs`) cắt alpha theo base layer bên dưới.
   - Lệnh `painter.layer.toggleClippingMask` + phím tắt `Ctrl+Alt+G` + mục menu `Layer → Create/Release Clipping Mask` + hiển thị mũi tên thụt lề trên panel `Layers`.
   - Đồng bộ đọc/ghi `.psd` (`clipping` byte).
3. **`LayerKind::Adjustment` (Lớp Điều chỉnh Không phá hủy)**
   - Biến `Brightness/Contrast`, `Levels`, `Hue/Saturation`, `Curves`, `Invert` thành `LayerKind::Adjustment(AdjustmentData)` áp dụng trực tiếp trong quá trình compose (tôn trọng `LayerMask`, `opacity`, `blend_mode`, `clip_to_below`).
   - Chỉnh sửa lại thông số bất kỳ lúc nào qua panel **Properties** (live update, 1 bước Undo khi kết thúc kéo/xác nhận).
   - Lệnh `painter.layer.addAdjustment` & `painter.layer.updateAdjustment` + menu `Layer → New Adjustment Layer` + tương thích `.psd`.
4. **`Layer Effects` cơ bản**
   - Hỗ trợ `Drop Shadow`, `Stroke`, `Color Overlay`, `Outer Glow` gắn trên `LayerNode` (non-destructive, bật/tắt độc lập).
   - Dialog/Panel cấu hình Layer Effects + menu `Layer → Layer Style`.

### Tiêu chí Hoàn thành (DoD)
- Test headless chứng minh: paint vào `LayerMask` chỉ ẩn/hiện pixel không mất dữ liệu gốc; `Apply Mask` đốt mask vào alpha; `Clipping Mask` cắt đúng theo base layer; `AdjustmentLayer` đổi thông số nhiều lần không gây suy hao pixel; round-trip `.psd` bảo toàn mask & clipping.
- `cargo xtask ci` xanh hoàn toàn.

---

## Bước 3 — Free Transform (`Ctrl+T`), Quản lý Layer Đầy đủ & Sidebar Tương tác Thật ✅ *(Hoàn thành — `80f1b31`, `48bf23e`, `bebd525`)*

**Mục tiêu**: Hoàn thiện thao tác bố cục/biến đổi trực quan và biến các tab Sidebar chỉ-đọc thành công cụ tương tác đầy đủ.
**Tham chiếu `photocraft`**: `crates/ops`, `crates/doc`.

### Hạng mục
1. **Free Transform (`Ctrl+T`)**
   - `ActiveTransformSession` trong `engine-painter` (Scale, Rotate, Flip H/V, Skew, đổi tâm pivot, bilinear/bicubic resampling) + hỗ trợ Raster, Vector, Text và Selection.
   - Khung bounding box 8 tay nắm góc/cạnh + tay nắm xoay + tâm pivot trên `InteractiveImageStage` (`L5 ui-iced-kit`).
   - Preview thời gian thực khi kéo, `Shift` khóa tỷ lệ, `Enter` commit 1 bước Undo, `Esc` hủy sạch.
2. **Thao tác Quản lý Layer Đầy đủ**
   - Kéo thả sắp xếp thứ tự layer và kéo vào/ra `Group` trong panel `Layers`.
   - `Duplicate Layer` (`Ctrl+J`), `Merge Down` (`Ctrl+E`), `Merge Visible` (`Ctrl+Shift+E`), `Flatten Image`, `Group Layers` (`Ctrl+G`), `Ungroup` (`Ctrl+Shift+G`), `Lock Alpha` & `Lock Layer`.
3. **Biến các Panel Sidebar thành Tương tác Thật**
   - **History Panel**: hiển thị danh sách bước lịch sử từ `Session::history`; bấm vào bất kỳ dòng nào để nhảy thẳng tới mốc Undo/Redo đó.
   - **Channels Panel**: bật/tắt hiển thị & chỉnh sửa từng kênh `R/G/B/A`.
   - **Paths Panel**: danh sách các path đã lưu; chọn, ẩn/hiện, xóa, Fill Path, Stroke Path, Make Selection.
   - **Navigator & Rulers/Guides**: minimap kéo pan + hiển thị viewport box; thước đo viền canvas (`Ctrl+R`), kéo tạo Guide từ thước, khóa/xóa Guides và nối thật logic **Snapping** (`show_guides`/`snap_enabled`).

### Tiêu chí Hoàn thành (DoD)
- Test headless + UI test cho Free Transform (`begin/update/commit/cancel` + 1-step Undo), các lệnh Merge/Duplicate/Group/Lock, nhảy mốc History và Snap to Guides.
- `cargo xtask ci` xanh hoàn toàn.

---

## Bước 4 — Nâng cấp Brush Engine & Trải nghiệm Vẽ / Text Trực tiếp ✅ *(Hoàn thành — `839ae26`, `9c15734`)*

**Mục tiêu**: Nâng chất lượng nét vẽ kỹ thuật số lên chuẩn studio và cải thiện thao tác biên tập chữ.
**Tham chiếu `photocraft`**: `crates/paint/src/{brush.rs, stroke.rs, symmetry.rs}`, `crates/text`.

### Hạng mục
1. **Stroke Smoothing (Stabilizer)**: bộ lọc làm mượt đường chuột/bút vẽ theo thời gian thực (`smoothing` `0..100%`, chế độ `catch-up` khi nhả chuột).
2. **Brush Dynamics & Cursor Preview**:
   - Thông số `angle`, `roundness`, `spacing`, `scatter`, size/opacity/angle jitter (theo tốc độ/ngẫu nhiên/pressure), hỗ trợ texture/sampled tips.
   - Vòng tròn preview đầu cọ thời gian thực trên `InteractiveImageStage` phản ánh đúng `size`, `angle`, `roundness` và tỉ lệ zoom hiện tại.
3. **Symmetry Painting (`symmetry.rs`)**: vẽ đối xứng dọc, ngang, 4 góc và xuyên tâm/mandala với đường trục trực quan trên canvas.
4. **Inline Text Editing**: gõ và chỉnh sửa trực tiếp multi-line có IME ngay tại vị trí `Text` layer trên canvas (font, size, leading, tracking, alignment, color cập nhật tức thì), giữ modal `Add Text Layer...` làm fallback/CLI parity.

### Tiêu chí Hoàn thành (DoD)
- Unit tests cho Stabilizer, Dynamics deterministic seed, Symmetry mirror/radial dab generation và Inline Text editing.
- `cargo xtask ci` xanh hoàn toàn.

---

## Bước 5 — Hiệu năng Ảnh Lớn & Tính năng Nhiếp ảnh Chuyên sâu (Dài hạn)

**Mục tiêu**: Đảm bảo thao tác mượt mà trên ảnh `4K–16K` nhiều lớp và mở rộng sang workflow nhiếp ảnh.
**Tham chiếu `photocraft`**: `crates/raster/src/spill.rs`, `crates/color`, `crates/raw`.

### Hạng mục
1. ✅ **Dirty-Tile GPU Compositing & Mip Pyramid** *(Hoàn thành — `31093eb`)*:
   - Chỉ composite và upload lên GPU các tile `256×256` bẩn (`dirty tiles`) thay vì flatten lại toàn khung hình khi vẽ/chỉnh sửa trên ảnh lớn (`dirty_tiles.rs`, `gpu_cache.rs`).
   - Tận dụng mip-pyramid (`codecs` `L1`) khi hiển thị thu nhỏ.
2. ✅ **Quản lý RAM Lịch sử Undo (`spill`)** *(Hoàn thành — `31093eb`)*:
   - Nén tile zlib / giới hạn bộ nhớ lịch sử và spill ra đĩa tạm (`TileSpillStore` trong `spill.rs`), kèm lệnh `painter.memory.stats` & `painter.memory.purgeHistory` (`Edit → Purge History`).
3. ⏳ **Bit-depth 16-bit/32f, Quản lý Màu ICC & RAW Import** *(tùy chọn theo nhu cầu — để mở cho tương lai)*:
   - Pipeline 16-bit integer / 32-bit float linear, chuyển đổi profile ICC (`sRGB`/`Display P3`/`AdobeRGB`) và đọc ảnh RAW máy ảnh.

---

## Danh mục Dọn Nợ Kỹ thuật Xen Kẽ (Opportunistic Refactoring)
Khi chạm vào các file vượt ngưỡng ~300 dòng của [AGENTS.md](../AGENTS.md), tách gọn theo submodule rõ ràng:
- ✅ [crates/engine-painter/src/commands/](../crates/engine-painter/src/commands/mod.rs) — đã tách theo nhóm domain (`mod.rs`, `doc.rs`, `layer.rs`, `paint.rs`, `selection.rs`, `filter.rs`, `vector.rs`).
- ✅ [crates/engine-painter/src/retouch_handlers.rs](../crates/engine-painter/src/retouch_handlers.rs) — đã tách toàn bộ unit tests sang [retouch_tests.rs](../crates/engine-painter/src/retouch_tests.rs).
- ✅ [crates/ui-iced-painter/src/studio_handlers.rs](../crates/ui-iced-painter/src/studio_handlers.rs) & [crates/ui-iced-painter/src/sidebar_snapshot.rs](../crates/ui-iced-painter/src/sidebar_snapshot.rs) — đã tách thành `studio_handlers.rs` + `dialog_handlers.rs` và `sidebar_snapshot.rs` + `options_snapshot.rs`.
