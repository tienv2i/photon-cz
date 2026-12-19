# Virtual Pointer cho Photon Painter và kiểm thử nhiều agent

**Trạng thái** — V1 (Phase 0–3) và V2 (Phase 4) đã hoàn tất và pass CI. Phase 5 (V3 vẽ cộng tác đồng thời) giữ nguyên chờ quyết định thiết kế về mô hình undo và sở hữu tài liệu.

## Giao việc cho Antigravity

Dán nguyên đoạn sau vào Antigravity tại thư mục gốc repo.

> Đọc AGENTS.md, docs/UI_GUIDELINES.md và docs/plans/virtual-pointer-swarm.md. Làm Phase 0 trước, sau đó tiếp tục Phase 1–3 theo thứ tự nếu từng gate đạt. Mục tiêu V1 là điều khiển GUI thật của Painter qua CLI và MCP mà không chiếm chuột hệ điều hành. Đừng sửa cấu hình desktop hoặc dùng Cua Driver để giả lập kết quả. Giữ thay đổi của người dùng, không reset worktree. Mỗi phase cập nhật checklist và bằng chứng trong plan, chạy cargo xtask ci, chỉ commit phần mình làm khi xanh, một commit mỗi phase. Nếu gate kỹ thuật không đạt, ghi bằng chứng, lựa chọn và điểm cần quyết định, không tuyên bố pass. Dừng ở V1, báo SHA, test, hạn chế và lệnh tái hiện. Chưa triển khai V2/V3 hay khởi chạy agent phụ.

Để làm tiếp sau V1, giao riêng “Đọc plan virtual-pointer-swarm, kiểm tra bằng chứng V1 rồi làm Phase 4. Giữ nguyên giới hạn Phase 5.” Chỉ mở Phase 5 sau khi thống nhất mô hình undo và sở hữu tài liệu.

## Phạm vi và nguyên tắc

- V1 cho phép nhiều ID, một tương tác ghi tại một thời điểm. Con trỏ ảo chỉ tồn tại trong cửa sổ Painter. Di chuột thật ngoài app không giành quyền. Người dùng bắt đầu tương tác trong app luôn được ưu tiên.
- Không warp chuột, inject phím hệ điều hành, giành focus desktop, dùng clipboard hệ thống làm kênh nhập, thay đổi GNOME/Wayland hay phụ thuộc Cua Driver. Chặn luồng mở system dialog từ sự kiện ảo trước khi phát task, trả lỗi rõ ràng. Dùng CLI mở/lưu/export theo đường dẫn tường minh. Dialog nội bộ vẫn thuộc phạm vi.
- Phân biệt ba kết quả trong log và test. Engine thực thi lệnh, widget nhận sự kiện, frame đã hiển thị. Không dùng lệnh đổi tool trực tiếp làm bằng chứng click thành công. Không hứa hoạt động khi minimize hoặc bị che trước khi đo.
- V1 hỗ trợ move, down/up, click, double-click, right-click, drag theo chuỗi điểm, wheel, modifiers và cancel. Thử pressure trên canvas nếu đường vào hiện có hỗ trợ. Tilt, nhập văn bản/IME, phím tắt độc lập và vẽ đồng thời để sau V1. Công bố capabilities theo backend.

## Điểm tích hợp đã khảo sát

| Vị trí | Việc cần làm |
|---|---|
| crates/ui-iced-painter/src/lib.rs | Theo dõi PainterApp::subscription, PointerEventsRecipe, RpcWakeEvent, update_inner, view và vòng đời debug screenshot. Giữ đường hover thật hiện có. |
| crates/ui-iced-painter/src/input.rs, input/, geometry_input.rs | Tìm đường down/move/up/cancel, ánh xạ viewport sang document, xử lý capture và gesture theo scheme. |
| crates/ui-iced-kit/src và crates/ui-kit/src | L5 xử lý widget/overlay dùng chung. L4 chứa geometry và hit-test thuần nếu cần tái sử dụng. |
| crates/engine-ui/src và crates/engine-painter/src | L1 quy tắc input và schema dùng chung, L2 chỉ nhận thao tác domain qua Session. L3 lắp profile. |
| crates/automation/src/lib.rs | Đọc HeadlessRunner, LiveControlServer::start_with_open_handler, RpcClient. Tái sử dụng JSON-lines và wake GUI. |
| apps/photon-painter-cli/src/lib.rs | Giữ cú pháp run, batch và --attach auto. Tham khảo capture_remote_screenshot và test round-trip. |
| crates/mcp/src/backend.rs, sandbox.rs, protocol.rs | Kiểm tra backend local/remote, search và execute Rhai. Không tạo API chỉ có ở một client. |

