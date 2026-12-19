# Features Guide

This guide gives a practical tour of what you can create and edit in **Photon Painter**.

## Digital Painting & Brushes

- **Responsive brush engine**: Smooth, natural strokes with 28 standard blend modes (`Normal`, `Multiply`, `Screen`, `Overlay`, and more).
- **Brush Settings (`F5`)**: Customize tip shapes, size, opacity, flow, scatter, jitter, taper, smudge, and `Clear`/`Behind` brush modes. Save, duplicate, tag, and organize your own custom presets.
- **Eraser Mode (`E`)**: Toggle eraser mode on the active brush so you can erase with the exact same tip shape and dynamics you are currently painting with — including on vector layers.
- **Watercolor & Outline Fill**: Paint expressive watercolor washes or fill closed areas cleanly with Outline Fill.
- **Layer & Mask Support**: Paint directly on layers, layer masks, or Quick Mask mode.

## Canvas & Drawing Aids

Designed to feel right at home for illustrators coming from Krita or Photoshop:

- **Pop-up Palette**: Quick on-canvas color and brush access right under your cursor.
- **Symmetry**: Mirror your strokes live with `Vertical`, `Horizontal`, `DualAxes`, or `Radial` symmetry.
- **Drawing Assistants**: Snap and guide strokes with `Ruler`, `Parallel`, `Ellipse`, and `VanishingPoint` assistants.
- **Reference Images**: Keep visual references alongside your artwork while painting.
- **Stroke Stabilizer**: Choose `None`, `Basic`, or `Weighted` stabilization with a visual delay circle for smooth line art.
- **Gamut Mask**: Limit your color wheel to a curated palette for harmonious colors.
- **Wrap-Around Mode (`W`)**: Tile your canvas seamlessly while painting game textures or repeating patterns.
- **Alpha Inheritance (`α`)**: Paint inside the transparency of layers below without extra clipping setup.
- **Canvas-Only Mode, Navigator & Snapshots**: Distraction-free painting, quick overview navigation, and saveable document snapshots to compare states or roll back freely.

## Vector Illustration & Typography

- **Vector Brush & Width/Taper**: Draw smooth, editable Bézier strokes and adjust their thickness or taper later.
- **Vector Eraser**: Trim vector strokes cleanly up to their intersections.
- **Shapes & QuickShape**: Draw parametric shapes with per-corner rounding, or turn rough strokes into crisp geometric shapes.
- **Pen & Curvature Pen**: Plot precise paths, split handles, perform Boolean path operations (`Path` menu), and create Live Vector Blends.
- **SVG Export**: Copy vector layers or vector containers straight to your clipboard as SVG, or export the document to `.svg`.
- **Typography**: Add crisp text layers using your system TrueType/OpenType fonts.

## Retouching, Selections & Adjustments

- **Smart Selections**: Marquee (Rectangular/Elliptical), Lasso (Freehand, Polygonal, Magnetic), Quick Select, Magic Wand, Object Selection, Selection Brush, **Color Range**, **Refine Edge**, and **Quick Mask**.
- **Retouching Tools**: **Content-Aware Fill** (`Edit › Content-Aware Fill…`), Spot Healing, Clone Stamp, Blur/Sharpen/Smudge, and Dodge/Burn/Sponge.
- **Non-Destructive Polish**: Layer Styles, Blend-If, Clipping Masks, Levels, Curves, Hue/Saturation, Color Balance, Black & White, Exposure, Photo Filter, and more.
- **Studios**: Interactive **Liquify Studio** and **Camera Raw Studio** with live preview.

## AI Tools (`Filter`)

Optional local AI tools live under the **Filter** menu. They run on your machine with downloadable models managed in the standalone **AI Models…** dialog (supports resumable downloads and safe checksum verification):

- **Gemini Dewatermark** — Cleanly detect and remove Gemini watermarks.
- **Watermark Remover** — General-purpose watermark cleanup.
- **Remove Background** — Non-blocking background removal so your canvas stays responsive while processing.

## Supported File Formats

| Category | Formats |
| :--- | :--- |
| **Raster Images** | `PNG`, `JPEG`, `WebP`, `GIF`, `BMP`, `TIFF`, `AVIF`, `HEIC`/`HEIF`, `ICO`, `ICNS` |
| **Layered Projects** | Photon Painter `.pcz` (with autosave), OpenRaster `.ora`, Photoshop `.psd` |
| **Vector & Print Export** | `.svg`, `.pdf` |

Large images open quickly with smart mip pyramids and low-memory streaming previews, and photo EXIF orientation is applied automatically.
