# Plan 7 — Krita Pro Painting & Studio Polish (`krita-pro-painting-and-polish`)

> **Goal**: Add Krita-style Non-Destructive Spatial Filter Layers, History/Document Snapshots, and complete Vietnamese i18n & layer-count polish (no animation timeline).

---

## Phase 1 — Non-Destructive Spatial Filter Layers (`Gaussian Blur`, `Sharpen`, `Pixelate`) (`L2` + `L6`)

- **Model (`crates/engine-painter/src/adjustment_layer.rs`)**:
  - Extend `AdjustmentData` with 3 non-destructive spatial filter variants:
    - `GaussianBlur { radius: f32 }`
    - `Sharpen { amount: f32, radius: f32 }`
    - `Pixelate { cell_size: u32 }`
  - Support creation/update in `default_for_kind`, `apply_params`, `kind_key`, `default_layer_name`, and `to_json_params`.
- **Compositor (`crates/engine-painter/src/compose.rs`)**:
  - Upgrade `composite_adjustment_region` to handle spatial filters with halo padding bounded to `ctx.region` (zero full-canvas scan, tile-safe, respects `opacity`, `blend`, `LayerMask`, `clip_to_below`, `inherit_alpha`).
  - Keep `sample_layer_pixel` safe (returns backdrop pixel for spatial filters) and add unit tests verifying Gaussian Blur softens sharp edges non-destructively, Pixelate quantizes blocks cleanly, and hiding the filter layer restores original pixels untouched.
- **Commands, Properties & i18n (`L2` + `L6`)**:
  - Update `painter.layer.addAdjustment` schema enum with `gaussian_blur`, `sharpen`, `pixelate`.
  - Expose live sliders (`Radius`, `Amount`, `Cell Size`) in the Properties panel (`sidebar_snapshot.rs`) + `En`/`Vi` i18n keys.
- **DoD**: `cargo xtask ci` passes, atomic commit.

---

## Phase 2 — Document Snapshots in History Panel (`L2` + `L4` + `L5` + `L6`)

- **Model & Commands (`crates/engine-painter/src/doc.rs`, `handlers.rs`, `commands/doc.rs`)**:
  - Add `pub struct DocumentSnapshot { pub id: u64, pub name: String, pub layer_count: usize, pub layers: Vec<LayerNode>, pub background_rgba: [u8; 4], pub size: PixelSize }` stored in `#[serde(skip)] pub snapshots: Vec<DocumentSnapshot>` on `PainterDocument`.
  - Register `painter.snapshot.create` (`name?: String`), `painter.snapshot.restore` (`id: u64`, undoable), `painter.snapshot.delete` (`id: u64`), and `painter.snapshot.list`.
  - Headless unit tests: create snapshot, paint changes, restore snapshot (verifies layers restored), undo restore (verifies changes return), delete snapshot.
- **History Panel UI (`L4` `ui-kit` + `L5` `ui-iced-kit` + `L6` `ui-iced-painter`)**:
  - Extend `HistoryPanelSpec` with `snapshots: Vec<SnapshotEntrySpec>`, `snapshots_title`, `create_snapshot_tooltip`, `delete_snapshot_tooltip`.
  - Render compact **Snapshots** section at the top of `history_panel_body` (`sidebar_panels.rs`) with `+` create button, click-to-restore rows, and `×` delete buttons (`Ghost` icon buttons, `En`/`Vi` i18n).
- **DoD**: `cargo xtask ci` passes, atomic commit.

---

## Phase 3 — 100% Vietnamese i18n Polish & Accurate Status Bar Layer Count (`L2` + `L5` + `L6`)

- Replace mixed `"Đường Path"` → `"Đường dẫn"` in `crates/engine-painter/src/i18n.rs`.
- Add `BlendMode::i18n_key()` and full `En`/`Vi` translations for all blend modes shown in Layers Panel & blend dropdown (`sidebar_snapshot.rs`, `i18n.rs`), ensuring blend mode selection maps cleanly by index back to `BlendMode::all()`.
- Add `PainterDocument::total_layer_count()` (recursively counting layers inside groups) and use it in the Status Bar (`snapshot.rs`) so grouped layers are counted accurately.
- **DoD**: `cargo xtask ci` passes, atomic commit.

---

## Phase 4 — Live GUI & Vision QA, Archive & Push

- Build binaries sequentially (`cargo build -p photon-painter -p photon-painter-cli`).
- Capture 3 live GUI screenshots via `photon-painter-cli`:
  1. `01_filter_layer_blur.png` — Non-destructive Gaussian Blur Filter Layer blurring a crisp painted shape + Properties panel slider (Dark, En).
  2. `02_snapshots_docker.png` — History panel showing Document Snapshots (`Phác thảo`, `Lên màu`), Vietnamese Paths tab (`Đường dẫn`), Vietnamese blend modes (`Thường`, `Xuyên suốt`), and accurate total layer count in status bar (Light, Vi).
  3. `03_filter_pixelate_alpha.png` — Non-destructive Pixelate Filter Layer with Krita Alpha Inheritance (`α`) inside a group (Dark, En).
- Delegate Vision QA to `flash` subagent; fix every defect until 100% PASS.
- Re-run `cargo xtask ci`, archive this plan to `docs/plans/archive/krita-pro-painting-and-polish.md`, commit, and `git push origin main`.
