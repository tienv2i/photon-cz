# Plan: Brush Engine & Toolbar Redesign (`photon-cz`)

- **Status:** Completed (Wave 1–4 committed and verified via `cargo xtask ci`)
- **Reference:** `photon-painter` (Pattern A/C/D, Scrubber, 1px hairline, icon-first) + `photocraft` (`v0.23.1-nightly`, `bb1eebce58` — 5% hard-round spacing, Blend Modes, Right-click Brush Picker, horizontal-scroll Options Bar, ToolRail flyouts)
- **Rule:** Commit after each Wave passes `cargo xtask ci`. Archive to `docs/plans/archive/` upon completion.

---

## Root Causes Audited

1. **CRITICAL (`crates/engine-painter/src/paint.rs:400-411, 550-603`)**: `composite_single_tile` initializes `tile_buf` from `pre_tile`, loops only over `step_dirty`, then overwrites the whole `256×256` tile — wiping earlier dabs of the active stroke in the same tile on every `stroke.move`.
2. **Perf (`paint.rs:266-282`, `input.rs:359-366`, `gpu_cache.rs:86-165`)**: Per-pixel `BTreeMap::entry` lookup inside `CoverageBuffer::accumulate_stamp`; no pointer coalescing; `refresh_snapshot()` rebuilds 10 menus, all layer thumbnails, and full Histogram flatten on every mouse move.
3. **Options Bar overflow (`options_snapshot.rs:190-279`, `ui-iced-kit/src/studio.rs:620-654`)**: 8 wide sliders + Symmetry + Zoom + Export packed into non-scrollable `32px` row (~1850px min width); missing `Wrapping::None`; `Slider` ignores `enabled: false`.
4. **Mask strokes bypass `ActiveStrokeSession`** (`quick_mask.rs`, `mask.rs`): Direct per-dab alpha stacking, no stabilizer/symmetry/ellipse, linear hardness falloff.
5. **Brush math & preset gaps**: `hardness == 0.99` discontinuity, `25%` default spacing (scalloped edges), constant PRNG seed across strokes, `BlendMode::Normal` hardcoded, presets omit dynamics/tip-shape/smoothing, size range mismatch (`1..200` UI vs `1..500` Krita vs `1..1000` engine).
6. **Cursor & input bugs**: `draw_brush_cursor` ignores `stage.mirror_h`, uses dotted square quads, missing on retouch tools, visible during pan/zoom; `on_stage_release` ignores mouse button identity.
7. **ToolRail & Panel gaps**: `ToolSlotSpec.group_items` flyouts are dead code; FG/BG swatches trigger `SwapColors`; hardcoded English tooltips; Brushes panel lacks search/edit/dynamics/real tip preview; missing menu parity for brush actions.

---

## Wave 1 — Brush Engine Correctness, Performance & Math (`L2`, `L5`, `L6`)

- **Fix tile wipe bug (`crates/engine-painter/src/paint.rs`)**:
  - Initialize `tile_buf` from `target.tile(tx, ty)` (fallback `pre_tile` / zeroed), reading base pixels from `pre_tile` inside `ix0..ix1, iy0..iy1`.
  - Add multi-step `push_points` regression test within a single `256×256` tile.
- **Optimize paint hot path**:
  - Hoist `CoverageBuffer` tile lookup outside inner pixel loop (`64×64` tile chunks).
  - In `ui-iced-painter`: coalesce `CursorMoved` points; skip menu/layer-thumb/histogram rebuild during active stroke (dirty-tile GPU update only).
- **Upgrade brush math & model (`L2`)**:
  - Continuous `radial_profile` AA across `0..1` hardness and low-roundness ellipses.
  - Default hard-round spacing `0.05` (`5%`); auto-advancing PRNG seed per stroke (explicit `seed` param still deterministic).
  - Route Quick Mask & Layer Mask strokes through `ActiveStrokeSession`.
  - Add `BrushBlendMode` (`Normal`, `Multiply`, `Screen`, `Overlay`, `Darken`, `Lighten`, `SoftLight`, `Behind`, `Clear`) and `BrushTipShape` (`Round`, `Square`, `SoftStar`, `Chalk`).
  - Expand `BrushPreset` to store full brush spec (`tip_shape`, `blend_mode`, `angle_deg`, `roundness`, `smoothing`, `catch_up`, `scatter`, `*_jitter`) + optional size-lock on preset switch.
  - Fix `on_stage_release` button matching; fix `draw_brush_cursor` (`mirror_h`, retouch tools, hide on pan/zoom, smooth stroke ring).
- **DoD**: Headless tests + `cargo xtask ci` green → **Commit Wave 1**.

## Wave 2 — Options Toolbar, Chrome De-cluttering & Button/Menu Standardization (`L4`, `L5`, `L6`)

- **Button & Disabled State Standardization (`crates/ui-kit/src/button.rs`, `crates/ui-iced-kit/src/theme.rs`)**:
  - Make `ButtonInteractState::Disabled` respect `ButtonVariant`: `Ghost` disabled = `0` background + `0` border + muted icon/text (never draw grey bordered box); `Secondary`/`Primary` disabled = dimmed fill/border/text.
  - Stop forcing `active: true` on toolbar/tab controls into bright solid `Primary` blue; use subtle `surface_selected` for toggled/active chrome controls, and remove blue hover border on `Ghost`/toolbar buttons.
