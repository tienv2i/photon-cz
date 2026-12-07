# photon-cz — Quy tắc Kiến trúc, Module & UI-Kit

> Tài liệu chuẩn cho mọi contributor và AI coding agent trong workspace `photon-cz`.

---

## 1. Phạm vi Multi-App & Công nghệ

Workspace `photon-cz` chia sẻ một **Engine Core + UI Contract (`L0`–`L4`)** cho nhiều ứng dụng:

- **`photon-cz-viewer` (Xem ảnh)**: Hỗ trợ **2 chế độ backend** (`egui + glow` và `iced + wgpu`, cùng một giao diện/hành vi theo Contract `L1`).
- **`photon-cz-editor` (Chỉnh sửa ảnh — chuẩn bị triển khai)**: **Chỉ dùng `iced + wgpu`** (kế thừa bộ `kit` dùng chung của `ui-iced`, tuyệt đối không kéo `egui`/`eframe`/`glow`).
- **`photon-cz-cli`**: CLI headless (`0%` GUI), điều khiển toàn bộ ứng dụng ở chế độ độc lập hoặc `--attach`.

Mọi ứng dụng đều nhúng duy nhất font `assets/fonts/NotoSans-Regular.ttf` (hỗ trợ đầy đủ EN/VI, tắt quét system `fontdb`) và dùng bảng màu/hình học riêng từ `DesignTokens` (bỏ qua khác biệt OS theme).

---

## 2. Phân tầng & Ranh giới Phụ thuộc (`cargo xtask layers`)

| Tầng | Crate | Vai trò |
| :--- | :--- | :--- |
| **`L0`** | `engine-core` | Kernel độc lập domain: `Session`, `CommandRegistry`, `Install`, `SlotInit`, `History`, `DebugLog`, `Journal`, `I18nCatalog`. |
| **`L1`** | `engine-ui`, `codecs` | `engine-ui`: **UI Contract dùng chung (`0%` GUI)**: `DesignTokens`, `Locale`/`i18n`, `UiState`, `ControlSpec`, `ButtonVariant`, `IconId`, `DialogState`/`DialogFieldSpec`/`DialogTabSpec`. `codecs`: **Media Codec dùng chung (`0%` GUI, `unsafe_code = "forbid"`)**: MIME sniffing, EXIF orientation/thumbnail, decode/stream overview, mip pyramid, thumbnail coordinator, PNG load/save & image export. |
| **`L2`** | `engine-viewer`, `engine-painter` | Các Domain Module độc lập (`0%` GUI). Hai module cùng `L2` **cấm phụ thuộc chéo**; logic pixel/ảnh dùng chung tách xuống `codecs` (`L1`). |
| **`L3`** | `engine` | Facade lắp ghép profile theo app (`Session::viewer()`, `Session::painter()`, `Session::painter_desktop()` kèm lưu trữ `settings.json` & `painter_history.json`). |
| **`L4`** | `automation`, `ui-kit` | `automation`: `HeadlessRunner`, JSON-lines RPC, `LiveControlServer` (`0%` GUI). `ui-kit`: `ButtonModel`, `ButtonSize`, `ToggleSwitchMetrics`, `resolve_button_style`, `DialogViewModel`/`DialogTabModel`, `DialogMetrics`, `ToolbarMetrics`, `PillBarSpec`, `PillBarLayout`, `rasterize_icon_rgba`, `ContextMenuEntry`, `resolve_input_style`, `desktop` (Wayland font scale & GNOME CSD config), `truncate_filename_preserving_ext`/`truncate_path_middle` (`0%` GUI, tái sử dụng độc lập cho nhiều app). |
| **`L5`** | `ui-iced-kit`, `system-dialog` | `ui-iced-kit`: Shared `iced` widget & theme kit (`UI_MIN_LAYER = 5`), font `NotoSans-Regular.ttf`, `titlebar` (`window_titlebar` cho GNOME Wayland), `app_window_icon`, `ImageStage`, pill bar và dialog chrome dùng chung cho cả Viewer và Painter. `system-dialog`: Trình quản lý hộp thoại hệ thống OS/Portal dùng chung (`Open`/`Save`/`Folder` qua `rfd::AsyncFileDialog` + `SystemDialogManager`, `0%` phụ thuộc `iced`/`egui`). |
| **`L6`** | `ui-iced`, `ui-iced-painter`, `ui-egui` | App UI shells & components dùng lại từ `ui-iced-kit` (`ui-iced`, `ui-iced-painter`) hoặc `egui-glow` (`ui-egui` chỉ phục vụ Viewer). |
| **Exempt** | `apps/*`, `xtask` | `photon-cz-cli` và `xtask` bắt buộc `0%` GUI. |

