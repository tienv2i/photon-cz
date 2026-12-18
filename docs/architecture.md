# Photon Painter Architecture

**Engine-first & command-driven** Rust painting studio workspace built on a layered headless Engine Core (`L0`–`L3`), Media Codecs & AI Runtime (`L1`), Automation/RPC, MCP & Pure UI-Kit (`L4`), Shared `iced` UI-Kit (`L5`), and the `iced + wgpu` Painter UI shell (`L6`):

- **`Photon Painter`** (`apps/photon-painter`): **`iced + wgpu` only**, maximized by default with single embedded `Noto Sans` at startup (`LazyFontCatalog` scans OS fonts only on `Type` tool), persistent open history & custom presets (`~/.config/photon-painter/painter_history.json`), reusing `ui-iced-kit` (`L5`), `ui-kit` (`L4`), `codecs` (`L1`), `ai-runtime` (`L1`), and `engine-ui` (`L1`).
- **`photon-painter-cli`** (`apps/photon-painter-cli`): Headless CLI & Rhai MCP Code Mode server (`0%` GUI) supporting standalone execution, JSON-lines RPC, batch scripts, and `--attach <addr>` live control / screenshots.

All UI chrome shares `DesignTokens` from `engine-ui` (ignoring OS theme differences) and embeds a single font (`assets/fonts/NotoSans-Regular.ttf`, supporting EN/VI with zero system `fontdb` scan). Ephemeral visual caches (thumbnails, GPU tile textures, mip pools) coordinate directly in `L6` using `photon-painter-codecs::ThumbnailCoordinator` (`L1`) without locking `Session`, while primary application state stays strictly inside `Engine`. Debugging captures flow via `ui.debug.screenshot` (`L1`) -> `ui-iced-kit::capture_window_screenshot_task` (`L5`) -> `codecs::save_rgba8_png` (`L1`) -> `ui.debug.completeScreenshot`.

## Layering (`cargo xtask layers`)

```text
Exempt        apps/photon-painter             iced + wgpu multi-layer painter (`Photon Painter`, maximized)
Exempt        apps/photon-painter-cli         Headless CLI & MCP Code Mode server (`0%` GUI)
L6            crates/ui-iced-painter          Painter iced+wgpu Studio shell & workspace built on `ui-iced-kit`
L5            crates/system-dialog            Shared OS/Portal async Open/Save/Folder file dialog manager (`rfd`, 0% GUI toolkit)
L5            crates/ui-iced-kit              Shared domain-agnostic iced UI-Kit, ThemeTokens, window_titlebar (GNOME Wayland CSD), app_window_icon, color_picker, studio chrome, pill bar, modal overlay, debug screenshot capture & InteractiveImageStage
L4            crates/ui-kit                   Shared pure button, desktop (Wayland font scale & GNOME chrome), dialog tabs, input, pill bar, shortcut, menu, studio/color specs, filename truncation & HSV math (0% GUI)
L4            crates/mcp                      Rhai-sandboxed MCP Code Mode server (`search` + `execute`, 0% GUI)
L4            crates/automation               HeadlessRunner, JSON-lines RPC, LiveControlServer, RpcClient (0% GUI)
L3            crates/engine                   App profile assembly (`Session::painter()`, `Session::painter_desktop()` with `settings.json` + `painter_history.json`)
L2            crates/engine-painter           Layered 256x256 CoW tiles, 28 blend modes, CPU compositor, .ora/.psd/.svg/.pdf I/O, persistent `PainterHistoryStore`, paint/retouch/fill/outline-fill/gradient/brushes (incl. `brush_eraser_mode` & watercolor presets), Content-Aware Fill, Hybrid Vector Brush (`LiveBrushStroke`, `fit_cubic_bezier`, `Width/Taper`, context-aware Vector Eraser, `QuickShape`), Live Vector Blend, `Copy SVG` (`svg_export`), Krita aids (Symmetry, Drawing Assistants, Reference Images, Stabilizer, Gamut Mask, Wrap-Around, Snapshots), Liquify/Camera Raw/scoped `Filter > AI` sessions, multi-select layer bulk ops, async `Remove Background` worker, selection (wand/quick-select/quick-mask/refine/color-range)/clipboard/move/crop/rotate-view, adjustments/filters/histogram, parametric vector shapes (per-corner rounding)/pen/direct-select & glyph-outline text rasterizer (0% GUI)
L1            crates/ai-runtime               ONNX Runtime dynamic loader, model registry, resumable SHA-256 downloader & 3-stage non-blocking warm-up (0% GUI)
L1            crates/codecs                   Shared media codecs (`0%` GUI, `unsafe_code = "forbid"`): MIME, EXIF, streaming overview, mip pyramid, thumbnail coordinator, export & PNG load/save (`decode_png_rgba8`, `save_rgba8_png`)
L1            crates/engine-ui                Shared UI Contract: DesignTokens, i18n, ControlSpec, DialogFieldSpec, DialogTabSpec, DialogProgress, `CanvasControlScheme` (`Krita`/`Photoshop`/`Hybrid`), StartupWindowFit, `ui.debug.screenshot` (0% GUI)
L0            crates/engine-core              Session, CommandRegistry, Install, Slot, History, DebugLog, Journal, I18nCatalog, apischema
Exempt        xtask                           `layers`, `ci`, `benchmark`, `install`, `install-dev`, `uninstall`
```

## Key Guidelines

- AI coding rules & workflow: [AGENTS.md](../AGENTS.md)
- Active plan (Krita feature parity): [docs/plans/krita-feature-parity.md](plans/krita-feature-parity.md)
- Archived plans & roadmaps: [docs/plans/archive/](plans/archive/)
- UI-Kit, Studio & Brush design contract: [docs/UI_GUIDELINES.md](UI_GUIDELINES.md)
- Sample benchmark assets generator: [benchmark/README.md](../benchmark/README.md)
