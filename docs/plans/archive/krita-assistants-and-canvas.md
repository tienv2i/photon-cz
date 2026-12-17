# Plan 4: Krita Assistants & Canvas Tools

> Bring Krita's signature canvas-level drawing aids to `photon-painter`: geometric **Drawing Assistants** with stroke snapping, seamless **Wrap-Around Mode (`W`)** for tileable textures/patterns, and on-canvas **Reference Images** (excluded from flatten/export).

---

## Phase 1: Drawing Assistants (`L2` + `L5` + `L6`)
- **Model (`crates/engine-painter/src/assistants.rs` + `doc.rs`)**:
  - `AssistantKind`:
    - `Ruler { x0, y0, x1, y1 }` (2-point straight line segment/line)
    - `Parallel { x0, y0, x1, y1 }` (parallel ruler locked to stroke start offset along direction `(x1-x0, y1-y0)`)
    - `Ellipse { cx, cy, rx, ry, rotation_deg }` (ellipse guide)
    - `VanishingPoint { x, y }` (1-point perspective ray from vanishing point through stroke start point)
  - `DrawingAssistant { id, kind, visible }` stored per `PainterDocument` (`assistants`, `assistants_visible`, `assistants_snap`), auto-persisted in `.pcz`.
- **Commands (`crates/engine-painter/src/commands/doc.rs` + `handlers.rs`)**:
  - `painter.assistant.add` (add ruler/parallel/ellipse/vanishing_point)
  - `painter.assistant.remove` (by `id`)
  - `painter.assistant.clear`
  - `painter.assistant.setOptions` (`visible`, `snap`, `toggle_visible`, `toggle_snap`)
- **Stroke Snapping (`crates/engine-painter/src/paint.rs` + `paint_handlers.rs`)**:
  - When `doc.assistants_snap` is enabled and visible assistants exist, `ActiveStrokeSession` snaps incoming stroke points onto the nearest assistant guide (locking to the chosen assistant & anchor offset at stroke start for predictable Krita feel).
- **UI & Overlays (`L5` `ui-iced-kit/src/image_stage.rs` + `L6` `ui-iced-painter`)**:
  - Render crisp guide overlays on `ImageStage` (`StageOverlay.assistants`).
  - View menu submenu / items (`Show Assistants`, `Snap to Assistants`, `Add Ruler / Parallel / Ellipse / Vanishing Point`, `Clear Assistants`) + Brush toolbar snap toggle + 100% `En`/`Vi` i18n parity.
- **DoD**: Headless unit tests for all 4 assistant projections, stroke snapping, `.pcz` round-trip, and `cargo xtask ci` green.

---

## Phase 2: Wrap-Around Mode (`W`) (`L2` + `L5` + `L6`)
- **Model & Command (`doc.rs`, `handlers.rs`, `commands/doc.rs`)**:
  - `wrap_around: bool` on `PainterDocument` (default `false`, persisted in `.pcz`).
  - `painter.view.toggleWrapAround` (`enabled?: bool`).
- **3-Mode Shortcut (`L1` `engine-ui` + `L6` `shortcuts.rs`)**:
  - `W` toggles Wrap-Around Mode in `Krita` mode; `Shift+W` in `Photoshop`/`Hybrid` (preserving `W` = Magic Wand in Photoshop/Hybrid). Explicit pure predicate on `CanvasControlScheme` with unit tests across all 3 schemes.
  - View menu check item (`Wrap-Around Mode`) + `En`/`Vi` i18n.
- **Seamless Brush Dab Wrapping (`paint.rs`)**:
  - When `wrap_around == true`, `ActiveStrokeSession` wraps brush & smudge dabs modulo `(canvas_w, canvas_h)` (including straddling edge tiles via wrapped offsets `{-W, 0, +W} × {-H, 0, +H}`) while keeping edits dirty-rect/tile-bounded.
- **GPU Tiled 3×3 Preview (`ui-iced-kit/src/image_stage.rs`)**:
  - When `wrap_around == true`, draw the 8 surrounding tiled copies around the primary canvas quad (with subtle boundary outline) using the existing GPU image handle (0 extra CPU copies).
- **DoD**: Headless wrap-around stroke test verifying edge-crossing pixels wrap to opposite side, 3-scheme shortcut test, and `cargo xtask ci` green.

---

## Phase 3: Reference Images (`L2` + `L5` + `L6`)
- **Model (`crates/engine-painter/src/doc.rs`)**:
  - `ReferenceImage { id, label, x, y, width, height, scale, opacity, visible, rgba: Vec<u8> }` stored on `PainterDocument` (serializable metadata + PNG/base64 or bytes; excluded from `flatten()` and raster export).
- **Commands (`commands/doc.rs`, `handlers.rs`)**:
  - `painter.reference.add` (from file path via `codecs` or inline solid/test buffer, positioned neatly beside canvas by default)
  - `painter.reference.update` (`id`, `x`, `y`, `scale`, `opacity`, `visible`)
  - `painter.reference.remove` (`id`)
  - `painter.reference.clear`
- **UI & Stage Overlay (`L5` `ui-iced-kit` + `L6` `ui-iced-painter`)**:
  - Render reference images on `ImageStage` with opacity + subtle frame (cached GPU `image::Handle` keyed by `(id, revision)` in `L6`, never cloned on hot-path).
  - View menu items (`Add Reference Image...` via `rfd` file dialog, `Clear Reference Images`) + `En`/`Vi` i18n.
- **DoD**: Headless tests verifying reference CRUD, exclusion from `flatten()`, and `cargo xtask ci` green.

---

## Phase 4: Live GUI + Vision QA + Archive
- Run real `photon-painter` + `photon-painter-cli --attach` across Dark/Light, En/Vi, and compact `640×420` scenarios covering:
  1. Drawing Assistants overlays (Ruler, Parallel, Ellipse, Vanishing Point) + snapped stroke.
  2. Wrap-Around Mode 3×3 tiled canvas preview + edge-wrapping stroke.
  3. On-canvas Reference Image overlay + View menu parity.
- Delegate screenshot inspection to `flash` Vision QA subagent (text-only report). Fix any defect until 100% PASS.
- Archive `docs/plans/krita-assistants-and-canvas.md` → `docs/plans/archive/krita-assistants-and-canvas.md`, commit cleanly, and push to `origin/main`.
