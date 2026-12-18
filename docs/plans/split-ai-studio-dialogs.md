# Split AI Studio into Standalone Dialogs & AI Models Manager

> Replace the monolithic `Filter › AI Studio…` dialog with 3 focused, single-purpose `CanvasStudioDialog` workspaces (**Gemini Dewatermark**, **Watermark Remover**, **AI Background Remover**) plus a dedicated **AI Models…** manager modal under `Filter › AI`. Keeps the existing CPU `Layer › Remove Background` dialog untouched.

## Confirmed Decisions

1. **Menu placement**: Submenu `Filter › AI` containing `Gemini Dewatermark…`, `Watermark Remover…`, `AI Background Remover…`, separator, `AI Models…`.
2. **AI Background Remover**: Standalone dialog (`rembg` ONNX), separate from existing CPU `Layer › Remove Background`.
3. **AI Models Manager**: Include a dedicated `AI Models…` modal managing all 8 cataloged models (`download`, `cancel`, `warmup`, `unload`, `import .onnx`, `delete`, `warmup_policy`).

## Architecture Notes

- **Shared `L6` studio shell, strict `L2` mode isolation**: Reuse `CanvasStudioDialog` + `StudioDialogGpuCache` (no duplicating ~1.5k LOC of pan/zoom/split/undo boilerplate), locking each session to a single `AiToolKind` (`GeminiDewatermark` | `WatermarkRemover` | `AiBackgroundRemover`).
- **Module size (`AGENTS.md` §3.4)**: Split `crates/engine-painter/src/ai_studio_session.rs` (842 LOC) into focused submodules (`ai_tools/{mod,gemini,watermark,rembg}.rs`, each `<= 300 LOC`).
- **Backward compatibility**: Keep `painter.ai.geminiDewatermark` (one-shot), `painter.ai.*` (runtime/model), `painter.filter.aiStudio.{setOption,action,undo,redo,apply,cancel}`, and `painter.filter.aiStudio.open` (alias routing by `mode`) so existing CLI/MCP scripts continue working.
- **Bugs fixed during split**:
  1. Only auto-run `run_gemini_preview(false)` on open for `GeminiDewatermark` (not for `WatermarkRemover` / `AiBackgroundRemover`).
  2. Allocate `mask_alpha` (`W × H`) only for `WatermarkRemover` (empty `Vec` for the other two).
  3. Move `inpaint_model` into `WatermarkRemover` (shown only when `algorithm == AiOnnxInpaint`) and remove `warmup_policy` from tool sidebars (moved to `AI Models…`).
  4. Remove stray `brush_size` top control from `AiBackgroundRemover`; default `output_mode` to `LayerMask` for `AiBackgroundRemover` and hide irrelevant `LayerMask` option from Gemini & Watermark.
  5. Reject cross-mode `select_tool` calls and shortcuts.

---

## Phase 1 — `L2` Scoped AI Tool Sessions & Commands

- Split `crates/engine-painter/src/ai_studio_session.rs` into `crates/engine-painter/src/ai_tools/` (`mod.rs`, `gemini.rs`, `watermark.rs`, `rembg.rs`), re-exporting `AiStudioSession` / `AiStudioMode` / `AiStudioTool` / `AiOutputMode` for compatibility.
- Introduce `AiStudioSession::new_for_mode(kind, doc_id, layer_id, w, h, source_rgba)` with lazy init (Gemini auto-detect only for `GeminiDewatermark`; `mask_alpha` only for `WatermarkRemover`; default `left_collapsed = true` for Gemini & AI Background Remover; default `output_mode = LayerMask` for `AiBackgroundRemover`).
- Scope `to_studio_dialog_state()` strictly to `self.active_mode` (own title/key, own ToolRail tools, own `top_controls`, single parameter section + scoped `Output` section).
- Reject tools outside `self.active_mode` in `select_tool()`.
- Update `active_model_id()` to return `Some(&selected_inpaint_model)` only when `WatermarkRemover` uses `AiOnnxInpaint`, `Some(&selected_rembg_model)` for `AiBackgroundRemover`, and `None` otherwise.
- Register dedicated open commands in `crates/engine-painter/src/commands/filter.rs`:
  - `painter.filter.geminiDewatermark.open`
  - `painter.filter.watermarkRemover.open`
  - `painter.filter.aiRemoveBackground.open`
