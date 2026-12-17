# Plan 6 — Krita Advanced Workflow (`krita-advanced-workflow`)

> **Goal**: Bring 3 high-impact Krita / Pro Studio workflow upgrades to `photon-painter`:
> 1. **Krita Alpha Inheritance (`α`)** for Group & stack layers (distinct from Photoshop single-layer Clipping Mask).
> 2. **Advanced Color Selector Docker** (HSV Hue Wheel + Inner SV Square + Gamut Mask presets + Color History) in the right sidebar.
> 3. **Customizable Keyboard Shortcuts** persisted in `AppSettings` with Preferences UI & engine commands.

---

## Phase 1 — Krita Alpha Inheritance (`α`) (`L2` + `L4` + `L5` + `L6`)

- **Model (`crates/engine-painter/src/doc.rs`)**:
  - Add `#[serde(default)] pub inherit_alpha: bool` on `LayerNode` (persisted in `.pcz`, backwards-compatible).
- **Compositor (`crates/engine-painter/src/compose.rs`)**:
  - In `composite_stack_region` and `sample_stack_pixel`: when a layer has `inherit_alpha = true`, clip its alpha against the **accumulated alpha of all lower layers in the current stack** (for layers inside a non-pass-through Group, that is the group's isolated backdrop alpha; for root layers, that is the accumulated alpha of lower layers).
  - Tile/region-bounded: read `backdrop[idx + 3]` directly in the active `RegionCtx` (O(dirty_rect), zero full-canvas scan).
  - Preserve full compatibility with existing `clip_to_below` (Photoshop clipping mask).
  - Unit tests: group with 2 base layers + 1 `inherit_alpha` shading layer clips to the union of both lower layers; disabling `inherit_alpha` restores unclipped pixels; `sample_document_pixel` matches `flatten_document`.
- **Command & UI (`L2` + `L4` + `L5` + `L6`)**:
  - Register undoable `painter.layer.setInheritAlpha` (`id?: u64, enabled?: bool` — toggles if omitted).
  - Expose `inherit_alpha: bool` on `LayerRowSpec` (`ui-kit`) and add compact `Ghost` `α` toggle button on each layer row in `layers_panel.rs` (using `IconId::AlphaInherit` or dedicated SVG icon — zero raw text hacks) + `Layer → Inherit Alpha` menu item (`menus.rs`) + `En`/`Vi` i18n keys (`i18n.rs`).
- **DoD**: `cargo xtask ci` passes, atomic commit.

---

## Phase 2 — Advanced Color Selector Docker (`HSV Color Wheel + Gamut Mask`) (`L1` + `L4` + `L5` + `L6`)

- **State & Gamut Masks (`L4` `ui-kit` + `L5` `ui-iced-kit`)**:
  - Add `ColorSelectorMode` (`Wheel` default | `Box`) and `GamutMaskPreset` (`None`, `AtmosphericTriad`, `Complementary`, `WarmCool`, `Analogous`) with pure HSV/gamut math & unit tests in `crates/ui-kit/src/color_wheel.rs` (or `crates/engine-painter/src/color.rs` + `ui-kit`).
  - Add interactive `iced::widget::canvas` **HSV Color Wheel** (`crates/ui-iced-kit/src/color_picker/wheel.rs`): outer Hue ring, inner SV square, active Hue/SV reticles, and optional Gamut Mask overlay that visually dims out-of-gamut hues and gently constrains/snaps picked colors to the active mask.
  - Upgrade `color_panel_body` (`crates/ui-iced-kit/src/color_picker/panel.rs`) with:
    - Compact mode switch (`Wheel` / `Box`), Gamut Mask selector (`pick_list`), and Recent Colors swatch strip.
    - Hot-path safe drag: emits `StudioEvent::SetColorRgba` without rebuilding full `UiSnapshot` on every drag move.
  - 100% `En`/`Vi` i18n parity, Dark/Light & `640×420` verified.
- **DoD**: `cargo xtask ci` passes, atomic commit.

---

## Phase 3 — User Shortcut Customization (`L1` + `L6`)

- **Settings Persistence (`crates/engine-ui/src/settings.rs`)**:
  - Add `#[serde(default)] pub shortcut_overrides: BTreeMap<String, String>` (action/command ID → key chord string, e.g. `"painter.tool.brush" -> "B"`, `"painter.view.mirror" -> "Ctrl+M"`) to `AppSettings` and `UiState`.
  - Add normalized key-chord parser & formatter (`ShortcutChord`) in `engine-ui` with unit tests.
  - Register `settings.shortcuts.list`, `settings.shortcuts.set`, `settings.shortcuts.reset` commands.
  - Add `"Shortcuts"` tab (`ui.settings.tab.shortcuts`) to the Painter `Settings` dialog showing key customizable actions with editable chord fields + Reset support.
- **Runtime Dispatch (`crates/ui-iced-painter/src/shortcuts.rs`)**:
  - Check `UiState::shortcut_overrides` before built-in scheme dispatch so custom bindings work cleanly across all 3 `CanvasControlScheme` modes (`Krita`, `Photoshop`, `Hybrid`), with unit tests verifying override precedence and fallback.
- **DoD**: `cargo xtask ci` passes, atomic commit.

---

## Phase 4 — Live GUI & Vision QA, Archive & Push

- Build debug binaries sequentially (`cargo build -p photon-painter -p photon-painter-cli`).
- Run live GUI app with `--control-port` and capture 3 screenshots via `photon-painter-cli`:
  1. `01_alpha_inherit.png` — Group with 2 base shapes + `inherit_alpha` brush/fill layer clipped to both lower siblings, `α` badge active in Layers panel (Dark, En).
  2. `02_color_wheel_gamut.png` — Right sidebar Color panel showing HSV Color Wheel + active Gamut Mask + Recent Colors (Light, Vi).
  3. `03_shortcuts_settings.png` — Settings dialog on Shortcuts tab showing customizable keybindings (Dark, En + compact layout check).
- Delegate Vision QA to `flash` subagent; fix every issue until 100% PASS.
- Re-run `cargo xtask ci`, archive this plan to `docs/plans/archive/krita-advanced-workflow.md`, commit, and `git push origin main`.
