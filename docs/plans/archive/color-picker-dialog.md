# Plan: Full-Parity Color Picker Dialog (`photoncz-painter`)

- **Status:** Active
- **References:** `photocraft` `v0.24.3` (`bb1eebce58`) — `crates/ui-egui/src/dialogs/color_picker_ui.rs`, `color_picker_preview.rs`, `color_picker_ui/{live_preview.rs,tests.rs,screen_button_tests.rs}`, `color_picker_eyedropper_tool_tests.rs`, `color_picker_swatch_name_tests.rs`, `color_picker_drag_tests.rs`, `menu_catalog.rs:800`. Framework picker: `craft-libs@5a1966b61206ab083157d44650c0d719176a3dde` (`crates/color-ui/src/ui/picker/{mod.rs,full.rs,compact.rs}`, `picker_dialog.rs`) — dependency ngoài, **không vendored**, tự dựng lại bằng iced.
- **Attribution:** mọi commit port/referencing photocraft trong plan này phải có trailer `Based-on: photocraft v0.24.3 (bb1eebce58)`.

## Quyết định đã chốt

1. Click chip FG/BG (ToolRail + sidebar) mở **modal Pattern C**, không còn focus sidebar; panel sidebar giữ để xem nhanh.
2. State nằm trong **engine dialog stack** (`DialogState.kind`, `confirm_command`, `preview_command`, `cancel_command`) → CLI/MCP/control-channel parity.
3. **Full parity**: HSB/RGB/HEX/CMYK/Lab/OKLCH, Alpha, `Only Web Colors`, out-of-gamut + not-web-safe warning (click để snap), swatch-library view, compare Old/New, Enter=OK / Escape=Cancel / Alt+Cancel=Reset.
4. Có **Alpha slider + number row** (photocraft ẩn ở Full picker, nhưng yêu cầu thêm).
5. Menu theo photocraft: `Window > Color (F6)` mở modal picker; giữ nguyên entry swatch click. Không thêm mục `Edit` riêng.
6. Lưu plan ở `/home/huynhat/.opencode/plan/color-picker-dialog.md` và bản active repo ở `docs/plans/color-picker-dialog.md`.

## Hành vi đích (đối chiếu photocraft)

- FG/BG picker giữ màu trong dialog; **FG/BG chỉ đổi khi OK**, Cancel/Escape/close không đổi (`color_picker_ui.rs:395-406`, `tests.rs:24-57`). Không có canvas preview cho FG/BG.
- Full layout: vùng 2D vuông + strip dọc; radio chọn model điều khiển vùng/strip; nhóm field 1 = HSB/RGB/HEX (`#` ở cột radio); nhóm 2 = CMYK/Lab/OKLCH/host model; compare chips + warning chips + action buttons (`picker/full.rs:38-128`). Handle cache SV theo hue, không rebuild mỗi frame.
- `PickedColor` giữ `ModelValues` gốc (`picker/mod.rs:33-58`) → inks CMYK đã nhập sống qua OK và mở lại (`tests.rs:75-90`).
- Web-safe: 216 màu, snap khi bật và khi mở nếu nhớ (`picker_dialog.rs:804-827`); warning not-web-safe/out-of-gamut click để apply màu gần nhất (`:1041-1050`).
- Eyedropper: mở picker → tool tạm thành Eyedropper (trừ đang gesture/text edit), click sample canvas, FG giữ nguyên đến OK, đóng picker trả tool/settings cũ (`color_picker_eyedropper_tool_tests.rs:54-313`); transparent/ngoài view không sample (`tests.rs:100-159`).
- Add to Swatches: dialog con xin tên, default `Swatch N`, giữ picker mở, tên rỗng bị từ chối, control-channel confirm được (`swatch_name_tests.rs:1-147`).
- Recent colors: app-level, mới nhất trước, dedup, tối đa 15, chỉ ghi khi OK (`tools/paint_picker.rs`).
- Drag dialog: kéo padding/titlebar, **không** kéo body (`color_picker_drag_tests.rs:42-56`).
- Live canvas preview chỉ cho command target (`type.setStyle`, gradient stop): chạy lệnh thật trên `Document` clone, cache key `(doc, revision, dialog, params)`, damage rect theo layer bounds, không đụng session/history, `shown_for` để OK refresh đúng vùng (`color_picker_preview.rs:22-215`).

## Khoảng trống hiện tại

