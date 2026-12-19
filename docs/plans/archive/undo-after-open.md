# Undo lần chỉnh sửa đầu tiên sau Open làm mất tài liệu active

**Đã hoàn tất · Ưu tiên cao** — Đã sửa ở Phase 1 (`f64592e`) và kiểm chứng đầy đủ bằng headless tests, CLI (`Coral-Moon.pcz`), GUI `Ctrl+Z` unit test và tiến trình GUI sống (`--attach`). Không có sai khác pixel.

## Bằng chứng và cách tái hiện

Mở Coral-Moon.pcz (800 × 1000) trong Session mới. Chỉnh sửa một lần, Undo rồi export. Mong đợi tài liệu gốc vẫn active, ảnh xuất giống trước chỉnh sửa. Cả bốn ca đều lỗi ở bước export.

```text
error: command `painter.doc.export` is disabled: no active painter document
```

Bộ thử cục bộ nằm ở `/mnt/data/bloom/Undo-repro.zip`. Chạy từ gốc repo, dùng thư mục tạm vì các kịch bản cùng ghi after-undo.png. Mỗi lần gọi CLI tạo một Session riêng.

```bash
cargo build -p photon-painter-cli
cli="$PWD/target/debug/photon-painter-cli"
work=$(mktemp -d)
cp /mnt/data/bloom/Undo-repro/{Coral-Moon.pcz,*.json} "$work/"
(
  cd "$work" || exit 1
  for f in resize.json crop.json crop-keep.json rename.json; do
    echo "$f"
    "$cli" batch "$f" && mv after-undo.png "${f%.json}-undo.png"
  done
)
```

| Kịch bản | Thao tác đầu tiên | Export nếu thêm Redo ngay sau Undo |
| --- | --- | --- |
| resize.json | Resize exact, Lanczos | 400 × 500 |
| crop.json | Crop (100,80) đến (700,800), preserve_pixels=false | 600 × 720 |
| crop-keep.json | Cùng vùng, preserve_pixels=true | 600 × 720 |
| rename.json | Đổi tên layer thành Test | 800 × 1000 |

Đối chứng đã chạy thành công với cả bốn ca khi thêm một lần đổi tên layer thành Next trước Undo. Export giữ kích thước sau thao tác thứ nhất. Chưa đối chiếu pixel hay tên layer trong các ca đối chứng.

## Phase 1 — Khoanh vùng và sửa mốc History

- [x] Viết test headless trên Session với fixture tự tạo, không phụ thuộc đường dẫn máy. Xác nhận lỗi trước khi sửa (`documents.len() == 0, active_id == None` — mất tài liệu, không chỉ mất focus).
- [x] Kiểm chứng giả thuyết tại `83c3df0` và phát hiện thêm đường dẫn async file-open của GUI (`crates/ui-iced-painter/src/file_open.rs`) cũng đẩy tài liệu trực tiếp ngoài Undo.
- [x] Bảo đảm Undo về trạng thái vừa mở, giữ Open ngoài danh sách Undo (`Session::mark_history_baseline_dirty` ở `L0` làm mới baseline lười biếng trước lệnh undoable/undo/redo kế tiếp, không sao chép ảnh trên sự kiện chuột; `PainterDocumentSlot` ở `L2` theo dõi `opened_outside_history` / `closed_outside_history` và giữ `next_doc_id` đơn điệu). Commit Phase 1: `f64592e`.

**DoD** — Bốn ca đều Undo được về đúng tài liệu, kích thước, pixel, vector và layer ban đầu. Redo khôi phục chỉnh sửa. Hai chỉnh sửa liên tiếp Undo hai lần rồi Redo hai lần. `cargo xtask ci` xanh và commit riêng (`f64592e`).

## Phase 2 — Kiểm tra vòng đời tài liệu và GUI

- [x] Kiểm tra New, Open thất bại (thiếu file / file hỏng), mở hai tab, chuyển tab, Close (`closeSaved` & `close`) và Reopen trong `crates/engine-painter/src/undo_lifecycle_tests.rs`. Undo không làm mất hoặc thay đổi nhầm tài liệu khác và không hồi sinh tab đã đóng.
- [x] Chạy lại CLI và kiểm chứng GUI (`Ctrl+Z` trên `PainterApp::handle_key_shortcut` sau async `file_open` + tiến trình GUI `photon-painter --new-window --control-port 7891 Coral-Moon.pcz` qua `--attach`) với Image Size, hai chế độ Crop (`preserve_pixels=false/true`) và Rename:
  - Commit Phase 1: `f64592e`.
  - CLI (`resize.json`, `crop.json`, `crop-keep.json`, `rename.json`): cả 4 ca xuất `800×1000` (194,437 bytes), trùng khớp tuyệt đối `sha256=bc0ffd7fb4a012ad` với `baseline.png`, `can_undo=false`, `can_redo=true`.
  - GUI (`Coral-Moon.pcz` mở qua async startup `file_open.rs`): cả 4 ca sau Undo xuất `800×1000` (194,437 bytes), trùng khớp `sha256=bc0ffd7fb4a012ad`; test GUI `gui_ctrl_z_after_async_file_open_preserves_document_for_all_four_edits` xác nhận phím tắt `Ctrl+Z` giữ nguyên tài liệu, kích thước và tên layer cho cả 4 thao tác. Không có sai khác.

**DoD** — Có bằng chứng CLI và GUI, không hồi quy nhiều tab. Đã chạy `cargo xtask ci`, lưu trữ plan vào `docs/plans/archive/undo-after-open.md` và commit Phase 2.
