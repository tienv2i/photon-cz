# AGENTS.md — `photon-painter` AI Coder Rules

> Authoritative, high-density ruleset for AI coding agents. Follow every rule without exception.

---

## 1. Apps & Tech Stack

| App | Backend | Constraints |
| :--- | :--- | :--- |
| `photon-painter` | **`iced + wgpu` ONLY** | `0%` `egui`/`eframe`/`glow` |
| `photon-painter-cli`, `xtask` | Headless (`0%` GUI) | CLI parity (`--attach`, `mcp`, `screenshot`, batch/RPC) |

- **Font**: Embed `assets/fonts/NotoSans-Regular.ttf` only (`0 ms` OS `fontdb` scan at startup; `LazyFontCatalog` loads OS fonts only on `Type` tool).
- **Theme**: Colors & geometry from `DesignTokens` (`L1`), ignoring OS theme differences.

---

## 2. Layer Architecture (`cargo xtask layers`)

| Layer | Crates | Scope |
| :--- | :--- | :--- |
| `L0` | `engine-core` | Domain-free kernel: `Session`, `CommandRegistry`, `Install`, `Slot`, `History`, `DebugLog`, `Journal`, `I18nCatalog`, `apischema` |
| `L1` | `engine-ui`, `codecs`, `ai-runtime` | `engine-ui`: `DesignTokens`, `Locale`/i18n, `UiState`, `ControlSpec`, `ButtonVariant`, `IconId`, `DialogState`/`DialogFieldSpec`/`DialogTabSpec` (`0%` GUI). `codecs`: MIME, EXIF, decode/stream overview, mip pyramid, `ThumbnailCoordinator`, PNG/image export (`0%` GUI, `unsafe_code = "forbid"`). `ai-runtime`: ONNX Runtime loader, model registry, downloader & warm-up (`0%` GUI). |
| `L2` | `engine-painter` | Independent domain module (`0%` GUI). Shared image logic goes to `codecs` (`L1`). |
| `L3` | `engine` | Profile assembly (`Session::painter()`, `Session::painter_desktop()`). |
| `L4` | `automation`, `ui-kit`, `mcp` | `automation`: `HeadlessRunner`, JSON-lines RPC, `LiveControlServer`. `ui-kit`: pure UI view-models/metrics/icons/studio specs/desktop scale (`0%` GUI). `mcp`: Rhai Code Mode MCP server (`search` + `execute`, `0%` GUI). |
| `L5` | `ui-iced-kit`, `system-dialog` | `ui-iced-kit`: shared `iced` widgets, theme, `titlebar`, `ImageStage`, `layers_panel`, `studio`, `pill`, `kit`. `system-dialog`: `rfd` async OS/Portal dialogs (`0%` GUI toolkit). |
| `L6` | `ui-iced-painter` | Thin app UI shell (`UiSnapshot -> CommandInvocation`). |
| Exempt | `apps/*`, `xtask` | `photon-painter-cli` & `xtask`: `0%` GUI. |

**Hard rules**:
1. Strict downward deps only (`to < from`).
2. `0%` GUI crates (`iced`, `egui`, `eframe`, `winit`, `rfd`) in `L0`–`L4`, `cli`, `xtask`.
3. Register every new crate in `xtask/src/layers.rs` (`TABLE`).
4. **Shared Layers First**: Build/fix reusable widgets, chrome, codecs, shortcuts, and overlays in `L1`/`L4`/`L5` with regression tests—never one-off hacks in `apps/*` or single components.

---

## 3. Engine & Module Rules (`L0`–`L3`)

