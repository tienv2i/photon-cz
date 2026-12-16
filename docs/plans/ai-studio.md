# AI Studio — Implementation Plan (`CanvasStudioDialog` + AI Runtime + Warm-up)

> Interactive 5-region AI Studio workspace built on `CanvasStudioDialog` (`L1`/`L4`/`L5`/`L6`), combining lossless Gemini Dewatermark (ported from `../gemini-dewatermark`), Normal Watermark Removal (CPU built-in + ONNX AI Inpainting), `rembg` ONNX Background Removal, per-model Model Manager, and non-blocking AI Warm-up.

---

## Architecture & Invariants

1. **Layer Compliance (`cargo xtask layers`)**:
   - `L1` `crates/ai-runtime` (new crate, `0%` GUI, `unsafe_code = "forbid"`): Model Registry, resumable SHA-256 Downloader (`ureq`), ONNX Runtime dynamic loader (`ort` `load-dynamic`), **3-Stage Non-Blocking Warm-up State Machine**, `LruSessionCache`, and Idle TTL Auto-Unload.
   - `L2` `crates/engine-painter`: `gemini_dewatermark`, `watermark_remover`, `ai_studio_session`, `ai_studio_handlers`, async `LatestWinsWorker` jobs, CLI/MCP commands, 100% EN/VI i18n parity.
   - `L6` `crates/ui-iced-painter`: `ai_studio_dialog.rs` thin shell wired onto `CanvasStudioDialog` + `StudioDialogGpuCache` (60 fps `256×256` tile updates, zero full `refresh_snapshot()` on brush/slider hot-path).
2. **AI Warm-up Policy (`0 ms` app startup overhead)**:
   - States: `NotInstalled` → `Cold` → `LoadingRuntime` → `CompilingGraph` → `WarmingUp` (1 dummy forward pass) → `Ready { provider, load_ms, warmup_ms }` | `Failed`.
   - Default trigger: `OnStudioOpen` (pre-warms selected model in background the moment AI Studio opens or model switches; `Run` joins in-flight warm-up without double-loading).
   - Settings policies: `OnStudioOpen` (default) | `IdleAfterStartup` | `OnDemand`.
   - Memory safety: LRU session cache (`max_loaded_models`), Idle TTL auto-unload, manual `Warm Up` / `Unload` in Model Manager, CLI/MCP `painter.ai.{warmup,unload,status}`.

---

## Phases & Definition of Done

### Phase 1 — `AI Studio` Shell + Native Rust Gemini Dewatermark
- Embed MIT `bg_48.alpha` (48×48) & `bg_96.alpha` (96×96) alpha maps in `crates/engine-painter/assets/gemini/`.
- Implement `gemini_dewatermark.rs`: Reverse Alpha Blending, 5-method watermark detection score, `Auto`/`Small`/`Large` size, `logo_value`, `offset_x/y`, `passes`, `force`.
- Implement `AiStudioSession` (`L2`) projecting into `StudioDialogState` (ToolRail, Top Options, Right Accordion, Local 32-step Undo/Redo, Before/After/Split/Mask views, Output Mode).
- Wire `ai_studio_dialog.rs` (`L6`) + `Filter → AI Studio…` menu + EN/VI i18n + headless unit tests.
- **DoD**: `cargo xtask ci` passes; `painter.ai.geminiDewatermark` & `painter.dialog.aiStudio` work in GUI and CLI/MCP.

### Phase 2 — Normal Watermark Remover (Built-in CPU + Advanced)
- Interactive Mask Brush / Eraser / Box Marquee on `CanvasStudioDialog` with `256×256` GPU mask tile updates.
- Built-in CPU algorithms (zero model required):
  - Opaque removal: Exemplar/PatchMatch texture synthesis + Poisson Membrane Blending (`retouch.rs`).
  - Semi-transparent removal: Color/Alpha De-blending within mask.
- Advanced tools: `Mask Dilate`, `Mask Feather`, `Auto-Detect Watermark ROI`, `Repeating Watermark` template matching.
- **DoD**: `cargo xtask ci` passes; unit tests cover opaque & semi-transparent removal, dilate/feather, and crop-bounded dirty rect.

### Phase 3 — `crates/ai-runtime`, AI Warm-up & Model Manager
- Register `crates/ai-runtime` at `L1` in `xtask/src/layers.rs`.
- Static Model Registry (`rembg`: `u2netp`, `silueta`, `u2net`, `isnet-general-use`, `isnet-anime`, `birefnet-general-lite`; `inpaint`: `migan-512`, `lama-512`).
- Resumable HTTP downloader (`ureq` + `sha2`) with `.part` resume, progress `%`, cancel, SHA-256 verification, delete, and local `.onnx` import.
- `ort` (`load-dynamic`) runtime loader + `AiRuntimeWorker` + 3-stage Warm-up + `LruSessionCache` + Idle TTL + `WarmupPolicy` in Settings.
- Model Manager UI modal/panel inside AI Studio + Warm-up status badge + CLI/MCP `painter.ai.{warmup,unload,status}`.
- **DoD**: `cargo xtask ci` passes; unit tests verify state transitions, warm-up join/cancel, LRU eviction, and SHA-256 verification.

### Phase 4 — `rembg` ONNX Integration
- Run `rembg` ONNX models via `ai-runtime` on `LatestWinsWorker` with pre-processing (resize + ImageNet normalize) & post-processing (mask resize + Guided Alpha Matting + Color Decontamination).
- Keep/Drop Refine Brush on `CanvasStudioDialog` + `Built-in Heuristic` offline fallback.
- Sync engine selector with existing `Remove Background` dialog.
- **DoD**: `cargo xtask ci` passes; headless tests verify preprocessing/postprocessing, fallback, and Layer Mask / New Layer output modes.

### Phase 5 — AI Inpainting (`MI-GAN` & `LaMa`) + Polish
- Crop-around-mask ONNX inpainting (`512×512` context crop + tiled overlap for large masks) + feathered Poisson seam blending.
- Visual & i18n polish (`En` + `Vi`, `Dark` + `Light`, `640×420` compact window).
- Archive plan to `docs/plans/archive/ai-studio.md`.
- **DoD**: `cargo xtask ci` passes cleanly.
