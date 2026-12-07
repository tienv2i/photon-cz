# photon-cz

Engine-first, command-driven Rust image viewer workspace with 3 interchangeable GUI backends sharing one headless Engine Core, a custom theme wrapper, and a single embedded **Noto Sans** font (`assets/fonts/NotoSans-Regular.ttf`, no system `fontdb`).

## Apps & Backends

- **Launcher (`PhotonCZ Viewer`)**: `apps/photoncz-viewer-launcher` (reads `~/.config/photon-cz/settings.json`; default `egui-glow`)
- **iced + wgpu (`PhotonCZ Viewer (iced+wgpu)`)**: `apps/photoncz-viewer-iced-wgpu` (`crates/ui-iced`)
- **egui + glow (`PhotonCZ Viewer (egui+glow)`)**: `apps/photoncz-viewer-egui-glow` (`crates/ui-egui`)
- **Headless CLI**: `apps/photon-cz-cli`
- *(Comparison shells: `apps/photon-cz-gui`, `apps/photon-cz-egui-wgpu`, `apps/photon-cz-egui-glow`)*

## Build, Test & Install

```sh
cargo xtask ci

# Install PhotonCZ Viewer (launcher + egui-glow + iced-wgpu) and CLI
cargo xtask install-dev viewer
cargo xtask install viewer
cargo xtask install all

# Uninstall
cargo xtask uninstall viewer
cargo xtask uninstall all
```

## Run & Control via CLI

```sh
cargo run -p photoncz-viewer-egui-glow -- path/to/image.png
cargo run -p photoncz-viewer-iced-wgpu -- path/to/image.png
photoncz-viewer-launcher path/to/image.png

# Drive a running GUI window from CLI
cargo run -p photon-cz-cli -- --attach 127.0.0.1:7878 run settings.open
```
