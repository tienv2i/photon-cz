# photon-cz Architecture

**Engine-first & command-driven** Rust multi-app workspace sharing one headless Engine Core (`L0`–`L3`), Shared Media Codecs (`L1`), Automation/RPC & Pure UI-Kit (`L4`), Shared `iced` UI-Kit (`L5`), and interchangeable Viewer/App UI shells (`L6`):

- **`PhotonCZ Viewer`**: Launcher (`photoncz-viewer-launcher`) reading `~/.config/photon-cz/settings.json` (default: `egui-glow`) to launch **`PhotonCZ Viewer (egui+glow)`** (`photoncz-viewer-egui-glow`) or **`PhotonCZ Viewer (iced+wgpu)`** (`photoncz-viewer-iced-wgpu`), sharing identical `DesignTokens`, `i18n`, `DialogFieldSpec`, and `ControlId` behavior *(plus comparison shells `photon-cz-gui`, `photon-cz-egui-wgpu`, `photon-cz-egui-glow`)*.
- **`PhotonCZ Painter`** (`apps/photoncz-painter`): **`iced + wgpu` only**, maximized by default with single embedded `Noto Sans` at startup (`LazyFontCatalog` scans OS fonts only on `Type` tool), persistent open history & custom presets (`~/.config/photon-cz/painter_history.json`), reusing `ui-iced-kit` (`L5`), `ui-kit` (`L4`), `codecs` (`L1`), and `engine-ui` (`L1`) with zero `egui`/`glow` dependencies.
- **`photon-cz-cli`**: Headless CLI (`--attach` or standalone; `--profile viewer|painter`; `0%` GUI), including `screenshot <path.png>` (`--attach`) for window-focus-independent `wgpu` framebuffer capture.

All GUIs share `DesignTokens` from `engine-ui` (ignoring OS theme differences) and embed a single font (`assets/fonts/NotoSans-Regular.ttf`, supporting EN/VI with zero system `fontdb` scan). Ephemeral visual caches (filmstrip thumbnails, hover previews, GPU texture LRU pools) coordinate directly in `L6` using `photon-cz-codecs::ThumbnailCoordinator` (`L1`) without locking `Session`, while primary application state (`LoadedImage`, commands, validation, journal) stays strictly inside `Engine`. Debugging captures flow via `ui.debug.screenshot` (`L1`) -> `ui-iced-kit::capture_window_screenshot_task` (`L5`) -> `codecs::save_rgba8_png` (`L1`) -> `ui.debug.completeScreenshot`.

## Layering (`cargo xtask layers`)

```text
Exempt        apps/photoncz-viewer-launcher   Zero-GUI launcher reading settings.json -> egui-glow / iced-wgpu
Exempt        apps/photoncz-viewer-egui-glow  egui + glow viewer shell (`PhotonCZ Viewer (egui+glow)`)
Exempt        apps/photoncz-viewer-iced-wgpu  iced + wgpu viewer shell (`PhotonCZ Viewer (iced+wgpu)`)
Exempt        apps/photoncz-painter           iced + wgpu multi-layer painter (`PhotonCZ Painter`, maximized)
Exempt        apps/photon-cz-gui              iced + wgpu comparison shell
Exempt        apps/photon-cz-egui-wgpu        egui + wgpu comparison shell
Exempt        apps/photon-cz-egui-glow        egui + glow comparison shell
Exempt        apps/photon-cz-cli              Headless CLI (`--attach` or standalone; `--profile viewer|painter`; 0% GUI)
L6            crates/ui-iced                  Viewer iced+wgpu shell & components built on `ui-iced-kit`
L6            crates/ui-iced-painter          Painter iced+wgpu Studio shell & workspace built on `ui-iced-kit`
L6            crates/ui-egui                  Viewer egui UI-Kit adapter & components (egui-glow / egui-wgpu)
L5            crates/system-dialog          Shared OS/Portal async Open/Save/Folder file dialog manager (`rfd`, 0% GUI toolkit)
L5            crates/ui-iced-kit            Shared domain-agnostic iced UI-Kit, ThemeTokens, window_titlebar (GNOME Wayland CSD), app_window_icon, color_picker, studio chrome, pill bar, modal overlay, debug screenshot capture & InteractiveImageStage
L4            crates/ui-kit                 Shared pure button, desktop (Wayland font scale & GNOME chrome), dialog tabs, input, pill bar, shortcut, menu, studio/color specs, filename truncation & HSV math (0% GUI)
L4            crates/mcp                    Rhai-sandboxed MCP Code Mode server (`search` + `execute`, 0% GUI)
L4            crates/automation             HeadlessRunner, JSON-lines RPC, LiveControlServer, RpcClient (0% GUI)
L3            crates/engine                 App profile assembly (`Session::viewer()`, `Session::painter()`, `Session::painter_desktop()` with `settings.json` + `painter_history.json`)
L2            crates/engine-viewer          Viewer state, playlist, zoom/pan/rotate/nav, export/print/trash handlers (0% GUI)
L2            crates/engine-painter         Layered 256x256 CoW tiles, 28 blend modes, CPU compositor, .ora/.psd/.svg/.pdf I/O, persistent `PainterHistoryStore`, paint/retouch/fill/gradient/brushes, Hybrid Vector Brush (`LiveBrushStroke`, `fit_cubic_bezier`, `Width/Taper`, context-aware Vector Eraser, `QuickShape`), multi-select layer bulk ops, async `Remove Background` worker, selection (wand/quick-select/quick-mask/refine/color-range)/clipboard/move/crop/rotate-view, adjustments/filters/histogram, parametric vector shapes (per-corner rounding)/pen/direct-select & glyph-outline text rasterizer (0% GUI)
L1            crates/codecs                 Shared media codecs (`0%` GUI, `unsafe_code = "forbid"`): MIME, EXIF, streaming overview, mip pyramid, thumbnail coordinator, export & PNG load/save (`decode_png_rgba8`, `save_rgba8_png`)
L1            crates/engine-ui              Shared UI Contract: DesignTokens, i18n, ControlSpec, DialogFieldSpec, DialogTabSpec, DialogProgress, `CanvasControlScheme` (`Krita`/`Photoshop`/`Hybrid`), StartupWindowFit, `ui.debug.screenshot` (0% GUI)
L0            crates/engine-core              Session, CommandRegistry, Install, Slot, History, DebugLog, Journal, I18nCatalog, apischema
Exempt        xtask                           `layers`, `ci`, `benchmark`, `install`, `install-dev`, `uninstall`
```

## Key Guidelines

- AI coding rules & workflow: [AGENTS.md](../AGENTS.md)
- Archived plans & roadmaps: [docs/plans/archive/](plans/archive/)
- UI-Kit, Studio & Brush design contract: [docs/UI_GUIDELINES.md](UI_GUIDELINES.md)
- Sample benchmark assets generator: [benchmark/README.md](../benchmark/README.md)