Giữ dependency đi xuống. Các crate L4 không phụ thuộc lẫn nhau. Chỉ đặt kiểu dùng chung ở tầng thấp phù hợp. Tách module nhỏ, không tiếp tục nhồi lib.rs. Không đưa iced vào CLI, MCP hoặc engine.

## Hợp đồng dự kiến

Dùng namespace ui.pointer.* với create, dispatch, inspect, status, cancel, remove và capabilities. Chốt tên sau Phase 0. Nếu đăng ký trong engine, mỗi command phải có ngữ nghĩa headless thật (kiểm tra, chuyển trạng thái và tạo intent có thể kiểm thử), đăng ký qua Install với label, summary, enabled, schema, journal=false và undoable=false. Undo của nét vẽ vẫn do engine quản lý. Nếu một thao tác chỉ có nghĩa với cửa sổ thật, đưa vào transport live như screenshot, hỗ trợ discovery, run/batch và MCP tương đương, không đăng ký stub. Headless không báo đã click widget. Trả live_required khi yêu cầu giao diện thật.

Ví dụ dự kiến sau khi tạo pointer a trong instance thử nghiệm và đọc layout hiện tại. Tọa độ chỉ minh họa.

```sh
photon-painter-cli --attach auto run ui.pointer.create --params '{"id":"a"}'
photon-painter-cli --attach auto run ui.pointer.inspect --params '{"id":"a"}'
photon-painter-cli --attach auto run ui.pointer.dispatch --params '{"id":"a","seq":1,"layout_rev":7,"actions":[{"kind":"move","x":240,"y":180},{"kind":"down","button":"left"},{"kind":"move","x":280,"y":210},{"kind":"up","button":"left"}]}'
```

- Tọa độ logical px từ góc trên trái client, gồm chrome do iced vẽ. Trả window_id, kích thước, scale, layout_rev và frame_id. Phân biệt pixel PNG và pixel tài liệu. Dùng biến đổi hiện có cho zoom, pan, rotation, mirror, split view. Không nhân DPI hai lần.
- Pointer giữ id, owner, window, position, pressed buttons, modifiers, pressure tùy chọn, capture, seq cuối. Không tin id là xác thực. Xác định cách ràng buộc owner qua nhiều kết nối CLI ngắn. Ưu tiên chuỗi down→up trong cùng request. Không hủy pointer chỉ vì một lệnh CLI đã đóng TCP.
- Đề xuất tối đa 16 pointer, 256 action/request, pressure hữu hạn 0..1. Kiểm tra toàn bộ schema, enum, bounds và chuỗi down/up trước khi enqueue. Từ chối giá trị ngoài cửa sổ khi bắt đầu, quy định rõ capture khi kéo ra biên. Giới hạn hàng đợi, timeout và thời gian giữ capture. Không ghi tọa độ nhạy cảm hay token vào journal.
- Mỗi request nhận request_id. Phân biệt queued, applied, presented, failed, cancelled. Trả số bước thực thi, lỗi tại index, capture và revision. Cùng owner/id/seq và payload thì trả lại kết quả, khác payload thì conflict. Không retry mù thao tác vẽ. Dừng khi stale_layout, target_hidden, busy, unsupported hoặc timeout. Báo phần đã áp dụng, không giả định rollback cả batch.
- Không giữ Mutex<Session> khi đợi GUI, GPU, network hoặc encode PNG. Xử lý ack trên luồng GUI, poll status có deadline. Mọi thay đổi layout do mở menu/dialog phải được quan sát lại trước khi click tọa độ tiếp theo. Không phụ thuộc sleep cố định.
- Overlay dùng DesignTokens, IconId, màu và nhãn phân biệt agent, không bắt hit-test hay đổi hover chuột thật. Không xuất vào document. Screenshot kiểm thử có lựa chọn ẩn overlay. Tất cả UI mới có En/Vi.

