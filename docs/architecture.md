# photon-cz Architecture

**Engine-first & command-driven** Rust multi-app workspace sharing one headless Engine Core (`L0`–`L3`), Automation/RPC (`L4`), and an `L1` UI Contract across CLI and interchangeable pure UI-Kit shells:

- **`PhotonCZ Viewer`**: Launcher (`photoncz-viewer-launcher`) reading `~/.config/photon-cz/settings.json` (default: `egui-glow`) to launch **`PhotonCZ Viewer (egui+glow)`** (`photoncz-viewer-egui-glow`) or **`PhotonCZ Viewer (iced+wgpu)`** (`photoncz-viewer-iced-wgpu`), sharing identical `DesignTokens`, `i18n`, `DialogFieldSpec`, and `ControlId` behavior *(plus comparison shells `photon-cz-gui`, `photon-cz-egui-wgpu`, `photon-cz-egui-glow`)*.
- **`photon-cz-editor`** *(planned)*: **`iced + wgpu` only**, reusing the domain-agnostic `ui-iced` `kit` and `L1` UI Contract without depending on `egui`/`glow`.
- **`photon-cz-cli`**: Headless CLI (`--attach` or standalone; `0%` GUI).

All GUIs share `DesignTokens` from `engine-ui` (ignoring OS theme differences) and embed a single font (`assets/fonts/NotoSans-Regular.ttf`, supporting EN/VI with zero system `fontdb` scan).

## Layering (`cargo xtask layers`)

```text
Exempt        apps/photoncz-viewer-launcher   Zero-GUI launcher reading settings.json -> egui-glow / iced-wgpu
Exempt        apps/photoncz-viewer-egui-glow  egui + glow viewer shell (`PhotonCZ Viewer (egui+glow)`)
Exempt        apps/photoncz-viewer-iced-wgpu  iced + wgpu viewer shell (`PhotonCZ Viewer (iced+wgpu)`)
Exempt        apps/photon-cz-gui         iced + wgpu comparison shell
Exempt        apps/photon-cz-egui-wgpu   egui + wgpu comparison shell
Exempt        apps/photon-cz-egui-glow   egui + glow comparison shell
Exempt        apps/photon-cz-cli         Headless CLI (`--attach` or standalone; 0% GUI)
L5            crates/ui-iced             Pure iced UI-Kit adapter (shared Viewer + Editor) & Viewer views
L5            crates/ui-egui             Pure egui UI-Kit adapter & Viewer views (egui-glow / egui-wgpu)
L4            crates/ui-kit              Shared button, input, and modal dialog spec/styles (0% GUI)
L4            crates/automation          HeadlessRunner, JSON-lines RPC, LiveControlServer, RpcClient (0% GUI)
L3            crates/engine              App profile assembly (`Session::viewer()`, future `Session::editor()`)
L2            crates/engine-viewer       Viewer state, MIME detection, decoding, zoom/pan/rotate/nav (0% GUI)
L1            crates/engine-ui           Shared UI Contract: DesignTokens, i18n, ControlSpec, DialogFieldSpec (0% GUI)
L0            crates/engine-core         Session, CommandRegistry, Install, Slot, History, DebugLog, Journal, I18nCatalog
Exempt        xtask                      `layers`, `ci`, `install`, `install-dev`, `uninstall`
```

## Key Guidelines

- Contributor & agent rules: [AGENTS.md](../AGENTS.md)
- UI-Kit, Button, Dialog & i18n standard: [docs/UI_GUIDELINES.md](UI_GUIDELINES.md)
