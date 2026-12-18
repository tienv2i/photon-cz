# Photon Painter (`v1.4.1-beta`)

Engine-first, command-driven Rust painting and vector studio built on `iced + wgpu` (`0%` `egui`, `unsafe_code = "forbid"`).

All application state, history, i18n, and 500+ commands live in a headless, layered Rust engine (`L0`–`L3`) shared between the GPU-accelerated desktop app (`photon-painter`) and the headless CLI / MCP server (`photon-painter-cli`). Startup embeds a single **Noto Sans** font (`assets/fonts/NotoSans-Regular.ttf`, `0 ms` OS `fontdb` scan; system fonts load lazily only when using the `Type` tool).

## Quick Install (Linux `x86_64`)

Automatically detects your OS/distro (`deb`, `rpm`, `arch`, or user-local `tarball` fallback), verifies `SHA256SUMS.txt`, and installs from GitHub Releases:

```sh
# Install the latest stable release
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash

# Fedora x86_64 · install the 1.4.1 beta RPM
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --method rpm --version v1.4.1-beta

# Update an existing installation (keeps current install method & checks version first)
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --update

# Uninstall (auto-detects native package, Flatpak, AppImage, or ~/.local install)
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --uninstall

# Pick a specific method (auto|deb|rpm|arch|flatpak|appimage|tarball) or preview with --dry-run
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --method tarball --prefix ~/.local
```

> **Note**: Prebuilt GitHub releases currently target Linux `x86_64`. On macOS, Windows, or `arm64`, build from source via `cargo xtask install all`.

## Features

- **Painting & Brushes**: `256×256` CoW tile surface, 28 W3C/Photoshop blend modes, Krita-first `ToolRail` (promoted `Eraser` and `Transform` slots, dedicated tool icons), `E` eraser-mode toggle (erases while preserving active brush tip and dynamics, including vector layers), `Outline Fill`, watercolor presets, and full Brush Settings (`F5` — tip shapes, scatter, jitter, taper, smudge, `Clear`/`Behind` brush modes, custom preset CRUD).
- **Krita-Style Canvas & Aids**: Pop-up Palette, Symmetry (`Vertical`, `Horizontal`, `DualAxes`, `Radial`), Drawing Assistants (`Ruler`, `Parallel`, `Ellipse`, `VanishingPoint`), Reference Images, Stroke Stabilizer (`None` / `Basic` / `Weighted` with delay circle), Gamut Mask, Wrap-Around mode (`W`), Alpha Inheritance (`α`), Canvas-Only mode, Navigator panel, and Document Snapshots (`painter.snapshot.*`).
- **Vector & Typography**: Hybrid `Vector Brush` (`LiveBrushStroke`, cubic Bézier fitting), `Width / Taper`, context-aware `Vector Eraser` (Up-to-Intersection trimming), `QuickShape`, parametric Shape flyout with per-corner rounding, Pen / Curvature Pen & boolean path ops (`Path` menu), Live Vector Blend, `Copy SVG` (single vector layers and vector layer containers), and TrueType/OpenType text rasterization.
- **Retouch, Selections & Adjustments**: `Edit > Content-Aware Fill…`, Spot Healing, Clone Stamp, Blur/Sharpen/Smudge, Dodge/Burn/Sponge, Marquee / Lasso (Freehand, Poly, Magnetic) / Quick Select / Magic Wand / Object Selection / Selection Brush, Refine Edge (matting), Color Range, Quick Mask, Layer Styles, Blend-If, Clipping Masks, Liquify Studio, and Camera Raw Studio.
- **Filter › AI Tools**: Scoped dialogs for **Gemini Dewatermark** (with Banana 3 multi-candidate detector), **Watermark Remover**, and non-blocking async **Remove Background**, backed by a standalone **AI Models…** manager (`ai-runtime` ONNX loader, resumable SHA-256 downloads).
- **Formats & High-Speed I/O**: `PNG`, `JPEG`, `WebP`, `GIF`, `BMP`, `TIFF`, `AVIF` (in-process `avif-native`/`dav1d`), `HEIC`/`HEIF`, `ICNS`, `ICO`, plus OpenRaster `.ora`, Photoshop `.psd`, `.pcz` project/autosave, `.svg`, and `.pdf` export (EXIF auto-orientation and IFD1 thumbnail extraction). Streaming `BufReader` decode, `512×512` padded-tile mip pyramids (`> 4096 px`), low-RAM streaming overview (`> 512 MiB`), and LRU GPU thumbnail & inactive-document caches.
- **Desktop UX & Automation**: Single-instance tab-first file opening (`--new-window`, async bounded-worker multi-file open, auto-scrolling `DocumentTabBar`, `Alt+1..9` tab jump), native Wayland `text-scaling-factor` scaling + GNOME CSD `window_titlebar`, `Dark` / `Light` / `HighContrast` themes, `En` / `Vi` i18n, persistent open history (`~/.config/photon-painter/painter_history.json`), locked modal dialogs with Live Preview, and headless/live automation via `photon-painter-cli`.

