# Plan: Hoàn thiện System Clipboard, `Ctrl+Alt+N`, `New Document` Clipboard & Photoshop Paste

- **Status:** Active
- **Scope:** `L2` (`engine-painter`) + `L4` (`ui-kit`) + `L5` (`system-dialog`, `ui-iced-kit`) + `L6` (`ui-iced-painter`)

---

## Mục tiêu

1. **System Clipboard 2 chiều chính xác pixel (`L5` `system-dialog`)**:
   - Dùng `arboard` trên persistent background worker thread (giữ sống dữ liệu clipboard trên Linux X11/Wayland, không block UI thread).
   - Straight RGBA8 bit-exact, chuẩn hoá pixel `a == 0` → `[0, 0, 0, 0]`, nhận biết roundtrip nội bộ qua `content_hash` để bảo toàn `offset_x, offset_y`.
2. **Phím tắt thống nhất, 0% xung đột trên cả 3 `CanvasControlScheme`**:
   - `Ctrl+N` (`!shift && !alt`) → `New Document`
   - `Ctrl+Alt+N` (`!shift && alt`) → `New from Clipboard` (chạy cả ở Splash lẫn khi mở doc)
   - `Ctrl+Shift+N` (`shift && !alt`) → `New Layer` (giữ nguyên)
   - `Ctrl+Shift+C` → `Copy Merged`
   - `Ctrl+Shift+V` → `Paste in Place`
3. **Paste chuẩn Photoshop (không flatten, không crop biên)**:
   - Luôn tạo raster layer mới chèn **ngay trên `active_layer_id`** trong cùng container (kế thừa `clipping_mask` nếu active layer đang clipped).
   - Không cắt xén pixel vượt biên canvas (`TiledSurface` giữ đủ kích thước gốc).
   - `Paste` (`Ctrl+V`): căn giữa `selection.bounds()` (và bỏ selection) hoặc căn giữa canvas theo tọa độ nguyên `i32`.
   - `Paste in Place` (`Ctrl+Shift+V`): giữ nguyên `(offset_x, offset_y)` cho copy nội bộ.
   - `Copy` hỗ trợ cả Vector/Shape/Text layer; tôn trọng `ColorMode::Grayscale8`.
4. **Hộp thoại `New Document` (`Ctrl+N`) có 2 chế độ Clipboard**:
   - Preset card `Clipboard` (`W × H px`, `72 PPI`) để lấy kích thước tạo tài liệu trống.
   - Nút `From Clipboard` ở footer để tạo thẳng tài liệu từ pixel clipboard.

---

## Phases & DoD

### Phase 1 — Engine Clipboard Ops, Non-Destructive Paste & `New Document` Clipboard Preset (`L2`)
- **Files:** `crates/engine-painter/src/{tools.rs,selection_handlers.rs,new_doc_handlers.rs,commands/selection.rs,commands/doc.rs,i18n.rs,tests.rs}`
- **DoD:** Headless tests cho `copy` (raster + vector), `copyMerged`, `paste` (chèn trên active layer, không flatten, không crop biên, căn giữa selection/canvas, grayscale), `pasteInPlace`, `clipboard.set`, `newDocDialog.selectPreset("clipboard")`, `newFromClipboard` đóng modal; pass `cargo xtask ci`.

### Phase 2 — Persistent System Clipboard Worker (`L5` `system-dialog`)
- **Files:** `Cargo.toml`, `crates/system-dialog/{Cargo.toml,src/lib.rs,src/clipboard.rs}`
- **DoD:** Persistent `arboard` worker thread, straight RGBA8 sanitize (`a == 0`), unit tests; pass `cargo xtask ci`.

### Phase 3 — UI Integration, `New Document` Button & Shortcuts (`L4` + `L5` + `L6`)
- **Files:** `crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/{studio.rs,new_document.rs}`, `crates/ui-iced-painter/src/{lib.rs,shortcuts.rs,menus.rs,splash_snapshot.rs,snapshot.rs,dialog_handlers.rs,studio_handlers.rs}`
- **DoD:** System clipboard sync on-demand 2 chiều, `Ctrl+Alt+N` / `Ctrl+Shift+C` / `Ctrl+Shift+V` / `New Document` card + footer button, tests đủ 3 `CanvasControlScheme` + `En`/`Vi`; pass `cargo xtask ci`.
