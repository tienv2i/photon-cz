# Plan: Tab-First File Open & Multi-File Pipeline

> Goal: Every file-open entry point (file manager, CLI, `Ctrl+O`, drag-and-drop) defaults to opening files as **tabs** inside the active `photon-painter` window (use `--new-window` for an isolated window), with clean per-tab state isolation, non-blocking batch decode, and fast LRU tab switching.

## Decisions
1. Opening files from outside while a modal/studio/active transform is open on Tab A → **open in background (`focus: false`)** without disturbing Tab A's active dialog.
2. Opening multiple files at once → **activate the last tab** in the batch.
3. **`--new-window`** → **keep** (ephemeral `--control-port 0` and PID-scoped autosave directory).
4. **Zero new external crates** (use `std::thread`, existing `LiveControlServer`/`RpcClient`, and a small `Vec`-based LRU cache).

---

## Phase 1 — Engine Open & Decode Fixes (`L1`–`L3`)
- [x] Add `decode_rgba8_for_import` (no unused mip pyramid, no extra `.to_vec()` clone) in `crates/codecs/src/decode.rs`; export from `crates/codecs/src/lib.rs`.
- [x] Fix oversized raster (> `ram_budget_bytes`) in `crates/engine-painter/src/io.rs`: return a clear error (instead of silently passing downscaled `overview_rgba8` into `TiledSurface::from_rgba8` which yields `Self::empty()`).
- [x] Move/share `file://` URI decoding (`resolve_startup_path`) so `handle_doc_open` (`L2`) handles `file://` URIs directly without violating `L2 < L3`.
- [x] Set `painter.doc.open` to `undoable: false` (keep `journal: true` so `revision` bumps for RPC wakeups).
- [x] Add optional `focus: bool` (default `true`) to `painter.doc.open` and `PainterDocumentSlot::push_document_with_focus`.
- [x] Call `clear_path_selection_state(session)` in `handle_doc_open` and isolate `quick_mask` per document (or reset `ws.quick_mask = false` on tab open/switch when focus changes).
- [x] Surface startup file-open failures in `PainterApp::status_message` instead of `let _ = session.execute(cmd)`.
- [x] **DoD**: Headless tests pass for non-undoable open (new + `already_open`), `file://` URI, `focus: false`, `quick_mask`/path cleanup, oversized image error; `cargo xtask ci` green; atomic commit.

## Phase 2 — Single-Instance & Multi-File Entry Points (`L4`, `L5`, `L6`, `apps`, `packaging`)
- [x] Update `apps/photon-painter/src/main.rs` (`files: Vec<PathBuf>`, `--new-window`) and `packaging/desktop/photon-painter.desktop` (`Exec=photon-painter %F`).
- [x] Implement runtime instance metadata (`$XDG_RUNTIME_DIR/photon-painter/instance.json` with `pid`, `port`) and stale cleanup in `crates/automation`.
- [x] Forward paths from secondary launches (when `!new_window`) to the live instance via `RpcClient` and exit immediately without spawning `wgpu`.
- [x] Scope `--new-window` instances to ephemeral port `0` and PID-scoped autosave directory in `crates/engine-painter/src/autosave.rs`.
- [x] Raise/focus window (`window::gain_focus`) on external file-open activation (not on generic CLI/MCP wakeups).
- [x] Support `--attach auto` in `apps/photon-painter-cli` reading `instance.json`.
- [x] Add `run_open_files_async` (`pick_files()`) in `crates/system-dialog` for `Ctrl+O` / `File > Open`.
- [x] Handle `window::Event::FileDropped(path)` in `crates/ui-iced-painter` subscription (coalescing bursts into the tab-open pipeline).
- [x] Open incoming files in background (`focus: false`) when a modal/studio/transform/inline-text is active, showing a localized (`En`/`Vi`) status notice.
- [x] **DoD**: Tests cover CLI parsing, stale `instance.json`, multi-file dialog/drop, modal background-open guard, PID-scoped autosave; `cargo xtask ci` green; atomic commit.

## Phase 3 — Async Batch Open & LRU GPU Cache (`L6` + `L2`)
- [x] Decode batches of files outside `Mutex<Session>` using a bounded `std::thread` pool (`<= 4` workers) triggered via `iced::Task`.
- [x] Insert decoded documents in a single short `Session` lock (deduplicating `already_open`, writing `recent_files` once, activating only the last tab unless backgrounded), surfacing a localized summary for any failed files, and running `refresh_snapshot()` once.
- [x] Replace `Option<CachedGpuDocument>` with `GpuDocumentCache` (LRU: up to 4 docs and soft byte cap ~384 MiB, always keeping at least the active doc); evict on tab close.
- [x] **DoD**: Tests cover LRU hit/eviction/close cleanup and partial-failure batch open; `cargo xtask ci` green; atomic commit.

## Phase 4 — Tab Bar UX & Polish (`L5` + `L6`)
- [x] Assign a stable `widget::Id` to `DocumentTabBar`'s horizontal `scrollable` and auto-scroll to keep the active tab visible on open, `already_open`, `Ctrl+Tab`, and `Alt+1..9`.
- [x] Add `Alt+1..9` tab-jump shortcuts (`Alt+9` = last tab) respecting modal guards and all 3 `CanvasControlScheme` modes (uses `Alt+` instead of `Ctrl+` to preserve existing `Ctrl+1` zoom 100% and `Ctrl+2..7` channel-target shortcuts).
- [x] Verify i18n parity (`En`/`Vi`) for all new keys and archive this plan to `docs/plans/archive/tab-first-file-open.md`.
- [x] **DoD**: Tests cover `Alt+1..9` across all 3 control schemes and i18n parity; `cargo xtask ci` green; atomic commit.