- **MenuBar & Dropdown Standardization (`crates/ui-iced-kit/src/studio.rs`, `theme.rs`)**:
  - Top MenuBar labels use `tokens.text` (not muted grey); remove duplicated app/document title tail on right of MenuBar (already shown in OS Title Bar & Document Tab Bar).
  - Vertically center `menu_action_row` & `menu_submenu_row` (`row!.height(Length::Fill)`).
  - Replace raw Unicode `"●"`/`"○"` with fixed leading gutter + `IconId::Check` (shown only when checked); use subtle `surface_hover` for menu item hover so labels, check icons, and shortcuts keep high contrast in all themes.
  - Use dedicated popup surface style (not input box `panel_style`) for dropdown menus.
- **Shared `L4`/`L5` controls (`crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/studio.rs`, `layers_panel.rs`)**:
  - Add `CompactScrubber` (`24 px` height, `82–96 px` width, horizontal drag + click-to-type + subtle progress track, respects `enabled: false`).
  - Add `OptionControlSpec::{Dropdown, IconAction, BrushPresetTrigger}` with mandatory tooltips and `Wrapping::None`.
  - Wrap `themed_options_bar` in horizontal `scrollable` (zero overflow at `960 px`–`4K`).
  - Switch Options Bar icon/action buttons and Layers Panel lock/footer icon buttons to `Ghost`-first (`0` idle fill/border) to eliminate visual box clutter without removing any tool/action.
- **Refactor Brush Options Bar (Pattern A + Progressive Disclosure)**:
  - Keep high-frequency controls directly on 1 row: `[Icon + Brush] | [Preset Picker ▾] [Brush Settings] | [Mode ▾] | [Size] [Hardness] [Opacity] [Flow] [Smoothing] | [Symmetry ▾] [Reset Axis]` (~650–700 px).
  - Move lower-frequency controls (`Angle`, `Roundness`, `Scatter`, `Spacing`, `Jitter`, `Tip Shape`) into Brush Picker Popover & Brush Settings (`F5`).
  - Remove duplicated `Zoom -/Fit/100%/+` and `Export` from non-Zoom toolbars (Zoom is in Tab Bar, Status Bar, Zoom tool, Menu/Wheel; Export is in `File -> Export`).
  - Unify `Size (1..=1000 px)` and `Opacity (0..=100%)` across Engine, UI, and shortcuts.
- **DoD**: `cargo xtask ci` green + live CLI screenshot audit → **Commit Wave 2**.

## Wave 3 — Brush Picker Popover, Brush Settings & Shortcuts (`L4`–`L6`)

- **Shared Brush Preset Picker Popover** (same model for Options Bar trigger + Canvas right-click when painting tool active):
  - Quick `Size` + `Hardness` + `Angle/Roundness` controls, search filter, `Built-in` (`Lock` icon, read-only) vs `Custom` groups with vector tip previews.
- **Brushes Panel & Brush Settings (`F5`)**:
  - Expose all unwired engine params (`spacing`, `catch_up`, `size/opacity/angle jitter`, `scatter`, `tip_shape`, `blend_mode`) + live stroke preview + preset CRUD (`Save As`, `Duplicate`, `Rename`, `Delete`).
- **Painting Shortcuts & Menu Parity**:
  - `Shift+Click` straight line from last stroke endpoint.
  - Proportional `[` / `]` (`±10%`, min `1px`), `Shift+[` / `Shift+]` hardness (`±10%`), number keys `1`–`0` opacity (non-Krita mode).
  - 100% Top Menu Bar parity + EN/VI i18n.
- **DoD**: `cargo xtask ci` green → **Commit Wave 3**.

## Wave 3.5 — i18n Audit Fix & `photon-painter` Brush Toolbar/Dynamics Parity (`L2`, `L4`–`L6`)

- **Fix all i18n bugs**: add missing `painter.symmetry.radial`, localize all `BrushBlendMode` & `BrushTipShape` dropdown options + Zoom `Fit` + Reset Center tooltip; support `Length::Fill` in `CompactScrubber` and widen toolbar scrubbers so `Vi` labels never clip; add unit test verifying all `tr(...)` keys resolve in `En` + `Vi`.
- **Toolbar & Preset parity**: add `Eraser Mode (E)` toggle and `Radial Segments N (2..16)` scrubber on Brush Options Bar; add `painter.brushes.duplicate` command + UI button.
- **Engine Dynamics parity**: add `follow_direction`, `roundness_jitter`, `scatter_count` (`1..16`), `hue_jitter`, `fg_bg_jitter` to `BrushParams`, `PainterState`, `BrushPreset`, `ActiveStrokeSession`, and Brushes panel.
- **DoD**: `cargo xtask ci` green + live CLI screenshots verified in both `En` and `Vi` → **Commit Wave 3.5**.

## Wave 4 — ToolRail Flyouts, Swatches & i18n Cleanup (`L4`–`L6`)

- Activate `ToolSlotSpec.group_items` flyouts (corner triangle indicator + right-click/long-press flyout popover for Marquee, Lasso, Blur/Sharpen/Smudge, Dodge/Burn/Sponge, Brush/Eraser).
- Clicking FG/BG swatch opens/focuses Color Picker (instead of `SwapColors`).
- Separate `PathSelect` icon from `Move`; fix `Gradient` shortcut display (`G` vs `Shift+G`); localize all remaining hardcoded English tooltips in `ToolRail` & `BrushesPanel`.
- **DoD**: `cargo xtask ci` green → **Commit Wave 4** → **Archive this plan to `docs/plans/archive/`**.
