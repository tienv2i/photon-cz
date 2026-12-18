# PhotoCraft Sync — Wave 7 (`v0.24.6`, `965b4970a0..d608aa84a2`)

Port selected bugfixes, retouch/transform polish, and painting features from `/home/huynhat/Projects/photocraft` (`d608aa84a2`) into `photon-painter`.

> Every wave commit must include `Based-on: photocraft v0.24.6 (d608aa84a2)` and pass `cargo fmt --all && cargo xtask ci`.
> If an upstream commit does not apply or is already covered by `photon-painter`'s architecture, skip it and document why.

## Wave 7A — Quick Bugfixes & Quality
- [x] `45825426c7` — Paste creating a new layer resets `edit_target` to `LayerEditTarget::Content` and resets `channel_target` away from `LayerMask` / `Alpha(_)`.
- [x] `2fad3eb478` — Area-average layer thumbnails (`#12055`) via bounded `4×4` premultiplied-alpha sampling in `sample_surface_thumb` and `sample_mask_thumb`.
- [x] `09f15eedf2` — PSD: write the Curves `Crv ` extra section (`#16448`) in `crates/engine-painter/src/psd.rs`.
- [x] *(skipped — N/A)* `e4c0a7bbcb` & `de2f429198` — Upstream commits were test-only for egui drag-and-drop; `ui-iced-kit::layers_panel` does not implement row drag-and-drop yet.
- [x] `155112f518` — Bound Refine Edge Brush tile lookups (`EdgeBrush::has_tile_in` in `selection_matting/edge_brush.rs`, eliminating bbox false positives on sparse strokes).
- [x] *(skipped — N/A)* `1a3b8b162a` — `photon-painter` does not have `global_light` / `useGlobalLight` or `Reset to Default` in `effects_handlers.rs`.
- **DoD**: Headless unit tests for each applicable fix; `cargo fmt --all && cargo xtask ci` passes; atomic commit.

## Wave 7B — Retouch, Transform & Canvas Polish
- [x] *(skipped — N/A)* `0aca7721c9` — Content-Aware Fill feathered/AA lasso edges: `photon-painter` only has Spot Healing `HealMode::ContentAware`, no standalone Content-Aware Fill command/dialog with lasso options.
- [x] *(skipped — already covered)* `73917cbce1` — Free Transform detach clips: `can_gpu_transform_preview` already returns `false` for clipped layers and clipping bases, falling back to full CPU `compose.rs`.
- [x] *(verified + regression test)* `ccf1017aea` — Outside stroke continuous across `256×256` tile borders: upstream fix was for `photocraft`'s WGSL shader; `compose.rs` already pads by `fx.max_pad()`. Added regression test across `x = 256`.
- [x] `94645b8904` — Painting tools: right-clicking outside the canvas (pasteboard) does not open the Brush Picker (keeps `Alt+Right-Drag` resize intact).
- **DoD**: Regression tests for each applicable fix; `cargo fmt --all && cargo xtask ci` passes; atomic commit.

## Wave 7C — New Painting Features
- [ ] `0c86957c1a` — **Outline Fill tool** (`#13506` / `#22322`): freehand lasso outline + fill/stroke in one step, options bar, `IconId`, EN/VI i18n, 3-mode `CanvasControlScheme` safety, CLI/MCP command.
- [ ] `0c645f42a2` — **Watercolour presets** (`#24841`): sparser dabs for fast painting.
- [ ] `4b81d1bc80` — **Copy SVG** in Layers row context menu (`painter.layer.copySvg` + clipboard + EN/VI i18n).
- [ ] `481369a5b5` *(optional)* — Properties: draw slow adjustment drag's canvas preview when pointer rests (`#6978`), only if a real gap exists.
- **DoD**: Unit tests (incl. EN/VI i18n parity & 3-mode shortcuts); `cargo fmt --all && cargo xtask ci` passes; archive this plan into `docs/plans/archive/`; atomic commit.
