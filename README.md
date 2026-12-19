<p align="center">
  <img src="assets/icons/photon-painter.png" width="96" alt="Photon Painter icon" />
</p>

<h1 align="center">Photon Painter (<code>v1.5.0</code>)</h1>

<p align="center">
  A fast, GPU-accelerated desktop studio for digital painting, vector illustration, and photo editing.
</p>

<p align="center">
  <a href="#install-linux-x86_64">Install</a> ·
  <a href="docs/getting-started.md">Getting Started</a> ·
  <a href="docs/features.md">Features</a> ·
  <a href="docs/shortcuts.md">Shortcuts</a>
</p>

<p align="center">
  <img src="docs/images/workspace-dark.png" alt="Photon Painter dark mode workspace" width="100%" />
</p>

## Why Photon Painter?

- **Responsive painting**: Smooth, low-latency brushwork powered by your GPU, designed to handle large canvases and multi-layer artwork comfortably.
- **Familiar controls**: Switch freely between **Krita** (default), **Photoshop**, and **Hybrid** navigation and shortcut schemes.
- **All-in-one studio**: Paint raster art, draw crisp editable vectors, retouch photos, adjust colors, and export to web or print formats in a single app.
- **Private, local AI tools**: Optional background removal and watermark cleanup run locally on your machine using downloadable models.
- **Bilingual & themeable**: Full **English** and **Tiếng Việt** interface, with **Dark**, **Light**, and **High Contrast** themes.

## Install (Linux `x86_64`)

The installer automatically detects your distro (`deb`, `rpm`, `arch`, or user-local `tarball`), verifies checksums, and installs the latest release:

```sh
# Install the latest release
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash

# Update an existing installation (keeps your install method and settings)
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --update

# Uninstall
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --uninstall
```

You can also choose a specific install method (`auto`, `deb`, `rpm`, `arch`, `flatpak`, `appimage`, or `tarball`), pin a version with `--version v1.5.0`, or preview actions with `--dry-run`.

> **macOS, Windows, or `arm64`:** Prebuilt releases currently target Linux `x86_64`. You can build from source — see the [For Developers](#for-developers) section below.

## Highlights

- **Brushes & Painting** — Rich brush presets (including watercolor), customizable tip shapes, scatter, jitter, taper, smudge, and Brush Settings (`F5`). Press **`E`** to turn any brush into an eraser while keeping its shape and feel.
- **Canvas & Drawing Aids** — Pop-up Palette, Symmetry (`Vertical`, `Horizontal`, `DualAxes`, `Radial`), Drawing Assistants (`Ruler`, `Parallel`, `Ellipse`, `VanishingPoint`), Reference Images, Stroke Stabilizer, Gamut Mask, Wrap-Around mode (`W`) for seamless textures, Alpha Inheritance (`α`), Navigator panel, and Document Snapshots.
- **Vector & Typography** — Hybrid Vector Brush, editable `Width / Taper`, Vector Eraser (trim up to intersection), QuickShape, rounded parametric shapes, Pen & Curvature Pen, Boolean path operations, Live Vector Blend, Copy SVG, and system font text layers.
- **Retouching, Selections & Color** — Content-Aware Fill, Spot Healing, Clone Stamp, Blur/Sharpen/Smudge, Dodge/Burn/Sponge, Marquee/Lasso (including Magnetic), Quick Select, Magic Wand, Object Selection, Refine Edge, Color Range, Quick Mask, Layer Styles, Blend-If, Clipping Masks, Liquify Studio, and Camera Raw Studio.
- **AI Tools (`Filter`)** — **Gemini Dewatermark**, **Watermark Remover**, and **Remove Background**, managed from the standalone **AI Models…** dialog with resumable downloads.
- **Wide Format Support** — Open and edit `PNG`, `JPEG`, `WebP`, `GIF`, `BMP`, `TIFF`, `AVIF`, `HEIC`/`HEIF`, `ICNS`, `ICO`, OpenRaster (`.ora`), Photoshop (`.psd`), and Photon Painter projects (`.pcz` with autosave). Export to `.svg` and `.pdf` as well.

## Themes & Languages

Switch between **Dark**, **Light**, and **High Contrast** themes and **English** / **Tiếng Việt** at any time in Settings.

<table>
  <tr>
    <td width="50%" align="center">
      <img src="docs/images/workspace-light.png" alt="Photon Painter light mode" width="100%" /><br />
      <sub>Light Theme (English)</sub>
    </td>
    <td width="50%" align="center">
      <img src="docs/images/workspace-vi.png" alt="Photon Painter Vietnamese interface" width="100%" /><br />
      <sub>Dark Theme (Tiếng Việt)</sub>
    </td>
  </tr>
</table>

## Canvas Control Schemes

Choose the control scheme that matches your muscle memory in Settings (**Krita** is the default):

| Scheme | Scroll / Zoom | Resize Brush | Sample Color | Quick Keys |
| :--- | :--- | :--- | :--- | :--- |
| **Krita** *(default)* | Plain scroll zooms | `Shift+Left-Drag` | `Ctrl+Click` (Brush/Eraser) | `E` eraser mode, `1/2/4/5/6` zoom/rotate, `M` mirror, `W` wrap-around, `Shift+Space` / `Shift+Middle` rotate |
| **Photoshop** | Plain scroll pans, `Alt+Scroll` zooms | `Alt+Right-Drag` | `Alt+Click` | `Shift+Click` straight line, `Ctrl+Drag` temp-move, `1..0` opacity, `M` marquee |
| **Hybrid** | Plain scroll zooms | `Shift+Left-Drag` | `Alt+Click` | `Shift+Click` straight line, `Ctrl+Drag` temp-move, `1..0` opacity, `M` marquee, `Shift+M` mirror |

See [docs/shortcuts.md](docs/shortcuts.md) for the full shortcut cheat sheet.

## Documentation

### User Guides
- [Getting Started](docs/getting-started.md) — Installing, first launch, opening/saving files, themes, languages, and projects
- [Features Guide](docs/features.md) — Painting, drawing aids, vectors, retouching, AI tools, and supported formats
- [Shortcuts & Controls](docs/shortcuts.md) — Mouse gestures and keyboard shortcuts for Krita, Photoshop, and Hybrid modes

### For Developers

<details>
<summary>Building from source, CLI, and architecture links</summary>

Requirements: **Rust 1.95+** (`edition = "2024"`) and a `wgpu`-compatible GPU backend (Vulkan, Metal, DX12, or GL).

```sh
# Build and install release binaries, icon, and desktop entry
cargo xtask install all --desktop

# Launch Photon Painter directly
cargo run --release -p photon-painter -- [FILES...]

# Headless CLI & MCP server
cargo run --release -p photon-painter-cli -- --version
cargo run --release -p photon-painter-cli -- convert input.png output.webp --quality 90
cargo run --release -p photon-painter-cli -- mcp

# Run full repository verification
cargo xtask ci
```

Developer references:
- Architecture & shared layers: [docs/architecture.md](docs/architecture.md)
- UI-Kit & visual design guidelines: [docs/UI_GUIDELINES.md](docs/UI_GUIDELINES.md)
- Pure UI-Kit crate: [crates/ui-kit/README.md](crates/ui-kit/README.md)
- AI coding rules & workflow: [AGENTS.md](AGENTS.md)
- Benchmark suite: [benchmark/README.md](benchmark/README.md)
- Completed plans archive: [docs/plans/archive/](docs/plans/archive/)

</details>

## License

Dual-licensed under **MIT** or **Apache-2.0**.