1. **Registration**: `1 module = 1 register(install: &mut Install)` (slots, commands, controls, i18n). No ad-hoc wiring after `Session::from_install`.
2. **Commands**: ID format `<module>.<entity>.<action>`, valid `params_schema`, accurate `enabled` predicate, explicit `journal` & `undoable` flags. Any command that reads `args` MUST declare explicit `properties` (types, `enum`, bounds, `required`) and validate unknown enum/option values (returning `EngineError::InvalidParams` instead of silently ignoring them) — never leave `{"type": "object"}` on a parameterized command.
3. **Cross-`L2` comms**: Via `Session::execute` only.
4. **File size**: Split files > ~300 LOC into focused submodules (`state.rs`, `handlers.rs`, `controls.rs`, `i18n.rs`, `ops.rs`).
5. **Headless tests**: Every `L1`–`L3` module must test 100% headlessly on `Session`.
6. **Ephemeral caches**: Thumbnail filmstrips & GPU tile textures live in `L6` (via `codecs::ThumbnailCoordinator`), never inside `Mutex<Session>` or `UiSnapshot`.
7. **CLI & MCP Parity (`photon-painter-cli`, `crates/mcp`)**:
   - Every new feature MUST be callable deterministically via `photon-painter-cli` (`run` / `batch`) and MCP Code Mode (`search` + `execute`), with a non-empty `label` and `summary`.
   - Do not register new GUI-only stubs (`*.placeholder`, `*Stub`) in `CommandRegistry`; handle OS/GUI-only flows (e.g. Save As prompt when a doc has no path) in `L5`/`L6` while keeping the engine command explicit and deterministic.
   - When adding commands that produce/mutate visual state, ensure parameters are discoverable via MCP `search` (accurate `params_schema` + keywords in `summary`) and verifiable headlessly (e.g. return structured metadata and/or export via `painter.doc.export`).

---

## 4. UI, Brush & Toolbar Contract (Full spec: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md))

1. **Engine-First & Parity**: Business logic/validation/i18n in `L0`–`L3`. All Painter features sync across `ui-iced-painter`, `photon-painter-cli`, and `mcp`.
2. **Curated Top Menu Bar & 100% i18n Parity (Strict Verification)**:
   - Keep Top Menu Bar (`File`..`Help`) focused and curated with primary document, editing, image, layer, selection, filter, view, and window actions only; keep tool-specific micro-options, brush/node tweaks, and secondary toggles in the Options Toolbar, Sidebar Panels, or Context Menus (never bloat top menus with extraneous items).
   - Zero hardcoded UI strings in `L5`/`L6` (including dropdown options, tooltips, tab labels, zoom labels).
   - Every `tr("...")` key referenced in `L5`/`L6` MUST exist in static `i18n.rs` with non-empty `En` + `Vi` strings (never render raw `"painter.*"` keys); verify with unit tests.
   - All compact controls (`CompactScrubber`, `pick_list`, buttons) MUST accommodate the longer `Vi` translation without clipping or value overlap (`Length::Fill` in panels, generous width on toolbars); verify visually in both `En` and `Vi`.
3. **Icon-First, Tooltip-Only**: Use `IconId` only (ban raw ASCII/Unicode symbols like `"X"`, `"[]"`, `"_"`). Zero prose descriptions in main UI; put explanations + shortcuts in tooltips.
4. **No Raw Widgets & Strict Button Taxonomy**: All `L6` components must build through `ui-iced-kit` / `ui-egui::kit` (`kit`, `pill`, `studio`, `layers_panel`). Strictly separate button tiers (never mix bulky dialog buttons into dense toolbars):
   - **Dialog / Card Action Buttons**: `ButtonSize::Standard` (`28–32 px`), bordered/filled (`Primary`/`Secondary`/`Danger`, `radius_md`).
   - **Toolbar / ToolRail / Panel Chrome Buttons**: `Ghost`-first (`0` idle & `0` disabled fill/border, seamless on `surface`), `24×24 px` (`Options`/panel footer) or `28×28 px` (`ToolRail`), `radius_sm`, subtle `surface_hover`/`surface_selected` on hover/active/toggled (never pop blue borders or grey disabled boxes on `Ghost` buttons).
   - **Functional Controls**: `CompactScrubber` & `pick_list`/`PresetTrigger` (`24 px`, subtle `surface_alt` + `1 px` border + chevron), `Segmented` (`spacing = 0`, shared `1 px` border, outer `radius_sm`), `Toggle` pill (`34×18 px`), and session `Commit`/`Cancel` (`24 px` `Primary`/`Danger` at toolbar far right only).
   - **Menus & De-cluttering**: Menu rows vertically centered (`height: Fill`), fixed `IconId::Check` gutter (no Unicode `"●"`/`"○"`), subtle `surface_hover`; avoid duplicating info across bars (e.g., no doc title repeated on MenuBar, no Zoom/Export on non-Zoom toolbars). Keep high-frequency controls directly visible; fold secondary params into popovers/panels (progressive disclosure, never strip features).
