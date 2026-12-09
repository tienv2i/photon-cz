# `photon-cz` UI-Kit, Studio & Brush Design Contract

> Technical UI specification shared across `engine-ui` (`L1`), `ui-kit` (`L4`), `ui-iced-kit` (`L5`), and `ui-iced` / `ui-iced-painter` / `ui-egui` (`L6`).

---

## 1. Single Source of Truth (`L1` `engine-ui` & `L4` `ui-kit`)

- **Tokens (`crates/engine-ui/src/tokens.rs`)**: All colors (`Dark`/`Light`/`HighContrast`) and geometry (`radius_sm`/`radius_md`, `border_width`, `button_padding`, `panel_padding`, `input_padding`, `chip_padding`, `font_size_*`) come strictly from `DesignTokens`. Keep soft `DesignTokens` radii (do not force `0 px` flat).
- **Icons (`crates/engine-ui/src/lib.rs`, `crates/ui-kit/src/icons.rs`)**: 100% vector via `IconId` + `IconPrimitive` (`4×4` SSAA raster cache in `iced`, GPU painter in `egui`). Zero raw ASCII/Unicode symbols (`"X"`, `"[]"`, `"_"`, `"•"`, `"‹"`).
- **i18n (`crates/engine-ui/src/i18n.rs`, `crates/engine-painter/src/i18n.rs`)**: Static embedded catalog (`En`, `Vi`), `0 ms` startup I/O. Every key must have non-empty `En` + `Vi` strings AND every `tr("...")` call in `L5`/`L6` must resolve (never leak raw key strings). Zero hardcoded English strings in dropdowns/tooltips/buttons. Controls must fit `Vi` translations without clipping (`Length::Fill` in panels, sized widths on toolbars).
- **Shared Chrome (`L4`/`L5`)**:
  - `Seamless IDE`: single `1 px` hairline divider between adjacent regions; never stack double borders.
  - `System Font Scale & CSD`: `ui-kit::desktop` auto-scales Wayland fonts and enables `window_titlebar` (`36 px`, 8-edge resize) on GNOME Wayland only; native SSD elsewhere.
  - `SystemDialogManager` (`L5` `system-dialog`): OS/Portal `Open`/`Save`/`Folder` dialogs; close open menus before locking background.
  - `CLI Screenshot`: `photon-cz-cli --attach <addr> screenshot <path.png>` via `ui.debug.screenshot` (`L1`) + `capture_window_screenshot_task` (`L5`).

---

## 1.5. Button & Functional Control Taxonomy (Seamless Visual Hierarchy)

Strictly separate standard action buttons from toolbar chrome and functional controls so toolbars never look like a noisy grid of dialog boxes:

| Tier | Where Used | Visual Style & Geometry | State Behavior |
| :--- | :--- | :--- | :--- |
| **1. Standard Action Button** | Modal Dialogs (`OK`/`Cancel`/`Reset`), Home cards (`New`/`Open`), Manager Detail actions | `ButtonSize::Standard` (`28–32 px` h), `radius_md`, explicit `Primary` / `Secondary` / `Danger` fill + `1 px` border. Paired footer buttons equal width (`>= 84 px`). | Never place inside Options Toolbar, ToolRail, or Panel headers/footers. |
| **2. Toolbar & Chrome Button** | Options Toolbar icons, ToolRail slots, Panel Header/Footer (`+`, Trash, Mask, Fx, Settings), MenuBar, TabBar | **Ghost-first (`0` idle & `0` disabled fill/border)** so controls sit seamlessly on `surface`. `24×24 px` (Options/Panels) or `28×28 px` (ToolRail), `radius_sm`. Groups separated by `1 px` hairline divider (`4 px` intra-group gap). | Hover → subtle `surface_hover` (no border pop); Active/Toggled → subtle `surface_selected` (never solid bright `Primary` blue on toolbar toggles); Disabled → `0` bg/border, muted icon/text. |
| **3. Menu Items & Popups** | Top MenuBar dropdowns, Context Menus, Submenus | Vertically centered (`row!.height(Length::Fill)`), fixed leading `IconId::Check` gutter (ban Unicode `"●"`/`"○"`), dedicated popup surface. Top MenuBar text uses `tokens.text` (never muted). | Hover → subtle `surface_hover` preserving label/check/shortcut contrast; Disabled → `text_muted`. |
| **3. Value / Picker Trigger** | `pick_list` (Blend Mode, Symmetry, Font), `BrushPresetTrigger`, `CompactScrubber` (`82–96 px`), `ColorSwatch` (`Fill [■]` / `Stroke [□]` / `Color`) | `24 px` h, `radius_sm`, subtle `surface_alt` fill + `1 px` `border` (+ trailing `ChevronDown` for dropdowns / thin progress bar for scrubbers / `16×16 px` live color swatch or red-cancel none indicator for `ColorSwatch`). | Hover/Open/Focus → `1 px` `accent` border (`Ghost` hover on `ColorSwatch`). Visually signals editable value vs flat chrome icon. |
| **4. Segmented & Toggle Controls** | Exclusive mode switches (`<= 5` items), boolean settings | **Segmented**: `spacing = 0`, shared `1 px` border + `1 px` inner hairlines, outer corners `radius_sm`, inner `0 px`. **Toggle**: `34×18 px` pill (`ToggleSwitchMetrics`). | Active segment uses `Primary`/`bg_selected`; disabled keeps exact geometry (`text_muted`). |
| **5. Session Commit / Cancel** | Active canvas sessions (`Crop`, `Free Transform`, `Pen`, `Inline Text`) only | Compact `24 px` h `Primary` (`Commit`/`Check`) + `Danger`/`Secondary` (`Cancel`), pinned at far right of Options Toolbar after a `1 px` divider. | Hidden when no interactive session is active. |

