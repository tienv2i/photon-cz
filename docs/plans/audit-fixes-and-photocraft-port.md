# Audit Bug Fixes & PhotoCraft `v0.24.6` Port Plan

## Goal
Resolve verified logic bugs & wiring gaps found across `photon-cz`, then port high-ROI fixes and core Adjustments/Filters from `../photocraft` (`v0.24.6`, `965b4970a0`).

---

## Wave 1: Critical & Medium Logic Bug Fixes (`photon-cz`)
**Scope**:
1. **Tone GPU preview panic & mirror**: Fix 3-byte into 4-byte `copy_from_slice` panic in `tone_preview::render_clipping_overlay` + mirror-H UV support; add unit test.
2. **Viewer `ui-egui` double-trash**: Remove duplicate `egui::Key::Delete` dispatch in `handle_messages` (already handled by `handle_shortcuts`).
3. **Brightness/Contrast GPU proxy preview**: Skip CPU debounce flush when GPU LUT proxy handles `painter.adjust.bc`; clear/sync `tone_proxy` on `live_preview` toggle OFF and `Reset`.
4. **Remove Background Live Preview toggle**: Only drop `active_remove_bg` in `handle_cancel` when the dialog is actually closing (not on `live_preview: false`).
5. **Crop / Image Size / Canvas Size completeness**: Translate/clip/resize `layer.mask`, `doc.alpha_channels`, `doc.guides`, use `self.dpi` for text layers, and scale parametric vector shapes + stroke width.
6. **`Merge Visible` transparency**: Composite with `flatten_slice(doc.size, &doc.layers)` instead of `flatten_document(doc)` so opaque document background isn't baked in.
7. **Medium engine/UI fixes**:
   - Free Transform commit re-renders when interactive drag downgraded `Bicubic` → `Bilinear`.
   - `convert_document_to_color_mode` also converts `doc.background_rgba` and `layer.effects` colors.
   - `handle_retouch_move` updates `active.dirty |= !dirty.is_empty()`.
   - `handle_filter_apply_commit` honors `args["layer_id"]`.
   - `CanvasControlScheme::Hybrid` supports `Ctrl+Scroll` vertical pan & `Shift+Scroll` horizontal pan.
   - `F5` toggles `"brush_settings"` matching `Window > Brush Settings`.
   - `painter.layer_style` / `painter.about` confirm button IDs + `Enter` key in `handle_modal_shortcut`.
   - `handle_mask_apply` supports `GradientFill` & `SolidFill`.
   - Remove hardcoded English strings in `ui-iced-painter` (`i18n` parity).

**DoD**: Regression unit tests for each critical/medium fix; `cargo xtask ci` green; atomic commit.

---

## Wave 2: PhotoCraft `v0.24.6` Sync + Core Adjustments Pack (GPU Proxy Preview)
**Scope** (`Based-on: photocraft v0.24.6 (965b4970a0)`):
1. **PhotoCraft `v0.24.6` Bugfix Sync**:
   - Soft-edge selection blending in Spot Healing (`#8975`).
   - `.ora` lossy export preserves dirty flag when non-ORA layers/effects are flattened (`#24675`).
   - Gradient editor preserves opaque default after stop deletion (`#20678`).
2. **Core Adjustments Pack (Destructive + Non-Destructive `AdjustmentData` + Zero-Mutation GPU LUT Proxy Preview + En/Vi i18n + Menus + CLI/MCP)**:
   - `Exposure` (Exposure, Offset, Gamma Correction)
   - `Color Balance` (Shadows / Midtones / Highlights Cyan-Red, Magenta-Green, Yellow-Blue + Preserve Luminosity)
   - `Posterize` (Levels `2..=255`)
   - `Threshold` (Level `1..=255`)
   - Promote `Vibrance` to non-destructive `AdjustmentData::Vibrance` layer as well.

**DoD**: Headless engine tests + LUT equivalence tests + i18n En/Vi coverage tests; `cargo xtask ci` green; atomic commit with `Based-on: photocraft v0.24.6 (965b4970a0)`.

---

## Wave 3 (Follow-up): Core Filter Pack & Layer Styles
- Filters: `Unsharp Mask`, `High Pass`, `Motion Blur`, `Radial Blur`, `Box Blur`, `Surface Blur`, `Add Noise`, `Median`, `Offset`, `Minimum`/`Maximum`, `Last Filter` (`Ctrl+F`).
- Layer Styles: `Fill Opacity`, `Blend If`, `Inner Shadow`, `Inner Glow`, `Gradient Overlay`, `Bevel & Emboss`.
- File I/O: PSD read/write & SVG import/export.