**Luật cứng:**
1. Chỉ phụ thuộc xuống tầng thấp hơn nghiêm ngặt (`to < from`).
2. `0%` crate GUI (`iced`, `egui`, `eframe`, `winit`, `rfd`, ...) trong `L0`–`L4`, `cli`, `xtask`.
3. Mọi crate mới phải đăng ký vào `TABLE` của `xtask/src/layers.rs`.
4. **Ưu tiên thiết kế tầng dùng chung đa ứng dụng (Shared Layers First — No One-Off Code)**:
   - Mọi năng lực hạ tầng không gắn riêng một app (`codecs`, `engine-ui`, `ui-kit`, `ui-iced-kit`, `automation`, modal backdrop/dialog chrome, phím tắt, theme, thumbnail coordinator) phải được thiết kế tổng quát, tái sử dụng cho nhiều ứng dụng (`viewer`, `editor`, ...) ngay từ đầu thay vì viết dạng dùng 1 lần trong `apps/*` hoặc một component đơn lẻ.
   - Khi phát hiện lỗi hành vi hoặc lệch layout ở widget/chrome dùng chung (như Z-order modal backdrop, cắt viền, lock nền), ưu tiên sửa triệt để ở tầng dùng chung (`L1`/`L4`/`L5`/module `kit`) kèm test hồi quy tại đó.

---

## 3. Quy tắc Thiết kế Module (`L0`–`L3`)

1. **Một Module = Một `register(install: &mut Install)`**:
   - Nạp đủ `slots` (`add_slot` hoặc `add_undoable_slot`), `tables` (`CommandSpec`), `controls` (`ControlSpec`), và `i18n` (`Locale` -> key/text).
   - Không cài đặt control hoặc state rải rác bằng tay sau `Session::from_install`.
2. **Namespace lệnh & Tránh trùng ID**:
   - Đặt `CommandSpec.id` theo dạng `<module>.<entity>.<action>` (vd `viewer.zoom.in`, `ui.locale.set`, `config.set`).
   - Mọi command phải có `params_schema`, `enabled` predicate chính xác, cờ `journal` & `undoable` rõ ràng.
3. **Giao tiếp liên-module**:
   - Module `L2` không đọc/ghi trực tiếp vào cấu trúc nội bộ của module `L2` khác; giao tiếp qua `Session::execute` (`CommandInvocation`).
4. **Ngưỡng tách file bên trong crate**:
   - Khi một file vượt ~300 dòng hoặc gộp nhiều trách nhiệm, tách thành submodule rõ ràng (`state.rs`, `handlers.rs`, `controls.rs`, `i18n.rs`, `ops.rs`).
5. **Test cô lập 100% headless**:
   - Mỗi module `L1`–`L3` phải tự test được trên `Session` không GUI.

---

## 4. Quy tắc UI-Kit, Button, Dialog & i18n: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md)

1. **Engine-first & CLI Parity**:
   - Logic nghiệp vụ, ảnh chính (`LoadedImage`), trạng thái điều khiển, validation dialog và ngôn ngữ đều nằm ở `L0`–`L3`; `ui-*` và `apps/*` chỉ nhận `UiSnapshot` và phát `CommandInvocation` (`UiMessage` / Intent).
   - **Tài nguyên hiển thị tạm (Ephemeral Display Caches — thumbnail filmstrip / hover preview / GPU texture cache)**: `Engine` (`ViewerState`) chỉ giữ danh sách đường dẫn `playlist` và trạng thái bật/tắt; các shell GUI (`L6`) điều phối trực tiếp qua `ThumbnailCoordinator` của `photon-cz-codecs` (`L1`) và lưu LRU texture GPU cục bộ để tránh lock `Mutex<Session>` và clone `UiSnapshot`.
   - Tính năng dùng chung (`settings`, `theme`, `i18n`, `dialog`...) hoặc của Viewer triển khai đồng bộ trên `ui-iced`, `ui-egui` và `cli`. Tính năng riêng của Editor chỉ cần `ui-iced` + `cli`.
