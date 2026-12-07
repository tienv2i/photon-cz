# photon-cz (`v1.0.0`)

Engine-first, command-driven Rust multi-app workspace with shared headless Engine Core (`L0`–`L3`), Shared Media Codecs (`L1`), Pure UI-Kit (`L4`), Shared `iced` UI-Kit (`L5`), interchangeable Viewer shells (`L6`), and a single embedded **Noto Sans** font (`assets/fonts/NotoSans-Regular.ttf`, no system `fontdb`).

## Highlights
- **Multi-App Workspace**: Powers both **`PhotonCZ Viewer`** (`egui+glow` & `iced+wgpu`) and **`PhotonCZ Painter`** (`iced+wgpu` layered studio with `256×256` CoW tiles, 28 W3C/Photoshop blend modes, OpenRaster `.ora` I/O, brush/eraser/fill/eyedropper, HSV color picker, swatches, selection masks, move, crop, and clipboard).
- **Supported Image Formats**: `PNG`, `JPEG`, `WebP`, `GIF`, `BMP`, `TIFF`, `AVIF` (in-process `avif-native`/`dav1d`), `HEIC`/`HEIF`, `ICNS`, `ICO`, plus OpenRaster `.ora` multi-layer archives (in Painter) with EXIF auto-orientation and IFD1 embedded thumbnail extraction.
- **High-Speed Pipelined Decoding**: `BufReader` streaming, `Tier 2` `512x512` padded-tile mip pyramids for `> 4096 px` images, `Tier 3` low-RAM streaming overview (`> 512 MiB` raw PNG/TIFF/JPEG), async background sibling scan, and local GUI GPU thumbnail LRU cache (`ThumbnailCoordinator`).
- **Unified Multi-App UI-Kit**: `ui-kit` (`L4`) + `ui-iced-kit` (`L5`) + `ui-egui::kit` (`L6`) keeping seamless IDE chrome, studio color/layers docks, floating capsule bottom bar, EN/VI i18n, keyboard shortcuts, and locked modal dialogs consistent across apps.

## Apps & Backends

- **Launcher (`PhotonCZ Viewer`)**: `apps/photoncz-viewer-launcher` (reads `~/.config/photon-cz/settings.json`; default `egui-glow`)
- **iced + wgpu (`PhotonCZ Viewer (iced+wgpu)`)**: `apps/photoncz-viewer-iced-wgpu` (`crates/ui-iced` + `crates/ui-iced-kit`)
- **egui + glow (`PhotonCZ Viewer (egui+glow)`)**: `apps/photoncz-viewer-egui-glow` (`crates/ui-egui`)
- **Studio Painter (`PhotonCZ Painter`, `iced+wgpu`)**: `apps/photoncz-painter` (`crates/ui-iced-painter` + `crates/engine-painter` + `crates/ui-iced-kit`)
- **Headless CLI**: `apps/photon-cz-cli` (`--profile viewer` or `--profile painter`)
- *(Comparison shells: `apps/photon-cz-gui`, `apps/photon-cz-egui-wgpu`, `apps/photon-cz-egui-glow`)*

## Build, Test, Benchmark & Install

```sh
# Full verification (fmt, architecture layers + ui-kit rules, clippy -D warnings, all workspace tests)
cargo xtask ci

# Generate sample images for decode benchmarking (512px..16k landscape/portrait)
cargo xtask benchmark create-sample-image --sizes 512,4k,16k --formats png,jpg,webp,avif,heic

# Install release binaries & desktop entry
cargo xtask install viewer cli --desktop

# Install debug/dev binaries
cargo xtask install-dev viewer cli --desktop

# Uninstall
cargo xtask uninstall viewer
cargo xtask uninstall all
```

## Run & Control via CLI

```sh
photoncz-viewer-launcher path/to/image.png
cargo run --release -p photoncz-viewer-egui-glow -- path/to/image.png
cargo run --release -p photoncz-viewer-iced-wgpu -- path/to/image.png

# Launch PhotonCZ Painter (iced + wgpu, maximized)
cargo run --release -p photoncz-painter

# Drive a running GUI window or run Painter batch scripts from CLI
photon-cz-cli --attach 127.0.0.1:7878 run viewer.settings
photon-cz-cli --profile painter commands
```

## Documentation
- Architecture & shared layers: [docs/architecture.md](docs/architecture.md)
- Painter technical spec & porting roadmap: [docs/PAINTER_SPEC_AND_ROADMAP.md](docs/PAINTER_SPEC_AND_ROADMAP.md)
- Contributor & AI coding rules: [AGENTS.md](AGENTS.md)
- UI-Kit & visual design contract: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md)
- Benchmark suite: [benchmark/README.md](benchmark/README.md)