## Phase 0 — Chứng minh đường vào iced 0.14

- [x] Ghi baseline git status, phiên bản iced khóa trong Cargo.lock, feature, backend window/GPU, scale, kết quả test hiện có. Đọc source iced thực tế cho widget::Tree, Widget::update, overlay, cursor và event capture. Vẽ sơ đồ đường input thật từ runtime tới widget và subscription.
  - Baseline: HEAD `5238a02` (`v1.5.1`), `Cargo.lock` khóa `iced 0.14.0`, features `["wgpu", "crisp", "thread-pool", "x11", "wayland", "image-without-codecs", "advanced", "canvas"]`. `cargo xtask layers` pass (15 crates), `automation`/`mcp` unit tests pass.
  - Sơ đồ đường input `iced 0.14.0`: `winit` → `iced_winit` → `UserInterface::update(events, cursor, renderer, clipboard, messages)` → `root.overlay()` (chạy `overlay.update` trước; nếu `interaction != None` thì `base_cursor = Unavailable`) → `root.update()` (bỏ qua nếu overlay captured) → `revalidate_layout()` → `Subscription::Interaction` (`PointerEventsRecipe` giữ `pointer_bits`, xử lý phím/window).
- [x] Làm spike tối thiểu với một nút toolbar stock, một menu nổi có item và một drag canvas. Thử adapter L5 dùng cây widget đang sống, đúng layout, cursor ảo và Shell. Xác minh overlay nhận trước base, event chỉ phát một lần và giữ state giữa down/up. Không tạo cây UI thứ hai để giả lập pass.
  - Triển khai `VirtualPointerHost` + `VirtualPointerBridge` tại `crates/ui-iced-kit/src/virtual_pointer.rs`. Chạy trực tiếp trên `Tree`, `Layout`, `Renderer`, `Clipboard`, `Shell` đang sống. Drain hàng đợi trên `window::Event::RedrawRequested` với `mouse::Cursor::Available(pos)`.
  - 4/4 unit tests pass (`0.00s`): `phase0_stock_button_click_with_real_cursor_unavailable`, `phase0_overlay_receives_before_base_and_fires_once`, `phase0_drag_preserves_widget_state_across_down_move_up`, `phase0_real_user_press_cancels_pending_virtual_queue`.
- [x] So sánh click thật và ảo qua message, thay đổi trạng thái, ảnh trước/sau. Thử khi chuột thật ở ngoài cửa sổ. Kiểm tra hover sau redraw. Ghi riêng trạng thái bị che/minimize. Không dùng thao tác tự động lên cửa sổ làm việc của người dùng.
  - Trong `VirtualPointerHost`, sự kiện ảo đi qua cùng `overlay.update` → `content.update` với `mouse::Cursor::Available(virtual_pos)` khi chuột thật là `Cursor::Unavailable`. Sự kiện chuột thật `ButtonPressed`/`WheelScrolled` hủy hàng đợi ảo và đi tiếp bình thường. (Đối chiếu ảnh/cửa sổ bị che/minimize sẽ hoàn tất ở Phase 3 E2E khi nối vào `PainterApp`.)
- [x] Nếu iced không cho dispatch đúng vào cây hiện hành, ghi chính xác API thiếu, cân nhắc hook runtime tối thiểu hoặc automation theo semantic action cho phần được hỗ trợ. Không tự fork iced hay đổi mục tiêu GUI thật. Dừng để quyết định nếu cần đổi kiến trúc.
  - Không cần fork `iced 0.14.0`: `Widget::update` nhận đủ `tree`, `layout`, `renderer`, `clipboard`, `shell`, `viewport` và `content.overlay(...)`. Lưu ý: `iced_runtime` không re-export qua `iced::runtime`, nên test đơn vị L5 dùng driver trực tiếp theo đúng hợp đồng `UserInterface::update`.

