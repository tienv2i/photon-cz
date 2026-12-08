# Plan: Channels System Overhaul (`photon-cz`)

- **Status:** Completed (Archived)
- **Reference:** `photocraft` (`v0.23.1-nightly`, `bb1eebce58` — `channel_cmds.rs`, `channels_panel.rs`, `channel_view.rs`)
- **Rule:** Commit after each Phase passes `cargo xtask ci` (with `Based-on: photocraft v0.23.1-nightly (bb1eebce58)` trailer). Archive to `docs/plans/archive/` upon completion.

---

## Phase 1 — Separate Channel View from Export, Grayscale Solo & Channel Targeting (`L2`, `L6`)

- **Decouple View from Export (`crates/engine-painter/src/compose.rs`, `doc.rs`, `sidebar_ops.rs`)**:
  - Remove `doc.channel_mask.apply_to_rgba` from `flatten_document` / `flatten_document_region` / `sample_document_pixel` so PNG/JPEG/PSD exports and pixel sampling always use true document RGBA.
  - Replace `ChannelMask` view-only usage with `ChannelView` (visibility per color channel + `ChannelTarget`: `Composite`, `Color(usize)`, `Alpha(usize)`, `QuickMask`, `LayerMask`) and apply `ChannelView` strictly in UI display rendering (`gpu_cache.rs` / `flatten_display_rgba`)—including grayscale solo-channel preview when only 1 color channel is visible, and proper RGB display when Alpha is toggled.
- **Channel Targeting in Paint / Fill / Adjustments / Filters (`L2`)**:
  - Route `paint_handlers`, `retouch_handlers`, `gradient_handlers`, `filter_handlers`, `adjustments` through active `ChannelTarget` restriction (`r`/`g`/`b` mask bits when targeting single color channel; direct `QuickMask` or `LayerMask` grayscale editing when targeted).
  - Add `painter.channels.target` command (`composite`, `r`, `g`, `b`, `mask`, `quick_mask`, `alpha`, `extend: bool`).
- **DoD**: Headless tests (export untouched when channel hidden, single-channel grayscale preview, painting restricted to Red channel only) + `cargo xtask ci` green → **Commit Phase 1**.

## Phase 2 — Alpha Channels, Save/Load Selection & Rubylith Overlay (`L2`, `L5`, `L6`)

- **AlphaChannel Model & Commands (`crates/engine-painter/src/doc.rs`, `channel_cmds`, `psd.rs`)**:
  - Add `AlphaChannel` (`id`, `name`, `surface: LayerMask` / 8-bit sparse tiles, `color: Rgba8`, `opacity: f32`, `indicates: ChannelIndicates::{MaskedAreas, SelectedAreas}`, optional `spot: Option<(Rgba8, f32)>`) on `PainterDocument` + PSD extra-channel round-trip.
  - Add `painter.channels.new`, `painter.channels.duplicate`, `painter.channels.delete`, `painter.channels.rename`, `painter.channels.reorder`, `painter.channels.options` (`Channel Options…` dialog), `painter.select.save_to_channel`, `painter.select.load_from_channel` (`new`/`add`/`subtract`/`intersect`, plus `composite` luminosity).
- **Canvas Rubylith & Spot Ink Display (`L2`, `L6`)**:
  - Composite visible Alpha channel rubylith overlays (and Spot ink overprints) onto display canvas preview without mutating document layers.
- **DoD**: Headless tests (Alpha CRUD, save/load selection round-trip, `MaskedAreas`↔`SelectedAreas` invert, PSD alpha channel round-trip) + `cargo xtask ci` green → **Commit Phase 2**.

## Phase 3 — Channels Panel UI, Thumbnails, Footer Actions & Shortcuts (`L4`–`L6`)

- **Rich Channels Panel (`crates/ui-kit/src/studio.rs`, `ui-iced-kit/src/sidebar_panels.rs`, `sidebar_snapshot.rs`, `gpu_cache.rs`)**:
  - Show dynamic rows: `Composite` (`RGB`/`Gray`), per-mode color channels, active `{Layer} Mask` row (when layer has mask), `Alpha` / `Spot` channels, and `Quick Mask` row (when active).
  - Render live cached thumbnails per channel (`LayerThumbMap` / channel thumb cache), active targeted highlight, eye visibility toggle, double-click rename/options, and `Ctrl+Click` to load channel as selection.
  - Add 4 footer icon buttons (`Load Selection`, `Save Selection`, `New Channel`, `Delete Channel`) + menu parity (`Select -> Save/Load Selection…`) + EN/VI i18n.
- **Channel Shortcuts (`crates/ui-iced-painter/src/shortcuts.rs`)**:
  - `Ctrl+2` (Composite), `Ctrl+3/4/5` (R/G/B or Alpha channels), `Ctrl+\` (Layer Mask), `Ctrl+Alt+2` (Load Luminosity).
- **DoD**: `cargo xtask ci` green → **Commit Phase 3** → **Archive this plan to `docs/plans/archive/`**.
