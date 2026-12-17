# Plan: Native Lossless Project Format (`.pcz`), Smart Save & Auto-Save Recovery

> **Status:** Active  
> **Scope:** `L2` (`engine-painter`), `L5` (`system-dialog`), `L6` (`ui-iced-painter`)

---

## 1. Mục tiêu

1. **Định dạng dự án gốc `.pcz` (100% Lossless)**:
   - Cấu trúc ZIP chuẩn (`mimetype` = `application/x-photon-painter`, `version = 1`):
     - `manifest.json`: lưu đầy đủ `PainterDocument` (size, dpi, color_mode, background, guides, symmetry_mode, symmetry_center, alpha_channels metadata, toàn bộ cây `layers` gồm `VectorLayer`, `Vector`, `Text`, `Blend`, `Adjustment`, `GradientFill`, `SolidFill`, `Group`, `LayerEffects`, `LayerMask` metadata, `LiveShapeSpec`, `LiveBrushStroke`).
     - `surfaces/<key>.png`: lưu nguyên vẹn pixel của từng `LayerKind::Raster`, `LayerMask`, và `AlphaChannel` (dùng PNG nén, chỉ lưu vùng có dữ liệu / không lưu cache có thể tái tạo của Vector/Text/Blend/GradientFill để file siêu nhẹ!).
     - `mergedimage.png`: ảnh preview phẳng phục vụ thumbnail OS / xem nhanh.
   - Khi mở `.pcz`: đọc `manifest.json`, nạp lại các surface PNG, tự động `rebuild_cache` cho `Vector`, `Text`, `Blend`, `GradientFill`.
   - Hỗ trợ round-trip 100% không mất bất kỳ thuộc tính nào (kể cả Vector Layer container + Text + VectorBrush + LiveShape + LiveBlend + Adjustment + Layer Effects + Masks + Guides + Symmetry).
2. **Smart `File > Save` (`Ctrl+S`) & `Save As…` (`Ctrl+Shift+S`)**:
   - Đổi `painter.doc.save` (`handle_menu_save_stub` → `handle_doc_save`):
     - Nếu `doc.file_path` là `.pcz` (hoặc format lossless) → lưu trực tiếp đè lên file cũ và đặt `doc.dirty = false`.
     - Nếu `doc.file_path` chưa có (Untitled) → UI tự động mở OS Save Dialog mặc định định dạng `.pcz` (`Save As…`) thay vì báo lỗi.
   - Bổ sung `.pcz` vào bộ lọc `Open…` và `Save / Export` của `ui-iced-painter` + `system-dialog`.
3. **Auto-Save & Crash Recovery**:
   - Thư mục lưu tự động: `$XDG_DATA_HOME/photon-painter/autosave/` (hỗ trợ override qua `PHOTON_PAINTER_AUTOSAVE_DIR` cho test headless).
   - Command `painter.doc.autosave` (ghi bản nháp `.pcz` cho các document đang `dirty`), `painter.doc.listRecovery`, `painter.doc.recover`, `painter.doc.discardRecovery`.
   - Khi lưu sạch hoặc đóng document có chủ đích → tự động xóa file autosave tương ứng.
   - Ở `ui-iced-painter`: timer định kỳ (mặc định 120s) tự lưu nháp nhẹ khi có document dirty; khi khởi động nếu phát hiện file recovery thì hiện banner/trạng thái hoặc nút khôi phục nhanh.

---

## 2. Phases & Definition of Done

### Phase 1 — Lossless `.pcz` Codec & Engine I/O (`L2` `engine-painter`)
- Tạo module mới `crates/engine-painter/src/pcz.rs` (≤ ~300 LOC, `0%` GUI, `unsafe_code = "forbid"`).
- Cài đặt `write_pcz_file(doc, path)` và `open_pcz_file(path, doc_id)` + `is_pcz_file(path)`.
- Nối vào `open_document_from_path` và `save_document_to_path` trong `crates/engine-painter/src/io.rs`.
- **DoD**: Headless round-trip tests cho document đầy đủ: Raster + Vector Layer container (Shape + Text + VectorBrush) + Live Blend + Adjustment + Layer Mask + Layer Effects + Guides + Symmetry + Alpha Channel; verify pixel & metadata khớp 100%; `cargo xtask ci` xanh.

### Phase 2 — Smart Save & Auto-Save Recovery Engine (`L2` `engine-painter`)
- Tạo `crates/engine-painter/src/autosave.rs` (≤ ~250 LOC): `default_autosave_dir()`, `save_recovery_snapshot()`, `list_recovery_files()`, `recover_document()`, `clear_recovery_file()`.
- Nâng cấp `painter.doc.save` (`handlers.rs`) trả `{ "needs_path": true }` hoặc lỗi rõ ràng ở headless, đồng thời dọn autosave khi save thành công và khi `painter.doc.close`.
- Đăng ký commands `painter.doc.autosave`, `painter.doc.listRecovery`, `painter.doc.recover`, `painter.doc.discardRecovery` trong `commands/doc.rs` + i18n `En`/`Vi`.
- **DoD**: Headless tests trên `Session` cho Save, Auto-save, Recover sau giả lập crash, Discard, và tự dọn khi Close/Save; `cargo xtask ci` xanh.

### Phase 3 — UI File Dialogs (`.pcz`), Smart `Ctrl+S` & Auto-Save Timer (`L6` `ui-iced-painter`)
- Cập nhật `dialog_handlers.rs` / `studio_handlers.rs` / `menus.rs`:
  - `File > Open…` hỗ trợ `.pcz`.
  - `File > Save` (`Ctrl+S`): nếu active doc chưa có `file_path`, tự động mở OS Save dialog mặc định `.pcz`!
  - `File > Save As…` (`Ctrl+Shift+S`): mở OS Save dialog mặc định `.pcz` (kèm `.ora`, `.psd`, `.svg`, `.png`, `.jpg`, `.webp`, `.pdf`).
  - Gắn periodic autosave tick (không chặn UI) + kiểm tra recovery khi khởi động.
- **DoD**: `cargo xtask ci` xanh (đủ i18n `En`/`Vi` parity tests + UI tests).

### Phase 4 — Live App Vision QA, Archive & Push
- Chạy `photon-painter` thật + `photon-painter-cli --attach`: tạo doc phức tạp (Vector Layer + Shape + Text + VectorBrush + Raster), lưu `.pcz`, đóng doc, mở lại từ `.pcz`, kiểm tra bằng Vision QA (so sánh trước/sau mở `.pcz`, menu `File > Save / Save As`, Layers panel `En` + `Vi`).
- Archive plan vào `docs/plans/archive/pcz-project-and-autosave.md`, commit & `git push origin main`.
