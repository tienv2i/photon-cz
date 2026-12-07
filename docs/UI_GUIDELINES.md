# photon-cz UI-Kit, Button, Dialog & i18n Guidelines

> Chuẩn thống nhất giao diện giữa `ui-iced` (`L6`, kế thừa `ui-iced-kit` `L5`) và `ui-egui` (`L6`) dựa trên UI Contract tại `engine-ui` (`L1`) và `ui-kit` (`L4`).

---

## 1. Single Source of Truth tại `engine-ui` (`L1`)

Mọi quy ước về màu sắc, kích thước, loại nút, icon, cấu trúc form dialog và bản dịch nằm tại `crates/engine-ui`:

1. **`DesignTokens` (`crates/engine-ui/src/tokens.rs`)**:
   - Màu chuẩn `Rgba8` cho `Dark`, `Light`, `HighContrast`: `background`, `surface`, `surface_alt`, `border`, `text`, `text_muted`, `accent`, `danger`, `success`, `backdrop`.
   - Kích thước hình học chuẩn: `toolbar_padding`, `button_padding`, `button_spacing`, `radius_sm`/`radius_md`, `border_width`, `dialog_min_width`/`dialog_max_width`, `font_size_sm`/`md`/`lg`.
   - `ui-iced` và `ui-egui` chỉ chuyển đổi `Rgba8` sang `iced::Color` / `egui::Color32` và dùng đúng hằng số kích thước này.

2. **`ButtonVariant` & `IconId` (`crates/engine-ui/src/lib.rs` & `crates/ui-kit/src/icons.rs`)**:
   - Biến thể nút: `Primary`, `Secondary`, `Ghost`, `Danger`.
   - Biểu tượng nút: dùng `IconId` (`Open`, `Export`, `Print`, `ZoomIn`, `ZoomOut`, `ZoomActual`, `ZoomFit`, `Prev`, `Play`, `Pause`, `Next`, `RotateLeft`, `RotateRight`, `Filmstrip`, `Fullscreen`, `Trash`, `Settings`, `ChevronLeft`, `ChevronRight`, `Minimize`, `Maximize`, `Close`, ...) mô tả qua `IconPrimitive` trong `ui-kit/src/icons.rs` (`ui-egui` vẽ trực tiếp bằng GPU painter, `ui-iced` dùng bitmap 4x4 SSAA cache `rasterize_icon_rgba`); cấm viết ký tự ASCII/Unicode thô (`"X"`, `"[]"`, `"_"`, `"•"`, `"‹"`) ở component hay fallback widget.

