# Plan: Audit P0 Bug Fixes, ToolRail & Engine Hygiene

> Generated from the full application, ToolRail, Engine, and UI Shell audit.
> Scope: Fix all P0/High bugs across UI Shell, Pop-up Palette, Dialogs, ToolRail/Input, Engine safety, and i18n/UI hygiene.

---

## Phase 1 — UI Shell, Pop-up Palette, Dialogs & Shortcut Command Fixes

**Goal**: Fix all broken/dead UI controls, dialog interactions, and nonexistent command dispatches.

- [x] **Pop-up Palette commands** (`crates/ui-iced-kit/src/popup_palette.rs`):
  - Replace `"painter.color.swap"` → `"painter.colors.swap"`.
  - Replace `"painter.color.set"` (`{ "fg": [...] }`) → `"painter.colors.set"` (`{ "color": [...], "target": "fg" }`).
  - Pass `{ "fit": true }` to `"painter.view.zoomReset"`.
- [x] **Shortcut registry commands** (`crates/engine-ui/src/shortcuts.rs`):
  - Replace `"painter.tool.set"` → `"painter.tool.select"`.
  - Replace `"painter.view.mirrorHorizontal"` → `"painter.view.toggleMirror"`.
- [x] **Adjustment Layer Properties live UI sync** (`crates/ui-iced-painter/src/studio_handlers.rs`):
  - Update `self.snapshot.right_sidebar` adjustment fields during `exec_adjustment_layer_hot` so sliders/checkboxes reflect live edits without full `refresh_snapshot()`.
- [x] **Space+Drag pan in studio dialogs** (`crates/ui-iced-painter/src/lib.rs`):
  - Update `self.space_held` on `Space` press/release before delegating to Liquify / Camera Raw / AI Studio key handlers.
- [x] **AI Studio scrollbar pan & status polling** (`crates/ui-iced-painter/src/ai_studio_dialog.rs`, `lib.rs`):
  - Add delta (`+=`) on `StagePointerKind::ScrollbarPan`.
  - Include `self.ai_studio_ui.is_some()` in `selection_tick_stream` subscription condition.
- [x] **Camera Raw Zoom click & Invert Mask button** (`crates/ui-iced-painter/src/camera_raw_dialog.rs`):
  - Handle `CameraRawTool::Zoom` click on canvas (`Alt+Click` zooms out).
  - Render `InvertMask` button in `build_left_panel`.
- [x] **Channels panel Ctrl/Cmd+Click** (`crates/ui-iced-painter/src/studio_handlers.rs`):
  - Dispatch proper `source` for R/G/B, CMYK, and Layer Mask channels.

**DoD**: Unit tests covering fixed command dispatches & channel selection + `cargo xtask ci` passes + atomic commit.

---

## Phase 2 — ToolRail, Canvas Input & 3-Mode Scheme Bug Fixes

**Goal**: Fix broken ToolRail tools (`ConvertPoint`, `Width`, Vector `Eraser`, `Blend`, `Eyedropper`), Fit-zoom hit-testing, and 3-mode `CanvasControlScheme` shortcut inconsistencies.

- [x] **`ConvertPoint` handle break** (`crates/ui-iced-painter/src/input.rs`, `crates/engine-painter/src/path_edit_handlers.rs`):
  - Preserve `break_smooth: true` during drag when initiated by `ConvertPoint` instead of overwriting with `self.modifiers.alt()`.
- [x] **`Width` tool visibility, width base & lifecycle** (`crates/ui-iced-painter/src/snapshot.rs`, `input.rs`, `options_snapshot.rs`):
  - Include `PainterTool::Width` in `project_vector_overlay`.
  - Use active vector layer's `stroke_width` (fallback `ws.brush_size`) as base width instead of `brush_cursor` (`16.0`).
  - Clear `width_drag` on `Escape`, tool switch, and touch cancel; avoid showing `VectorBrush` options for `Width`.
- [x] **Vector `Eraser` drag support** (`crates/ui-iced-painter/src/input.rs`):
  - Track drag state on `on_stage_press` and erase continuously during pointer move until release.