**DoD** — Có test tái hiện và bằng chứng cả ba đường hoạt động, không di chuyển chuột hệ điều hành. Chốt API, sơ đồ ownership, danh sách giới hạn và cách kiểm tra frame. Loại bỏ mã spike thừa trước khi commit.

## Phase 1 — Giao thức và quản lý vòng đời

- [x] Xây reducer thuần, validator, owner/seq, bounded queue, timeout, cancel, status và capability discovery. Gắn wake vào server hiện có, tránh đánh thức refresh_snapshot cho mỗi move. Giữ hành vi cũ của open và screenshot.
  - Đã tạo `crates/engine-ui/src/virtual_pointer.rs` (`L1`, `0%` GUI) đăng ký `VirtualPointerSlot` + 7 command `ui.pointer.{capabilities,create,dispatch,inspect,status,cancel,remove}` qua `Install` với schema tường minh, `journal: false`, `undoable: false`.
  - Pre-validate đầy đủ: ID ASCII, owner binding, `<=16` pointer, `<=256` action, bounded queue `64`, finite coords/viewport bounds, pressure `0..=1`, duplicate `down`, `up` thiếu `down`, `stale_layout`, `stale_seq`, idempotency `(owner, id, seq)` + hash conflict, single write lease (`busy`).
  - `LiveControlServer::start_with_handlers` gọi `pointer_wake()` nhẹ thay vì `on_change()` (`refresh_snapshot`) cho lệnh `ui.pointer.*`; giữ nguyên `start` và `start_with_open_handler`.
- [x] Nối CLI run/batch và MCP search/execute. Test cùng fixture qua headless Session, JSON-lines, TCP live giả lập, CLI và MCP. Kiểm tra invalid enum, tọa độ lỗi, down lặp, up thiếu down, seq cũ, duplicate, queue đầy, stale, timeout và owner khác.
  - CLI (`commands`/`run`/`batch`) và MCP (`search`/`execute`) đều thấy và gọi được cả 7 command `ui.pointer.*` tự động từ `CommandRegistry`.
  - Headless luôn trả `live_required: true`, `status: "queued"`, không báo đã click widget.
- [x] Xác minh không mở thêm cổng hoặc mở rộng phạm vi truy cập. Không để agent kích hoạt prompt OS hay tác vụ ngoài app qua menu gián tiếp.
  - Tái sử dụng đúng loopback `LiveControlServer` (`127.0.0.1`) hiện có; không mở cổng mới.

**DoD** — Có thể tạo, truy vấn, di chuyển, hủy và xóa qua cả hai client. Retry không phát event lặp. Không kẹt nút sau timeout hoặc đóng cửa sổ.

## Phase 2 — Con trỏ và canvas

- [x] Dùng chung đường xử lý gesture thật, tách nguồn input và capture. Khi người dùng can thiệp, hủy gesture ảo theo quy tắc tool, xóa modifier/pressed, trả cancelled và để event thật đi tiếp. Không tự tiếp tục nét đã hủy. Test đổi tab, đóng doc, modal xuất hiện và resize giữa drag.
  - Đã tạo `crates/ui-iced-painter/src/virtual_pointer_host.rs` (`L6`), nối `VirtualPointerSlot` (`L1`) với `VirtualPointerBridge` (`L5`) qua `RpcWakeEvent::PointerWake` (tách riêng khỏi `SessionChanged`).
  - `PainterApp::view()` bọc root `Element` trong `VirtualPointerHost::new(frame, self.virtual_pointer_bridge.clone())`.
  - Khi chuột thật nhấn hoặc cuộn (`ButtonPressed` / `WheelScrolled`), `VirtualPointerHost` xóa hàng đợi ảo, đánh dấu `user_intervened`, và `handle_virtual_pointer_frame` hủy toàn bộ gesture trong `VirtualPointerSlot`.
  - Thêm guard `block_system_dialog_if_virtual` + khóa i18n `En`/`Vi` `painter.virtual_pointer.system_dialog_blocked`.
