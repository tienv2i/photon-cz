# Plan: Phân Tích & Tối Ưu Các Điểm Nghẽn Trong Preview Pipeline (`Adjustment` / `Filter` / `Select & Mask`)

- **Status:** Active (Plan Mode — Chờ duyệt trước khi triển khai)
- **Scope:**
  1. **Adjustment & Filter Live Preview** (Modal dialogs: `Brightness/Contrast`, `Levels`, `Hue/Saturation`, `Vibrance`, `Gaussian Blur`, `Sharpen` + Non-destructive `Adjustment Layer` trong Properties panel).
  2. **Select & Mask (`Refine Edge`) & Color Range Preview** (Slider matting, cọ `EdgeBrush`/`Brush`/`Lasso`/`QuickSelect`, chuyển `View Mode`/`Opacity`).
  3. **Tầng UI / GPU / Worker dùng chung** (`ui-iced-kit`, `ui-iced-painter`, `preview_worker.rs`).
- **References:**
  - `crates/engine-painter/src/{preview_worker.rs,filter_handlers.rs,filters.rs,adjustments.rs,adjustment_layer.rs,effects_handlers.rs}`
  - `crates/engine-painter/src/selection_matting/{preview.rs,command.rs,refine.rs,guided.rs,edge_brush.rs}`
  - `crates/engine-painter/src/selection_color_range/command.rs`
  - `crates/engine-painter/src/selection_magnetic/command.rs`
  - `crates/ui-iced-painter/src/{dialog_handlers.rs,gpu_cache.rs,gpu_cache/lod.rs,lib.rs,snapshot.rs,input/refine.rs,sidebar_snapshot.rs}`
  - `crates/ui-iced-kit/src/kit.rs`

---

## 1. Phân Tích Các Điểm Nghẽn (Bottleneck Audit)

### 1.1. Tầng dùng chung (UI / Dialog / Worker / GPU)