- Update `handle_ai_studio_open` in `crates/engine-painter/src/ai_studio_handlers.rs` to use `new_for_mode` and only pre-warm when `active_model_id()` is `Some`.
- Add headless unit tests verifying mode isolation, lazy `mask_alpha`, no unintended Gemini auto-detect on `AiBackgroundRemover`, and cross-mode tool rejection.
- **DoD**: `cargo xtask ci` passes; 1 atomic commit.

## Phase 2 — `L6` 3 Standalone Tool Dialogs, `Filter › AI` Submenu & i18n

- Update `crates/ui-iced-painter/src/ai_studio_dialog.rs`:
  - Scope `try_ai_studio_key` single-key shortcuts strictly to tools valid for `active_mode` (`B`/`E`/`H`/`Z` for Watermark; `H`/`Z` for Gemini & AI Background Remover).
  - Simplify `build_quick_actions` per mode:
    - `GeminiDewatermark`: `Run` + detection status badge.
    - `WatermarkRemover`: `Run`, `Find Repeating`, `Clear Mask` (+ compact model download/warmup/unload only when `AiOnnxInpaint` is active).
    - `AiBackgroundRemover`: `Remove Background` + compact model download/warmup/unload + live status line.
  - Check `active_mode` in `same_session` inside `sync_ai_studio_ui_from_session` so switching tools via CLI/MCP rebuilds state cleanly.
  - Poll `poll_ai_studio_status` only when `active_model_id.is_some()`.
- Replace `Filter › AI Studio…` in `crates/ui-iced-painter/src/menus.rs` with submenu `Filter › AI` (`Gemini Dewatermark…`, `Watermark Remover…`, `AI Background Remover…`).
- Add complete `En` + `Vi` translations in `crates/engine-painter/src/i18n.rs` (keeping existing `painter.ai_studio.*` keys used by `ai-runtime/src/registry.rs`).
- **DoD**: `cargo xtask ci` passes (including EN/VI parity test); 1 atomic commit.

## Phase 3 — `AI Models…` Manager Modal (`L2`/`L5`/`L6`)

- Add `painter.dialog.aiModels` command in `engine-painter` (tracks open flag via `PainterState` or dedicated slot) so GUI, CLI, and MCP share one entry point.
- Add `SystemDialogSpec::onnx_model()` (`.onnx` filter) in `crates/system-dialog/src/lib.rs` to reuse the existing async `SystemDialogManager` for offline model import.
- Create `crates/ui-iced-painter/src/ai_models_dialog.rs` (`<= 300 LOC`, opaque backdrop modal, `ui-iced-kit` `ButtonSize`/`ButtonVariant` + `IconId` only, fixed header + footer, scrollable body safe at `640×420`):
  - Top bar: `Warm-up Policy` `pick_list` + `Unload All` button.
  - Scrollable grouped list (`Background Removal`, `Inpainting`) of all 8 `AI_MODELS`: localized name, formatted size (`format_bytes_human`), license, live status/progress `%`, and per-row contextual actions (`Download`, `Import .onnx`, `Cancel`, `Warm Up`, `Unload`, `Delete`).
  - Inline error banner on failed download/import/delete.
  - Footer: `Close` button.
- Wire `AI Models…` into:
  - `Filter › AI` submenu (after separator).
  - `Manage Models…` button inside `Watermark Remover` (when ONNX active) and `AI Background Remover`.
  - `PainterApp` overlay stack, `Esc` dismiss, `file_open::has_blocking_overlay_or_session`, and tick polling while open.
- Add `En` + `Vi` i18n keys + unit tests (`painter.dialog.aiModels`, `SystemDialogSpec::onnx_model`).
- **DoD**: `cargo xtask ci` passes; 1 atomic commit; archive plan to `docs/plans/archive/split-ai-studio-dialogs.md`.