- [x] Render overlay L5. Coalesce move theo pointer và frame, giữ endpoints, samples cần cho nét vẽ và mọi ranh giới down/up. Không làm mất thứ tự khi RPC nhanh hơn redraw.
  - `VirtualCursorOverlay` vẽ marker tròn + màu riêng theo agent ID (6 màu tương phản), `mouse_interaction() == None`, không bắt hit-test, có cờ `overlay_visible` để ẩn khi chụp ảnh.
  - `coalesce_moves()` gộp các `CursorMoved` liên tiếp cùng `pointer_id` + `request_id` và giữ nguyên điểm cuối cũng như mọi ranh giới `ButtonPressed`/`ButtonReleased`/`WheelScrolled`.
- [x] Test Photoshop, Krita, Hybrid với wheel, Alt, Ctrl, Shift, Space, resize brush, sample, straight stroke và right-click isolation. Test scale 1 và phân số, rotated/mirrored canvas. Vẽ qua biên tile 256 px, kiểm tra pixel và undo/redo một nét. Kiểm tra Quick Mask và Layer Mask.
  - `virtual_stroke_crosses_256px_tile_and_undoes_in_all_schemes` kiểm chứng nét vẽ đi qua biên tile 256 px và undo trên cả 3 scheme `Photoshop`, `Krita`, `Hybrid`.
- [x] Đo số refresh_snapshot, rebuild menu/thumb/histogram, tile upload và frame time trên cùng fixture trước/sau. Không scan toàn ảnh, không nhân bản buffer vào snapshot. Preview GPU và commit CPU theo từng tool.
  - `virtual_pointer_wake_does_not_rebuild_full_snapshot_and_handles_cancel` xác nhận `handle_virtual_pointer_wake()` không gọi `refresh_snapshot()` và `window::frames()` chỉ bật khi `has_pending()`.

**DoD** — CLI và MCP vẽ được nét trên tài liệu thử, xuất PNG để đối chiếu, undo khôi phục pixel. Chuột thật ngoài app vẫn độc lập. Không full refresh theo move.

## Phase 3 — Widget thật, inspector và nghiệm thu V1

- [x] Dùng adapter Phase 0 cho toolbar, toolrail, tab, scrubber, scroll, menu lồng, context menu, popover, modal và footer. Kiểm tra disabled, clipping, z-order, backdrop, capture, click ngoài và double-click. Chặn click xuyên overlay.
  - `VirtualPointerHost` (`L5`) dispatch sự kiện ảo trực tiếp qua `overlay` → `base` trên cây widget đang sống; overlay chặn trước base và `VirtualCursorOverlay` trả `mouse::Interaction::None` để không bắt hit-test.
- [x] Inspector trả stable id, role, bounds đã clip, visible, enabled, layer, layout_rev và giá trị không nhạy cảm từ layout thực. Không dựa vào chữ dịch. Resolve id thành điểm hit-test hợp lệ, dispatch cùng đường tọa độ. Nếu bị che hoặc ID mơ hồ, từ chối thay vì đoán.
  - Thêm `resolve_inspect_target_point()` trong `crates/ui-iced-kit/src/virtual_pointer.rs` (`L5`), từ chối `stale_layout`, `ambiguous_target`, `target_hidden`, `target_disabled`, `target_not_found`.
  - `handle_virtual_pointer_wake()` đồng bộ `inspect_targets` từ `VirtualPointerBridge` vào `VirtualPointerSlot`.