5. **Visual System (`photon-painter` layout + `DesignTokens` soft radii + `photocraft` depth)**:
   - `4 px` grid, single `1 px` hairline dividers (no double borders), soft radii from `DesignTokens` (never force `0 px` flat).
   - **Shell order**: `MenuBar` (starts at `File`, no leading icon, hover-switch) → `Options Toolbar` (1-row horizontal-scrollable, `24 px` controls, `CompactScrubber` `82–96 px`, `pick_list`, `24×24` icon buttons; **never pin Zoom/Export on non-Zoom toolbars**) → `ToolRail` (left, default 2-col, flyout triangle + right-click sub-tools, FG/BG opens color picker) | `Center` (`DocumentTabBar` `[Home] [tabs ×] [+]` with middle-click + right-click context menu over `Canvas`/`Home`) | `Right Sidebar` (2-col: collapsed icon strip + flyout + docked tabs).
   - **Never Overflow & No Jumps**: `Wrapping::None` on single-line labels, `truncate_filename_preserving_ext` / `truncate_path_middle`, disabled controls retain size/position (`text_muted`), right-click isolation (never paints/selects).
6. **Brush Engine Invariants**:
   - Tile-safe snapshot compositor: initialize working tile from current `target.tile`, read base from `pre_tile` only inside dirty rect (never wipe earlier dabs in the same tile).
   - Hoist `CoverageBuffer` tile lookup outside inner pixel loop; coalesce pointer moves & skip menu/thumb/histogram rebuilds during active stroke.
   - `5%` default spacing for hard-round presets; route Quick Mask & Layer Mask through `ActiveStrokeSession`; `draw_brush_cursor` respects `rotation + mirror_h`.
7. **Dialog, Menu & Popover Contract** (Full checklist: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md) §2.5):
   - **Placement & Anchor**: Open slightly above geometric center (`DialogMetrics::initial_top_left` optical center); remain **top-left anchored** on tab switches and bottom-right resize drags so Header and Tab strip never jump.
   - **Small-Window & Smart Scroll (`640×420`)**: Dialogs MUST keep Titlebar + Tab strip + Footer buttons 100% intact (including with `error` banners or dense tabs/fields), shrinking/scrolling only the Body. Dialogs, Menus, Context Menus, and Popovers MUST shrink-to-fit with **zero spurious scrollbar** when space allows, and clamp + scroll cleanly when constrained.
   - **Backdrop Lock & Parity**: Modal dialogs use an `opaque` backdrop locking all background UI (except canvas-interactive floating panels like `Refine Edge` / `Color Range`). Shared Viewer dialogs MUST verify parity across both `ui-iced` and `ui-egui`.
   - **Verification Gate**: Verify every new/updated dialog or popover in `En` + `Vi`, `Dark` + `Light`, normal + compact (`640×420`) window sizes, and `error`/dense states.
8. **3-Mode Canvas Control Scheme (`CanvasControlScheme`: `Photoshop` | `Krita` (default) | `Hybrid`)**:
   - Every new canvas gesture, scroll-wheel action, modifier drag (`Shift`/`Ctrl`/`Alt`/`Space`), or single-key shortcut in Painter MUST explicitly respect all 3 schemes via pure predicates on `CanvasControlScheme` (`L1` `engine-ui`)—never hardcode ad-hoc `if krita` booleans or break one scheme when adding a gesture for another.
   - **Mode invariants**: `Photoshop` = plain scroll pans (`Alt+Scroll` zooms), `Alt+Right-Drag` resizes brush, `Shift+Click` connects straight stroke, `Ctrl+Drag` temp-moves, `1..0` = Opacity, `M` = Marquee; `Krita` (default) = plain scroll zooms, `Shift+Left-Drag` resizes brush, `Ctrl+Click` samples color on Brush/Eraser, `Shift+Space/Middle` rotates, `1/2/4/5/6` = Zoom/Rotate, `M` = Mirror; `Hybrid` = Krita navigation/scroll/resize (`Shift+Drag` resizes, `Shift+Click` connects straight stroke) + Photoshop shortcuts (`1..0` = Opacity, `M` = Marquee, `Shift+M` = Mirror, `Ctrl+Drag` temp-moves, `Alt+Click` samples color).
   - Verify any new canvas input/shortcut across all 3 schemes with unit tests.