## Canvas Control Schemes

Switch between three built-in input schemes in Settings (`Krita` is default):

| Scheme | Scroll / Zoom | Brush Resize | Color Sample | Eraser / Key Shortcuts |
| :--- | :--- | :--- | :--- | :--- |
| **Krita** *(default)* | Plain scroll zooms | `Shift+Left-Drag` | `Ctrl+Click` (on Brush/Eraser) | `E` eraser mode, `1/2/4/5/6` zoom/rotate, `M` mirror, `W` wrap-around, `Shift+Space/Middle` rotate |
| **Photoshop** | Plain scroll pans, `Alt+Scroll` zooms | `Alt+Right-Drag` | `Alt+Click` | `Shift+Click` straight stroke, `Ctrl+Drag` temp-move, `1..0` opacity, `M` marquee |
| **Hybrid** | Plain scroll zooms | `Shift+Left-Drag` | `Alt+Click` | `Shift+Click` straight stroke, `Ctrl+Drag` temp-move, `1..0` opacity, `M` marquee, `Shift+M` mirror |

## Apps

- **`photon-painter`** (`apps/photon-painter`): `iced + wgpu` desktop studio (`ui-iced-painter` + `engine-painter` + `ui-iced-kit`).
- **`photon-painter-cli`** (`apps/photon-painter-cli`): Headless CLI & Rhai MCP Code Mode server, `0%` GUI (`automation` + `mcp` + `engine`).

## Requirements

- Rust **1.95+** (`edition = "2024"`)
- A GPU backend supported by `wgpu` (Vulkan, Metal, DX12, or GL) for the desktop GUI

## Build, Test, Benchmark & Install

```sh
# Full verification (fmt, architecture layers + ui-kit rules, clippy -D warnings, all workspace tests)
cargo xtask ci

# Generate sample images for decode benchmarking (512px..16k landscape/portrait)
cargo xtask benchmark create-sample-image --sizes 512,4k,16k --formats png,jpg,webp,avif,heic

# Install release binaries, icon & desktop entry
cargo xtask install all --desktop

# Install debug/dev binaries
cargo xtask install-dev all --desktop

# Uninstall
cargo xtask uninstall all
```

## Run

```sh
# Launch Photon Painter (reuses running instance & opens files as tabs)
cargo run --release -p photon-painter -- [FILES...]

# Launch an independent window on a custom live-control port
cargo run --release -p photon-painter -- --new-window --control-port 7879

# Headless CLI & MCP server
cargo run --release -p photon-painter-cli -- --version
cargo run --release -p photon-painter-cli -- commands --query brush --names-only
cargo run --release -p photon-painter-cli -- run painter.doc.new --params '{"width":1920,"height":1080}'
cargo run --release -p photon-painter-cli -- convert input.png output.webp --quality 90
cargo run --release -p photon-painter-cli -- mcp --max-commands 512

# Attach to a running GUI instance (CLI screenshot or MCP Code Mode with `search`, `execute`, `screenshot`)
cargo run --release -p photon-painter-cli -- --attach 127.0.0.1:7879 screenshot out.png
cargo run --release -p photon-painter-cli -- --attach auto mcp
```

## Documentation

- Architecture & shared layers: [docs/architecture.md](docs/architecture.md)
- Active plan (Krita feature parity): [docs/plans/krita-feature-parity.md](docs/plans/krita-feature-parity.md)
- Archived plans & roadmaps: [docs/plans/archive/](docs/plans/archive/)
- UI-Kit & visual design contract: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md)
- Pure UI-Kit crate (`L4`): [crates/ui-kit/README.md](crates/ui-kit/README.md)
- AI coding rules & workflow: [AGENTS.md](AGENTS.md)
- Benchmark suite: [benchmark/README.md](benchmark/README.md)

## License

Dual-licensed under **MIT** or **Apache-2.0**.