3. **`DialogFieldSpec` & `DialogButton`**:
   - Mọi hộp thoại dùng schema thống nhất qua `DialogFieldSpec`:
     - `Text`: ô nhập chuỗi (full-width, viền `1 px`)
     - `Toggle`: công tắc bật/tắt dạng pill **`[on/off]`** dùng chung `ToggleSwitchMetrics` (`34×18 px`, núm `6.5 px`), hiển thị cùng hàng ngang với label (`Label ........ [switch] ON/OFF`)
     - `Select { options }`: **Segmented Toggle liền lạc** `[tuỳ chọn | tuỳ chọn | tuỳ chọn]` — `spacing = 0`, bo góc chỉ ở cạnh ngoài đầu/cuối, vách ngăn `1 px` giữa các mục, chia đều chiều rộng; nếu có **`<= 2` items** hoặc **`3` item ngắn (`<= 14` ký tự/item)** thì đặt **cùng hàng ngang với label** (`Label   [op1 | op2 | op3]`), còn lại đặt full-width bên dưới label.
     - `Number { min, max, step }`: giá trị số
     - `Info`: dòng thông tin chỉ đọc; khi `label.trim().is_empty()` (ví dụ banner `restart_note` trong Settings) phải ẩn hẳn dòng nhãn phía trên thay vì chừa tiêu đề trống/dư.
   - Mỗi `DialogButton` khai báo `variant` (`Primary`/`Secondary`/`Danger`) và `slot` (`Left`/`Right`), kích thước & kéo/resize dùng chung `DialogMetrics::clamp_size` và `DialogMetrics::clamp_offset`.
   - Hiển thị thống nhất dạng **modal overlay + lock UI nền**: nền dim (`backdrop`), khóa toàn bộ thao tác & trạng thái hiển thị của toolbar/canvas/filmstrip/notice phía dưới trong khi dialog mở, giữ `modal_backdrop` ở tầng thấp hơn `modal_dialog` (`Order::Middle` vs `Order::Foreground` trong `egui` để click ra ngoài dialog không đẩy backdrop đè lên vô hiệu hóa dialog; dùng `opaque` bọc ngoài `card` trong `ui-iced-kit`), card `528 px` căn giữa, **title bar riêng** (`surface`, kéo thả di chuyển cửa sổ dialog + nút đóng `✕`), đường kẻ `1 px`, body có thể cuộn khi thu gọn (`padding = 14 px`), **nút resize ở góc phải dưới**, và **hàng nút bottom** chuẩn `[Reset] [Live Preview] ........ [OK] [Cancel]`.
   - **Seamless IDE Chrome**: không đặt border 4 cạnh lên vỏ ngoài (`shell`) hay xếp chồng 2 border cạnh nhau giữa các toolbar/panel; dùng duy nhất `1 px` hairline divider tại ranh giới giữa các panel phẳng (`top_toolbar |1px| canvas`), còn thanh pill nổi dưới đáy đặt trên nền `tokens.background` (không vẽ đường kẻ ngang cắt phía trên viên pill; chỉ thêm divider `1 px` trước `status_bar` khi bật).
   - **Top Toolbar & Tách biệt Dialog**: thanh trên chuẩn `Open | Export | Print | [Film Strip icon] [Full Screen icon] ...... Settings` (không để ô nhập debug/IME thừa trên toolbar); hộp thoại **Export** (`export_image`) và **Print** (`print_image`) tách riêng hoàn toàn (không gộp chung một hộp thoại), đều đăng ký control/command độc lập tại `engine-viewer`.
   - **Floating Capsule Bottom Bar (`PillBarSpec` & `PillBarLayout`)**: thanh điều khiển đáy theo phong cách Windows Photo Viewer:
     - Vỏ capsule bo tròn toàn phần (`capsule_height = 34 px`, `capsule_radius = 17 px`, nằm giữa strip `52 px`), cánh trái (`Zoom Out`, `Zoom In`, `Fit`, `100%`), cụm giữa ghép khít (`Prev` cánh cong trái `13 px`, nút tròn `Play`/`Pause` `42×42 px` nổi giữa với viền halo `2 px` gối đều `4 px` sang mỗi cánh, `Next` cánh cong phải `13 px`), cánh phải (`Rotate Left`, `Rotate Right`, vạch chia `1 px`, nút `Move to Trash` màu `Danger`).
     - Để tránh lệch layout trong `iced` flexbox với hai cánh bất đối xứng, bắt buộc tính toán một lần qua `PillBarLayout::compute(...)`, dùng `spacing(0)` + spacer tường minh và khóa cùng chiều rộng `capsule_width` cho cả layer `capsule` và layer `orb` trong `stack!`.
   - **Move to Trash (`viewer.trash`)**: hành động xoá dùng cơ chế chuyển tệp vào Thùng rác hệ thống chuẩn Freedesktop (`.trashinfo` + `files/`, hỗ trợ phím `Del` và context menu), tự chuyển sang ảnh tiếp theo trong playlist và phát thông báo i18n, không xoá vĩnh viễn đột ngột.
   - **Menu chuột phải đồng bộ (`ContextMenuEntry`)**: canvas hỗ trợ menu ngữ cảnh chuột phải (`ui-kit::build_canvas_context_menu`) dùng chung cấu trúc, phím tắt và EN/VI i18n giữa cả 2 backend (`Open`, `Export`, `Print`, `Zoom +/-/100%/Fit`, `Prev/Next`, `Rotate`, `Copy Path`, `Film Strip`, `Full Screen`, `Move to Trash`, `Settings`).
   - **Tự ẩn Top Toolbar, Viewer Control & Status Bar qua Settings**: Settings cung cấp 3 tuỳ chọn bật/tắt tức thì (có Live Preview): `auto_hide_toolbar` (mặc định `false`), `show_viewer_controls` (mặc định `true`), và `show_status_bar` (mặc định `false` — không hiện status bar khi khởi động). Thanh điều khiển capsule dưới đáy luôn hiển thị ổn định.
   - **Định dạng Ảnh, Filmstrip Lazy-Load & Khởi động**: hỗ trợ đầy đủ `PNG`, `JPEG`, `WebP`, `GIF`, `BMP`, `TIFF`, `AVIF`, `HEIC`/`HEIF`, `ICNS`, `ICO` đồng bộ giữa `SUPPORTED_IMAGE_MIME_TYPES`, nhận diện magic bytes + extension, bộ lọc `rfd::FileDialog`, thumbnail filmstrip bất đồng bộ (`ThumbnailCoordinator`) và `.desktop` `MimeType=`; khi khởi động với tệp/thư mục/`file://` URI, cửa sổ tự fit tỉ lệ hợp lý (`StartupWindowFit::AutoFit`) và canvas luôn hard-clip gọn trong vùng hiển thị.
   - Không đặt `active = true` cố định cho các nút lệnh hành động thông thường như `Open`.

