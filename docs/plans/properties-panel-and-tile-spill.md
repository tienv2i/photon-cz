# Plan: Complete Properties Panel & Wire `TileSpillStore` into Undo History

## Phase 1 — Complete Properties Panel for All Adjustment Layers

- [x] **Preset support in `AdjustmentData::patch_from_json`** (`crates/engine-painter/src/adjustment_layer.rs`):
  - Support `preset` on `PhotoFilter` (`warming_85`, `cooling_80`, `sepia`, `underwater`, `red`, `emerald`) and `GradientMap` (`bw`, `sepia`, `sunset`, `ocean`, `violet`) so users can switch filter/gradient colors directly from the Properties panel.
- [x] **Expose all missing controls in Properties panel** (`crates/ui-iced-painter/src/sidebar_snapshot.rs`, `crates/engine-painter/src/i18n.rs`):
  - `ColorBalance`: Shadows R/G/B, Midtones R/G/B, Highlights R/G/B, Preserve Luminosity.
  - `BlackAndWhite`: Reds, Yellows, Greens, Cyans, Blues, Magentas, Tint toggle.
  - `PhotoFilter`: Preset dropdown, Density, Preserve Luminosity toggle.
  - `ChannelMixer`: Red→R, Green→R, Blue→R, Green→G, Blue→B, Monochrome toggle.
  - `GradientMap`: Preset dropdown, Reverse toggle.
  - Full `En` + `Vi` i18n parity for all new labels.

**DoD**: Unit tests verifying all 5 adjustment layer parameter updates + En/Vi i18n parity + `cargo xtask ci` passes + atomic commit.

---

## Phase 2 — Wire `TileSpillStore` into Undo/Redo History

- [ ] **Domain-free aux-slot snapshot adapter in `L0`** (`crates/engine-core/src/registry.rs`, `session.rs`):
  - Add `SlotInit::undoable_with_aux<T, Aux, Snap>(capture, restore)` so an undoable slot (`T`) can compress/spill and restore its snapshots using a sibling slot (`Aux`) without leaking domain types into `L0`.
- [ ] **Deduplicated compressed/spilled `PainterDocumentSlot` history** (`crates/engine-painter/src/spill.rs`, `doc.rs`, `lib.rs`):
  - Add `store_arc(&mut self, tile: &Arc<Vec<u8>>) -> io::Result<SpillTileId>` to `TileSpillStore` using `Weak<Vec<u8>>` pointer deduplication so unchanged COW tiles hit O(1) without re-compressing.
  - Implement `capture_history_spilled(&PainterDocumentSlot, &mut TileSpillStore) -> SpilledDocumentSlot` and `restore_history_spilled(&mut PainterDocumentSlot, &SpilledDocumentSlot, &TileSpillStore)` to compress & spill inactive raster/mask tiles into `TileSpillStore` and restore them losslessly on Undo/Redo.
  - Register `PainterDocumentSlot` with `SlotInit::undoable_with_aux` in `engine-painter::register`.

**DoD**: Unit tests proving history tiles compress & spill to disk under tight RAM budget and Undo/Redo restores pixels bit-for-bit losslessly + `cargo xtask ci` passes + atomic commit + archive plan.