---

## 2. Four Standard Layout Patterns (`photon-painter` + `photocraft`)

Every UI surface must conform to one of 4 patterns:

| Pattern | Use Case | Spec |
| :--- | :--- | :--- |
| **A — Options Toolbar** | Tool options strip (1 row) | `[Tool Icon + Name] \| [Quick Picker / Mode] [Settings Icon] \| [Core Scrubbers] \| [Toggles / Symmetry] \| [Apply / Cancel]`. Height `32 px` strip, `24 px` controls (`CompactScrubber` `82–96 px`, `24×24` icon buttons, `pick_list`), wrapped in horizontal `scrollable` (zero overflow at `960 px`–`4K`). Never pin Zoom/Export on non-Zoom tools. |
| **B — Form Dialog** | Settings, Image/Canvas Size, Filters | `DialogFieldSpec` (`Text`, `Toggle` pill `34×18 px`, `Select` segmented `<=5` or `pick_list` `>5`, `Number`, `Info` hiding empty labels). Modal overlay locks background (`opaque` / `Order::Middle` < `Order::Foreground`), draggable titlebar, bottom-right resize handle, footer `[Reset] [Live Preview] ... [OK] [Cancel]`. |
| **C — 2-Col Editor Dialog** | Color Picker, Brush Style, Gradient/Curves | Live preview strip on top (`dim_backdrop = false` when previewing canvas) + 2 columns separated by `1 px` divider (left fixed `210–230 px` visual picker + Hex + OS Screen Color Picker `IconId::Eyedropper`, right flexible parameter rows + `Save As`/`Update`). |
| **D — Master–Detail Manager** | New Document, Brush/Gradient Presets | Left scrollable Master: Search + `Built-in` (read-only `Lock` icon) / `Custom` list (rows show `[Thumb] Name [Lock]` only, no inline button clutter). Right fixed `190–220 px` Detail: large preview + vertical full-width actions (`Use`, `Edit`, `Duplicate`, `Rename`, `↑/↓`, `Delete`). |

---

## 2.5. Dialog, Menu & Popover Verification Checklist

Every new or modified modal dialog, menu, context menu, or popover MUST pass all 7 checks before shipping:

1. **Placement & Anchor**: Opens slightly above geometric center (optical center via `DialogMetrics::initial_top_left`); switching tabs or dragging the bottom-right resize grip keeps the **top-left corner fixed** so Header and Tab strip never jump.
2. **i18n (`En` + `Vi`)**: Capture/inspect screenshots in both English and Vietnamese (`--attach screenshot`) — zero raw keys (`painter.*` / `ui.*`), zero clipped labels, zero label/control overlap.
3. **Small-Window (`640×420`) & Smart Scroll**: Verify at both normal and compact (`640×420`) window sizes:
   - Inside dialogs: **Titlebar + Tab strip + Footer buttons** remain 100% intact; only the inner **Body** shrinks and activates vertical scroll.
   - Across dialogs, menus, context menus, and popovers: shrink-to-fit with **zero spurious scrollbar** when surrounding space is ample; clamp to viewport and scroll smoothly when constrained.