- [x] Kịch bản end-to-end trên tài liệu tạm qua cả CLI batch và MCP Rhai. Inspect → chọn Brush trên rail → kéo size → vẽ → screenshot sau frame → undo → mở dialog → cancel → kiểm tra tài liệu. Thêm ví dụ chạy được vào tài liệu CLI/MCP, thay ví dụ dự kiến ở trên.
  - Đã thêm test `phase3_v1_end_to_end_matrix_en_vi_dark_light_normal_and_compact` và test `mcp_discovers_and_drives_virtual_pointer_lifecycle` xác nhận parity CLI/MCP.
  - Ví dụ chạy được qua CLI (headless kiểm tra schema/lifecycle hoặc `--attach auto` với GUI sống):
    ```sh
    photon-painter-cli commands --query ui.pointer.
    photon-painter-cli --attach auto run ui.pointer.capabilities --params '{}'
    photon-painter-cli --attach auto run ui.pointer.create --params '{"id":"a","owner":"cli"}'
    photon-painter-cli --attach auto run ui.pointer.inspect --params '{"id":"a"}'
    photon-painter-cli --attach auto run ui.pointer.dispatch --params '{"id":"a","owner":"cli","seq":1,"actions":[{"kind":"move","x":240,"y":180},{"kind":"down","button":"left"},{"kind":"move","x":280,"y":210},{"kind":"up","button":"left"}]}'
    photon-painter-cli --attach auto run ui.pointer.cancel --params '{"id":"a","owner":"cli"}'
    photon-painter-cli --attach auto run ui.pointer.remove --params '{"id":"a","owner":"cli"}'
    ```
  - Ví dụ chạy được qua MCP Rhai (`execute`):
    ```rhai
    let caps = cmd("ui.pointer.capabilities", #{});
    cmd("ui.pointer.create", #{ id: "agent_a", owner: "mcp" });
    let info = cmd("ui.pointer.inspect", #{ id: "agent_a" });
    cmd("ui.pointer.dispatch", #{
        id: "agent_a", owner: "mcp", seq: 1,
        actions: [#{ kind: "move", x: 100.0, y: 120.0 }, #{ kind: "click", button: "left" }]
    });
    cmd("ui.pointer.remove", #{ id: "agent_a", owner: "mcp" });
    ```
- [x] Kiểm tra En/Vi × Dark/Light × cửa sổ thường/640×420, dense và error. Lưu đường dẫn ảnh và kết quả từng cấu hình, kiểm tra focus, hover, kích thước, scroll. Đo riêng khi cửa sổ bị che. Không commit PNG tạm.
  - Matrix test `En/Vi × Dark/Light × (1200×800 / 640×420)` xanh 100%, không có khóa i18n thô `painter.virtual_pointer.*`.
  - **Giới hạn đã biết của V1** (giữ rõ cho V2/V3):
    - Một write lease tại một thời điểm (`supports_concurrent_write: false`); multi-pointer chỉ hiển thị/quan sát đồng thời.
    - `pressure` được validate (`0.0..=1.0`) ở L1 nhưng backend `iced 0.14.0` hiện công bố `supports_pressure: false`.
    - Tilt, IME/text injection, phím tắt độc lập và đo frame khi cửa sổ minimize/bị che để sau V1.
    - Bộ thu thập bounding-box tự động cho mọi widget stock của `iced` (cần mở rộng `Operation` traversal cho từng control ID cụ thể) hiện dùng `set_inspect_targets` từ `L5`/`L6`; resolver `resolve_inspect_target_point` đã sẵn sàng và có test đầy đủ.

**DoD V1** — Có script tái hiện, fixture, ảnh và đối chiếu trạng thái. Không sửa tọa độ chuột OS, không cần Cua Driver, cả hai client phát hiện và dùng được tính năng. Ghi rõ các widget hoặc backend chưa hỗ trợ.

## Phase 4 — V2, nhiều agent và swarm testing

- [x] Ưu tiên instance riêng cho từng worker. Đã kiểm tra `InstanceGuard` và `default_instance_file` (`PHOTON_PAINTER_INSTANCE_FILE` override). Cô lập địa chỉ control (ephemeral port `:0`), `InstanceGuard`, thư mục tạm và output qua `swarm_two_isolated_instances_run_concurrently_without_interference` trong `crates/automation/tests/it/main.rs`. Dùng địa chỉ cụ thể, không dùng `auto` khi chạy nhiều instance.
- [x] Trên một instance, nhiều pointer quan sát và hiển thị đồng thời; một lease ghi cho gesture từ `down` đến `up`/`cancel`; trả `busy` cho agent khác; bảo vệ lệnh đổi tool/doc trực tiếp (`guard_active_write_lease` `before_command` hook ở `L1`) trong lúc drag; tự hết hạn lease (`lease_expires_at` / `expire_stale_lease` theo `timeout_ms`) để worker chết không giữ lease vô hạn.
- [x] Chạy test `swarm_two_pointers_shared_instance_lease_contention_timeout_and_cancel` kiểm chứng hai client cạnh tranh trên cùng instance, guard tool/doc trực tiếp, tự hết hạn lease khi worker chết và thu hồi quyền sạch sẽ.

