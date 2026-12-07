# photon-cz Architecture

**Engine-first & command-driven** Rust multi-app workspace sharing one headless Engine Core (`L0`–`L3`), Shared Media Codecs (`L1`), Automation/RPC & Pure UI-Kit (`L4`), Shared `iced` UI-Kit (`L5`), and interchangeable Viewer/App UI shells (`L6`):

- **`PhotonCZ Viewer`**: Launcher (`photoncz-viewer-launcher`) reading `~/.config/photon-cz/settings.json` (default: `egui-glow`) to launch **`PhotonCZ Viewer (egui+glow)`** (`photoncz-viewer-egui-glow`) or **`PhotonCZ Viewer (iced+wgpu)`** (`photoncz-viewer-iced-wgpu`), sharing identical `DesignTokens`, `i18n`, `DialogFieldSpec`, and `ControlId` behavior *(plus comparison shells `photon-cz-gui`, `photon-cz-egui-wgpu`, `photon-cz-egui-glow`)*.
- **`PhotonCZ Painter`** (`apps/photoncz-painter`): **`iced + wgpu` only**, maximized by default with single embedded `Noto Sans` at startup (`LazyFontCatalog` scans OS fonts only on `Type` tool), reusing `ui-iced-kit` (`L5`), `ui-kit` (`L4`), `codecs` (`L1`), and `engine-ui` (`L1`) with zero `egui`/`glow` dependencies.
- **`photon-cz-cli`**: Headless CLI (`--attach` or standalone; `--profile viewer|painter`; `0%` GUI).

All GUIs share `DesignTokens` from `engine-ui` (ignoring OS theme differences) and embed a single font (`assets/fonts/NotoSans-Regular.ttf`, supporting EN/VI with zero system `fontdb` scan). Ephemeral visual caches (filmstrip thumbnails, hover previews, GPU texture LRU pools) coordinate directly in `L6` using `photon-cz-codecs::ThumbnailCoordinator` (`L1`) without locking `Session`, while primary application state (`LoadedImage`, commands, validation, journal) stays strictly inside `Engine`.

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
L5            crates/ui-iced-kit              Shared domain-agnostic iced UI-Kit, ThemeTokens, color_picker, studio chrome, pill bar, modal overlay & InteractiveImageStage
L4            crates/ui-kit                   Shared pure button, input, pill bar, shortcut, menu, studio/color specs & HSV math (0% GUI)
L4            crates/automation               HeadlessRunner, JSON-lines RPC, LiveControlServer, RpcClient (0% GUI)
L3            crates/engine                   App profile assembly (`Session::viewer()`, `Session::painter()`, `Session::painter_desktop()`)
L2            crates/engine-viewer            Viewer state, playlist, zoom/pan/rotate/nav, export/print/trash handlers (0% GUI)
L2            crates/engine-painter           Layered document CoW 256x256 tiles, 28 blend modes, CPU compositor, .ora I/O, paint/fill/eyedrop/selection/clipboard/move/crop & lazy font catalog (0% GUI)
L1            crates/codecs                   Shared media codecs (`0%` GUI, `unsafe_code = "forbid"`): MIME, EXIF, streaming overview, mip pyramid, thumbnail coordinator, export encode
L1            crates/engine-ui                Shared UI Contract: DesignTokens, i18n, ControlSpec, DialogFieldSpec, StartupWindowFit (0% GUI)
L0            crates/engine-core              Session, CommandRegistry, Install, Slot, History, DebugLog, Journal, I18nCatalog, apischema
Exempt        xtask                           `layers`, `ci`, `benchmark`, `install`, `install-dev`, `uninstall`
```

## Key Guidelines

- Contributor & agent rules: [AGENTS.md](../AGENTS.md)
- Painter spec & porting roadmap: [docs/PAINTER_SPEC_AND_ROADMAP.md](PAINTER_SPEC_AND_ROADMAP.md)
- UI-Kit, Button, Dialog & i18n standard: [docs/UI_GUIDELINES.md](UI_GUIDELINES.md)
- Sample benchmark assets generator: [benchmark/README.md](../benchmark/README.md)