---

## 5. Performance & Large-Image Invariants

Design every new feature and interactive tool to obey these 5 invariants from day one:

1. **Separate Hot-Path from Full `refresh_snapshot()`**:
   - Continuous interactions (pointer drag, scrubber/slider drag, pan/zoom/rotate, selection/move/transform) MUST NOT call full `refresh_snapshot()` (never rebuild `MenuBar`, `Sidebar`, layer/channel thumbnails, or histogram on every frame).
   - Coalesce pointer/slider events and update only the specific state/GPU slice that changed.
2. **GPU-First Interactive Preview, CPU Commit Later**:
   - Interactive transform/move/framing operations (Move, Transform, Crop, Selection Move, Marquee/Lasso/Shape/Gradient preview) MUST render live via GPU quads, UV offsets, or vector overlays during drag; rasterize or resample CPU pixels only on pointer release or `Commit`.
3. **Dirty-Rect & Tile-Bounded (`256×256`)**:
   - Every local pixel edit, composite, or GPU texture upload MUST be bounded to `dirty_rect` / touched `256×256` tiles. Never scan, clone, or re-upload the full canvas $O(W \times H)$ for local edits.
4. **Viewport-Clipped / Proxy LOD for Heavy Live Previews**:
   - Full-image $O(W \times H)$ effects (Filters, Adjustments, Color Range, Refine Edge) MUST run live slider previews on the visible viewport region or a downscaled proxy/mip (`choose_lod` / mip pyramid), running full-res whole-image processing only on `OK` / `Commit`.
5. **No Large Buffers in `UiSnapshot` & Short `Session` Locks**:
   - Keep GPU textures, mip caches, and thumbnails in revision-keyed / LRU caches in `L6`; never clone large pixel buffers on snapshot sync or hold `Mutex<Session>` across heavy work.

---

## 6. Code Quality, Workflow & Git Discipline

- **Rust**: `edition = "2024"`, `unsafe_code = "forbid"`.
- **Clippy workspace denies**: `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `unreachable`, `wildcard_imports`, `cognitive_complexity`, `too_many_arguments`.
- **Mandatory CI Gate**: Must pass before finishing any code change or phase:
  ```sh
  cargo xtask ci
  ```
- **Plans (`docs/plans/`)**:
  - Save active multi-step plans in `docs/plans/<slug>.md` (concise, Wave/Phase-structured with DoD).
  - **Archive on completion**: When a plan is done, immediately move `docs/plans/<slug>.md` (and any walkthrough) into `docs/plans/archive/` so `docs/plans/` only holds active work.
- **Phase Commits**:
  - After completing **each Phase / Wave** and passing `cargo xtask ci`, **commit immediately** (1 clean, atomic commit per phase).
  - **PhotoCraft Attribution**: Every commit porting/referencing `/home/huynhat/Projects/photocraft` MUST include trailer:
    ```text
    Based-on: photocraft v<version> (<short-sha>)
    ```
- **Release Checklist (`v<X.Y.Z[-pre]>`)**:
  - Whenever preparing a new release version:
    1. Bump `version` in `Cargo.toml` (`[workspace.package]`) and regenerate `Cargo.lock` (so `cargo build --release --locked` in `.github/workflows/release.yml` succeeds).
    2. Update the version badge/heading in `README.md`.
    3. **Update `install.sh`**: set `DEFAULT_VERSION="v<X.Y.Z[-pre]>"` (and its `--help` example) and verify `select_asset` patterns still match all artifacts produced by `.github/workflows/release.yml` and `packaging/`.
    4. Pass `cargo xtask ci` and `bash -n install.sh`, commit cleanly, then tag `v<X.Y.Z[-pre]>` and push `main` + tag to trigger `.github/workflows/release.yml`.
