# Photon Painter (`v1.2.0-beta.1`)

Engine-first, command-driven Rust painting studio with shared headless Engine Core (`L0`–`L3`), Media Codecs (`L1`), AI Runtime (`L1`), Pure UI-Kit (`L4`), Shared `iced` UI-Kit (`L5`), GPU-accelerated Painter shell (`L6`, `iced + wgpu`), headless CLI + MCP server (`photon-painter-cli`), and a single embedded **Noto Sans** font (`assets/fonts/NotoSans-Regular.ttf`, no system `fontdb`).

## Highlights
- **Layered Painting & Vector Studio (`Photon Painter`, `iced + wgpu`)**: `256×256` CoW tiles, 28 W3C/Photoshop blend modes, `.ora`/`.psd`/`.svg`/`.pdf` I/O, Hybrid Brush + Pen tools (`Brush`, `Vector Brush` with `LiveBrushStroke`, `Width / Taper`, context-aware `Vector Eraser` with Up-to-Intersection trimming, `QuickShape`), Krita-first `ToolRail` (promoted `Eraser` & `Transform` slots, dedicated tool icons, `E` eraser-mode toggle preserving brush tip/dynamics), `Outline Fill`, watercolor brush presets, `Copy SVG` (single vector layers & vector layer containers), `Edit > Content-Aware Fill…`, Shape flyout with per-corner rounding, boolean Vector Shapes/Pen paths & `Path` menu, Live Vector Blend, multi-select layers/objects with GPU multi-layer move preview, Krita painting aids (Pop-up Palette, Symmetry, Drawing Assistants, Reference Images, Stabilizer, Gamut Mask, Wrap-Around, Document Snapshots), Liquify Studio, Camera Raw Studio, scoped `Filter › AI` tools (`Gemini Dewatermark` with Banana 3 detector, `Watermark Remover`, non-blocking async `Remove Background`) + standalone `AI Models…` manager, 3-mode canvas controls (`Krita` / `Photoshop` / `Hybrid`), and TrueType/OpenType Text rasterization.
- **Supported Image Formats**: `PNG`, `JPEG`, `WebP`, `GIF`, `BMP`, `TIFF`, `AVIF` (in-process `avif-native`/`dav1d`), `HEIC`/`HEIF`, `ICNS`, `ICO`, plus OpenRaster `.ora`, Photoshop `.psd`, `.svg`, and `.pdf` export with EXIF auto-orientation and IFD1 embedded thumbnail extraction.
- **High-Speed Pipelined Decoding**: `BufReader` streaming, `Tier 2` `512x512` padded-tile mip pyramids for `> 4096 px` images, `Tier 3` low-RAM streaming overview (`> 512 MiB` raw PNG/TIFF/JPEG), and local GPU thumbnail LRU cache (`ThumbnailCoordinator`).
- **Desktop Polish & CLI / MCP Automation**: Native Wayland `text-scaling-factor` scaling + GNOME-aware `window_titlebar`, single-instance tab-first file opening (`--new-window`, async bounded-worker multi-file open, auto-scrolling `DocumentTabBar`, `Alt+1..9` tab jump, LRU inactive GPU cache), custom SVG/PNG app icons (`assets/icons/photon-painter.*`), persistent open history (`~/.config/photon-painter/painter_history.json`), studio color/layers/histogram/brushes docks, EN/VI i18n, keyboard shortcuts, locked modal dialogs with Live Preview, and headless/attached automation via `photon-painter-cli` (`commands`, `run`, `batch`, `serve`, `mcp`, `--attach <addr> screenshot <path.png>`).

## Apps

- **Studio Painter (`Photon Painter`, `iced+wgpu`)**: `apps/photon-painter` (`crates/ui-iced-painter` + `crates/engine-painter` + `crates/ui-iced-kit`)
- **Headless CLI & MCP Server (`photon-painter-cli`, `0%` GUI)**: `apps/photon-painter-cli` (`crates/automation` + `crates/mcp` + `crates/engine`)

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
# Launch Photon Painter (iced + wgpu, maximized)
cargo run --release -p photon-painter

# Run headless CLI / MCP server
cargo run --release -p photon-painter-cli -- commands
cargo run --release -p photon-painter-cli -- mcp
```

## Documentation
- Architecture & shared layers: [docs/architecture.md](docs/architecture.md)
- Active plan (Krita feature parity): [docs/plans/krita-feature-parity.md](docs/plans/krita-feature-parity.md)
- Archived plans & roadmaps: [docs/plans/archive/](docs/plans/archive/)
- AI coding rules & workflow: [AGENTS.md](AGENTS.md)
- UI-Kit & visual design contract: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md)
- Benchmark suite: [benchmark/README.md](benchmark/README.md)