- Chưa có dialog: `StudioEvent::OpenColorPicker` → `painter.view.selectSidebarTab` (`studio_handlers.rs:206`); `ColorPanelSpec` chỉ SV 48px + hue bar + RGB slider (`color_picker.rs:239-353`).
- `DialogFieldKind` chỉ `Text/Toggle/Select/LocalizedSelect/Number/Info` (`engine-ui/src/lib.rs:177`) → bắt buộc custom card L5.
- `PainterSnapshot.ui_dialog` render generic `dialog_model_overlay` (`components/workspace.rs:167-200`); painter chưa handle `DialogDragStart/DialogResizeStart` (`dialog_handlers.rs:209-242`), viewer đã có (`ui-iced/src/lib.rs:597-626`).
- `PainterState` có `fg_color/bg_color/picker_hue_deg/picker_target_bg/swatches` (`tools.rs:731-735`) nhưng chưa có model metadata/recent colors; chưa có conversion CMYK/Lab/OKLCH/web-safe (chỉ có `ColorMode::Cmyk8` label).
- `painter.tool.eyedrop` luôn ghi FG (`paint_handlers.rs:461-480`) → cần command sample riêng.
- `Window > Color` hiện trỏ sidebar tab (`menus.rs:1564-1571`, không có F6); cần đổi sang picker.
- Chưa có i18n key cho modal picker; test cũ `ui-iced-painter/src/lib.rs:1602` chốt hành vi sidebar.

## Kiến trúc

### L2 `engine-painter` — module mới `color_picker/` (mỗi file ≤ ~300 LOC)
- `model.rs`: `enum ColorModel { Hsb, Rgb, Cmyk, Lab, Oklch }`, `struct ModelValues { model, values }`, conversions sRGB↔HSB/CMYK/Lab/OKLCH (D65), `web_safe_snap`, `nearest_web_safe`, gamut warning. Ghi rõ giới hạn: chuyển đổi sRGB xác định, không ICC; `ColorMode::Cmyk8` chỉ ảnh hưởng output command.
- `state.rs`: `PainterState.picker_model: Option<ModelValues>`, `recent_colors: Vec<Rgba8>` (max 15), `color_picker_tool_restore: Option<PainterTool>`.
- `handlers.rs`: commands (`journal: false`, schema đầy đủ, i18n):
  - `painter.colorPicker.open { target?: "fg"|"bg", color?, title_key? }` → `ui.dialog.open` với `kind="painter.colorPicker"`, fields `{ target, color:[r,g,b,a], hue_deg, model, model_values, only_web_colors }`, `reset_fields` = màu lúc mở, `confirm_command="painter.colors.set"`, `buttons=[Reset, OK, Cancel]`; nếu dialog cùng target đã mở → raise/focus.
  - `painter.colorPicker.set { dialog_id, hex?|rgba?|hsva?|model_values?, hue_deg? }` → parse/validate (hex chỉ 6 ASCII hexdigit, không multibyte/`+`), sync hue, cập nhật fields; không đổi FG/BG.
  - `painter.colorPicker.sample { dialog_id, x, y, source?: "all"|"current" }` → trả màu vào dialog, không ghi FG.
  - `painter.colorPicker.openSwatchName { dialog_id }` → dialog con `ui.dialog.open` (field `name`, default `Swatch N`), OK gọi `painter.swatches.add { color, name }`.
  - `painter.colorPicker.preview { ...fields }` → chỉ dùng cho command target ở Phase 6.
  - `painter.colorPicker.close` → cleanup tool restore.
- I18n En+Vi: title `Color Picker (Foreground/Background/...)`, `Hex/R/G/B/H/S/B/C/M/Y/K/L/a/b/OKLCH/Alpha/Old/New/Only Web Colors/Out of Gamut/Not Web Safe/Eyedropper/Add to Swatches/Recently Used/Swatch Name`.

### L4 `ui-kit` — `ColorPickerSpec` (`studio.rs`)
- Dựng từ `PainterState` + dialog fields: màu hiện tại/đầu, hue, model values, web-safe flag, warnings, labels đã `tr()`, swatch list + recent. Không có string hardcoded trong L5/L6.

### L5 `ui-iced-kit` — tách `color_picker.rs` thành `color_picker/{panel.rs,picker_widgets.rs,dialog_card.rs}`
- `picker_widgets`: SV square/Hue/Alpha bar, parameter size, handle cache theo hue; Old/New chips; warning chips; model radio; hex input.
- `dialog_card`: 2 cột, left `210–230px`, right flexible, divider `1px`, preview strip trên cùng (Old/New; Phase 6 thêm canvas proxy), footer `Reset | Add to Swatches | OK Cancel` (`Standard 28–32px`).
- Drag/resize: header/padding emit `DialogDragStart`; body không emit.

