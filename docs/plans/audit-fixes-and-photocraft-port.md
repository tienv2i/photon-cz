# Master Plan: Audit Fixes, Vector Path Overhaul & PhotoCraft `v0.24.6` Port

- **Baseline**: `photon-cz` (`main`) + reference `../photocraft` `v0.24.6` (`965b4970a0`).
- **CI Gate**: Every Wave MUST pass `cargo xtask ci` (`fmt`, `layers`, `clippy -D warnings`, `test --workspace`) and commit atomically (with `Based-on: photocraft v0.24.6 (965b4970a0)` trailer when porting/referencing PhotoCraft).

---

## Completed Waves

### Wave 1 — Audit Logic Bugs, GPU Preview Leaks & i18n Parity (`DONE` — `2153064`)
- Fixed Levels Alt-drag Clipping Overlay 3-byte→4-byte slice panic & `view_mirror_h` support.
- Fixed `ui-egui` Viewer double-trash on `Delete` key.
- Fixed Brightness/Contrast GPU LUT proxy scheduling redundant CPU debounce & leaking overlay on Live Preview OFF / Reset.
- Fixed Remove Background Live Preview OFF permanently destroying active session.
- Fixed Crop / Image Size / Canvas Size preserving `layer.mask`, `alpha_channels`, `guides`, document `dpi`, and vector `live_shape` / stroke scaling.
- Fixed `Merge Visible` transparency (stopped baking opaque `doc.background_rgba`).
- Fixed Free Transform `Bicubic` commit after interactive drag, Color Mode conversion of background & effects, `handle_retouch_move` dirty flag, `handle_filter_apply_commit` `layer_id` targeting, `Hybrid` vertical scroll pan, `F5` → `brush_settings`, `Enter` modal confirm, `handle_mask_apply` for Fill layers, deferred float materialization, and `L6` hardcoded English strings.

### Wave 2 — PhotoCraft Core Adjustments Pack + GPU Proxy Preview (`DONE` — `87b00a5`)
- Ported exact PhotoCraft math (`Based-on: photocraft v0.24.6 (965b4970a0)`) for **Exposure** (2.2 power + dark toe), **Color Balance** (`BalanceCurve` with Hermite knee + Preserve Luminosity, `Ctrl+B`), **Posterize**, and **Threshold** (`30R + 59G + 11B`).
- Added non-destructive `AdjustmentData` variants (`Exposure`, `ColorBalance`, `Posterize`, `Threshold`, `Vibrance`), PSD tagged-block round-trip (`expA`, `blnc`, `post`, `thrs`, `vibA`), zero-mutation GPU proxy preview, menus, sidebar properties, and En/Vi i18n.

### Wave 3 — Vector `Path` Overhaul: True Geometric Boolean, Curve-Safe `Inset`/`Outset` & `Blend Paths` (`DONE`)
- Implemented exact 2D planar-arrangement geometric Boolean clipping (`vector_boolean.rs`) for `Union`, `Subtract`, `Intersect`, and `Exclude`, removing internal stroke seams and preserving Fill, Stroke, Direct Select, Offset, Simplify, and SVG parity.
- Fixed recursive layer-tree targeting and removal inside `LayerKind::Group` for Boolean, Combine Layers, and Break Apart, plus accurate `MenuEnableFlags` (`can_boolean_vector`, `can_combine_vector`, `can_break_apart_vector`).
- Fixed `handle_path_offset` to flatten Bézier curves before offsetting and clean inward self-intersections, added `painter.dialog.path.offset`, and grouped `Outset (+4 px)` / `Inset (-4 px)` / `Offset / Inset Path…` into a compact `Offset / Inset` submenu.
- Added `Blend Paths` (`vector_blend.rs`: `painter.path.blend` + `painter.dialog.path.blend`) with uniform arc-length resampling, closed-loop alignment, and Fill/Stroke color & width interpolation into an editable `LayerKind::Group`.

---

## Upcoming Waves

### Wave 4 — PhotoCraft `v0.24.6..965b4970a0` Bugfix Sync
**Scope** (`Based-on: photocraft v0.24.6 (965b4970a0)`):
1. **Spot Healing soft-edge selection blending** (`#8975`): Blend healed pixels by selection coverage at feathered edges instead of binary cutoff.
2. **Marquee Copy/Paste padding** (`#12522`, `#24334`): Preserve transparent padding on rectangular marquee Copy and keep painted pixels visible when pasting onto smaller canvases.
3. **OpenRaster (`.ora`) lossy-save dirty flag** (`#24675`): Keep document marked unsaved when non-ORA features (effects/adjustments/vectors) are flattened on export.
4. **Type Free Transform crisp preview** (`#5901`): Render upscaled Type layers sharply during live Free Transform preview.
5. **Layers Panel & Gradient Editor parity** (`#19637`, `#24209`, `#20678`): Prevent long layer names from collapsing rows, match disabled state in Layers context menu, and preserve opaque default stop after gradient stop deletion.

**DoD**: Regression tests per fix; `cargo xtask ci` green; atomic commit with PhotoCraft trailer.

---

### Wave 5 — Core Filter Pack (from `../photocraft`)
**Scope** (`Based-on: photocraft v0.24.6 (965b4970a0)`):
1. **Blur**: `Box Blur` (integer radius), `Motion Blur` (angle + distance), `Radial Blur` (spin/zoom), `Surface Blur` (edge-preserving).
2. **Sharpen / Detail**: `Unsharp Mask` (Amount / Radius / Threshold), `High Pass`.
3. **Noise & Morphology**: `Add Noise` (Uniform/Gaussian + Monochromatic), `Median`, `Minimum` / `Maximum` (`r + 0.5` disc).
4. **Other & Workflow**: `Offset` (wrap-around seamless tiling), `Last Filter` repeat (`Ctrl+F`).
5. **Performance**: Viewport-clipped / proxy LOD live preview for all heavy $O(W \times H)$ filters; full-res on `OK`.

**DoD**: Headless filter accuracy tests + proxy preview tests + En/Vi i18n + `Filter` menu wiring; `cargo xtask ci` green; atomic commit.

---

### Wave 6 — Layer Styles, Blending Options & Remaining Adjustments
**Scope** (`Based-on: photocraft v0.24.6 (965b4970a0)`):
1. **Layer Styles & Live Preview**:
   - Wire `painter.effects.preview` / `cancel` Live Preview for `painter.layer_style` dialog (completing unfinished wiring from audit).
   - Add **Fill Opacity** (`fill_opacity` independent of `opacity`) & **Blend If** (`This Layer` / `Underlying Layer` split ramps + R/G/B channel exclusions).
   - Add remaining Layer Effects: `Inner Shadow`, `Inner Glow`, `Gradient Overlay`, `Bevel & Emboss`.
2. **Remaining Tier 1 Adjustments**: `Black & White` (6-color weights + Tint), `Photo Filter`, `Gradient Map`, `Channel Mixer`, `Shadows/Highlights` (with zero-mutation GPU proxy preview + PSD blocks).

**DoD**: Compositor & PSD round-trip tests + En/Vi i18n + UI verification; `cargo xtask ci` green; atomic commit.