4. **`i18n` (`crates/engine-ui/src/i18n.rs`)**:
   - `Locale` (`En`, `Vi`) được quản lý tập trung trong `UiState.locale` và đổi tức thì qua command `ui.locale.set`.
   - Toàn bộ từ điển nhúng tĩnh (`0 ms` I/O khi khởi động).
   - `ControlStatus`, `DialogState`, thông báo rỗng/trợ giúp/lỗi resolve văn bản theo `UiState.locale` tại engine/snapshot; component UI chỉ hiển thị chuỗi đã dịch.
   - Mọi key dịch phải có đủ bản dịch khác rỗng cho cả `En` và `Vi` (kiểm chứng bằng unit test).

---

## 2. Shared UI-Kit (`crates/ui-kit`, `L4`) & Adapters (`L5`) — Tái sử dụng Đa ứng dụng

- **`crates/ui-kit` (`0%` GUI, [README](../crates/ui-kit/README.md))** là thư viện UI-Kit độc lập domain dùng chung cho `photoncz-viewer`, `photon-cz-editor` và mọi ứng dụng khác trên nền `engine-ui`:
  - `button`: `ButtonSize`, `ButtonModel`, `ButtonStyle`, `ButtonInteractState`, `SegmentEdge`, `ToggleSwitchMetrics`, `resolve_button_style`, `segment_edge`.
  - `dialog`: `DialogMetrics` (kèm `clamp_size`, `clamp_offset`), `DialogViewModel`, `DialogFieldModel` (`is_inline_row`), `DialogButtonModel`.
  - `toolbar`: `ToolbarMetrics`, `PillActionItem`, `PillBarSpec`, `PillBarMetrics`, `PillBarLayout` (`PillBarLayout::compute`).
  - `icons`: `IconPrimitive`, `icon_primitives`, `rasterize_icon_rgba`, `ALL_ICONS`.
  - `menu`: `ContextMenuEntry`, `ContextMenuMetrics`, `build_canvas_context_menu`.
  - Root (`lib`): `InputStyle`, `resolve_input_style`.
- **Phân tách adapter độc lập domain (`ui-iced-kit` `L5`, `kit` & `pill`)**:
  - `ui-kit` (`L4`), `ui-iced-kit/src/{kit.rs, pill.rs, theme.rs, image_stage.rs}` (`L5`), `ui-egui/src/{kit.rs, pill.rs, theme.rs}` chỉ đọc Contract từ `engine-ui` (`L1`) và `ui-kit` (`L4`), **không phụ thuộc `ViewerState`**; các app khác chỉ cần truyền `ControlStatus`/`ControlLookup`, `DialogState`, `PillBarSpec` của riêng mình là tái sử dụng nguyên vẹn 100% giao diện button, toggle, segmented control, toolbar, pill bar và modal dialog.
- **API song sinh giữa `ui-iced-kit::kit` (`L5`) và `ui-egui::kit` (`L6`)**:
  - `action_button`, `action_icon_button`, `icon_button`, `floating_pill_bar`
  - `toggle_control`, `segmented_group`, `divider`
  - `themed_toolbar`, `themed_panel`, `themed_shell`
  - `modal_dialog_card` / `modal_overlay`, `dialog_field_row`, `dialog_button`
- **Cửa sổ & Icon theo hệ thống**: Cửa sổ sử dụng native OS titlebar & window controls (`decorations: true`) cùng system icon theme (`Icon=image-x-generic` ở `.desktop`); tiêu đề cửa sổ đồng bộ trực tiếp từ Engine Core (`PhotonCZ Viewer (egui+glow)` / `PhotonCZ Viewer (iced+wgpu)` kèm tên ảnh, kích thước, zoom, góc xoay).
- **Cấm widget trần ngoài `kit.rs`**:
  - Các module trong `components/` (`top_toolbar`, `bottom_toolbar`, `filmstrip`, `canvas_view`, `dialog_host`) không gọi trực tiếp `ui.button(...)` hay `iced::widget::button(...)` mà phải đi qua `kit::*`.
- **Luồng dữ liệu một chiều (`Snapshot -> CommandInvocation`)**:
  - Component không tự giữ state nghiệp vụ và không gọi trực tiếp hàm xử lý ảnh; mọi tương tác phát message chuyển thành `CommandInvocation` gửi vào `SharedSession`.
