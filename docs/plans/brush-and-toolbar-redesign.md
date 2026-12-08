# Plan: Brush Engine & Toolbar Redesign (`photon-cz`)

- **Status:** Active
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

## Wave 2 — Options Toolbar Redesign (`L4`, `L5`, `L6`)

- **Shared `L4`/`L5` controls (`crates/ui-kit/src/studio.rs`, `crates/ui-iced-kit/src/studio.rs`)**:
  - Add `CompactScrubber` (`24px` height, `82–96px` width, horizontal drag + click-to-type + subtle progress track, respects `enabled: false`).
  - Add `OptionControlSpec::{Dropdown, IconAction, BrushPresetTrigger}` with mandatory tooltips and `Wrapping::None`.
  - Wrap `themed_options_bar` in horizontal `scrollable` (zero overflow at `960px`–`4K`).
- **Refactor Brush Options Bar (Pattern A)**:
  - `[Icon + Brush] | [Preset Picker ▾] [Brush Settings] | [Mode ▾] | [Size] [Hardness] [Opacity] [Flow] [Smoothing] | [Symmetry ▾] [Reset Axis]`
  - Remove permanently pinned `Zoom -/Fit/100%/+` and `Export` from all tool option bars (Zoom belongs to Zoom/Hand tool + Menu/Status bar; Export is in `File -> Export`).
  - Unify `Size (1..=1000 px)` and `Opacity (0..=100%)` across Engine, UI, and shortcuts.
- **DoD**: `cargo xtask ci` green → **Commit Wave 2**.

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

## Wave 4 — ToolRail Flyouts, Swatches & i18n Cleanup (`L4`–`L6`)

- Activate `ToolSlotSpec.group_items` flyouts (corner triangle indicator + right-click/long-press flyout popover for Marquee, Lasso, Blur/Sharpen/Smudge, Dodge/Burn/Sponge, Brush/Eraser).
- Clicking FG/BG swatch opens/focuses Color Picker (instead of `SwapColors`).
- Separate `PathSelect` icon from `Move`; fix `Gradient` shortcut display (`G` vs `Shift+G`); localize all remaining hardcoded English tooltips in `ToolRail` & `BrushesPanel`.
- **DoD**: `cargo xtask ci` green → **Commit Wave 4** → **Archive this plan to `docs/plans/archive/`**.