4. **Structure & Alignment**: Adhere to the `4 px` grid, single `1 px` hairline dividers (no double borders), and `ButtonSize::Standard` (`Primary` / `Secondary` / `Danger`) for modal footer actions.
5. **Theme & Contrast**: Verify at least `Dark` and `Light` themes — primary text, muted text, hover, active, and disabled states remain legible and distinct.
6. **Edge States (`error` & dense tabs/fields)**: Active validation `error` banners or tall multi-field tabs never overflow or clip `OK` / `Cancel` footer buttons.
7. **Backdrop Lock & Backend Parity**: `opaque` backdrop strictly blocks all background UI (except canvas-interactive floating panels such as `Refine Edge` / `Color Range`). Shared Viewer dialogs MUST be verified on both `ui-iced` and `ui-egui`.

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
   - Grouped slots with corner flyout triangle; right-click/long-press opens sub-tool flyout popover (`Marquee`, `Lasso`, `Blur/Sharpen/Smudge`, `Dodge/Burn/Sponge`, `Brush/Eraser`, `Pen/Curvature/Add/Delete/Convert`, `Path Selection/Direct Selection`).
   - Vertical scroll when height is tight; FG/BG swatches (click opens/focuses Color Picker), Swap (`X`), Reset (`D`), Quick Mask (`Q`), Screen Mode (`F`) always pinned at bottom.
   - **Touchscreen parity**: `InteractiveImageStage`, `CompactScrubber`, and Color Picker `sv_box`/`hue_bar` must handle `iced::Event::Touch` directly before mouse guards.
4. **Brush UI**:
   - **Options Bar (Pattern A)**: `[Icon + Brush] | [Preset Picker ▾] [Brush Settings] | [Mode ▾] | [Size] [Hardness] [Opacity] [Flow] [Smoothing] | [Symmetry ▾] [Reset Axis]`.
   - **Shared Brush Preset Picker Popover**: Opened from both Options Bar trigger and canvas right-click (when painting tool active). Contains quick Size/Hardness/Angle/Roundness, Search, and `Built-in` (`Lock`) / `Custom` presets with vector tip previews.
   - **Brushes / Brush Settings (`F5`)**: Full dynamics (`Spacing`, `Scatter`, `Size/Opacity/Angle Jitter`, `Tip Shape`, `Blend Mode`, `Catch-up`) + live stroke preview + preset CRUD.
5. **Invariants**:
   - **Never Overflow & No Layout Jumps**: Disabled controls stay in place with `text_muted`.
   - **Right-Click Isolation**: Right-click on canvas/tab opens context menu/picker only—never triggers left-click paint/selection/commit.
   - **Context Menu Hygiene**: Pure data model (`MenuBarModel` / `MenuNode`); auto-close on `Escape`, outside click, or active document change/close.
   - **Icon-First, Zero Prose & Progressive Disclosure**: No explanatory sentences in main UI/panels/dialogs (move all explanations & shortcuts into tooltips). Eliminate duplicate chrome across bars (no doc title repeated in MenuBar, no Zoom/Export on non-Zoom toolbars). Keep high-frequency controls directly accessible on 1 row; fold lower-frequency parameters into 1-click popovers/panels without removing functionality.

---

## 4. Viewer-Specific Chrome (`photoncz-viewer-*`)

- **Top Toolbar**: `Open | Export | Print | [Film Strip] [Full Screen] ... Settings` (separate `export_image` and `print_image` dialogs; no debug/IME fields on toolbar; `auto_hide_toolbar` default `false`, `show_viewer_controls` default `true`, `show_status_bar` default `false`).
- **Floating Capsule Bottom Bar (`PillBarSpec` + `PillBarLayout`)**: `34 px` capsule (`17 px` radius) in `52 px` strip; left wing (`Zoom Out/In/Fit/100%`), center (`Prev` + `42×42 px` `Play/Pause` orb + `Next`), right wing (`Rotate L/R | Move to Trash` `Danger`). Compute layout once via `PillBarLayout::compute` with `spacing(0)` and matched `capsule_width` across `stack!` layers.
- **Trash & Context Menu**: `viewer.trash` uses Freedesktop Trash (`Del`); canvas right-click uses `ui-kit::build_canvas_context_menu` across both `iced` and `egui`.
- **Formats & Startup**: `PNG/JPEG/WebP/GIF/BMP/TIFF/AVIF/HEIC/ICNS/ICO` synced across codecs, MIME, file dialogs, `ThumbnailCoordinator`, and `.desktop`; `StartupWindowFit::AutoFit` on file/dir launch.
