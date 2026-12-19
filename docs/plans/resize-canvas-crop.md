# Image Size, Canvas Size and Crop

Reference behaviour from photon-painter-legacy at 9b2d8ce. Keep iced/wgpu and the current command registry. Deliver each wave independently.

- [x] **Wave 1 — Correctness.** Match all nine anchors across engine, schema and shared 3×3 grid with localized tooltips. Reject invalid anchors, retain old journal aliases, and align both size dialogs with the 32,768 px engine limit. Verify expansion, clipping, odd deltas and undo.
- [ ] **Wave 2 — Shared dimensions.** Add headless width, height and ratio binding, locks, px/pt/in/cm/mm, DPI conversions and paper, standard and LoRA presets. Test rounding and invalid input.
- [ ] **Wave 3 — Canvas Size.** Extend the grid with background choices and picker, reset and live bounds overlay. Translate and clip selections consistently with masks, guides and channels. Verify the preview against commit.
- [ ] **Wave 4 — Image Size.** Add Exact and Pad & Fill, padding color, filter selection (nearest, bilinear, bicubic variants, Gaussian, Lanczos), reset and preview. Test transparent edges, selection resampling and layer fidelity.
- [ ] **Wave 5 — Crop interaction.** Move and resize using eight handles, cursor feedback, outside shade, thirds grid and X/Y/W/H controls. Add original ratio and retain 3:2. Test commit, cancel, rotation of view and all three input schemes.
- [ ] **Wave 6 — Preserve pixels.** Add optional non-destructive crop. Verify recovery after canvas expansion, masks, selections, supported project round trips and undo/redo.
- [ ] **Wave 7 — Rotated crop and integration.** Verify angle and sampling, large images, proxy previews, small-window layout and equivalent GUI, CLI and MCP output.

Each wave requires headless regression coverage, cargo xtask ci and an atomic commit. Check changed dialogs in English and Vietnamese, dark and light, normal and 640×420 including constrained and invalid states. Keep drag previews separate from full-resolution commits. Archive this plan after Wave 7.
