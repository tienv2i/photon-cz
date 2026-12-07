# photon-cz Architecture

**Engine-first & command-driven** Rust multi-app workspace sharing one headless Engine Core (`L0`–`L3`), Shared Media Codecs (`L1`), Automation/RPC & Pure UI-Kit (`L4`), Shared `iced` UI-Kit (`L5`), and interchangeable Viewer/App UI shells (`L6`):

- **`PhotonCZ Viewer`**: Launcher (`photoncz-viewer-launcher`) reading `~/.config/photon-cz/settings.json` (default: `egui-glow`) to launch **`PhotonCZ Viewer (egui+glow)`** (`photoncz-viewer-egui-glow`) or **`PhotonCZ Viewer (iced+wgpu)`** (`photoncz-viewer-iced-wgpu`), sharing identical `DesignTokens`, `i18n`, `DialogFieldSpec`, and `ControlId` behavior *(plus comparison shells `photon-cz-gui`, `photon-cz-egui-wgpu`, `photon-cz-egui-glow`)*.
- **`photon-cz-editor`** *(planned)*: **`iced + wgpu` only**, reusing the domain-agnostic `crates/ui-iced-kit` (`L5`), `crates/codecs` (`L1`), `crates/ui-kit` (`L4`), and `crates/engine-ui` (`L1`) without depending on `egui`/`glow`.
- **`photon-cz-cli`**: Headless CLI (`--attach` or standalone; `0%` GUI).

All GUIs share `DesignTokens` from `engine-ui` (ignoring OS theme differences) and embed a single font (`assets/fonts/NotoSans-Regular.ttf`, supporting EN/VI with zero system `fontdb` scan). Ephemeral visual caches (filmstrip thumbnails, hover previews, GPU texture LRU pools) coordinate directly in `L6` using `photon-cz-codecs::ThumbnailCoordinator` (`L1`) without locking `Session`, while primary application state (`LoadedImage`, commands, validation, journal) stays strictly inside `Engine`.

## Layering (`cargo xtask layers`)

```text
Exempt        apps/photoncz-viewer-launcher   Zero-GUI launcher reading settings.json -> egui-glow / iced-wgpu
Exempt        apps/photoncz-viewer-egui-glow  egui + glow viewer shell (`PhotonCZ Viewer (egui+glow)`)
Exempt        apps/photoncz-viewer-iced-wgpu  iced + wgpu viewer shell (`PhotonCZ Viewer (iced+wgpu)`)
Exempt        apps/photon-cz-gui              iced + wgpu comparison shell
Exempt        apps/photon-cz-egui-wgpu        egui + wgpu comparison shell
Exempt        apps/photon-cz-egui-glow        egui + glow comparison shell
Exempt        apps/photon-cz-cli              Headless CLI (`--attach` or standalone; 0% GUI)
L6            crates/ui-iced                  Viewer iced+wgpu shell & components built on `ui-iced-kit`
L6            crates/ui-egui                  Viewer egui UI-Kit adapter & components (egui-glow / egui-wgpu)
L5            crates/ui-iced-kit              Shared domain-agnostic iced UI-Kit, ThemeTokens, pill bar, modal overlay & ImageStage
L4            crates/ui-kit                   Shared pure button, input, pill bar, shortcut, menu, and dialog specs (0% GUI)
L4            crates/automation               HeadlessRunner, JSON-lines RPC, LiveControlServer, RpcClient (0% GUI)
L3            crates/engine                   App profile assembly (`Session::viewer()`, future `Session::editor()`)
L2            crates/engine-viewer            Viewer state, playlist, zoom/pan/rotate/nav, export/print/trash handlers (0% GUI)
L1            crates/codecs                   Shared media codecs (`0%` GUI, `unsafe_code = "forbid"`): MIME, EXIF, streaming overview, mip pyramid, thumbnail coordinator, export encode
L1            crates/engine-ui                Shared UI Contract: DesignTokens, i18n, ControlSpec, DialogFieldSpec (0% GUI)
L0            crates/engine-core              Session, CommandRegistry, Install, Slot, History, DebugLog, Journal, I18nCatalog
Exempt        xtask                           `layers`, `ci`, `benchmark`, `install`, `install-dev`, `uninstall`
```

## Key Guidelines

- Contributor & agent rules: [AGENTS.md](../AGENTS.md)
- UI-Kit, Button, Dialog & i18n standard: [docs/UI_GUIDELINES.md](UI_GUIDELINES.md)
- Sample benchmark assets generator: [benchmark/README.md](../benchmark/README.md)
