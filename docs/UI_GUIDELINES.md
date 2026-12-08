# `photon-cz` UI-Kit, Studio & Brush Design Contract

> Technical UI specification shared across `engine-ui` (`L1`), `ui-kit` (`L4`), `ui-iced-kit` (`L5`), and `ui-iced` / `ui-iced-painter` / `ui-egui` (`L6`).

---

## 1. Single Source of Truth (`L1` `engine-ui` & `L4` `ui-kit`)

- **Tokens (`crates/engine-ui/src/tokens.rs`)**: All colors (`Dark`/`Light`/`HighContrast`) and geometry (`radius_sm`/`radius_md`, `border_width`, `button_padding`, `panel_padding`, `input_padding`, `chip_padding`, `font_size_*`) come strictly from `DesignTokens`. Keep soft `DesignTokens` radii (do not force `0 px` flat).
- **Icons (`crates/engine-ui/src/lib.rs`, `crates/ui-kit/src/icons.rs`)**: 100% vector via `IconId` + `IconPrimitive` (`4×4` SSAA raster cache in `iced`, GPU painter in `egui`). Zero raw ASCII/Unicode symbols (`"X"`, `"[]"`, `"_"`, `"•"`, `"‹"`).
- **i18n (`crates/engine-ui/src/i18n.rs`)**: Static embedded catalog (`En`, `Vi`), `0 ms` startup I/O. Every key must have non-empty `En` + `Vi` strings (enforced by unit tests). Zero hardcoded UI strings in `L5`/`L6`.
- **Shared Chrome (`L4`/`L5`)**:
  - `Seamless IDE`: single `1 px` hairline divider between adjacent regions; never stack double borders.
  - `System Font Scale & CSD`: `ui-kit::desktop` auto-scales Wayland fonts and enables `window_titlebar` (`36 px`, 8-edge resize) on GNOME Wayland only; native SSD elsewhere.
  - `SystemDialogManager` (`L5` `system-dialog`): OS/Portal `Open`/`Save`/`Folder` dialogs; close open menus before locking background.
  - `CLI Screenshot`: `photon-cz-cli --attach <addr> screenshot <path.png>` via `ui.debug.screenshot` (`L1`) + `capture_window_screenshot_task` (`L5`).

---

## 2. Four Standard Layout Patterns (`photon-painter` + `photocraft`)

Every UI surface must conform to one of 4 patterns:

| Pattern | Use Case | Spec |
| :--- | :--- | :--- |
| **A — Options Toolbar** | Tool options strip (1 row) | `[Tool Icon + Name] \| [Quick Picker / Mode] [Settings Icon] \| [Core Scrubbers] \| [Toggles / Symmetry] \| [Apply / Cancel]`. Height `32 px` strip, `24 px` controls (`CompactScrubber` `82–96 px`, `24×24` icon buttons, `pick_list`), wrapped in horizontal `scrollable` (zero overflow at `960 px`–`4K`). Never pin Zoom/Export on non-Zoom tools. |
| **B — Form Dialog** | Settings, Image/Canvas Size, Filters | `DialogFieldSpec` (`Text`, `Toggle` pill `34×18 px`, `Select` segmented `<=5` or `pick_list` `>5`, `Number`, `Info` hiding empty labels). Modal overlay locks background (`opaque` / `Order::Middle` < `Order::Foreground`), draggable titlebar, bottom-right resize handle, footer `[Reset] [Live Preview] ... [OK] [Cancel]`. |
| **C — 2-Col Editor Dialog** | Color Picker, Brush Style, Gradient/Curves | Live preview strip on top (`dim_backdrop = false` when previewing canvas) + 2 columns separated by `1 px` divider (left fixed `210–230 px` visual picker, right flexible parameter rows + `Save As`/`Update`). |
| **D — Master–Detail Manager** | New Document, Brush/Gradient Presets | Left scrollable Master: Search + `Built-in` (read-only `Lock` icon) / `Custom` list (rows show `[Thumb] Name [Lock]` only, no inline button clutter). Right fixed `190–220 px` Detail: large preview + vertical full-width actions (`Use`, `Edit`, `Duplicate`, `Rename`, `↑/↓`, `Delete`). |

---

## 3. Studio Shell, ToolRail, Tabs & Menus (`photoncz-painter`)

