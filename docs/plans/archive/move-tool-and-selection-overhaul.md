# Plan: Move Tool & Selection Overhaul (`photon-cz`)

- **Status:** Completed (Archived)
- **Reference:** `photocraft` (`v0.23.1-nightly`, `bb1eebce58` — `move_ui.rs`, `move_tool.rs`, `move_mods.rs`, `float_cmds.rs`, `selection.rs`, `pick_cmds.rs`, `options_bar/navigate.rs`)
- **Rule:** Commit after each Phase passes `cargo xtask ci` (with `Based-on: photocraft v0.23.1-nightly (bb1eebce58)` trailer). Archive to `docs/plans/archive/` upon completion.

---

## Phase 1 — Core Move Fixes, Mask/Group Support, Snap & Perf (`L2`, `L6`)

- **Fix Move input lifecycle & Undo hygiene (`crates/ui-iced-painter/src/input.rs`, `selection_handlers.rs`, `commands/layer.rs`)**:
  - Track `move_start_doc_pos` instead of per-event delta threshold (`> 0.05` dropping slow drags); only trigger `moveBegin` / `moveEnd` on `mouse::Button::Left` once pointer actually moves (`>= 1 px` or nonzero `(ix, iy)`), avoiding empty Undo entries on click.
  - Guard `on_stage_release` with `btn == mouse::Button::Left` for `moving_layer`.
  - Fix `handle_layer_move_cancel` to restore pre-drag `revision` and `dirty` state cleanly without leaving phantom dirty flag.
- **Move `LayerMask`, `Group`, and multi-target (`crates/engine-painter/src/selection_handlers.rs`, `doc.rs`)**:
  - Translate `layer.mask` alongside `layer.kind` when `mask.linked` is true (or mask alone when `doc.edit_target == LayerEditTarget::Mask`).
  - Recursively translate `LayerKind::Group` children (refusing if any descendant is locked).
- **Fix Guide Snapping math (`selection_handlers.rs`, `sidebar_ops.rs`)**:
  - Compute layer content/vector/text bounding box `[x0, y0, x1, y1]` and snap its left/center/right & top/middle/bottom edges against guides (instead of snapping `eff_dx`/`eff_dy` deltas directly).
- **Optimize Move hot path (`surface.rs`, `gpu_cache.rs`, `input.rs`)**:
  - Replace pixel-by-pixel `write_pixel` loop in `TiledSurface::translated` with 2×2 source-tile block blit (`O(tiles)` instead of `O(pixels)` `BTreeMap` lookups).
  - Track union dirty rect (`prev_bounds ∪ next_bounds`) and use `exec_stroke_move` fast-path during `moveStep` so menus/thumbs/histogram are not rebuilt every pointer event.
- **DoD**: Headless tests (`Group` + `LayerMask` + bbox guide snap + zero-delta click no-op Undo) + `cargo xtask ci` green → **Commit Phase 1**.

## Phase 2 — Selection Interaction & Floating Pixels (`L2`, `L6`)

- **Floating Selection (`CutParts` / `painter.select.float` / `painter.select.drop` in `L2`)**:
  - When `doc.selection.is_some()` on a single unlocked visible Raster layer (or targeted Layer Mask), `Move` cuts selected pixels into a floating piece (`CutParts`: `rest`, `piece`, shrunk `outline`, `offset`), leaves transparent hole (or background color on Background layer/mask), and composites live preview without baking into layer until `select.drop` (`Enter`, `Deselect`, tool switch, or next mutating command).
  - Support `copy: true` (`Alt+Drag` / `Alt+Arrow` duplicates selected pixels without cutting original).
- **Selection Outline Drag (`Marquee` / `Lasso` / `QuickSelect`)**:
  - Clicking & dragging inside active selection with selection tools translates the `SelectionMask` outline without touching layer pixels (matching PhotoCraft `selection.rs`).
- **`Ctrl/Cmd` Temporary Move & Keyboard Nudge (`shortcuts.rs`, `input.rs`)**:
  - `Ctrl/Cmd+Drag` from selection/other tools temporarily invokes Move on selected pixels/layers.
  - `Arrow` / `Shift+Arrow` (`1 px` / `10 px` screen-scaled) nudges selected pixels (floating) or active layer(s); `Alt+Arrow` duplicates first.
- **DoD**: Headless & UI tests for float/drop/copy/outline-drag/nudge + `cargo xtask ci` green → **Commit Phase 2**.

## Phase 3 — Move Options Bar, Auto-Select, Modifiers & Overlays (`L2`, `L4`–`L6`)

- **Move Options Bar (`L2` state, `L6` `options_snapshot.rs`, `i18n.rs`)**:
  - Add `Auto-Select` toggle + target selector (`Layer` / `Group`), `Show Transform Controls` toggle, and **Align / Distribute** strip (`Left/Center/Right`, `Top/Middle/Bottom`, `Distribute H/V`) relative to Selection or Canvas.
- **Auto-Select & Layer Marquee (`L2` hit-test + `L6` drag)**:
  - Implement `painter.layer.pickAt` (alpha hit-test through visible layers/groups) on press when `Auto-Select` is enabled (inverted by `Ctrl/Cmd`), plus Layer Marquee box selection when dragging from empty/locked spot.
- **Modifiers & Canvas Overlays (`L5`, `L6`)**:
  - `Shift+Drag` 8-way axis/45° constrain; `Alt+Drag` layer duplicate + move in 1 Undo step.
  - Render layer bounding box / transform handles (when `Show Transform Controls` is on), active snap guide lines, and cursor states (`Move` / `Copy` / `NotAllowed`).
- **DoD**: `cargo xtask ci` green → **Commit Phase 3** → **Archive this plan to `docs/plans/archive/`**.