| Mức độ | Điểm nghẽn | Vị trí mã nguồn | Tác động thực tế |
| :--- | :--- | :--- | :--- |
| **P0** | **Full `refresh_snapshot()` trên mỗi pixel kéo slider dialog** | `crates/ui-iced-kit/src/kit.rs:212-220`<br>`crates/ui-iced-painter/src/dialog_handlers.rs:230-238, 421` | Slider phát `KitEvent::DialogFieldChanged` liên tục không throttle/coalesce; `handle_kit_event` gọi `self.exec()` → full `refresh_snapshot()` dựng lại toàn bộ `MenuBar`, `Sidebar`, `OptionsBar`, `layer_thumbs`, `channel_thumbs`, `histogram`, `selection_outline` trên mỗi tick (vi phạm Invariant #1). |
| **P1** | **Polling cố định `55 ms` (~18 Hz) cho async preview** | `crates/ui-iced-painter/src/lib.rs:924-936`<br>`crates/engine-painter/src/preview_worker.rs` | `LatestWinsWorker` không có wake notifier; UI chờ `selection_tick_stream` ngủ cứng `55 ms` mới poll kết quả → cộng thêm ~28–55 ms độ trễ hiển thị ngay cả khi compute chỉ mất 5 ms. |

---

### 1.2. Adjustment & Filter Preview (`filter_handlers.rs`, `adjustments.rs`, `filters.rs`, `effects_handlers.rs`, `gpu_cache.rs`)

| Mức độ | Điểm nghẽn | Vị trí mã nguồn | Tác động thực tế |
| :--- | :--- | :--- | :--- |
| **P0** | **Chạy đồng bộ 100% trên UI thread & giữ `Mutex<Session>`** | `crates/engine-painter/src/filter_handlers.rs:269-293` | `painter.filter.preview` chạy trực tiếp trong `ui.dialog.setField` trên UI thread, hoàn toàn chưa dùng `LatestWinsWorker`. |
| **P0** | **Proxy pipeline vẫn tốn `3× O(W × H)` full-res mỗi tick slider** | `crates/engine-painter/src/filter_handlers.rs:100-120, 270-290`<br>`crates/engine-painter/src/filters.rs:247-406` | 1. `handle_filter_preview` `.clone()` toàn bộ `ActiveFilterSession` (chứa `base_surface` full-res).<br>2. `downsample_region_box(base, ...)` quét lại toàn bộ `base` full-res mỗi tick dù `base` bất biến (không cache `proxy_in`).<br>3. `upsample_region_into_surface` clone `base` + bilinear upsample lại full-res.<br>4. `ChannelWriteMask::apply_surface_mask` quét thêm lượt full-res kể cả khi bật đủ 4 kênh RGBA. |
| **P0** | **Mutate `doc.raster_surface` + `ws_dirty = None` → full `build_cached_gpu_doc()` mỗi tick** | `crates/engine-painter/src/filter_handlers.rs:71-75, 282-291`<br>`crates/ui-iced-painter/src/gpu_cache.rs:289-303` | Khi không có `SelectionMask`, `selection_dirty_rect` trả `None` → `can_patch == false` → `gpu_cache` rơi vào `build_cached_gpu_doc()`: flatten lại **tất cả layer**, dựng lại toàn bộ `mip_levels`, `tile_handles`, `checker_rgba`, `layer_thumbs`, `channel_thumbs`, `selection_outline` trên mỗi tick kéo slider! |
| **P1** | **Tra `BTreeMap` theo từng pixel trong vòng lặp trong** | `crates/engine-painter/src/adjustments.rs:10-53`<br>`crates/engine-painter/src/filters.rs:173-190, 210-234` | `map_masked_rgba`, `gaussian_blur_surface`, `sharpen_surface` gọi `surf.read_pixel(wx, wy)` và `out.write_pixel(wx, wy, ...)` bên trong vòng lặp pixel (2–3 lần tra `BTreeMap` / pixel) thay vì lấy slice `&[u8]`/`&mut [u8]` của từng tile `256×256` ngoài vòng lặp. |
| **P1** | **Thiếu LUT & thuật toán blur $O(W \cdot H \cdot r)$ đắt đỏ** | `crates/engine-painter/src/adjustments.rs:74-92`<br>`crates/engine-painter/src/filters.rs:139-235, 485-518` | `brightness_contrast` tính float từng pixel (trong khi `AdjustmentData::compile()` đã dùng 256-LUT). `gaussian_blur_surface` chạy convolution 1D với nhân lên tới `385 taps` (`radius=64`) và `clamp()` trong inner loop; `sharpen_surface` clone surface 2 lần. |
| **P1** | **Adjustment Layer (Non-destructive) rebuild toàn bộ composite mỗi tick** | `crates/ui-iced-painter/src/sidebar_snapshot.rs:531-640`<br>`crates/engine-painter/src/effects_handlers.rs:51-76` | Kéo slider trên Properties panel gọi `painter.layer.updateAdjustment` → `doc.touch()` không có `dirty_rect` + đi qua `self.exec()` → full `refresh_snapshot()` + `build_cached_gpu_doc()` flatten lại cả các layer dưới không đổi. |

---

### 1.3. Select & Mask (`Refine Edge`) & Color Range Preview (`selection_matting/*`, `selection_color_range/*`, `input/refine.rs`)

| Mức độ | Điểm nghẽn | Vị trí mã nguồn | Tác động thực tế |
| :--- | :--- | :--- | :--- |
| **P0** | **Deep-clone toàn bộ `PainterDocument` trên UI thread mỗi tick** | `crates/engine-painter/src/selection_matting/command.rs:34`<br>`crates/engine-painter/src/selection_color_range/command.rs:69` | Mỗi lần đổi slider (`Feather`, `Contrast`, `View`, `Opacity`, `Fuzziness`) hoặc gửi stroke `60 ms`, UI thread gọi `doc.clone()` sao chép toàn bộ các raster layer, mask, vector cache trước khi đẩy sang worker! |
| **P0** | **Vẽ cọ làm mất toàn bộ `BaseCache` → rebuild `sample_pixel` ×3 + replay toàn bộ `edits`** | `crates/engine-painter/src/selection_matting/preview.rs:92-174`<br>`crates/engine-painter/src/selection_magnetic/command.rs:73-84` | `BaseKey` chứa `edits: Vec<Edit>`. Mỗi `60 ms` khi rê cọ (`input/refine.rs:84-87`), `build_cache()` chạy lại từ đầu: clone `doc` thêm lần nữa tạo `backdrop`, lặp toàn bộ ảnh proxy `1600 px` (tới `2.56M` px) gọi `sample_pixel` 3 lần/pixel (duyệt toàn bộ layer stack + tra `BTreeMap` từng pixel!), rồi `edit_base()` replay toàn bộ các nét cọ từ đầu. |
| **P0** | **Đổi `View` / `Opacity` / `Show Edge` chạy lại toàn bộ matting `refine()`** | `crates/engine-painter/src/selection_matting/preview.rs:112-130` | Không cache `last_refined_mask` theo `(BaseKey, RefineParams)`. Đổi chế độ hiển thị (`Overlay` ↔ `On Black` ↔ `B&W`) hay kéo `Opacity` đều chạy lại toàn bộ `guided_filter_color` + `edt_sq` + `gaussian_blur`. |
| **P0** | **`gaussian_blur` $O(N \cdot \sigma)$ + `halo` phình tile khổng lồ + không `cancel()` giữa chừng** | `crates/engine-painter/src/selection_matting/refine.rs:181-222`<br>`crates/engine-painter/src/selection_matting/guided.rs:35-121`<br>`crates/engine-painter/src/selection_matting/edge_brush.rs:60-110` | - Khi `feather = 250` (`sigma = 125`), `gaussian_blur` dùng kernel **751 taps** trên từng tile!<br>- `halo = max(margin + 2*radius, edge.window * 4)` có thể lên tới **512 px** mỗi phía → tile `256×256` phình thành `1280×1280` chồng lấn lớn giữa các tile.<br>- `guided_filter_color` gọi **14 lần `box_mean`** & `edge_brush::estimate` gọi **16 lần `box_mean`** (cấp phát mới `Vec<f64>`/`Vec<f32>` mỗi lần).<br>- Không check `cancel()` bên trong `refine_guided`/`gaussian_blur`/`estimate`, worker kẹt tới hết tile lớn. |
| **P1** | **Thumbnail full-size `~7.7 MB` + double-clone RGBA + vượt `MAX_SYNC_HANDLE_BYTES`** | `crates/engine-painter/src/selection_matting/preview.rs:176-194`<br>`crates/ui-iced-painter/src/snapshot.rs:386-403` | `render_preview` xuất `thumbnail` ở độ phân giải đầy đủ của proxy (`1600×1200` ≈ `7.68 MB`) + `rgba` overlay (`7.68 MB`). `RefineImage::from_preview` clone cả hai trên UI thread (~15 MB copy) rồi gọi `Handle::from_rgba` vượt ngưỡng `1.5 MB` (`MAX_SYNC_HANDLE_BYTES`), không dùng `make_sync_handle`. |
| **P1** | **Pan / Zoom & Stroke trong Select & Mask đi qua full `self.exec()`** | `crates/ui-iced-painter/src/input/refine.rs:68-118` | `refine.pan` và `refine.zoom` gọi `self.exec()` (full `refresh_snapshot()`) thay vì `self.exec_view_only()`; `refine.stroke` transient mỗi `60 ms` cũng trigger full `refresh_snapshot()`. |
| **P2** | **Color Range không cache proxy pixel buffer** | `crates/engine-painter/src/selection_color_range/command.rs:84-102` | Mỗi lần kéo `Fuzziness`/`Range` đều lặp qua toàn bộ proxy gọi `sample_pixel(doc, x, y, sample_all_layers)` thay vì duyệt mảng `[u8; 4]` đã cache 1 lần. |

---

## 2. Kiến Trúc Mục Tiêu (Tuân thủ 5 Performance Invariants — `AGENTS.md` §5)

1. **Hot-path tách biệt hoàn toàn khỏi `refresh_snapshot()`**:
   - Mọi tương tác liên tục trong dialog preview (`DialogFieldChanged` của slider, `refine.stroke` transient, `updateAdjustment` khi kéo) chỉ cập nhật phần UI dialog + gửi request preview; tuyệt đối không dựng lại `MenuBar`, `Sidebar`, `layer_thumbs`, `channel_thumbs`, `histogram`.
2. **Event-driven Async Preview (`LatestWinsWorker` + Wake Callback)**:
   - Worker nhận `on_complete: Arc<dyn Fn() + Send + Sync>` để đánh thức `iced` ngay khi xong frame mới (`0 ms` polling lag thay vì `55 ms`).
3. **Zero `PainterDocument::clone()` trên UI thread & Cache 3 tầng**:
   - **Adjustment/Filter**: Cache `Arc<TiledSurface>` (`base_surface`) và `Arc<ProxyInput>` một lần khi mở dialog; worker chỉ nhận `(Arc<ProxyInput>, params)` → trả về `FilterPreviewOverlay` nhẹ (`<= 1024 px`) vẽ bằng GPU quad phủ lên layer đang sửa (không mutate `doc.raster_surface`, không `build_cached_gpu_doc()` trong lúc kéo slider!). Chỉ áp dụng full-res vào `doc` khi `OK` / `Commit`.
   - **Select & Mask / Color Range**: Cache nguồn ảnh proxy (`SourceCache`) theo `(doc_id, pixel_revision, active_layer_id)` bằng `flatten_document`/`copy_rect_rgba8` (một lần duy nhất), tách rời khỏi `EditCache` (incremental stroke) và `RefinedMaskCache` (tách biệt matting khỏi `DisplayParams`).
4. **Thuật toán $O(N)$ độc lập bán kính & Hoist Tile Slice**:
   - Thay `gaussian_blur` $O(N \cdot \sigma)$ ở preview bằng 3-pass box blur $O(N)$ tái sử dụng scratch buffer + truyền `cancel()` vào từng pass.
   - Hoist tra `BTreeMap` ra ngoài vòng lặp pixel trong `adjustments.rs` và `filters.rs`.

---

## 3. Lộ Trình Thực Hiện Theo Phases

### Phase 1 — Hot-Path Dispatch & Event-Driven Preview Wakeup (`L2` + `L6`)
- **Files:**
  - `crates/engine-painter/src/preview_worker.rs`
  - `crates/ui-iced-painter/src/dialog_handlers.rs`
  - `crates/ui-iced-painter/src/input/refine.rs`
  - `crates/ui-iced-painter/src/lib.rs`
- **Công việc:**
  1. Bổ sung `spawn_with_wake` (hoặc callback `on_ready: Option<Arc<dyn Fn() + Send + Sync>>`) vào `LatestWinsWorker` (`preview_worker.rs`) để đẩy tín hiệu wake tới `PainterMsg::PreviewReady` ngay khi worker hoàn tất, không chờ `55 ms` `selection_tick_stream`.
  2. Thêm hot-path `exec_dialog_field_hot` trong `dialog_handlers.rs`: khi `KitEvent::DialogFieldChanged` thuộc các dialog live-preview (`painter.adjust.*`, `painter.filter.*`, `painter.select.refineEdge`, `painter.select.colorRange`), chỉ thực thi `ui.dialog.setField` và đồng bộ nhẹ `snapshot.ui_dialog` (+ `refine_controls` nếu cần), **bỏ qua** full `refresh_snapshot()` (không rebuild `MenuBar`, `Sidebar`, thumbnails, histogram).
  3. Chuyển `refine.pan` và `refine.zoom` trong `input/refine.rs` sang `self.exec_view_only(...)`; chuyển `refine.stroke` transient sang hot-path không gọi `refresh_snapshot()`.
  4. Chống phát trùng `DialogFieldChanged` nếu giá trị số sau khi snap giống hệt giá trị hiện tại của field.
- **DoD:**
  - Unit tests xác nhận `LatestWinsWorker` gọi wake callback đúng cho generation mới nhất và bỏ qua generation cũ.
  - Unit tests `ui-iced-painter` xác nhận kéo slider filter / refine / color-range và pan/zoom trong Select & Mask không rebuild `layer_thumbs` / `MenuBar`.
  - Pass `cargo xtask ci`.

---

### Phase 2 — Async Proxy + GPU Overlay cho Adjustment & Filter Preview (`L2` + `L6`)
- **Files:**
  - `crates/engine-painter/src/filter_handlers.rs` (tách thêm `filter_preview_worker.rs` nếu > 300 LOC)
  - `crates/engine-painter/src/filters.rs`
  - `crates/engine-painter/src/adjustments.rs`
  - `crates/engine-painter/src/tools.rs`
  - `crates/ui-iced-painter/src/gpu_cache.rs`
  - `crates/ui-iced-painter/src/components/workspace.rs`
- **Công việc:**
  1. **Tối ưu nội tại `adjustments.rs` & `filters.rs`:**
     - `map_masked_rgba`: duyệt trực tiếp từng tile `(&[u8], &mut [u8])` một lần thay vì `read_pixel`/`write_pixel` mỗi pixel; bỏ qua tile ngoài `mask.bounds()`.
     - `brightness_contrast`: dùng 256-entry LUT giống `AdjustmentData::compile()`.
     - `ChannelWriteMask::apply_surface_mask`: fast-path `O(1)` trả về trực tiếp `raw` khi cả 4 kênh RGBA đều bật.
     - `gaussian_blur_surface` & `sharpen_surface`: hoist tile slice khi ghi kết quả; bỏ double-clone trong `sharpen_surface`; hỗ trợ 3-pass box blur $O(N)$ cho preview bán kính lớn (`radius >= 4.0`).
  2. **Cache `ProxyInput` & Async `LatestWinsWorker` trong `ActiveFilterSession`:**
     - Lưu `base_surface: Arc<TiledSurface>` + `proxy_input: Arc<ProxyInput>` (tính 1 lần duy nhất khi mở dialog cho `region` + `scale`).
     - Không mutate `doc.raster_surface` trong `handle_filter_preview`! Thay vào đó, worker tính trên `proxy_input` (có check `cancel()`) và xuất `FilterPreview { doc_id, layer_id, region, size, rgba: Arc<Vec<u8>> }` vào `PainterState::filter_preview`.
     - Khi `OK`/`Commit`: áp dụng full-res trực tiếp vào `doc` (không còn cần bước restore `base_surface` trước commit vì `doc` chưa bị mutate trong preview!). Khi `Cancel`: chỉ hủy worker + xóa `filter_preview` (`O(1)`).
  3. **GPU Preview Quad cho Filter & Adjustment Layer (`gpu_cache.rs`):**
     - Khi có `filter_preview`, `gpu_cache` chia composite 1 lần (tương tự `MoveGpuPreview`/`TransformGpuPreview`: `below_tiles` + `preview_quad` + `above_quads`) và chỉ upload 1 texture proxy nhỏ (`<= 1024 px`, `< 1.5 MB` hoặc tiled) mỗi khi worker xong → **0 lần `build_cached_gpu_doc()` trong suốt quá trình kéo slider**!
     - Áp dụng cơ chế tương tự (hoặc viewport-clipped LUT/HSL trên `below_composite` cache) cho **Non-destructive Adjustment Layer** khi kéo slider trong Properties panel (`painter.layer.updateAdjustment`), chỉ rebuild full mipmap/thumbnails khi thả chuột.
- **DoD:**
  - Headless tests: mở dialog trên ảnh `2048×2048`, preview dùng proxy đã cache, `Cancel` giữ nguyên `doc.revision` / pixel gốc, `OK` cho kết quả bit-exact với `eval_filter_surface` full-res + Undo/Redo chuẩn.
  - Benchmark/test xác nhận thời gian preview `Brightness/Contrast`, `Levels`, `HSL`, `Vibrance`, `Gaussian Blur (r=32)`, `Sharpen` trên ảnh `2048×2048` ở mức `< 15 ms` trên proxy (không chặn UI thread).
  - Pass `cargo xtask ci`.

---

### Phase 3 — Cache 3 Tầng, Thuật Toán $O(N)$ & Zero-Clone cho Select & Mask và Color Range (`L2` + `L6`)
- **Files:**
  - `crates/engine-painter/src/selection_matting/{preview.rs,command.rs,refine.rs,guided.rs,edge_brush.rs}`
  - `crates/engine-painter/src/selection_color_range/command.rs`
  - `crates/ui-iced-painter/src/snapshot.rs`
  - `crates/ui-iced-painter/src/gpu_cache.rs`
- **Công việc:**
  1. **Loại bỏ `doc.clone()` trên UI thread (cả Select & Mask và Color Range):**
     - Tạo `RefineSourceSnapshot` / `ColorRangeSourceSnapshot` (lưu `Arc<ProxySource>` trong `PainterState` keyed bởi `(doc_id, pixel_revision, active_layer_id, sample_all_layers)`).
     - Khi build `ProxySource` lần đầu: dùng `flatten_document` / `copy_rect_rgba8` + downsample 1 lần (không gọi `sample_pixel` per-pixel ×3!). Các lần kéo slider / vẽ cọ sau chỉ gửi `Arc::clone(&source)` (`O(1)`, 0 byte copy pixel!).
  2. **Tách 3 tầng cache trong `selection_matting/preview.rs`:**
     - **Tầng 1 — `SourceCache`**: `guide`, `original`, `below`, `initial` mask (chỉ tạo lại khi `(doc_id, pixel_revision, layer_id)` đổi).
     - **Tầng 2 — `EditCache`**: lưu `(applied_prefix_len, base_mask, edge_brush)` — khi thêm nét cọ mới (hoặc cập nhật nét transient cuối), chỉ rasterize delta của nét mới thay vì replay toàn bộ lịch sử `edits` và không bao giờ đụng tới `SourceCache`.
     - **Tầng 3 — `RefinedMaskCache`**: cache `Arc<SelectionMask>` theo `(edit_key, RefineParams)`. Khi người dùng chỉ đổi `View`, `Preview Opacity`, `Show Edge`, hay `Show Original` → bỏ qua hoàn toàn `refine()`, chỉ chạy `render_preview()` (`~1–2 ms`).
  3. **Tối ưu thuật toán `refine.rs`, `guided.rs`, `edge_brush.rs`:**
     - Thay `guided::gaussian_blur` $O(N \cdot \sigma)$ (751 taps khi `feather=250`) bằng **3-pass box blur $O(N)$** tái sử dụng scratch buffer cho preview (giữ Gaussian chính xác hoặc 3-pass chuẩn hóa ở full-res commit).
     - Tái sử dụng scratch buffer (`tmp`, `col`) trong `box_mean` / `guided_filter_color` để loại bỏ hàng trăm MB cấp phát/giải phóng mỗi giây.
     - Truyền `cancel: &dyn Fn() -> bool` vào trong `guided_filter_color`, `box_mean`/`gaussian_blur`, và `edge_brush::estimate` để hủy tức thì (< 2 ms) khi slider di chuyển tiếp.
     - Trong `edge_brush::estimate`: chỉ tính `far` (`window * 4`) khi thực sự có pixel trong vùng `brush > 0` thiếu dữ liệu `near` (tránh chạy thừa 8 lần `box_mean` toàn tile).
     - Hạ kích thước proxy tương tác xuống `1024 px` (giống filter) và giới hạn `halo` hợp lý theo tile tránh phình `256 → 1280` chồng lấn nặng.
  4. **Tối ưu GPU Upload cho `RefineImage` (`preview.rs` + `snapshot.rs`):**
     - Downsample `thumbnail` ngay trong worker về cạnh dài `<= 256 px` (giảm từ `7.68 MB` xuống `<= 256 KB`).
     - Dùng `Arc` / `make_sync_handle` (hoặc tile hóa overlay) trong `RefineImage::from_preview` để không vượt `MAX_SYNC_HANDLE_BYTES` (`1.5 MB`) và tránh clone thừa `Vec<u8>` trên UI thread.
- **DoD:**
  - Headless tests:
    - Đổi `View`/`Opacity`/`Show Edge` trong Select & Mask không kích hoạt lại `refine()` (verified bằng counter/cache-hit test).
    - Rê cọ `EdgeBrush`/`Brush` tăng dần không rebuild `SourceCache` và không replay các nét cũ.
    - `Feather = 250` hoàn thành nhanh $O(N)$, hỗ trợ hủy sớm khi generation mới tới.
    - `RefinePreview::thumbnail` có kích thước cạnh dài `<= 256 px`.
    - Color Range kéo `Fuzziness` dùng cached `Arc<ProxySource>` (0 lần `doc.clone()`).
  - Pass `cargo xtask ci`.

---

### Phase 4 — Verification Toàn Diện & Regression Benchmarks
- **Công việc:**
  1. Thêm bộ test hồi quy hiệu năng & đúng đắn (headless) trên canvas `2048×2048` cho cả 3 luồng:
     - Adjustment & Filter live preview (có & không có selection, có & không có channel mask).
     - Adjustment Layer slider drag trong Properties panel.
     - Select & Mask (slider `Radius`/`Smart Radius`/`Smooth`/`Feather`/`Contrast`/`Shift Edge`, cọ `EdgeBrush`/`Brush`, chuyển 7 `View` modes) + Color Range (`Fuzziness`/`Range`/`Localized`).
  2. Kiểm tra trực quan UI ở `En` + `Vi`, `Dark` + `Light`, cửa sổ thường & `640×420`, kiểm tra `Cancel` / `OK` / `Undo` / `Redo` trên cả 3 luồng.
  3. Chạy `cargo xtask ci` (fmt, clippy, layers, full workspace test) và archive plan khi hoàn tất.
- **DoD:**
  - `cargo xtask ci` pass 100% không warning.
  - Không còn bất kỳ `doc.clone()`, full `refresh_snapshot()`, hay `build_cached_gpu_doc()` nào trong hot-path preview của cả 3 tính năng.