1. **Frame Order**:
   - `MenuBar` (top, full width, starts directly at `File`, hover-switch across open menus, left-aligned dropdowns by measured button width, viewport-clamped auto-flipping submenus).
   - `Options Toolbar` (directly under `MenuBar`, full width, Pattern A).
   - `Body`: `ToolRail` (left, default 2-col, toggleable 1/2-col) | `Center` (`DocumentTabBar` `[Home] [tabs ×] [+]` above `Canvas`/`Home`) | `Right Sidebar` (2-col: collapsed icon strip + flyout + docked tabbed groups).
2. **Document Tab Bar**:
   - Click to activate; middle-click or `×` to close; right-click context menu (`build_tab_context_menu`: `Close`, `Close Others`, `Close to the Right`, `Close Saved`, `Close All`) wired to `painter.doc.*`.
   - Single-line `Wrapping::None`, `truncate_filename_preserving_ext`, clipped label so `×` is never pushed out; full name/path in tooltip.
3. **ToolRail**:
   - Grouped slots with corner flyout triangle; right-click/long-press opens sub-tool flyout popover (`Marquee`, `Lasso`, `Blur/Sharpen/Smudge`, `Dodge/Burn/Sponge`, `Brush/Eraser`).
   - Vertical scroll when height is tight; FG/BG swatches (click opens/focuses Color Picker), Swap (`X`), Reset (`D`), Quick Mask (`Q`), Screen Mode (`F`) always pinned at bottom.
4. **Brush UI**:
   - **Options Bar (Pattern A)**: `[Icon + Brush] | [Preset Picker ▾] [Brush Settings] | [Mode ▾] | [Size] [Hardness] [Opacity] [Flow] [Smoothing] | [Symmetry ▾] [Reset Axis]`.
   - **Shared Brush Preset Picker Popover**: Opened from both Options Bar trigger and canvas right-click (when painting tool active). Contains quick Size/Hardness/Angle/Roundness, Search, and `Built-in` (`Lock`) / `Custom` presets with vector tip previews.
   - **Brushes / Brush Settings (`F5`)**: Full dynamics (`Spacing`, `Scatter`, `Size/Opacity/Angle Jitter`, `Tip Shape`, `Blend Mode`, `Catch-up`) + live stroke preview + preset CRUD.
5. **Invariants**:
   - **Never Overflow & No Layout Jumps**: Disabled controls stay in place with `text_muted`.
   - **Right-Click Isolation**: Right-click on canvas/tab opens context menu/picker only—never triggers left-click paint/selection/commit.
   - **Context Menu Hygiene**: Pure data model (`MenuBarModel` / `MenuNode`); auto-close on `Escape`, outside click, or active document change/close.
   - **Icon-First, Zero Prose**: No explanatory sentences in main UI/panels/dialogs; move all explanations & shortcuts into tooltips.

---

## 4. Viewer-Specific Chrome (`photoncz-viewer-*`)

- **Top Toolbar**: `Open | Export | Print | [Film Strip] [Full Screen] ... Settings` (separate `export_image` and `print_image` dialogs; no debug/IME fields on toolbar; `auto_hide_toolbar` default `false`, `show_viewer_controls` default `true`, `show_status_bar` default `false`).
- **Floating Capsule Bottom Bar (`PillBarSpec` + `PillBarLayout`)**: `34 px` capsule (`17 px` radius) in `52 px` strip; left wing (`Zoom Out/In/Fit/100%`), center (`Prev` + `42×42 px` `Play/Pause` orb + `Next`), right wing (`Rotate L/R | Move to Trash` `Danger`). Compute layout once via `PillBarLayout::compute` with `spacing(0)` and matched `capsule_width` across `stack!` layers.
- **Trash & Context Menu**: `viewer.trash` uses Freedesktop Trash (`Del`); canvas right-click uses `ui-kit::build_canvas_context_menu` across both `iced` and `egui`.
- **Formats & Startup**: `PNG/JPEG/WebP/GIF/BMP/TIFF/AVIF/HEIC/ICNS/ICO` synced across codecs, MIME, file dialogs, `ThumbnailCoordinator`, and `.desktop`; `StartupWindowFit::AutoFit` on file/dir launch.