2. **Contract dùng chung ở `L1` & `L4`**:
   - Dùng `DesignTokens` từ `engine-ui` cho màu sắc, bo góc, khoảng cách, chiều cao thanh công cụ và modal dialog.
   - Không dùng text thô (`"X"`, `"[]"`, `"_"`); dùng `IconId` thống nhất.
   - Mọi form/dialog dùng `DialogFieldSpec` (`Text`, `Toggle`, `Select`, `Number`, `Info`) và `ButtonVariant`.
   - Giao diện tuân thủ **Seamless IDE** (`1 px` hairline divider duy nhất giữa các vùng, không 2 border sát mí), **floating capsule pill bar** (`PillBarSpec` + `PillBarLayout`, `Move to Trash` `viewer.trash` + phím `Del`), **lock UI nền** khi dialog mở, **hỗ trợ kéo titlebar + resize góc phải dưới dialog**, `show_status_bar` mặc định tắt, tách biệt **Open / Export / Print**, **thumbnail filmstrip bất đồng bộ**, **context menu chuột phải đồng bộ**, và hỗ trợ định dạng `AVIF`/`HEIC`/`ICNS`/`ICO`.
   - **Đầy đủ Menu (`100%` UI-to-Menu Parity)**: Mọi tính năng, hành động hoặc chuyển đổi hiển thị trên giao diện bên ngoài (Home/Blank page, Options Toolbar, ToolRail, Right Dock Panels, Color/Swatches/Layers, Context Menu, Dialogs) **bắt buộc** phải có đầy đủ mục tương ứng bên trong Top Menu Bar (`File`, `Edit`, `Image`, `Layer`, `Type`, `Select`, `Filter`, `View`, `Window`, `Help`).
   - **Gọn gàng, Icon-First & Tooltip-Only (Không description trong UI chính)**: Giao diện chính giữ sạch sẽ, trực quan; **cấm** giải thích quá nhiều hoặc chèn đoạn `description`/chú thích dài vào màn hình hay panel chính; toàn bộ giải thích tính năng và phím tắt phải đưa vào **tooltip**, ưu tiên **icon-first**.
   - **Layout Liền Lạc & Chung Mẫu Padding/Margin (Tương tự & mở rộng `photon-painter`, không bắt buộc flat)**: Giao diện đồng bộ spacing/alignment theo lưới `4 px` từ `DesignTokens` (`L1`) & `StudioChromeMetrics` / `ButtonSize` (`L4`), giữ bo góc dịu đặc trưng của `DesignTokens` chứ không ép `0px` flat.
   - **Bố cục Studio & Thanh Tab Tài liệu (`photon-painter` + `photocraft`)**:
     - Thứ tự khung giao diện chuẩn: `MenuBar` (trên cùng, **không** đặt icon cọ ở đầu thanh menu) -> `Options Toolbar` (ngay dưới `MenuBar`, toàn chiều ngang) -> thân giữa gồm **`ToolRail` (trái, mặc định 2 cột) | Khung Trung tâm (`Document Tab Bar` ở phía trên ngay dưới Toolbar, nút `Home` ở đầu thanh tab + các tab tài liệu + nút `+`; bên dưới là `Canvas` hoặc `Home Screen`) | `Right Sidebar` (phải)**.
     - Thanh tab tài liệu hỗ trợ đầy đủ **middle-click đóng tab**, nút `×` và **context menu chuột phải** (`Close`, `Close Others`, `Close to the Right`, `Close Saved`, `Close All`) trỏ trực tiếp tới command thật của Engine theo `target_id` (quy tắc `photocraft` `#11403`).
   - **Quy tắc Kế thừa từ `photocraft` (`docs/ui-design.md` & `context-menu-parity.md`)**:
     - **Nhãn không tràn hàng (`Never Overflow`)**: text trên tab/toolbar/panel/menu không tràn đè control kế cận (tắt wrap trên nút một dòng, rút gọn tên tệp dài giữ nguyên `.ext` qua `truncate_filename_preserving_ext`, bảo toàn nút đóng `×` trên tab, và đưa tên/đường dẫn đầy đủ vào tooltip).
     - **Giữ vị trí khi vô hiệu hóa**: nút/control khi disable vẫn giữ nguyên vị trí bằng màu `text_muted` để giao diện không giật nhảy khi đổi trạng thái giữa Home và Document.
     - **Hành vi MenuBar & Context Menu chuẩn desktop**: click để mở menu đầu, di chuột ngang qua các tiêu đề trên MenuBar tự động chuyển menu, căn mép trái dropdown thẳng hàng theo chiều rộng nút đo thực tế, clamp trong cửa sổ + tự lật submenu khi chạm mép, tự đóng context menu khi đổi/đóng tài liệu đang chọn hoặc bấm `Escape`/ra ngoài.
3. **No raw widgets outside `kit.rs` / `pill.rs`**:
   - Mọi component trong `ui-iced/src/components/` và `ui-egui/src/components/` phải dựng thông qua `kit::*` (nhận style từ `DesignTokens` / `ui-kit` và text từ `UiSnapshot`/i18n).
4. **i18n**:
   - Toàn bộ nhãn hiển thị cho người dùng (button, dialog, thông báo lỗi, placeholder, title) quản lý qua `i18n` catalog nhúng tĩnh (`0 ms` I/O khi startup), kiểm tra đủ bản dịch cho mọi `Locale` (`En`, `Vi`).

---

## 5. Quy tắc Code, Lint & Cổng Kiểm tra

- Rust `edition = "2024"`, `unsafe_code = "forbid"`.
- Clippy workspace đặt `deny` với `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unreachable`, `wildcard_imports`, `cognitive_complexity`, `too_many_arguments`.
- Trước khi hoàn tất mọi thay đổi code, bắt buộc pass:
  ```sh
  cargo xtask ci
  ```
  (bao gồm `cargo fmt --all -- --check`, `cargo xtask layers`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`).
- **Quy tắc Commit tham chiếu `photocraft`**: Mỗi commit có port hoặc tham chiếu tính năng/module từ `/home/huynhat/Projects/photocraft` **phải** ghi chú rõ phiên bản & commit SHA của `photocraft` trong nội dung commit message (ví dụ trailer: `Based-on: photocraft v0.24.2 (921d1e60721e)`).