- [x] **`Blend` tool cycling & options enablement** (`crates/engine-painter/src/handlers.rs`, `crates/ui-iced-painter/src/options_snapshot.rs`):
  - Include `PainterTool::Blend` in `Shift+A` cycle (`PathSelect → DirectSelect → Blend → PathSelect`).
  - Gate `Reverse Spine` / `Expand` / `Release` buttons on `has_blend_layer` instead of `has_doc`.
- [x] **`Eyedropper` live Color Picker drag & Alt+Click BG** (`crates/ui-iced-painter/src/input.rs`):
  - Route drag move to `painter.colorPicker.sample` when Color Picker is open; support `Alt+Click` to sample BG color.
- [x] **Fit-zoom hit-testing** (`crates/ui-iced-painter/src/input.rs`, `shortcuts.rs`):
  - Replace `d.zoom_override.unwrap_or(1.0)` with actual effective zoom (`compute_fit_zoom`) for Vector, Path, Blend, and Guide hit-testing.
- [x] **Lifecycle & 3-mode shortcut consistency** (`crates/ui-iced-painter/src/input.rs`, `shortcuts.rs`, `sidebar_snapshot.rs`, `menus.rs`, `crates/engine-painter/src/handlers.rs`):
  - Clear `vector_brush_draft` on `Escape`/tool switch/touch cancel.
  - Include `SelectionBrush` in `Shift+W` cycle and arrow-key nudge.
  - Respect `CanvasControlScheme` for ToolRail `W` label and View menu Wrap-Around shortcut label.

**DoD**: Unit tests for `ConvertPoint`, `Shift+A`/`Shift+W`, and 3-mode scheme labels + `cargo xtask ci` passes + atomic commit.

---

## Phase 3 — Engine Data Safety, Correctness & UI/i18n Hygiene

**Goal**: Fix data-loss risks, locked-layer bypasses, stale caches, AI Studio error/undo bugs, and hardcoded UI strings / raw Unicode icons.

- [ ] **True atomic file writes** (`crates/engine-painter/src/io.rs`):
  - Implement `write_bytes_atomic` using sibling temp file + `fs::rename` with cleanup on error.
- [ ] **Enforce `layer.locked` in studio dialogs** (`crates/engine-painter/src/camera_raw_handlers.rs`, `liquify_handlers.rs`, `ai_studio_handlers.rs`):
  - Reject opening/applying destructive edits on locked layers.
- [ ] **Color mode conversion completeness** (`crates/engine-painter/src/color_mode_ops.rs`):
  - Rebuild `vec_data.cache` & `text_data.cache`, convert fill/stroke gradients, and convert `inner_shadow`, `inner_glow`, `bevel_emboss`, `gradient_overlay`.
- [ ] **AI Studio error propagation & undo hygiene** (`crates/engine-painter/src/ai_studio_handlers.rs`, `ai_studio_session.rs`):
  - Surface inference failures in command result/payload and avoid pushing a no-op undo snapshot when `AiOnnxInpaint` fails.
- [ ] **`.pcz` recovery title preservation** (`crates/engine-painter/src/autosave.rs`, `pcz.rs`):
  - Preserve original `doc.title` on autosave recovery instead of overwriting with `"doc_<id>"`.
- [ ] **i18n & UI hygiene** (`workspace.rs`, `snapshot.rs`, `dialog_handlers.rs`, `sidebar_snapshot.rs`, `sidebar_panels.rs`, `filter_pack_handlers.rs`, `crates/mcp/src/protocol.rs`):
  - Localize hardcoded `"Fit"`, `"Mirrored"`, `"{} layers"`, `"Zoom {}"`, `"Essentials"`, and filter pack options (`Spin`/`Zoom`/`Uniform`/`Gaussian`) in both `En` & `Vi`.
  - Preserve `· {color_mode}` on tab `zoom_label` in `exec_view_only`.
  - Use `d.total_layer_count()` in Properties panel.
  - Replace raw `"●"`/`"○"` and `"←↑↓→"` in `sidebar_panels.rs` with `IconId`.
  - Update `"photon-cz"` references in `crates/mcp` to `"photon-painter"`.

**DoD**: Unit tests for atomic write, locked layer guard, color mode vector/text cache, AI Studio error/undo, and En/Vi i18n parity + `cargo xtask ci` passes + atomic commit + archive plan to `docs/plans/archive/`.
