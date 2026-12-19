# Getting Started with Photon Painter

Welcome to **Photon Painter** — a fast desktop studio for digital painting, vector illustration, and photo editing.

![Photon Painter workspace](images/workspace-dark.png)

## 1. Install on Linux (`x86_64`)

Run the installer script in your terminal. It automatically detects your Linux distribution (`deb`, `rpm`, `arch`, or user-local `tarball`), verifies the download checksum, and sets up the app launcher:

```sh
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash
```

### Choose a Specific Package Method

Pass `--method` with one of `auto`, `deb`, `rpm`, `arch`, `flatpak`, `appimage`, or `tarball`:

```sh
# Install as a user-local tarball into ~/.local
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --method tarball --prefix ~/.local

# Install a specific version
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --version v1.5.0

# Preview what the installer will do without making changes
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --dry-run
```

### Update or Uninstall

```sh
# Update in-place (keeps your existing install method and settings)
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --update

# Uninstall Photon Painter
curl -fsSL https://raw.githubusercontent.com/tienv2i/photon-painter/main/install.sh | bash -s -- --uninstall
```

> **Tip:** On macOS, Windows, or `arm64` Linux, build from source using the instructions in [README.md](../README.md#for-developers).

## 2. First Launch & Workspace Overview

Launch **Photon Painter** from your application menu or run `photon-painter` in a terminal.

The main workspace is organized into four clear areas:

1. **Top Menu Bar & Options Toolbar** — Primary menus (`File` through `Help`) and quick controls for the active tool (brush preset, size, opacity, flow, blend mode, and tool options).
2. **Left Tool Rail** — All painting, selection, vector, text, and navigation tools, plus your foreground/background colors at the bottom. Right-click tools with a small triangle to reveal grouped sub-tools.
3. **Center Canvas & Tab Bar** — Open multiple artworks as tabs. Click **Home** for recent files, or use `Alt+1`–`Alt+9` to jump directly to a tab.
4. **Right Sidebar** — Color wheel & mixer, Swatches, Layers, Channels, Paths, and docked panels. You can switch between collapsed icon strips and expanded panels.

## 3. Opening, Saving & Exporting Files

- **Open files**: Use **File › Open…** or pass file paths when launching (`photon-painter art1.png art2.psd`). If Photon Painter is already running, files open as new tabs in the same window. Use `--new-window` to open a separate window.
- **Save projects (`.pcz`)**: Save your layered document with full edit history and autosave support using **File › Save**.
- **Export images**: Use **File › Export…** to save finished artwork as `PNG`, `JPEG`, `WebP`, `AVIF`, `HEIC`/`HEIF`, `TIFF`, `GIF`, `BMP`, `ICO`, `ICNS`, `.psd`, `.ora`, `.svg`, or `.pdf`.

Your recent file history is remembered across sessions.

## 4. Customizing Theme, Language & Controls

Open **Settings** to tailor Photon Painter to your workflow:

- **Theme**: Choose **Dark**, **Light**, or **High Contrast**.
- **Language**: Switch instantaneously between **English** and **Tiếng Việt**.
- **Canvas Control Scheme**: Pick **Krita** *(default)*, **Photoshop**, or **Hybrid** to match the mouse/scroll/keyboard shortcuts you already know.

<table>
  <tr>
    <td width="50%" align="center">
      <img src="images/workspace-light.png" alt="Light theme" width="100%" /><br />
      <sub>Light Theme (English)</sub>
    </td>
    <td width="50%" align="center">
      <img src="images/workspace-vi.png" alt="Vietnamese interface" width="100%" /><br />
      <sub>Dark Theme (Tiếng Việt)</sub>
    </td>
  </tr>
</table>

## Next Steps

- Explore painting, drawing aids, vectors, retouching, and AI tools in [Features Guide](features.md).
- Keep your hands on the canvas with [Shortcuts & Controls](shortcuts.md).