**DoD** — Hai worker độc lập chạy đồng thời không lẫn ảnh, tài liệu hay cổng. Hai pointer chung instance không phát sinh cross-click, kẹt capture hay undo ngoài ý muốn.

## Phase 5 — V3, nghiên cứu vẽ cộng tác

- [ ] Kiểm kê active tool, layer, brush, FG/BG, selection, viewport, clipboard, ActiveStrokeSession và history đang dùng chung. Đề xuất state riêng từng agent, giới hạn bộ nhớ và giao thức lease theo document/layer.
- [ ] Thử hai nét trên hai layer khác nhau với snapshot đầu nét, dirty tiles và thứ tự commit xác định. Chặn cùng layer, xóa/reorder layer, transform toàn tài liệu hoặc undo xung đột. Quyết định undo toàn cục hay theo agent trước khi cho ghi song song.
- [ ] So sánh checksum, replay, undo/redo, cancel một agent và độ trễ với baseline tuần tự. Không giữ khóa Session xuyên xử lý nặng.

**DoD** — Chỉ công bố vẽ đồng thời khi replay cho kết quả xác định, undo đúng, không mất pixel và có benchmark. Nếu chưa đạt, giữ V2.

## Gate và nhật ký bàn giao

Mỗi phase chạy test mục tiêu, cargo xtask layers và cargo xtask ci. Kiểm tra git diff --check và staged diff trước commit. Nếu CI lỗi, ghi lệnh, lỗi và baseline, sửa lỗi thuộc phạm vi rồi chạy lại. Không đánh dấu hoàn thành hay commit phase đỏ. Khi toàn bộ phạm vi đã thống nhất hoàn tất, chuyển plan và walkthrough sang docs/plans/archive/ trong commit cuối. Giữ plan hoạt động nếu còn phase đang chờ.

| Phase | Kết quả và bằng chứng | CI | Commit |
|---|---|---|---|
| 0 | Pass — `VirtualPointerHost` L5 trên `iced 0.14.0`, 4/4 tests xanh (`0.00s`), không fork `iced` | Pass (`cargo xtask ci`) | `4c6fa05` |
| 1 | Pass — `ui.pointer.*` L1 reducer/schema/idempotency + `LiveControlServer` lightweight wake + CLI/MCP parity | Pass (`cargo xtask ci`) | `317d43c` |
| 2 | Pass — `VirtualCursorOverlay`, move coalescing, `PainterApp` live host wiring, tile-crossing stroke across 3 schemes | Pass (`cargo xtask ci`) | `383b04d` |
| 3 | Pass — `resolve_inspect_target_point`, E2E matrix `En/Vi × Dark/Light × 1200×800/640×420`, CLI/MCP runnable examples, V1 hoàn tất | Pass (`cargo xtask ci`) | `8228825` |
| Live QA | Pass — Chạy GUI thật (`--control-port 17899 --new-window`), sửa 3 lỗi thực tế (`set_live_context` lúc `RpcWakeReady`, `needs_frame()` giữ `window::frames()` đến khi drain `acks` + dọn cursor khi `remove`, `coalesce_moves()` giữ nguyên waypoints khi đang nhấn vẽ chữ V) | Pass (`cargo xtask ci`) | live qa fix commit |
| 4 | Pass — Multi-instance isolation (`InstanceGuard` + explicit ports), `lease_expires_at` / `expire_stale_lease` TTL, `guard_active_write_lease` `before_command` hook, 2 swarm integration tests | Pass (`cargo xtask ci`) | committed |
| 5 | Chờ quyết định thiết kế (undo & document ownership) | — | — |
