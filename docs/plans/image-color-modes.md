# Plan: Hoàn thiện Hệ thống Chế độ Màu (`Image > Mode`: RGB 8/16-bit, CMYK, Grayscale)

- **Status:** Active (Pending execution)
- **References:**
  - `crates/engine-painter/src/{doc.rs,handlers.rs,compose.rs,channels.rs,surface.rs,i18n.rs}`.
  - `crates/ui-iced-painter/src/{menus.rs,sidebar_snapshot.rs,gpu_cache.rs}`.

---

## Vấn đề hiện tại

- `painter.doc.setColorMode` (`handlers.rs:1072`) hiện mới chỉ đổi mỗi trường metadata `doc.color_mode = mode`, **không biến đổi hình ảnh hiển thị hay dữ liệu pixel**:
  - Chuyển sang **`Grayscale (8-bit)`** ảnh trên canvas vẫn còn nguyên màu, vẽ cọ vẫn ra màu, bảng `Channels` chưa thu về 1 kênh `Gray`.
  - Chuyển sang **`CMYK (8-bit)`** chưa áp dụng mô phỏng không gian màu CMYK (soft-proof / gamut clamp) và bảng `Channels` chưa tách 4 kênh `C / M / Y / K`.
  - Chuyển sang **`RGB 16-bit`** chưa đồng bộ hiển thị thông số trên Status Bar / Title / Export PNG 16-bit.

---

## Kế hoạch thực thi theo Phase

### Phase 1 — Chuyển đổi Pixel & Compositor theo `ColorMode` (`L2` `engine-painter`)
- **Files:** `crates/engine-painter/src/{color_mode_ops.rs,handlers.rs,compose.rs,paint.rs,tests.rs}` (giữ mỗi file ≤ ~300 LOC)
- **Công việc:**
  1. **`Grayscale8`**:
     - Khi đổi sang `Grayscale8` (`undoable: true`, `journal: true`), chuyển toàn bộ raster layers, vector `fill_color`/`stroke.color`, text `color` sang độ sáng `luma = 0.2126 R + 0.7152 G + 0.0722 B` (r=g=b=luma, giữ alpha).
     - Trong `paint.rs` / `compose.rs`: khi `doc.color_mode == Grayscale8`, mọi thao tác vẽ mới (Brush, Fill, Gradient, Shape) tự động ép màu đầu vào sang luminance để không thể vẽ màu lên tài liệu Grayscale.
  2. **`Cmyk8`**:
     - Trong `compose.rs` (hoặc hàm chuyển đổi `rgb_to_cmyk_gamut`): áp dụng chuyển đổi không gian màu RGB → CMYK → sRGB soft-proof (hoặc lưu chuẩn CMYK gamut) khi chuyển sang `Cmyk8` và khi composite để ảnh phản ánh đúng màu in CMYK.
  3. **`Rgb16`**:
     - Hỗ trợ lưu trạng thái 16-bit/channel trên `PainterDocument`, hiển thị rõ `(RGB/16)` trên tiêu đề tab/status bar và hỗ trợ xuất PNG 16-bit ở `codecs` (`L1`).
- **DoD:** Headless tests cho `RGB8 ↔ Grayscale8` (bao gồm vẽ cọ trên tài liệu Grayscale ra đúng xám + Undo/Redo khôi phục lại màu gốc!), `RGB8 ↔ Cmyk8`, và `Rgb16`; pass `cargo xtask ci`.

### Phase 2 — Đồng bộ Bảng `Channels`, Status Bar & Export (`L2` + `L5` + `L6`)
- **Files:** `crates/engine-painter/src/channels.rs`, `crates/ui-iced-painter/src/{sidebar_snapshot.rs,snapshot.rs,menus.rs}`, `crates/codecs/src/encode.rs`
- **Công việc:**
  1. **Bảng `Channels` động theo `ColorMode`**:
     - `Grayscale8`: chỉ hiện kênh `Gray` (+ Alpha channels nếu có).
     - `Cmyk8`: hiện `CMYK`, `Cyan`, `Magenta`, `Yellow`, `Black` kèm thumbnail từng kênh tách màu CMYK thực tế và chế độ solo grayscale từng kênh.
     - `Rgb8` / `Rgb16`: giữ `RGB`, `R`, `G`, `B`.
  2. **Status Bar & Document Tab**: hiển thị nhãn chế độ màu hiện tại (`RGB/8`, `RGB/16`, `CMYK/8`, `Gray/8`) rõ ràng ở cả `En` + `Vi`.
  3. **Export Parity**: xuất PNG grayscale / 16-bit đúng chuẩn từ `codecs` (`L1`).
- **DoD:** Kiểm chứng trực quan cả `En` + `Vi`, `Dark` + `Light` khi đổi giữa 4 chế độ trong `Image > Mode`; pass `cargo xtask ci`.
