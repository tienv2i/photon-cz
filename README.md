# photon-cz (`v1.1.0-beta.2`)

Engine-first, command-driven Rust multi-app workspace with shared headless Engine Core (`L0`–`L3`), Shared Media Codecs (`L1`), Pure UI-Kit (`L4`), Shared `iced` UI-Kit (`L5`), interchangeable Viewer shells (`L6`), and a single embedded **Noto Sans** font (`assets/fonts/NotoSans-Regular.ttf`, no system `fontdb`).

## Highlights
- **Multi-App Workspace**: Powers both **`PhotonCZ Viewer`** (`egui+glow` & `iced+wgpu`) and **`PhotonCZ Painter`** (`iced+wgpu` layered studio with `256×256` CoW tiles, 28 W3C/Photoshop blend modes, `.ora`/`.psd`/`.svg`/`.pdf` I/O, Hybrid Brush + Pen tools (`Brush`, `Vector Brush` with `LiveBrushStroke`, `Width / Taper`, context-aware `Vector Eraser` with Up-to-Intersection trimming, `QuickShape`), Shape flyout with per-corner rounding, boolean Vector Shapes/Pen paths & `Path` menu, multi-select layers/objects with GPU multi-layer move preview & union bounding box, non-blocking async `Remove Background` with progress bar, debounced live dialog previews, 3-mode canvas controls (`Krita` / `Photoshop` / `Hybrid`), and TrueType/OpenType Text rasterization).
- **Supported Image Formats**: `PNG`, `JPEG`, `WebP`, `GIF`, `BMP`, `TIFF`, `AVIF` (in-process `avif-native`/`dav1d`), `HEIC`/`HEIF`, `ICNS`, `ICO`, plus OpenRaster `.ora` multi-layer archives (in Painter) with EXIF auto-orientation and IFD1 embedded thumbnail extraction.
- **High-Speed Pipelined Decoding**: `BufReader` streaming, `Tier 2` `512x512` padded-tile mip pyramids for `> 4096 px` images, `Tier 3` low-RAM streaming overview (`> 512 MiB` raw PNG/TIFF/JPEG), async background sibling scan, and local GUI GPU thumbnail LRU cache (`ThumbnailCoordinator`).
- **Unified Multi-App UI-Kit, Desktop Polish & CLI Automation**: `ui-kit` (`L4`) + `ui-iced-kit` (`L5`) + `system-dialog` (`L5`) + `ui-egui::kit` (`L6`) keeping seamless IDE chrome, native Wayland `text-scaling-factor` scaling + GNOME-aware `window_titlebar` (`PHOTON_CZ_CSD`), custom minimalist SVG/PNG app icons (`assets/icons/photoncz-{viewer,painter}.*`), persistent Painter open history (`~/.config/photon-cz/painter_history.json`) with `.ext`-preserving filename truncation & tab close buttons, tabbed Settings (`General` + `Debug` IME test), studio color/layers/histogram docks, floating capsule bottom bar, EN/VI i18n, keyboard shortcuts, locked modal dialogs with Live Preview, and window-focus-independent GUI framebuffer screenshots via `photon-cz-cli --attach <addr> screenshot <path.png>`.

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

# Install release binaries, icons & desktop entries
cargo xtask install viewer painter cli --desktop

# Install debug/dev binaries
cargo xtask install-dev viewer painter cli --desktop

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

# Drive a running GUI window, capture PNG screenshot, or inspect Painter commands from CLI
photon-cz-cli --attach 127.0.0.1:7878 run viewer.settings
photon-cz-cli --attach 127.0.0.1:7879 screenshot debug_frame.png
photon-cz-cli --profile painter commands
```

## Documentation
- Architecture & shared layers: [docs/architecture.md](docs/architecture.md)
- Archived plans & roadmaps: [docs/plans/archive/](docs/plans/archive/)
- AI coding rules & workflow: [AGENTS.md](AGENTS.md)
- UI-Kit & visual design contract: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md)
- Benchmark suite: [benchmark/README.md](benchmark/README.md)