### L6 `ui-iced-painter`
- `PainterSnapshot.color_picker: Option<ColorPickerSpec>`; `workspace.rs` chọn `color_picker_dialog_overlay` khi `kind=="painter.colorPicker"`.
- `StudioEvent::OpenColorPicker{target_bg}` → `painter.colorPicker.open`; `Window > Color` → F6 + cùng command; tool rail chips giữ nguyên.
- Kit events → `painter.colorPicker.set/sample/openSwatchName`; port drag/resize từ viewer.

## Phases & DoD

### Phase 1 — Color model core (L2) ✅ `54e28ec`
- Files: `engine-painter/src/color_picker/{mod.rs,model.rs,i18n.rs}`, `engine-painter/src/tools.rs`, `crates/engine/src/lib.rs` (re-export).
- DoD: HSB/RGB/CMYK/Lab/OKLCH roundtrip tests, web-safe snap, warning flags, alpha preserved, `Rgba8` parity; headless `cargo test -p photon-cz-engine-painter`.

### Phase 2 — Engine dialog commands (L2) ✅
- Files: `color_picker/{fields.rs,handlers.rs}`, `commands/color_picker.rs`, `commands/mod.rs`, `color_picker/dialog_tests.rs`.
- DoD: open/raise, set hex/rgba/hsva/model_values, OK đổi đúng target, Cancel/Reset không đổi, CLI/MCP gọi được commands; no history; schema/i18n tests. Menu/shortcut + chuyển UI sang dialog chuyển sang Phase 3 để card Pattern C sẵn sàng.

### Phase 3 — Pattern C card & drag (L4/L5/L6) ✅
- Files: `ui-kit/src/studio.rs`, `ui-iced-kit/src/color_picker/{mod,widgets,panel,swatches,dialog_card}.rs`, `kit/lib.rs` export, `ui-iced-painter/src/{snapshot.rs,color_picker_snapshot.rs,components/workspace.rs,dialog_handlers.rs,menus.rs,shortcuts.rs,studio_handlers.rs}`, update test `lib.rs`.
- DoD: 2-col render, SV cache, alpha slider+number, all labels via `tr()`, EN/VI no clipping, drag titlebar only, resize grip, no raw widgets; menu `Window > Color (F6)` và click chip FG/BG mở dialog thay sidebar; `cargo xtask ci`.

### Phase 4 — Eyedropper & picker interactions ✅
- DoD: tool switch/restore (OK/Cancel/Escape/close, gesture/text edit exception), canvas sample composite/current layer, transparent/out-of-view ignored, Enter/Escape/Alt+Cancel, compare Old/New reset; UI tests.

### Phase 5 — Swatches, recent, web-safe, warnings ✅
- DoD: swatch-library view (named swatches), recent 15 dedup, `Add to Swatches` child dialog with `Swatch N`, blank name refused, web-safe snap + warning click-to-snap, out-of-gamut warning; headless + control-channel tests.

### Phase 6 — Live document preview (full parity) ✅
- Files: `engine-painter/src/color_picker/{preview.rs,preview_tests.rs}`, `commands/color_picker.rs`, `commands/vector.rs`, `vector_handlers.rs` (`painter.text.recolor`), `tools.rs`; `ui-iced-painter/src/{gpu_cache.rs,snapshot.rs,options_snapshot.rs,color_picker_preview_tests.rs}`.
- DoD: `painter.text.recolor` previews the Type tool's text colour on a cloned document (tagged `1<<60` cache key + damage rect), `painter.colorPicker.preview/clearPreview` quiet commands, Open applies `preview_command`/`preview_params` (title override), Type options expose a Text Color icon action in EN/VI, GPU cache patches only the layer tiles and keeps thumbnails on the committed doc. Refused/untargeted commands leave the canvas alone, Cancel leaves no trace, OK recolours the text layer in one step and leaves FG/BG untouched; 4K UI test + EN/VI tests. Gradient-stop pickers have no UI target yet, so `PREVIEW_COMMANDS` lists the reachable text command only.

## Hard rules (mỗi phase)

- Layer deps向下, `0%` GUI in L0–L4; files ≤ ~300 LOC; no `unwrap/expect/panic/todo/unimplemented/unreachable`/wildcard imports/high complexity.
- 100% menu + i18n parity; zero hardcoded strings in L5/L6; keys tồn tại En + Vi; tooltip-only prose.
- Headless tests L1–L3; UI tests L6; `cargo xtask ci` xanh → **commit ngay 1 atomic commit/phase** với trailer `Based-on: photocraft v0.24.3 (bb1eebce58)`.
- Khi xong: move `docs/plans/color-picker-dialog.md` → `docs/plans/archive/`.
