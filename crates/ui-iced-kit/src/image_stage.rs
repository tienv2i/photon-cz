//! Hard-clipped, un-clamped `iced` viewport stage widget for overview + rotated LOD tiles.
//!
//! Draws overview and LOD tiles via `image::Renderer::draw_image` strictly clipped to the
//! canvas bounds (`renderer.with_layer` + `clip_bounds`), preventing zoomed images from ever
//! bleeding over toolbars or being shrunk by `Pin` layout limits while panning.

use std::sync::Arc;

use iced::advanced::image::{self, Handle, Image as RenderImage, Renderer as ImageRenderer};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad, Renderer as CoreRenderer};
use iced::advanced::text::{self, Paragraph as _, Renderer as TextRenderer};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::wgpu;
use iced::widget::shader::{self, Shader};
use iced::{Border, Color, Element, Length, Point, Radians, Rectangle, Shadow, Size, Theme, mouse};

use crate::touch_gesture::{TouchAction, TouchGestureTracker, TouchInput};

/// Coordinate mapping parameters between widget-local pixels and canvas document pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageCoordSpace {
    pub stage_size: Size,
    pub draw_w: f32,
    pub draw_h: f32,
    pub pan: [f32; 2],
    pub rad: f32,
    pub mirror_h: bool,
    pub doc_width: u32,
    pub doc_height: u32,
}

impl StageCoordSpace {
    /// Converts a stage-local point `(x, y)` inside `ImageStage` bounds into document pixel coords.
    pub fn to_doc(self, stage_pos: Point) -> [f64; 2] {
        let cx = self.stage_size.width * 0.5 + self.pan[0];
        let cy = self.stage_size.height * 0.5 + self.pan[1];
        let vx = stage_pos.x - cx;
        let vy = stage_pos.y - cy;
        let (ux, uy) = if self.rad.abs() > 1e-6 {
            let (sin, cos) = self.rad.sin_cos();
            (vx * cos + vy * sin, -vx * sin + vy * cos)
        } else {
            (vx, vy)
        };
        let u_raw = (ux + self.draw_w * 0.5) / self.draw_w.max(1e-3);
        let u = if self.mirror_h { 1.0 - u_raw } else { u_raw };
        let v = (uy + self.draw_h * 0.5) / self.draw_h.max(1e-3);
        [f64::from(u) * f64::from(self.doc_width.max(1)), f64::from(v) * f64::from(self.doc_height.max(1))]
    }
}

/// Kind of pointer interaction emitted by [`InteractiveImageStage`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StagePointerKind {
    Pressed(mouse::Button),
    Moved,
    Released(mouse::Button),
    Scrolled(mouse::ScrollDelta),
    ScrollbarPan([f32; 2]),
    /// A second finger interrupted an in-progress stroke; roll it back before navigating.
    TouchCancelStroke,
    /// Direct viewport camera delta from a 2-finger pan/pinch/twist gesture (hot path).
    TouchTransform {
        pan_dx: f32,
        pan_dy: f32,
        zoom_factor: f32,
        pivot: Point,
        rotate_rad: f32,
    },
    /// User dragged the GPU Before/After split divider (`0.05..=0.95`).
    SplitDividerDragged(f32),
}

/// Pointer event carrying both document-space and stage-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StagePointerEvent {
    pub kind: StagePointerKind,
    pub doc_pos: [f64; 2],
    pub stage_pos: Point,
    pub stage_size: Size,
}

mod marching_ants;
mod sparse_mask;
use marching_ants::MarchingAntsProgram;
pub use sparse_mask::SparseMaskOverlay;

#[derive(Clone)]
pub struct TileQuad {
    pub handle: Handle,
    pub rel_x: f32,
    pub rel_y: f32,
    pub width: f32,
    pub height: f32,
}

/// GPU Before/After split comparison state drawn natively inside [`ImageStage`].
#[derive(Clone)]
pub struct StageSplitView {
    /// `true` = left/right split (vertical divider); `false` = top/bottom split (horizontal divider).
    pub side_by_side: bool,
    /// Normalized divider ratio inside stage bounds (`0.05..=0.95`).
    pub ratio: f32,
    /// Optional Before overview fallback handle.
    pub before_overview: Option<Handle>,
    /// Before tiles drawn strictly clipped to the Before side of the split.
    pub before_tiles: Vec<TileQuad>,
}

impl StageSplitView {
    pub fn clamped_ratio(&self) -> f32 {
        if self.ratio.is_finite() { self.ratio.clamp(0.05, 0.95) } else { 0.5 }
    }

    /// Hit-tests whether a stage-local pointer `local` is within the split divider grab zone (`±8 px`).
    pub fn hit_test_divider(&self, stage_size: Size, local: Point) -> bool {
        let ratio = self.clamped_ratio();
        if self.side_by_side {
            let sx = stage_size.width * ratio;
            (local.x - sx).abs() <= 8.0
        } else {
            let sy = stage_size.height * ratio;
            (local.y - sy).abs() <= 8.0
        }
    }

    /// Projects a stage-local pointer position to a clamped split ratio `[0.05..=0.95]`.
    pub fn ratio_for_local(&self, stage_size: Size, local: Point) -> f32 {
        let raw =
            if self.side_by_side { local.x / stage_size.width.max(1.0) } else { local.y / stage_size.height.max(1.0) };
        if raw.is_finite() { raw.clamp(0.05, 0.95) } else { 0.5 }
    }
}

/// GPU-composited sub-rect quad in normalized document UV coordinates (`[u0, v0, u1, v1]`).
#[derive(Clone, Debug)]
pub struct StageLayerQuad {
    pub handle: Handle,
    pub rect_uv: [f32; 4],
    pub opacity: f32,
}

/// Floating Krita-style reference image rendered on/beside the canvas (excluded from flatten/export).
#[derive(Clone, Debug)]
pub struct StageReferenceImage {
    pub handle: Handle,
    pub rect_uv: [f32; 4],
    pub opacity: f32,
}

/// Tessellated GPU mesh grid for live `TransformMode::Warp` preview.
#[derive(Clone, Debug)]
pub struct StageWarpGrid {
    pub cols: u32,
    pub rows: u32,
    /// `(cols + 1) * (rows + 1)` warped positions in normalized document UV coordinates `[0..1]`.
    pub pos_doc_uv: Vec<[f32; 2]>,
    /// `(cols + 1) * (rows + 1)` normalized source coordinates `[0..1]` inside `tex_uv_rect`.
    pub src_uv: Vec<[f32; 2]>,
}

/// GPU-warped projective quad (or bicubic Bézier warp mesh) preview for an active Free Transform session.
#[derive(Clone, Debug)]
pub struct StageTransformQuad {
    /// Stable source texture key (only re-uploaded when this ID changes).
    pub source_id: u64,
    /// Texture width in pixels (including 1 px transparent border if padded).
    pub width: u32,
    /// Texture height in pixels (including 1 px transparent border if padded).
    pub height: u32,
    /// Straight RGBA8 pixels (`width * height * 4`).
    pub rgba: Arc<Vec<u8>>,
    /// Normalized UV rect inside `rgba` representing the `src_bounds` content (`[u0, v0, u1, v1]`).
    pub tex_uv_rect: [f32; 4],
    /// Destination 4 corners `[TL, TR, BR, BL]` in normalized document UV coordinates `[0..1]`.
    pub corners_uv: [[f32; 2]; 4],
    /// Optional tessellated warp mesh (`None` = exact 3x3 projective homography).
    pub warp_grid: Option<StageWarpGrid>,
    /// Layer opacity `[0.0..1.0]`.
    pub opacity: f32,
    /// Use nearest-neighbor sampling instead of premultiplied bilinear.
    pub nearest: bool,
}

pub struct ImageStage {
    pub overview: Handle,
    pub draw_w: f32,
    pub draw_h: f32,
    pub pan: [f32; 2],
    pub rad: f32,
    pub mirror_h: bool,
    pub tiles: Vec<TileQuad>,
    pub move_quads: Vec<StageLayerQuad>,
    pub above_quads: Vec<StageLayerQuad>,
    pub split_view: Option<StageSplitView>,
}

fn draw_tiles_and_overview<Renderer>(
    renderer: &mut Renderer,
    overview: &Handle,
    tiles: &[TileQuad],
    rad: f32,
    bounds: Rectangle,
    ov_bounds: Rectangle,
    clip: Rectangle,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    renderer.draw_image(
        RenderImage {
            handle: overview.clone(),
            border_radius: Default::default(),
            filter_method: image::FilterMethod::Linear,
            rotation: Radians(rad),
            opacity: 1.0,
            snap: true,
        },
        ov_bounds,
        clip,
    );
    for tile in tiles {
        let tb = Rectangle::new(
            Point::new(bounds.x + tile.rel_x, bounds.y + tile.rel_y),
            Size::new(tile.width, tile.height),
        );
        if tb.x + tb.width < clip.x - 64.0
            || tb.y + tb.height < clip.y - 64.0
            || tb.x > clip.x + clip.width + 64.0
            || tb.y > clip.y + clip.height + 64.0
        {
            continue;
        }
        renderer.draw_image(
            RenderImage {
                handle: tile.handle.clone(),
                border_radius: Default::default(),
                filter_method: image::FilterMethod::Linear,
                rotation: Radians(rad),
                opacity: 1.0,
                snap: true,
            },
            tb,
            clip,
        );
    }
}

fn draw_split_divider<Renderer>(
    renderer: &mut Renderer,
    split: &StageSplitView,
    bounds: Rectangle,
    clip: Rectangle,
    highlighted: bool,
) where
    Renderer: CoreRenderer,
{
    let ratio = split.clamped_ratio();
    let line_color = if highlighted { Color::from_rgb(0.35, 0.72, 1.0) } else { Color::from_rgba(1.0, 1.0, 1.0, 0.92) };
    let shadow_color = Color::from_rgba(0.0, 0.0, 0.0, 0.55);
    renderer.with_layer(clip, |renderer| {
        if split.side_by_side {
            let sx = (bounds.x + bounds.width * ratio).round();
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(sx - 2.0, bounds.y), Size::new(4.0, bounds.height)),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                shadow_color,
            );
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(sx - 1.0, bounds.y), Size::new(2.0, bounds.height)),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                line_color,
            );
            let hy = bounds.y + bounds.height * 0.5 - 14.0;
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(sx - 5.0, hy), Size::new(10.0, 28.0)),
                    border: Border { color: shadow_color, width: 1.0, radius: 5.0.into() },
                    shadow: Shadow::default(),
                    snap: true,
                },
                line_color,
            );
        } else {
            let sy = (bounds.y + bounds.height * ratio).round();
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(bounds.x, sy - 2.0), Size::new(bounds.width, 4.0)),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                shadow_color,
            );
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(bounds.x, sy - 1.0), Size::new(bounds.width, 2.0)),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                line_color,
            );
            let hx = bounds.x + bounds.width * 0.5 - 14.0;
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(hx, sy - 5.0), Size::new(28.0, 10.0)),
                    border: Border { color: shadow_color, width: 1.0, radius: 5.0.into() },
                    shadow: Shadow::default(),
                    snap: true,
                },
                line_color,
            );
        }
    });
}

fn draw_stage_base<Renderer>(
    stage: &ImageStage,
    renderer: &mut Renderer,
    bounds: Rectangle,
    clip: Rectangle,
    include_above: bool,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    let img_x = bounds.x + (bounds.width - stage.draw_w) * 0.5 + stage.pan[0];
    let img_y = bounds.y + (bounds.height - stage.draw_h) * 0.5 + stage.pan[1];
    let ov_bounds = Rectangle::new(Point::new(img_x, img_y), Size::new(stage.draw_w, stage.draw_h));

    if let Some(split) = &stage.split_view {
        let ratio = split.clamped_ratio();
        let (before_rect, after_rect) = if split.side_by_side {
            let sx = bounds.x + bounds.width * ratio;
            (
                Rectangle::new(Point::new(bounds.x, bounds.y), Size::new((sx - bounds.x).max(0.0), bounds.height)),
                Rectangle::new(
                    Point::new(sx, bounds.y),
                    Size::new((bounds.x + bounds.width - sx).max(0.0), bounds.height),
                ),
            )
        } else {
            let sy = bounds.y + bounds.height * ratio;
            (
                Rectangle::new(Point::new(bounds.x, bounds.y), Size::new(bounds.width, (sy - bounds.y).max(0.0))),
                Rectangle::new(
                    Point::new(bounds.x, sy),
                    Size::new(bounds.width, (bounds.y + bounds.height - sy).max(0.0)),
                ),
            )
        };
        if let Some(b_clip) = clip.intersection(&before_rect) {
            let before_ov = split.before_overview.as_ref().unwrap_or(&stage.overview);
            renderer.with_layer(b_clip, |renderer| {
                draw_tiles_and_overview(renderer, before_ov, &split.before_tiles, stage.rad, bounds, ov_bounds, b_clip);
            });
        }
        if let Some(a_clip) = clip.intersection(&after_rect) {
            renderer.with_layer(a_clip, |renderer| {
                draw_tiles_and_overview(renderer, &stage.overview, &stage.tiles, stage.rad, bounds, ov_bounds, a_clip);
                if !stage.move_quads.is_empty() {
                    let mv_clip = if stage.rad.abs() <= 1e-6 { ov_bounds.intersection(&a_clip) } else { Some(a_clip) };
                    if let Some(mv_clip) = mv_clip {
                        let m = UvMap::new(stage, bounds);
                        draw_layer_quads(renderer, stage, &m, &stage.move_quads, mv_clip);
                    }
                }
                if include_above && !stage.above_quads.is_empty() {
                    let m = UvMap::new(stage, bounds);
                    draw_layer_quads(renderer, stage, &m, &stage.above_quads, a_clip);
                }
            });
        }
        draw_split_divider(renderer, split, bounds, clip, false);
        return;
    }

    renderer.with_layer(clip, |renderer| {
        draw_tiles_and_overview(renderer, &stage.overview, &stage.tiles, stage.rad, bounds, ov_bounds, clip);
        if !stage.move_quads.is_empty() {
            let mv_clip = if stage.rad.abs() <= 1e-6 { ov_bounds.intersection(&clip) } else { Some(clip) };
            if let Some(mv_clip) = mv_clip {
                let m = UvMap::new(stage, bounds);
                draw_layer_quads(renderer, stage, &m, &stage.move_quads, mv_clip);
            }
        }
        if include_above && !stage.above_quads.is_empty() {
            let m = UvMap::new(stage, bounds);
            draw_layer_quads(renderer, stage, &m, &stage.above_quads, clip);
        }
    });
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for ImageStage
where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        draw_stage_base(self, renderer, bounds, clip, true);
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        _event: &iced::Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        _shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
    }
}

impl<'a, Message: 'a> From<ImageStage> for Element<'a, Message> {
    fn from(stage: ImageStage) -> Self {
        Element::new(stage)
    }
}

fn draw_layer_quads<Renderer>(
    renderer: &mut Renderer,
    stage: &ImageStage,
    m: &UvMap,
    quads: &[StageLayerQuad],
    clip: Rectangle,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    for q in quads {
        let [u0, v0, u1, v1] = q.rect_uv;
        let qw = (u1 - u0).abs() * stage.draw_w;
        let qh = (v1 - v0).abs() * stage.draw_h;
        if qw <= 0.5 || qh <= 0.5 {
            continue;
        }
        let (cx, cy) = m.map([(u0 + u1) * 0.5, (v0 + v1) * 0.5]);
        let qb = Rectangle::new(Point::new(cx - qw * 0.5, cy - qh * 0.5), Size::new(qw, qh));
        if qb.x + qb.width < clip.x - 64.0
            || qb.y + qb.height < clip.y - 64.0
            || qb.x > clip.x + clip.width + 64.0
            || qb.y > clip.y + clip.height + 64.0
        {
            continue;
        }
        renderer.draw_image(
            RenderImage {
                handle: q.handle.clone(),
                border_radius: Default::default(),
                filter_method: image::FilterMethod::Linear,
                rotation: Radians(stage.rad),
                opacity: q.opacity,
                snap: true,
            },
            qb,
            clip,
        );
    }
}

/// Thickness in logical pixels of the top & left edge rulers when `show_rulers` is enabled.
pub const RULER_THICKNESS_PX: f32 = 18.0;

/// Canvas alignment guide rendered by [`InteractiveImageStage`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageGuide {
    pub horizontal: bool,
    pub pos_px: f32,
    pub locked: bool,
    pub snapped: bool,
}

/// Anchor or Bézier control handle marker in normalized image UV coordinates `[0..1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageAnchorMarker {
    pub pos_uv: [f32; 2],
    pub selected: bool,
    pub is_handle: bool,
    /// Smooth anchors are round; corner anchors are square. Handles are always square.
    pub smooth: bool,
}

/// On-canvas interactive live gradient axis, endpoint handles, color stops, and midpoints (`L5`).
#[derive(Clone, Debug, PartialEq)]
pub struct StageGradientWidget {
    pub start_uv: [f32; 2],
    pub end_uv: [f32; 2],
    /// Normalized stop positions (`0.0..=1.0`) and resolved display colors.
    pub stops: Vec<(f32, photon_painter_engine_ui::Rgba8)>,
    /// Midpoint positions (`0.0..=1.0` along the full axis) between adjacent stops.
    pub midpoints: Vec<f32>,
    /// Currently selected/active stop index (for accent highlight).
    pub active_stop: Option<usize>,
}

/// Non-destructive canvas overlay rendered over [`InteractiveImageStage`] (selections, marquee/crop drag, vector nodes, gradient vector).
#[derive(Clone, Debug, Default)]
pub struct StageOverlay {
    /// Active selection contour image fallback (`doc_width x doc_height` RGBA8).
    pub selection_outline: Option<Handle>,
    /// Vector selection boundary edge runs in normalized image UVs `([u0, v0], [u1, v1])`.
    pub selection_edges_uv: marching_ants::Edges,
    /// Document-UV translation applied to `selection_edges_uv` (zero-rebuild outline drags).
    pub selection_offset_uv: [f32; 2],
    pub selection_phase: f32,
    /// Live rubber-band box in normalized image UVs `[u0, v0, u1, v1]`.
    pub preview_rect_uv: Option<[f32; 4]>,
    /// Interactive Crop frame in normalized image UVs `[u0, v0, u1, v1]` (outside shade, thirds grid, 8 handles).
    pub crop_overlay_uv: Option<[f32; 4]>,
    /// When `true`, `preview_rect_uv` renders only the crisp border without translucent fill.
    pub preview_rect_border_only: bool,
    /// Live rubber-band line in normalized image UVs `([u0, v0], [u1, v1])` (e.g. Gradient tool).
    pub preview_line_uv: Option<([f32; 2], [f32; 2])>,
    /// Interactive live Gradient Fill layer widget (axis + endpoints + color stop handles + midpoints).
    pub gradient_widget: Option<StageGradientWidget>,
    /// Live Lasso polyline points in normalized image UVs `[u, v]`.
    pub preview_poly_uv: Vec<[f32; 2]>,
    pub preview_poly_dashed: bool,
    /// Vector path wireframe and rubber-band preview segments in normalized image UVs.
    pub vector_lines_uv: Vec<([f32; 2], [f32; 2])>,
    /// Vector Bézier control handle arms in normalized image UVs.
    pub vector_handle_arms_uv: Vec<([f32; 2], [f32; 2])>,
    /// Vector anchor and handle markers in normalized image UVs.
    pub vector_markers_uv: Vec<StageAnchorMarker>,
    /// Hovered Bézier segment body polylines in normalized image UVs.
    pub hovered_vector_lines_uv: Vec<([f32; 2], [f32; 2])>,
    /// Highlight color for rubber-band borders.
    pub accent: Option<Color>,
    /// Quick Mask tint image (`doc_width x doc_height` RGBA8) drawn above the canvas, below selection/vector overlays.
    pub quick_mask_overlay: Option<Handle>,
    pub quick_mask_tiles: Option<Arc<SparseMaskOverlay>>,
    /// Clone Stamp source anchor in normalized image UVs (crosshair + ring reticle).
    pub clone_source_uv: Option<[f32; 2]>,
    /// Free Transform (`Ctrl+T`) bounding box with 8 scale handles, rotation handle & pivot.
    pub transform_box: Option<photon_painter_ui_kit::TransformOverlaySpec>,
    /// Bicubic 4x4 Bézier Warp cage overlay (curved grid + 16 control handles) when `Warp` mode is active.
    pub warp_overlay: Option<photon_painter_ui_kit::transform_overlay::WarpOverlaySpec>,
    /// Real-time brush/eraser cursor preview outline scaled by zoom.
    pub brush_cursor: Option<photon_painter_ui_kit::BrushCursorSpec>,
    /// Stationary stage-local anchor `[x, y]` for Krita-style `Shift+drag` brush resize preview.
    pub brush_resize_anchor_stage: Option<[f32; 2]>,
    /// Compact dimension label (e.g. `"42 px"`) rendered beside the anchored brush resize preview.
    pub brush_resize_label: Option<String>,
    /// Symmetry painting axis segments in normalized image UVs `([u0, v0], [u1, v1])`.
    pub symmetry_lines_uv: Vec<([f32; 2], [f32; 2])>,
    /// Optional symmetry axis center marker in normalized image UVs `[u, v]`.
    pub symmetry_center_uv: Option<[f32; 2]>,
    /// Live stabilizer tether `(smoothed_tip_uv, raw_cursor_uv, delay_radius_px)` during active strokes.
    pub stabilizer_tether: Option<([f32; 2], [f32; 2], f32)>,
    /// Geometric drawing assistant guide polylines in normalized image UVs.
    pub assistant_polylines_uv: Vec<Vec<[f32; 2]>>,
    /// Geometric drawing assistant control handle markers in normalized image UVs.
    pub assistant_handles_uv: Vec<[f32; 2]>,
    /// Krita-style Wrap-Around Mode 3x3 tiled canvas preview around primary canvas.
    pub pixel_grid: bool,
    pub iso_grid: bool,
    pub wrap_around: bool,
    /// Floating on-canvas Krita-style reference images (never flattened or exported).
    pub reference_images: Vec<StageReferenceImage>,
    /// Show top & left pixel rulers along canvas viewport edges (`Ctrl+R`).
    pub show_rulers: bool,
    /// Show alignment guide lines over the canvas.
    pub show_guides: bool,
    /// Active alignment guides in document pixel coordinates.
    pub guides: Vec<StageGuide>,
    /// Document dimensions in pixels used for ruler tick alignment and guide projection.
    pub doc_width: u32,
    pub doc_height: u32,
}

#[derive(Default)]
struct InteractiveState {
    pressed: Option<mouse::Button>,
    last_stage_pos: Point,
    was_brush_hovered: bool,
    dragging_scrollbar: Option<(bool, f32)>,
    hovered_scrollbar: Option<bool>,
    dragging_split: bool,
    hovered_split: bool,
    touch: TouchGestureTracker,
}

/// Interactive wrapper around [`ImageStage`] translating mouse/wheel events into exact document coords.
pub struct InteractiveImageStage<'a, Message> {
    pub stage: ImageStage,
    pub doc_width: u32,
    pub doc_height: u32,
    pub interaction: mouse::Interaction,
    pub overlay: Option<StageOverlay>,
    pub transform_quad: Option<StageTransformQuad>,
    pub on_pointer: Box<dyn Fn(StagePointerEvent) -> Message + 'a>,
}

impl<Message> InteractiveImageStage<'_, Message> {
    fn doc_pos(&self, local: Point, stage_size: Size) -> [f64; 2] {
        StageCoordSpace {
            stage_size,
            draw_w: self.stage.draw_w,
            draw_h: self.stage.draw_h,
            pan: self.stage.pan,
            rad: self.stage.rad,
            mirror_h: self.stage.mirror_h,
            doc_width: self.doc_width,
            doc_height: self.doc_height,
        }
        .to_doc(local)
    }

    /// Maps an `iced` touch event into domain-agnostic stage pointer messages.
    ///
    /// Touch coordinates are window-relative, exactly like `mouse::Cursor`, so subtracting the
    /// widget origin produces the same stage-local pixel space used by all mouse events.
    fn handle_touch_event(
        &self,
        ev: &iced::touch::Event,
        bounds: Rectangle,
        state: &mut InteractiveState,
        shell: &mut Shell<'_, Message>,
    ) {
        let now_ms =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let to_local = |position: Point| Point::new(position.x - bounds.x, position.y - bounds.y);
        let input = match *ev {
            iced::touch::Event::FingerPressed { id, position } => TouchInput::FingerPressed {
                finger_id: id.0,
                position: to_local(position),
                at_ms: now_ms,
                inside: bounds.contains(position),
            },
            iced::touch::Event::FingerMoved { id, position } => {
                TouchInput::FingerMoved { finger_id: id.0, position: to_local(position) }
            }
            iced::touch::Event::FingerLifted { id, position } => {
                TouchInput::FingerLifted { finger_id: id.0, position: to_local(position) }
            }
            iced::touch::Event::FingerLost { id, position } => {
                TouchInput::FingerLost { finger_id: id.0, position: to_local(position) }
            }
        };
        let local = match input {
            TouchInput::FingerPressed { position, .. }
            | TouchInput::FingerMoved { position, .. }
            | TouchInput::FingerLifted { position, .. }
            | TouchInput::FingerLost { position, .. } => position,
        };
        let actions = state.touch.update(input);
        if actions.is_empty() {
            return;
        }
        shell.capture_event();
        shell.request_redraw();
        for action in actions {
            let kind = match action {
                TouchAction::DrawPress { .. } => StagePointerKind::Pressed(mouse::Button::Left),
                TouchAction::DrawMove { .. } => StagePointerKind::Moved,
                TouchAction::DrawRelease { .. } => StagePointerKind::Released(mouse::Button::Left),
                TouchAction::CancelStrokeAndStartTransform => StagePointerKind::TouchCancelStroke,
                TouchAction::TransformDelta { pan_dx, pan_dy, zoom_factor, pivot, rotate_rad } => {
                    StagePointerKind::TouchTransform { pan_dx, pan_dy, zoom_factor, pivot, rotate_rad }
                }
            };
            let stage_pos = match action {
                TouchAction::DrawPress { pos }
                | TouchAction::DrawMove { pos }
                | TouchAction::DrawRelease { pos }
                | TouchAction::TransformDelta { pivot: pos, .. } => pos,
                TouchAction::CancelStrokeAndStartTransform => local,
            };
            let stage_size = bounds.size();
            shell.publish((self.on_pointer)(StagePointerEvent {
                kind,
                doc_pos: self.doc_pos(stage_pos, stage_size),
                stage_pos,
                stage_size,
            }));
        }
    }

    fn handle_split_mouse_event(
        &self,
        mouse_ev: &mouse::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        state: &mut InteractiveState,
        shell: &mut Shell<'_, Message>,
    ) -> bool {
        let Some(split) = &self.stage.split_view else {
            return false;
        };
        let stage_size = bounds.size();
        match mouse_ev {
            mouse::Event::ButtonPressed(mouse::Button::Left)
                if state.pressed.is_none() && state.dragging_scrollbar.is_none() =>
            {
                if let Some(local) = cursor.position_in(bounds)
                    && split.hit_test_divider(stage_size, local)
                {
                    state.dragging_split = true;
                    state.hovered_split = true;
                    let ratio = split.ratio_for_local(stage_size, local);
                    shell.publish((self.on_pointer)(StagePointerEvent {
                        kind: StagePointerKind::SplitDividerDragged(ratio),
                        doc_pos: self.doc_pos(local, stage_size),
                        stage_pos: local,
                        stage_size,
                    }));
                    shell.capture_event();
                    shell.request_redraw();
                    return true;
                }
            }
            mouse::Event::CursorMoved { .. } => {
                if state.dragging_split {
                    if let Some(pos) = cursor.position() {
                        let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
                        let ratio = split.ratio_for_local(stage_size, local);
                        shell.publish((self.on_pointer)(StagePointerEvent {
                            kind: StagePointerKind::SplitDividerDragged(ratio),
                            doc_pos: self.doc_pos(local, stage_size),
                            stage_pos: local,
                            stage_size,
                        }));
                        shell.capture_event();
                        shell.request_redraw();
                    }
                    return true;
                }
                let next_hover =
                    cursor.position_in(bounds).is_some_and(|local| split.hit_test_divider(stage_size, local));
                if next_hover != state.hovered_split {
                    state.hovered_split = next_hover;
                    shell.request_redraw();
                }
                if next_hover && state.pressed.is_none() {
                    return true;
                }
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.dragging_split => {
                state.dragging_split = false;
                shell.capture_event();
                shell.request_redraw();
                return true;
            }
            _ => {}
        }
        false
    }

    fn make_ants(&self) -> Option<Shader<Message, MarchingAntsProgram>> {
        let overlay = self.overlay.as_ref()?;
        if overlay.selection_edges_uv.is_empty() {
            return None;
        }
        Some(
            Shader::new(MarchingAntsProgram {
                edges: Arc::clone(&overlay.selection_edges_uv),
                draw_size: [self.stage.draw_w, self.stage.draw_h],
                pan: self.stage.pan,
                rad: self.stage.rad,
                mirrored: self.stage.mirror_h,
                phase: overlay.selection_phase,
                offset_uv: overlay.selection_offset_uv,
            })
            .width(Length::Fill)
            .height(Length::Fill),
        )
    }

    fn make_shader(&self) -> Option<Shader<Message, TransformQuadProgram>> {
        let quad = self.transform_quad.as_ref()?.clone();
        Some(
            Shader::new(TransformQuadProgram {
                quad,
                draw_w: self.stage.draw_w,
                draw_h: self.stage.draw_h,
                pan: self.stage.pan,
                rad: self.stage.rad,
                mirror_h: self.stage.mirror_h,
            })
            .width(Length::Fill)
            .height(Length::Fill),
        )
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for InteractiveImageStage<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<InteractiveState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(InteractiveState::default())
    }

    fn children(&self) -> Vec<Tree> {
        let transform = self.make_shader();
        let ants = self.make_ants();
        let children: [Option<&dyn Widget<Message, Theme, iced::Renderer>>; 2] =
            [transform.as_ref().map(|w| w as _), ants.as_ref().map(|w| w as _)];
        children.into_iter().flatten().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let transform = self.make_shader();
        let ants = self.make_ants();
        let children: [Option<&dyn Widget<Message, Theme, iced::Renderer>>; 2] =
            [transform.as_ref().map(|w| w as _), ants.as_ref().map(|w| w as _)];
        let widgets: Vec<_> = children.into_iter().flatten().collect();
        tree.diff_children(&widgets);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &Limits) -> Node {
        <ImageStage as Widget<Message, Theme, iced::Renderer>>::layout(&mut self.stage, tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        if let Some(sh) = self.make_shader() {
            draw_stage_base(&self.stage, renderer, bounds, clip, false);
            if let Some(child_tree) = tree.children.first() {
                renderer.with_layer(clip, |renderer| {
                    <Shader<Message, TransformQuadProgram> as Widget<Message, Theme, iced::Renderer>>::draw(
                        &sh, child_tree, renderer, theme, style, layout, cursor, viewport,
                    );
                });
            }
            if !self.stage.above_quads.is_empty() {
                renderer.with_layer(clip, |renderer| {
                    let m = UvMap::new(&self.stage, bounds);
                    draw_layer_quads(renderer, &self.stage, &m, &self.stage.above_quads, clip);
                });
            }
        } else {
            draw_stage_base(&self.stage, renderer, bounds, clip, true);
        }
        if let Some(overlay) = &self.overlay {
            crate::canvas_grid::draw(renderer, &self.stage, overlay, bounds, clip);
            draw_stage_overlay(renderer, &self.stage, overlay, bounds, clip, cursor);
        }
        if let Some(ants) = self.make_ants()
            && let Some(child_tree) = tree.children.last()
        {
            renderer.with_layer(clip, |renderer| {
                <Shader<Message, MarchingAntsProgram> as Widget<Message, Theme, iced::Renderer>>::draw(
                    &ants, child_tree, renderer, theme, style, layout, cursor, viewport,
                );
            });
        }
        let state = tree.state.downcast_ref::<InteractiveState>();
        if let Some(split) = &self.stage.split_view
            && (state.dragging_split || state.hovered_split)
        {
            draw_split_divider(renderer, split, bounds, clip, true);
        }
        draw_canvas_scrollbars(renderer, &self.stage, bounds, clip, state.hovered_scrollbar, state.dragging_scrollbar);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<InteractiveState>();
        if let Some(split) = &self.stage.split_view
            && (state.dragging_split || state.hovered_split)
        {
            return if split.side_by_side {
                mouse::Interaction::ResizingHorizontally
            } else {
                mouse::Interaction::ResizingVertically
            };
        }
        if state.dragging_scrollbar.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let bounds = layout.bounds();
        if let Some(local) = cursor.position_in(bounds) {
            if self.overlay.as_ref().is_some_and(|ov| ov.show_rulers)
                && (local.x < RULER_THICKNESS_PX || local.y < RULER_THICKNESS_PX)
            {
                return mouse::Interaction::Idle;
            }
            let sb = photon_painter_ui_kit::CanvasScrollbarsLayout::compute(
                [bounds.width, bounds.height],
                [self.stage.draw_w, self.stage.draw_h],
                self.stage.pan,
            );
            if sb.hit_test([bounds.width, bounds.height], [local.x, local.y]).is_some() {
                return mouse::Interaction::Pointer;
            }
            if should_hide_os_cursor_for_brush(self.interaction, self.overlay.as_ref()) {
                // Hide the OS hardware crosshair when the GPU brush outline + center pip are rendered
                // in-app, preventing the hardware cursor from visually racing ahead of the brush ring.
                return mouse::Interaction::Hidden;
            }
            return self.interaction;
        }
        mouse::Interaction::default()
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<InteractiveState>();
        let stage_size = bounds.size();

        if let iced::Event::Touch(touch_ev) = event {
            self.handle_touch_event(touch_ev, bounds, state, shell);
            return;
        }
        let iced::Event::Mouse(mouse_ev) = event else {
            return;
        };
        // iced/winit may synthesize mouse events from a primary touch. Keep mouse handling
        // byte-for-byte identical while a touch gesture owns the stage.
        if state.touch.is_active() {
            return;
        }

        if self.handle_split_mouse_event(mouse_ev, bounds, cursor, state, shell) {
            return;
        }

        let sb = photon_painter_ui_kit::CanvasScrollbarsLayout::compute(
            [stage_size.width, stage_size.height],
            [self.stage.draw_w, self.stage.draw_h],
            self.stage.pan,
        );

        match mouse_ev {
            mouse::Event::ButtonPressed(btn) => {
                if *btn == mouse::Button::Left
                    && state.pressed.is_none()
                    && state.dragging_scrollbar.is_none()
                    && let Some(local) = cursor.position_in(bounds)
                    && let Some(is_horiz) = sb.hit_test([stage_size.width, stage_size.height], [local.x, local.y])
                {
                    let axis_pos = if is_horiz { local.x } else { local.y };
                    let axis_opt = if is_horiz { sb.horiz } else { sb.vert };
                    if let Some(axis) = axis_opt {
                        if !axis.contains_thumb(axis_pos) {
                            let cur_pan = if is_horiz { self.stage.pan[0] } else { self.stage.pan[1] };
                            let delta = axis.pan_delta_for_track_click(axis_pos, cur_pan);
                            let delta_pan = if is_horiz { [delta, 0.0] } else { [0.0, delta] };
                            shell.publish((self.on_pointer)(StagePointerEvent {
                                kind: StagePointerKind::ScrollbarPan(delta_pan),
                                doc_pos: self.doc_pos(local, stage_size),
                                stage_pos: local,
                                stage_size,
                            }));
                        }
                        state.dragging_scrollbar = Some((is_horiz, axis_pos));
                        state.hovered_scrollbar = Some(is_horiz);
                        shell.capture_event();
                        shell.request_redraw();
                        return;
                    }
                }
                if state.pressed.is_none()
                    && let Some(local) = cursor.position_in(bounds)
                {
                    state.pressed = Some(*btn);
                    state.last_stage_pos = local;
                    shell.publish((self.on_pointer)(StagePointerEvent {
                        kind: StagePointerKind::Pressed(*btn),
                        doc_pos: self.doc_pos(local, stage_size),
                        stage_pos: local,
                        stage_size,
                    }));
                    shell.capture_event();
                }
            }
            mouse::Event::CursorMoved { .. } => {
                if let Some((is_horiz, last_axis)) = state.dragging_scrollbar {
                    if let Some(pos) = cursor.position() {
                        let local = Point::new(pos.x - bounds.x, pos.y - bounds.y);
                        let cur_axis = if is_horiz { local.x } else { local.y };
                        let delta_px = cur_axis - last_axis;
                        if delta_px.abs() > 0.05 {
                            state.dragging_scrollbar = Some((is_horiz, cur_axis));
                            let axis_opt = if is_horiz { sb.horiz } else { sb.vert };
                            if let Some(axis) = axis_opt {
                                let d = axis.pan_delta_for_drag(delta_px);
                                let delta_pan = if is_horiz { [d, 0.0] } else { [0.0, d] };
                                shell.publish((self.on_pointer)(StagePointerEvent {
                                    kind: StagePointerKind::ScrollbarPan(delta_pan),
                                    doc_pos: self.doc_pos(local, stage_size),
                                    stage_pos: local,
                                    stage_size,
                                }));
                            }
                        }
                        shell.capture_event();
                    }
                    return;
                }
                let next_hover = cursor
                    .position_in(bounds)
                    .and_then(|local| sb.hit_test([stage_size.width, stage_size.height], [local.x, local.y]));
                if next_hover != state.hovered_scrollbar {
                    state.hovered_scrollbar = next_hover;
                    shell.request_redraw();
                }
                if next_hover.is_some() && state.pressed.is_none() {
                    return;
                }
                let has_brush = self.overlay.as_ref().is_some_and(|o| o.brush_cursor.is_some());
                if state.pressed.is_none() && has_brush {
                    if let Some(local) = cursor.position_in(bounds) {
                        state.last_stage_pos = local;
                        state.was_brush_hovered = true;
                        shell.request_redraw();
                        return;
                    }
                    if state.was_brush_hovered {
                        state.was_brush_hovered = false;
                        shell.request_redraw();
                    }
                }
                let local = cursor.position_in(bounds).or_else(|| {
                    state.pressed.and(cursor.position()).map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
                });
                if let Some(local) = local {
                    state.last_stage_pos = local;
                    shell.publish((self.on_pointer)(StagePointerEvent {
                        kind: StagePointerKind::Moved,
                        doc_pos: self.doc_pos(local, stage_size),
                        stage_pos: local,
                        stage_size,
                    }));
                }
            }
            mouse::Event::ButtonReleased(btn) => {
                if *btn == mouse::Button::Left && state.dragging_scrollbar.is_some() {
                    state.dragging_scrollbar = None;
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                if state.pressed == Some(*btn) {
                    state.pressed = None;
                    let local = cursor
                        .position()
                        .map(|p| Point::new(p.x - bounds.x, p.y - bounds.y))
                        .unwrap_or(state.last_stage_pos);
                    state.last_stage_pos = local;
                    shell.publish((self.on_pointer)(StagePointerEvent {
                        kind: StagePointerKind::Released(*btn),
                        doc_pos: self.doc_pos(local, stage_size),
                        stage_pos: local,
                        stage_size,
                    }));
                    shell.capture_event();
                }
            }
            mouse::Event::WheelScrolled { delta } => {
                if let Some(local) = cursor.position_in(bounds) {
                    shell.publish((self.on_pointer)(StagePointerEvent {
                        kind: StagePointerKind::Scrolled(*delta),
                        doc_pos: self.doc_pos(local, stage_size),
                        stage_pos: local,
                        stage_size,
                    }));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }
}

impl<'a, Message: 'a> From<InteractiveImageStage<'a, Message>> for Element<'a, Message> {
    fn from(interactive: InteractiveImageStage<'a, Message>) -> Self {
        Element::new(interactive)
    }
}

fn draw_canvas_scrollbars<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    stage: &ImageStage,
    bounds: Rectangle,
    clip: Rectangle,
    hovered: Option<bool>,
    dragging: Option<(bool, f32)>,
) {
    let sb = photon_painter_ui_kit::CanvasScrollbarsLayout::compute(
        [bounds.width, bounds.height],
        [stage.draw_w, stage.draw_h],
        stage.pan,
    );
    if sb.horiz.is_none() && sb.vert.is_none() {
        return;
    }
    let inset = photon_painter_ui_kit::CANVAS_SCROLLBAR_INSET;
    let thumb_thick = (sb.thickness - inset * 2.0).max(4.0);
    let track_bg = Color::from_rgba8(18, 20, 24, 0.32);

    renderer.with_layer(clip, |renderer| {
        if let Some(h) = sb.horiz {
            let active = dragging.is_some_and(|(is_h, _)| is_h) || hovered == Some(true);
            let track_rect = Rectangle {
                x: bounds.x + h.track_start,
                y: bounds.y + bounds.height - sb.thickness,
                width: h.track_len,
                height: sb.thickness,
            };
            renderer.fill_quad(
                Quad { bounds: track_rect, border: Border::default(), shadow: Shadow::default(), snap: true },
                track_bg,
            );
            let thumb_rect = Rectangle {
                x: bounds.x + h.thumb_start + inset,
                y: track_rect.y + inset,
                width: (h.thumb_len - inset * 2.0).max(16.0),
                height: thumb_thick,
            };
            let thumb_col =
                if active { Color::from_rgba8(215, 222, 232, 0.78) } else { Color::from_rgba8(170, 178, 190, 0.48) };
            renderer.fill_quad(
                Quad {
                    bounds: thumb_rect,
                    border: Border { radius: (thumb_thick * 0.5).into(), ..Border::default() },
                    shadow: Shadow::default(),
                    snap: true,
                },
                thumb_col,
            );
        }
        if let Some(v) = sb.vert {
            let active = dragging.is_some_and(|(is_h, _)| !is_h) || hovered == Some(false);
            let track_rect = Rectangle {
                x: bounds.x + bounds.width - sb.thickness,
                y: bounds.y + v.track_start,
                width: sb.thickness,
                height: v.track_len,
            };
            renderer.fill_quad(
                Quad { bounds: track_rect, border: Border::default(), shadow: Shadow::default(), snap: true },
                track_bg,
            );
            let thumb_rect = Rectangle {
                x: track_rect.x + inset,
                y: bounds.y + v.thumb_start + inset,
                width: thumb_thick,
                height: (v.thumb_len - inset * 2.0).max(16.0),
            };
            let thumb_col =
                if active { Color::from_rgba8(215, 222, 232, 0.78) } else { Color::from_rgba8(170, 178, 190, 0.48) };
            renderer.fill_quad(
                Quad {
                    bounds: thumb_rect,
                    border: Border { radius: (thumb_thick * 0.5).into(), ..Border::default() },
                    shadow: Shadow::default(),
                    snap: true,
                },
                thumb_col,
            );
        }
        if sb.horiz.is_some() && sb.vert.is_some() {
            let corner_rect = Rectangle {
                x: bounds.x + bounds.width - sb.thickness,
                y: bounds.y + bounds.height - sb.thickness,
                width: sb.thickness,
                height: sb.thickness,
            };
            renderer.fill_quad(
                Quad { bounds: corner_rect, border: Border::default(), shadow: Shadow::default(), snap: true },
                track_bg,
            );
        }
    });
}

/// Maps normalized image UVs to rotated stage screen coordinates (matches `draw_image` rotation about the image center).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvMap {
    pub cx: f32,
    pub cy: f32,
    pub draw_w: f32,
    pub draw_h: f32,
    pub cos: f32,
    pub sin: f32,
    pub mirror_h: bool,
}

impl UvMap {
    /// Builds the map for `stage` drawn inside `bounds` (screen space).
    pub fn new(stage: &ImageStage, bounds: Rectangle) -> Self {
        let (sin, cos) = stage.rad.sin_cos();
        Self {
            cx: bounds.x + bounds.width * 0.5 + stage.pan[0],
            cy: bounds.y + bounds.height * 0.5 + stage.pan[1],
            draw_w: stage.draw_w,
            draw_h: stage.draw_h,
            cos,
            sin,
            mirror_h: stage.mirror_h,
        }
    }

    /// Maps `[u, v]` (0..=1) to rotated (and optionally horizontally mirrored) screen `(x, y)`.
    pub fn map(&self, uv: [f32; 2]) -> (f32, f32) {
        let u = if self.mirror_h { 1.0 - uv[0] } else { uv[0] };
        let dx = (u - 0.5) * self.draw_w;
        let dy = (uv[1] - 0.5) * self.draw_h;
        (self.cx + dx * self.cos - dy * self.sin, self.cy + dx * self.sin + dy * self.cos)
    }

    fn is_rotated(&self) -> bool {
        self.sin.abs() > 1e-4
    }
}

fn draw_stage_overlay<Renderer>(
    renderer: &mut Renderer,
    stage: &ImageStage,
    overlay: &StageOverlay,
    bounds: Rectangle,
    clip: Rectangle,
    cursor: mouse::Cursor,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer + TextRenderer<Font = iced::Font>,
{
    let img_x = bounds.x + (bounds.width - stage.draw_w) * 0.5 + stage.pan[0];
    let img_y = bounds.y + (bounds.height - stage.draw_h) * 0.5 + stage.pan[1];
    let img_bounds = Rectangle::new(Point::new(img_x, img_y), Size::new(stage.draw_w, stage.draw_h));
    let border_col = overlay.accent.unwrap_or_else(|| Color::from_rgb(0.35, 0.68, 1.0));
    let m = UvMap::new(stage, bounds);

    renderer.with_layer(clip, |renderer| {
        draw_canvas_aids_underlay(renderer, stage, &m, overlay, bounds, img_bounds, clip);
        if let Some(mask) = &overlay.quick_mask_overlay {
            draw_rotated_image(renderer, mask, stage.rad, img_bounds, clip);
        } else if let Some(mask) = &overlay.quick_mask_tiles {
            mask.draw(renderer, &m, stage.rad, clip, [overlay.doc_width, overlay.doc_height]);
        }
        if let Some(sel_handle) = &overlay.selection_outline {
            draw_rotated_image(renderer, sel_handle, stage.rad, img_bounds, clip);
        }
        draw_crop_overlay(renderer, &m, stage.draw_w, stage.draw_h, overlay.crop_overlay_uv, border_col);
        if let Some([u0, v0, u1, v1]) = overlay.preview_rect_uv {
            if m.is_rotated() {
                let (l, r, t, b) = (u0.min(u1), u0.max(u1), v0.min(v1), v0.max(v1));
                let corners = [[l, t], [r, t], [r, b], [l, b], [l, t]];
                for pair in corners.windows(2) {
                    draw_uv_segment(renderer, &m, pair[0], pair[1], border_col);
                }
            } else {
                let (rx0, ry0) = m.map([u0.min(u1), v0.min(v1)]);
                let rw = (u1 - u0).abs() * stage.draw_w;
                let rh = (v1 - v0).abs() * stage.draw_h;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(Point::new(rx0, ry0), Size::new(rw.max(1.0), rh.max(1.0))),
                        border: Border { color: border_col, width: 1.5, radius: 0.0.into() },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    if overlay.preview_rect_border_only {
                        Color::TRANSPARENT
                    } else {
                        Color::from_rgba(border_col.r, border_col.g, border_col.b, 0.10)
                    },
                );
            }
        }
        if overlay.preview_poly_dashed {
            draw_dashed_preview(renderer, &m, &overlay.preview_poly_uv, border_col);
        }
        let solid_preview = if overlay.preview_poly_dashed { &[][..] } else { &overlay.preview_poly_uv };
        for pair in solid_preview.windows(2) {
            draw_uv_segment(renderer, &m, pair[0], pair[1], border_col);
        }
        for &uv in solid_preview {
            let (px, py) = m.map(uv);
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(px - 2.0, py - 2.0), Size::new(4.0, 4.0)),
                    border: Border { color: Color::BLACK, width: 0.5, radius: 1.0.into() },
                    shadow: Shadow::default(),
                    snap: true,
                },
                Color::WHITE,
            );
        }
        if let Some((a, b)) = overlay.preview_line_uv {
            draw_uv_segment(renderer, &m, a, b, border_col);
            draw_uv_marker(renderer, &m, a, 7.0, true, true, border_col);
            draw_uv_marker(renderer, &m, b, 7.0, false, true, border_col);
        }
        if let Some(gw) = overlay.gradient_widget.as_ref() {
            draw_gradient_widget(renderer, &m, gw, border_col);
        }
        let halo_col = Color::from_rgba(0.0, 0.0, 0.0, 0.45);
        for &(a, b) in &overlay.vector_lines_uv {
            draw_uv_segment_duo(renderer, &m, a, b, 1.85, border_col, halo_col);
        }
        for &(a, b) in &overlay.hovered_vector_lines_uv {
            draw_uv_segment_duo(renderer, &m, a, b, 2.4, Color::WHITE, halo_col);
        }
        let arm_col = Color::from_rgba(border_col.r, border_col.g, border_col.b, 0.92);
        for &(a, b) in &overlay.vector_handle_arms_uv {
            draw_uv_segment_duo(renderer, &m, a, b, 1.5, arm_col, Color::from_rgba(0.0, 0.0, 0.0, 0.35));
        }
        for marker in &overlay.vector_markers_uv {
            draw_vector_marker(renderer, &m, *marker, border_col);
        }
        if let Some(uv) = overlay.clone_source_uv {
            draw_clone_reticle(renderer, &m, uv);
        }
        if overlay.show_guides && !overlay.guides.is_empty() {
            draw_guides(renderer, &m, overlay, bounds, clip);
        }
        draw_symmetry_and_stabilizer_overlays(renderer, &m, overlay, stage);
        if let Some(warp) = &overlay.warp_overlay {
            draw_warp_overlay(renderer, &m, warp, border_col);
        } else if let Some(tbox) = &overlay.transform_box {
            draw_transform_box(renderer, &m, tbox, border_col);
        }
        let brush_center =
            overlay.brush_resize_anchor_stage.map(|[ax, ay]| Point::new(bounds.x + ax, bounds.y + ay)).or_else(|| {
                cursor
                    .position_in(bounds)
                    .filter(|p| !overlay.show_rulers || (p.x >= RULER_THICKNESS_PX && p.y >= RULER_THICKNESS_PX))
                    .map(|p| Point::new(bounds.x + p.x, bounds.y + p.y))
            });
        if let (Some(brush_spec), Some(center)) = (overlay.brush_cursor, brush_center) {
            let px_per_doc = stage.draw_w / (overlay.doc_width.max(1) as f32);
            draw_brush_cursor(renderer, center, brush_spec, px_per_doc, stage, clip);
            if overlay.brush_resize_anchor_stage.is_some() {
                draw_brush_resize_overlay(
                    renderer,
                    center,
                    brush_spec,
                    px_per_doc,
                    overlay.brush_resize_label.as_deref(),
                    clip,
                );
            }
        }
        if overlay.show_rulers {
            draw_rulers(renderer, stage, overlay, bounds);
        }
    });
}

fn draw_guides<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    overlay: &StageOverlay,
    bounds: Rectangle,
    clip: Rectangle,
) {
    let doc_w = overlay.doc_width.max(1) as f32;
    let doc_h = overlay.doc_height.max(1) as f32;
    for g in &overlay.guides {
        let color = if g.snapped {
            overlay.accent.unwrap_or(Color::WHITE)
        } else if g.locked {
            Color::from_rgba8(140, 200, 220, 0.75)
        } else {
            Color::from_rgba8(0, 212, 255, 0.90)
        };
        if m.is_rotated() {
            let (a, b) = if g.horizontal {
                let v = g.pos_px / doc_h;
                ([0.0, v], [1.0, v])
            } else {
                let u = g.pos_px / doc_w;
                ([u, 0.0], [u, 1.0])
            };
            draw_uv_segment(renderer, m, a, b, color);
        } else if g.horizontal {
            let v = g.pos_px / doc_h;
            let (_, py) = m.map([0.5, v]);
            let rect = Rectangle::new(Point::new(bounds.x, py.round()), Size::new(bounds.width, 1.0));
            if rect.intersection(&clip).is_some() {
                renderer.fill_quad(
                    Quad { bounds: rect, border: Border::default(), shadow: Shadow::default(), snap: true },
                    color,
                );
            }
        } else {
            let u = g.pos_px / doc_w;
            let (px, _) = m.map([u, 0.5]);
            let rect = Rectangle::new(Point::new(px.round(), bounds.y), Size::new(1.0, bounds.height));
            if rect.intersection(&clip).is_some() {
                renderer.fill_quad(
                    Quad { bounds: rect, border: Border::default(), shadow: Shadow::default(), snap: true },
                    color,
                );
            }
        }
    }
}

fn ruler_tick_step(px_per_doc_px: f32) -> f32 {
    let min_doc_step = 8.0 / px_per_doc_px.max(1e-3);
    for step in [1.0, 2.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0] {
        if step >= min_doc_step {
            return step;
        }
    }
    2000.0
}

fn draw_rulers<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    stage: &ImageStage,
    overlay: &StageOverlay,
    bounds: Rectangle,
) {
    let t = RULER_THICKNESS_PX;
    let bg = Color::from_rgba8(28, 30, 36, 0.94);
    let border_col = Color::from_rgba8(72, 76, 88, 0.9);
    let tick_minor = Color::from_rgba8(135, 142, 158, 0.85);
    let tick_major = Color::from_rgba8(215, 222, 236, 0.95);

    // Top horizontal ruler bar
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(bounds.x + t, bounds.y), Size::new((bounds.width - t).max(0.0), t)),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        },
        bg,
    );
    // Left vertical ruler bar
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(bounds.x, bounds.y + t), Size::new(t, (bounds.height - t).max(0.0))),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        },
        bg,
    );
    // Hairline inner borders
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(bounds.x, bounds.y + t - 1.0), Size::new(bounds.width, 1.0)),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        },
        border_col,
    );
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(bounds.x + t - 1.0, bounds.y), Size::new(1.0, bounds.height)),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        },
        border_col,
    );

    let doc_w = overlay.doc_width.max(1) as f32;
    let doc_h = overlay.doc_height.max(1) as f32;
    let px_per_doc_x = stage.draw_w / doc_w;
    let px_per_doc_y = stage.draw_h / doc_h;
    let img_x = bounds.x + (bounds.width - stage.draw_w) * 0.5 + stage.pan[0];
    let img_y = bounds.y + (bounds.height - stage.draw_h) * 0.5 + stage.pan[1];

    // Horizontal ticks
    let step_x = ruler_tick_step(px_per_doc_x);
    let start_dx = (((bounds.x + t - img_x) / px_per_doc_x.max(1e-3)) / step_x).floor() * step_x;
    let end_dx = ((bounds.x + bounds.width - img_x) / px_per_doc_x.max(1e-3)).ceil();
    let mut dx = start_dx;
    let mut guard = 0usize;
    while dx <= end_dx && guard < 400 {
        let sx = (img_x + dx * px_per_doc_x).round();
        if sx >= bounds.x + t && sx <= bounds.x + bounds.width {
            let major = ((dx / step_x).round() as i64).rem_euclid(5) == 0;
            let th = if major { 9.0 } else { 4.5 };
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(sx, bounds.y + t - th - 1.0), Size::new(1.0, th)),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                if major { tick_major } else { tick_minor },
            );
        }
        dx += step_x;
        guard += 1;
    }

    // Vertical ticks
    let step_y = ruler_tick_step(px_per_doc_y);
    let start_dy = (((bounds.y + t - img_y) / px_per_doc_y.max(1e-3)) / step_y).floor() * step_y;
    let end_dy = ((bounds.y + bounds.height - img_y) / px_per_doc_y.max(1e-3)).ceil();
    let mut dy = start_dy;
    guard = 0;
    while dy <= end_dy && guard < 400 {
        let sy = (img_y + dy * px_per_doc_y).round();
        if sy >= bounds.y + t && sy <= bounds.y + bounds.height {
            let major = ((dy / step_y).round() as i64).rem_euclid(5) == 0;
            let tw = if major { 9.0 } else { 4.5 };
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(bounds.x + t - tw - 1.0, sy), Size::new(tw, 1.0)),
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                },
                if major { tick_major } else { tick_minor },
            );
        }
        dy += step_y;
        guard += 1;
    }

    // Top-left corner square
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(bounds.x, bounds.y), Size::new(t, t)),
            border: Border { color: border_col, width: 1.0, radius: 0.0.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        bg,
    );
}

fn draw_rotated_image<Renderer>(renderer: &mut Renderer, handle: &Handle, rad: f32, bounds: Rectangle, clip: Rectangle)
where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    renderer.draw_image(
        RenderImage {
            handle: handle.clone(),
            border_radius: Default::default(),
            filter_method: image::FilterMethod::Nearest,
            rotation: Radians(rad),
            opacity: 1.0,
            snap: true,
        },
        bounds,
        clip,
    );
}

fn dot<Renderer: CoreRenderer>(renderer: &mut Renderer, x: f32, y: f32, size: f32, color: Color) {
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(x - size * 0.5, y - size * 0.5), Size::new(size, size)),
            border: Border::default(),
            shadow: Shadow::default(),
            snap: false,
        },
        color,
    );
}

/// Crosshair + ring reticle marking the Clone Stamp source.
fn draw_clone_reticle<Renderer: CoreRenderer>(renderer: &mut Renderer, m: &UvMap, uv: [f32; 2]) {
    let (px, py) = m.map(uv);
    let dark = Color::from_rgba8(18, 20, 26, 0.95);
    let light = Color::WHITE;
    let ring = 6.0_f32;
    for (w, col) in [(3.0_f32, dark), (1.5, light)] {
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(px - ring, py - ring), Size::new(ring * 2.0, ring * 2.0)),
                border: Border { color: col, width: w * 0.5 + 0.5, radius: ring.into() },
                shadow: Shadow::default(),
                snap: false,
            },
            Color::TRANSPARENT,
        );
    }
    for i in -12_i32..=12 {
        if i.abs() <= 3 {
            continue;
        }
        let t = i as f32;
        dot(renderer, px + t, py, 2.5, dark);
        dot(renderer, px, py + t, 2.5, dark);
    }
    for i in -12_i32..=12 {
        if i.abs() <= 3 {
            continue;
        }
        let t = i as f32;
        dot(renderer, px + t, py, 1.2, light);
        dot(renderer, px, py + t, 1.2, light);
    }
}

fn draw_transform_box<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    tbox: &photon_painter_ui_kit::TransformOverlaySpec,
    accent: Color,
) {
    let dark = Color::from_rgba8(18, 20, 26, 0.95);
    let corners = tbox.corners_uv;
    for i in 0..4 {
        draw_uv_segment(renderer, m, corners[i], corners[(i + 1) % 4], accent);
    }
    // Stem from top-center handle to rotation handle.
    draw_uv_segment(renderer, m, tbox.handles_uv[1], tbox.rotate_handle_uv, accent);

    // 8 scale handles (TL, T, TR, R, BR, B, BL, L).
    for &h_uv in &tbox.handles_uv {
        let (px, py) = m.map(h_uv);
        let size = 8.0_f32;
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(px - size * 0.5, py - size * 0.5), Size::new(size, size)),
                border: Border { color: accent, width: 1.5, radius: 1.0.into() },
                shadow: Shadow::default(),
                snap: true,
            },
            Color::WHITE,
        );
    }

    // Rotation handle (circular knob).
    let (rx, ry) = m.map(tbox.rotate_handle_uv);
    let r = 5.0_f32;
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(rx - r, ry - r), Size::new(r * 2.0, r * 2.0)),
            border: Border { color: Color::WHITE, width: 1.5, radius: r.into() },
            shadow: Shadow::default(),
            snap: false,
        },
        accent,
    );

    // Pivot reticle (ring + crosshair).
    let (px, py) = m.map(tbox.pivot_uv);
    let pr = 5.0_f32;
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(px - pr, py - pr), Size::new(pr * 2.0, pr * 2.0)),
            border: Border { color: dark, width: 2.0, radius: pr.into() },
            shadow: Shadow::default(),
            snap: false,
        },
        Color::from_rgba(1.0, 1.0, 1.0, 0.85),
    );
    for i in -8_i32..=8 {
        if i.abs() <= 2 {
            continue;
        }
        let t = i as f32;
        dot(renderer, px + t, py, 1.5, dark);
        dot(renderer, px, py + t, 1.5, dark);
    }
}

fn draw_warp_overlay<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    warp: &photon_painter_ui_kit::transform_overlay::WarpOverlaySpec,
    accent: Color,
) {
    let curve_col = Color::from_rgba(accent.r, accent.g, accent.b, 0.92);
    let arm_col = Color::from_rgba(accent.r, accent.g, accent.b, 0.55);
    for curve in &warp.grid_curves_uv {
        for pair in curve.windows(2) {
            draw_uv_segment(renderer, m, pair[0], pair[1], curve_col);
        }
    }
    const TANGENT_ARMS: [(usize, usize); 8] = [(0, 1), (0, 4), (3, 2), (3, 7), (12, 8), (12, 13), (15, 11), (15, 14)];
    for (a, b) in TANGENT_ARMS {
        draw_uv_segment(renderer, m, warp.points_uv[a], warp.points_uv[b], arm_col);
    }
    for (idx, &uv) in warp.points_uv.iter().enumerate() {
        let is_corner = matches!(idx, 0 | 3 | 12 | 15);
        let (px, py) = m.map(uv);
        let size = if is_corner { 8.0_f32 } else { 7.0_f32 };
        let half = size * 0.5;
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(px - half, py - half), Size::new(size, size)),
                border: Border { color: accent, width: 1.5, radius: if is_corner { 1.0.into() } else { half.into() } },
                shadow: Shadow::default(),
                snap: !is_corner,
            },
            if is_corner { Color::WHITE } else { Color::from_rgba(0.95, 0.97, 1.0, 0.92) },
        );
    }
}

fn draw_symmetry_and_stabilizer_overlays<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    overlay: &StageOverlay,
    stage: &ImageStage,
) {
    if !overlay.assistant_polylines_uv.is_empty() || !overlay.assistant_handles_uv.is_empty() {
        draw_drawing_assistants(renderer, m, &overlay.assistant_polylines_uv, &overlay.assistant_handles_uv);
    }
    if !overlay.symmetry_lines_uv.is_empty() {
        draw_symmetry_axes(renderer, m, &overlay.symmetry_lines_uv, overlay.symmetry_center_uv);
    }
    if let Some((tip_uv, raw_uv, delay_px)) = overlay.stabilizer_tether {
        let px_per_doc = stage.draw_w / (overlay.doc_width.max(1) as f32);
        draw_stabilizer_tether(renderer, m, tip_uv, raw_uv, delay_px, px_per_doc);
    }
}

fn draw_canvas_aids_underlay<Renderer>(
    renderer: &mut Renderer,
    stage: &ImageStage,
    m: &UvMap,
    overlay: &StageOverlay,
    bounds: Rectangle,
    img_bounds: Rectangle,
    clip: Rectangle,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    if overlay.wrap_around {
        draw_wrap_around_tiles(renderer, stage, bounds, img_bounds, clip);
    }
    if !overlay.reference_images.is_empty() {
        draw_reference_images(renderer, m, stage.rad, &overlay.reference_images, clip);
    }
}

fn draw_reference_images<Renderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    rad: f32,
    refs: &[StageReferenceImage],
    clip: Rectangle,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    for r in refs {
        let [u0, v0, u1, v1] = r.rect_uv;
        let (x0, y0) = m.map([u0, v0]);
        let (x1, y1) = m.map([u1, v1]);
        let left = x0.min(x1);
        let top = y0.min(y1);
        let w = (x1 - x0).abs().max(2.0);
        let h = (y1 - y0).abs().max(2.0);
        let rb = Rectangle::new(Point::new(left, top), Size::new(w, h));
        if rb.intersection(&clip).is_none() {
            continue;
        }
        renderer.draw_image(
            RenderImage {
                handle: r.handle.clone(),
                border_radius: Default::default(),
                filter_method: image::FilterMethod::Linear,
                rotation: Radians(rad),
                opacity: r.opacity.clamp(0.05, 1.0),
                snap: true,
            },
            rb,
            clip,
        );
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(left - 1.0, top - 1.0), Size::new(w + 2.0, h + 2.0)),
                border: Border { color: Color::from_rgba8(24, 30, 40, 0.78), width: 1.5, radius: 2.0.into() },
                shadow: Shadow::default(),
                snap: true,
            },
            Color::TRANSPARENT,
        );
    }
}

fn draw_wrap_around_tiles<Renderer>(
    renderer: &mut Renderer,
    stage: &ImageStage,
    bounds: Rectangle,
    img_bounds: Rectangle,
    clip: Rectangle,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    for dy in -1..=1 {
        for dx in -1..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let ox = (dx as f32) * img_bounds.width;
            let oy = (dy as f32) * img_bounds.height;
            let tb = Rectangle::new(Point::new(img_bounds.x + ox, img_bounds.y + oy), img_bounds.size());
            if tb.intersection(&clip).is_none() {
                continue;
            }
            renderer.draw_image(
                RenderImage {
                    handle: stage.overview.clone(),
                    border_radius: Default::default(),
                    filter_method: image::FilterMethod::Linear,
                    rotation: Radians(stage.rad),
                    opacity: 0.90,
                    snap: true,
                },
                tb,
                clip,
            );
            for tile in &stage.tiles {
                let tile_b = Rectangle::new(
                    Point::new(bounds.x + tile.rel_x + ox, bounds.y + tile.rel_y + oy),
                    Size::new(tile.width, tile.height),
                );
                if tile_b.intersection(&clip).is_none() {
                    continue;
                }
                renderer.draw_image(
                    RenderImage {
                        handle: tile.handle.clone(),
                        border_radius: Default::default(),
                        filter_method: image::FilterMethod::Linear,
                        rotation: Radians(stage.rad),
                        opacity: 0.90,
                        snap: true,
                    },
                    tile_b,
                    clip,
                );
            }
        }
    }
    renderer.fill_quad(
        Quad {
            bounds: img_bounds,
            border: Border { color: Color::from_rgba8(110, 196, 255, 0.72), width: 1.0, radius: 0.0.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        Color::TRANSPARENT,
    );
}

fn draw_drawing_assistants<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    polylines: &[Vec<[f32; 2]>],
    handles: &[[f32; 2]],
) {
    let halo = Color::from_rgba8(14, 24, 30, 0.55);
    let guide_col = Color::from_rgba8(78, 224, 196, 0.90);
    for poly in polylines {
        for pair in poly.windows(2) {
            let (x0, y0) = m.map(pair[0]);
            let (x1, y1) = m.map(pair[1]);
            let dist = (x1 - x0).hypot(y1 - y0);
            let steps = (dist / 2.2).ceil().clamp(1.0, 220.0) as usize;
            for i in 0..=steps {
                let t = (i as f32) / (steps as f32);
                let px = x0 + (x1 - x0) * t;
                let py = y0 + (y1 - y0) * t;
                dot(renderer, px, py, 2.2, halo);
                dot(renderer, px, py, 1.3, guide_col);
            }
        }
    }
    for &h_uv in handles {
        let (hx, hy) = m.map(h_uv);
        let r = 4.0_f32;
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(hx - r, hy - r), Size::new(r * 2.0, r * 2.0)),
                border: Border { color: halo, width: 1.5, radius: r.into() },
                shadow: Shadow::default(),
                snap: false,
            },
            guide_col,
        );
    }
}

fn draw_symmetry_axes<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    segments: &[([f32; 2], [f32; 2])],
    center_uv: Option<[f32; 2]>,
) {
    let dark = Color::from_rgba8(18, 22, 32, 0.72);
    let axis_col = Color::from_rgba8(92, 198, 255, 0.92);
    for &(a, b) in segments {
        let (x0, y0) = m.map(a);
        let (x1, y1) = m.map(b);
        let dist = (x1 - x0).hypot(y1 - y0);
        let steps = (dist / 2.5).ceil().clamp(1.0, 256.0) as usize;
        for i in 0..=steps {
            let t = (i as f32) / (steps as f32);
            let px = x0 + (x1 - x0) * t;
            let py = y0 + (y1 - y0) * t;
            let dash_on = ((t * dist / 6.0) as usize).is_multiple_of(2);
            dot(renderer, px, py, 2.5, dark);
            if dash_on {
                dot(renderer, px, py, 1.4, axis_col);
            }
        }
    }
    if let Some(c_uv) = center_uv {
        let (cx, cy) = m.map(c_uv);
        let r = 4.5_f32;
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(cx - r, cy - r), Size::new(r * 2.0, r * 2.0)),
                border: Border { color: dark, width: 1.5, radius: r.into() },
                shadow: Shadow::default(),
                snap: false,
            },
            axis_col,
        );
    }
}

fn draw_stabilizer_tether<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    tip_uv: [f32; 2],
    raw_uv: [f32; 2],
    delay_px: f32,
    px_per_doc: f32,
) {
    let (tx, ty) = m.map(tip_uv);
    let (rx, ry) = m.map(raw_uv);
    let dark = Color::from_rgba8(14, 18, 26, 0.72);
    let accent = Color::from_rgba8(120, 210, 255, 0.92);

    // Draw deadzone delay circle around smoothed tip when Weighted delay > 0.
    let delay_r = delay_px * px_per_doc;
    if delay_r >= 2.5 {
        let steps = ((std::f32::consts::TAU * delay_r) / 3.5).ceil().clamp(24.0, 96.0) as usize;
        for i in 0..steps {
            let a = std::f32::consts::TAU * (i as f32) / (steps as f32);
            let px = tx + delay_r * a.cos();
            let py = ty + delay_r * a.sin();
            dot(renderer, px, py, 2.0, dark);
            if i % 2 == 0 {
                dot(renderer, px, py, 1.1, Color::from_rgba8(240, 248, 255, 0.78));
            }
        }
    }

    // Draw tether string from smoothed brush tip to raw pointer.
    let dist = (rx - tx).hypot(ry - ty);
    if dist >= 1.5 {
        let steps = (dist / 2.2).ceil().clamp(2.0, 128.0) as usize;
        for i in 0..=steps {
            let t = (i as f32) / (steps as f32);
            let px = tx + (rx - tx) * t;
            let py = ty + (ry - ty) * t;
            dot(renderer, px, py, 2.0, dark);
            dot(renderer, px, py, 1.1, accent);
        }
        dot(renderer, tx, ty, 3.2, dark);
        dot(renderer, tx, ty, 2.0, accent);
    }
}

fn should_hide_os_cursor_for_brush(interaction: mouse::Interaction, overlay: Option<&StageOverlay>) -> bool {
    interaction == mouse::Interaction::Crosshair
        && overlay.is_some_and(|ov| ov.brush_cursor.is_some() && ov.brush_resize_anchor_stage.is_none())
}

fn draw_brush_cursor<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    center: Point,
    spec: photon_painter_ui_kit::BrushCursorSpec,
    px_per_doc: f32,
    stage: &ImageStage,
    clip: Rectangle,
) {
    let (rx, ry) = spec.screen_radii(px_per_doc);
    let tip_angle = if stage.mirror_h { -spec.angle_deg.to_radians() } else { spec.angle_deg.to_radians() };
    let rot = tip_angle + stage.rad;
    let dark = Color::from_rgba8(16, 18, 24, 0.85);
    let light = Color::from_rgba8(255, 255, 255, 0.92);

    // PhotoCraft #13602: when brush diameter < 4 px (radius < 2 px), draw a 4-arm crosshair with a center gap.
    if rx.max(ry) < 2.0 {
        let gap = 3.0_f32;
        let arm = 6.0_f32;
        let arms = [
            Rectangle::new(Point::new(center.x - gap - arm, center.y - 0.5), Size::new(arm, 1.0)),
            Rectangle::new(Point::new(center.x + gap, center.y - 0.5), Size::new(arm, 1.0)),
            Rectangle::new(Point::new(center.x - 0.5, center.y - gap - arm), Size::new(1.0, arm)),
            Rectangle::new(Point::new(center.x - 0.5, center.y + gap), Size::new(1.0, arm)),
        ];
        for r in arms {
            let outline = Rectangle::new(Point::new(r.x - 0.5, r.y - 0.5), Size::new(r.width + 1.0, r.height + 1.0));
            renderer.fill_quad(
                Quad { bounds: outline, border: Border::default(), shadow: Shadow::default(), snap: true },
                dark,
            );
            renderer
                .fill_quad(Quad { bounds: r, border: Border::default(), shadow: Shadow::default(), snap: true }, light);
        }
        return;
    }

    if !spec.is_square && (rx - ry).abs() < 0.75 {
        // Crisp continuous GPU circle using 2 concentric hollow border quads (zero dotted beads).
        let outer_r = rx + 0.75;
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(
                    Point::new(center.x - outer_r, center.y - outer_r),
                    Size::new(outer_r * 2.0, outer_r * 2.0),
                ),
                border: Border { color: dark, width: 2.0, radius: outer_r.into() },
                shadow: Shadow::default(),
                snap: false,
            },
            Color::TRANSPARENT,
        );
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(center.x - rx, center.y - rx), Size::new(rx * 2.0, rx * 2.0)),
                border: Border { color: light, width: 1.0, radius: rx.into() },
                shadow: Shadow::default(),
                snap: false,
            },
            Color::TRANSPARENT,
        );
    } else if spec.is_square && rot.abs() < 1e-4 {
        let (ox, oy) = (rx + 0.75, ry + 0.75);
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(center.x - ox, center.y - oy), Size::new(ox * 2.0, oy * 2.0)),
                border: Border { color: dark, width: 2.0, radius: 0.0.into() },
                shadow: Shadow::default(),
                snap: false,
            },
            Color::TRANSPARENT,
        );
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(center.x - rx, center.y - ry), Size::new(rx * 2.0, ry * 2.0)),
                border: Border { color: light, width: 1.0, radius: 0.0.into() },
                shadow: Shadow::default(),
                snap: false,
            },
            Color::TRANSPARENT,
        );
    } else if spec.is_square {
        draw_rotated_square_outline(renderer, center, rx, ry, rot, dark, light, clip);
    } else {
        draw_ellipse_outline(renderer, center, rx, ry, rot, dark, light, clip);
    }
    if rx.max(ry) >= 2.0 {
        let (r_dark, r_light) = if rx >= 8.0 { (2.2, 1.1) } else { (1.7, 0.85) };
        dot(renderer, center.x, center.y, r_dark, dark);
        dot(renderer, center.x, center.y, r_light, light);
    } else {
        draw_tiny_brush_crosshair(renderer, center, rx, dark, light, clip);
    }
}

/// Crisp 4-arm center crosshair with a clear gap, keeping sub-4 px tips findable on canvas.
fn draw_tiny_brush_crosshair<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    center: Point,
    radius: f32,
    dark: Color,
    light: Color,
    clip: Rectangle,
) {
    let gap = (radius + 2.75).max(3.5);
    let arm = 3.0;
    for (thickness, color) in [(2.0, dark), (1.0, light)] {
        let half = thickness * 0.5;
        let bars = [
            (center.x + gap, center.y - half, arm, thickness),
            (center.x - gap - arm, center.y - half, arm, thickness),
            (center.x - half, center.y + gap, thickness, arm),
            (center.x - half, center.y - gap - arm, thickness, arm),
        ];
        for (x, y, w, h) in bars {
            if in_clip_margin(x, y, clip) || in_clip_margin(x + w, y + h, clip) {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(Point::new(x, y), Size::new(w, h)),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: false,
                    },
                    color,
                );
            }
        }
    }
}

fn in_clip_margin(px: f32, py: f32, clip: Rectangle) -> bool {
    px >= clip.x - 4.0 && py >= clip.y - 4.0 && px <= clip.x + clip.width + 4.0 && py <= clip.y + clip.height + 4.0
}

#[allow(clippy::too_many_arguments)]
fn draw_rotated_square_outline<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    center: Point,
    rx: f32,
    ry: f32,
    rot: f32,
    dark: Color,
    light: Color,
    clip: Rectangle,
) {
    let (sin_r, cos_r) = rot.sin_cos();
    let corners = [(-rx, -ry), (rx, -ry), (rx, ry), (-rx, ry)]
        .map(|(lx, ly)| (center.x + lx * cos_r - ly * sin_r, center.y + lx * sin_r + ly * cos_r));
    for (size, col) in [(2.2, dark), (1.1, light)] {
        for i in 0..4 {
            let (x0, y0) = corners[i];
            let (x1, y1) = corners[(i + 1) % 4];
            let dist = (x1 - x0).hypot(y1 - y0);
            let steps = dist.ceil().clamp(4.0, 1024.0) as usize;
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                let px = x0 + (x1 - x0) * t;
                let py = y0 + (y1 - y0) * t;
                if in_clip_margin(px, py, clip) {
                    dot(renderer, px, py, size, col);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ellipse_outline<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    center: Point,
    rx: f32,
    ry: f32,
    rot: f32,
    dark: Color,
    light: Color,
    clip: Rectangle,
) {
    let (sin_r, cos_r) = rot.sin_cos();
    let approx_perim = std::f32::consts::PI * (3.0 * (rx + ry) - ((3.0 * rx + ry) * (rx + 3.0 * ry)).sqrt());
    let steps = approx_perim.ceil().clamp(36.0, 2048.0) as usize;
    for (size, col) in [(2.2, dark), (1.1, light)] {
        for i in 0..steps {
            let theta = std::f32::consts::TAU * (i as f32) / (steps as f32);
            let lx = rx * theta.cos();
            let ly = ry * theta.sin();
            let px = center.x + lx * cos_r - ly * sin_r;
            let py = center.y + lx * sin_r + ly * cos_r;
            if in_clip_margin(px, py, clip) {
                dot(renderer, px, py, size, col);
            }
        }
    }
}

fn draw_brush_resize_overlay<Renderer>(
    renderer: &mut Renderer,
    center: Point,
    spec: photon_painter_ui_kit::BrushCursorSpec,
    px_per_doc: f32,
    label: Option<&str>,
    clip: Rectangle,
) where
    Renderer: CoreRenderer + TextRenderer<Font = iced::Font>,
{
    let dark = Color::from_rgba8(16, 18, 24, 0.90);
    let light = Color::from_rgba8(255, 255, 255, 0.96);
    for (w, h, col) in [(9.0, 2.5, dark), (2.5, 9.0, dark), (7.0, 1.2, light), (1.2, 7.0, light)] {
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(center.x - w * 0.5, center.y - h * 0.5), Size::new(w, h)),
                border: Border::default(),
                shadow: Shadow::default(),
                snap: false,
            },
            col,
        );
    }

    let Some(text_str) = label.filter(|s| !s.trim().is_empty()) else {
        return;
    };
    let font_size = 11.5_f32;
    let para = Renderer::Paragraph::with_text(text::Text {
        content: text_str,
        bounds: Size::INFINITE,
        size: iced::Pixels(font_size),
        line_height: text::LineHeight::default(),
        font: renderer.default_font(),
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::default(),
        wrapping: text::Wrapping::None,
    });
    let text_bounds = para.min_bounds();
    let pad_x = 6.0_f32;
    let pad_y = 3.0_f32;
    let badge_w = (text_bounds.width + pad_x * 2.0).ceil();
    let badge_h = (text_bounds.height + pad_y * 2.0).ceil();

    let (rx, ry) = spec.screen_radii(px_per_doc);
    let offset = rx.max(ry) * 0.72 + 8.0;
    let min_x = clip.x + 4.0;
    let max_x = (clip.x + clip.width - badge_w - 4.0).max(min_x);
    let min_y = clip.y + 4.0;
    let max_y = (clip.y + clip.height - badge_h - 4.0).max(min_y);
    let bx = (center.x + offset).clamp(min_x, max_x).round();
    let by = (center.y - offset - badge_h).clamp(min_y, max_y).round();

    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(bx, by), Size::new(badge_w, badge_h)),
            border: Border { color: Color::from_rgba8(255, 255, 255, 0.22), width: 1.0, radius: 4.0.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        Color::from_rgba8(20, 22, 28, 0.88),
    );
    renderer.fill_text(
        text::Text {
            content: text_str.to_string(),
            bounds: Size::new(text_bounds.width + 2.0, text_bounds.height + 2.0),
            size: iced::Pixels(font_size),
            line_height: text::LineHeight::default(),
            font: renderer.default_font(),
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::default(),
            wrapping: text::Wrapping::None,
        },
        Point::new(bx + pad_x, by + pad_y),
        Color::from_rgba8(245, 247, 250, 0.98),
        clip,
    );
}

fn draw_dashed_preview<Renderer: CoreRenderer>(renderer: &mut Renderer, m: &UvMap, points: &[[f32; 2]], color: Color) {
    let mut phase = 0.0;
    for pair in points.windows(2) {
        let (x0, y0) = m.map(pair[0]);
        let (x1, y1) = m.map(pair[1]);
        let distance = (x1 - x0).hypot(y1 - y0);
        let steps = (distance / 1.2).ceil().clamp(1.0, 512.0) as usize;
        for i in 0..steps {
            let t = i as f32 / steps as f32;
            if (phase + distance * t) % 10.0 < 5.0 {
                dot(renderer, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, 1.5, color);
            }
        }
        phase = (phase + distance) % 10.0;
    }
}

fn draw_gradient_widget<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    gw: &StageGradientWidget,
    border_col: Color,
) {
    let halo = Color::from_rgba(0.0, 0.0, 0.0, 0.55);
    draw_uv_segment_duo(renderer, m, gw.start_uv, gw.end_uv, 2.0, Color::WHITE, halo);
    for &mp in &gw.midpoints {
        let uv = [
            gw.start_uv[0] + (gw.end_uv[0] - gw.start_uv[0]) * mp,
            gw.start_uv[1] + (gw.end_uv[1] - gw.start_uv[1]) * mp,
        ];
        let (px, py) = m.map(uv);
        renderer.fill_quad(
            Quad {
                bounds: Rectangle { x: px - 3.0, y: py - 3.0, width: 6.0, height: 6.0 },
                border: Border { color: Color::from_rgba(0.0, 0.0, 0.0, 0.7), width: 1.0, radius: 3.0.into() },
                ..Quad::default()
            },
            Color::WHITE,
        );
    }
    for (idx, &(pos, col)) in gw.stops.iter().enumerate() {
        let uv = [
            gw.start_uv[0] + (gw.end_uv[0] - gw.start_uv[0]) * pos,
            gw.start_uv[1] + (gw.end_uv[1] - gw.start_uv[1]) * pos,
        ];
        let (px, py) = m.map(uv);
        let active = gw.active_stop == Some(idx);
        let r = if active { 6.0 } else { 5.0 };
        renderer.fill_quad(
            Quad {
                bounds: Rectangle { x: px - r, y: py - r, width: r * 2.0, height: r * 2.0 },
                border: Border {
                    color: if active { border_col } else { Color::WHITE },
                    width: if active { 2.0 } else { 1.5 },
                    radius: r.into(),
                },
                ..Quad::default()
            },
            crate::theme::to_iced_color(photon_painter_engine_ui::Rgba8::rgb(col.r, col.g, col.b)),
        );
    }
    draw_uv_marker(renderer, m, gw.start_uv, 9.0, true, true, border_col);
    draw_uv_marker(renderer, m, gw.end_uv, 9.0, false, true, border_col);
}

fn draw_crop_overlay<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    draw_w: f32,
    draw_h: f32,
    uv_opt: Option<[f32; 4]>,
    accent: Color,
) {
    let Some(uv) = uv_opt else {
        return;
    };
    let l = uv[0].min(uv[2]);
    let r = uv[0].max(uv[2]);
    let t = uv[1].min(uv[3]);
    let b = uv[1].max(uv[3]);
    let sl = l.clamp(0.0, 1.0);
    let sr = r.clamp(0.0, 1.0);
    let st = t.clamp(0.0, 1.0);
    let sb = b.clamp(0.0, 1.0);
    let shade = Color::from_rgba(0.0, 0.0, 0.0, 0.52);

    // 1. Dimmed outside shade over canvas area outside the crop frame (4 non-overlapping regions when unrotated)
    if !m.is_rotated() {
        let rects = [[0.0, 0.0, 1.0, st], [0.0, sb, 1.0, 1.0], [0.0, st, sl, sb], [sr, st, 1.0, sb]];
        for [rx0, ry0, rx1, ry1] in rects {
            let rw = (rx1 - rx0) * draw_w;
            let rh = (ry1 - ry0) * draw_h;
            if rw > 0.5 && rh > 0.5 {
                let (px, py) = m.map([rx0, ry0]);
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(Point::new(px, py), Size::new(rw, rh)),
                        border: Border::default(),
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    shade,
                );
            }
        }
    }

    // 2. High-contrast rule-of-thirds grid inside crop frame (dark backing + crisp light line)
    let grid_dark = Color::from_rgba(0.0, 0.0, 0.0, 0.34);
    let grid_light = Color::from_rgba(1.0, 1.0, 1.0, 0.62);
    let third_x1 = l + (r - l) / 3.0;
    let third_x2 = l + (r - l) * (2.0 / 3.0);
    let third_y1 = t + (b - t) / 3.0;
    let third_y2 = t + (b - t) * (2.0 / 3.0);
    for (p0, p1) in [
        ([third_x1, t], [third_x1, b]),
        ([third_x2, t], [third_x2, b]),
        ([l, third_y1], [r, third_y1]),
        ([l, third_y2], [r, third_y2]),
    ] {
        draw_uv_segment_width(renderer, m, p0, p1, 2.2, grid_dark);
        draw_uv_segment_width(renderer, m, p0, p1, 1.0, grid_light);
    }

    // 3. High-contrast dual-stroke frame border (visible on both white and black canvases; accent tint when extending outside)
    let extends_outside = l < -1e-4 || t < -1e-4 || r > 1.0 + 1e-4 || b > 1.0 + 1e-4;
    let corners = [[l, t], [r, t], [r, b], [l, b], [l, t]];
    let outer_col = if extends_outside {
        Color::from_rgba(accent.r, accent.g, accent.b, 0.90)
    } else {
        Color::from_rgba(0.0, 0.0, 0.0, 0.65)
    };
    let frame_col = Color::from_rgba(1.0, 1.0, 1.0, 0.96);
    for pair in corners.windows(2) {
        draw_uv_segment_width(renderer, m, pair[0], pair[1], 3.0, outer_col);
        draw_uv_segment_width(renderer, m, pair[0], pair[1], 1.5, frame_col);
    }

    // 4. Eight resize handles (corners + edge midpoints)
    let mx = (l + r) * 0.5;
    let my = (t + b) * 0.5;
    let handles = [[l, t], [mx, t], [r, t], [r, my], [r, b], [mx, b], [l, b], [l, my]];
    let hs = 8.0f32;
    let half = hs * 0.5;
    let handle_border = Color::from_rgba(accent.r, accent.g, accent.b, 0.95);
    for uv_pt in handles {
        let (hx, hy) = m.map(uv_pt);
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(Point::new(hx - half, hy - half), Size::new(hs, hs)),
                border: Border { color: handle_border, width: 1.5, radius: 1.0.into() },
                shadow: Shadow::default(),
                snap: true,
            },
            Color::WHITE,
        );
    }
}

fn draw_uv_segment<Renderer: CoreRenderer>(renderer: &mut Renderer, m: &UvMap, a: [f32; 2], b: [f32; 2], color: Color) {
    draw_uv_segment_width(renderer, m, a, b, 1.5, color);
}

fn draw_uv_segment_width<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    color: Color,
) {
    let (x0, y0) = m.map(a);
    let (x1, y1) = m.map(b);
    let dist = (x1 - x0).hypot(y1 - y0);
    let step_px = (width * 0.65).max(1.0);
    let steps = (dist / step_px).ceil().clamp(1.0, 512.0) as usize;
    for i in 0..=steps {
        let t = (i as f32) / (steps as f32);
        dot(renderer, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, width, color);
    }
}

fn draw_uv_segment_duo<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    a: [f32; 2],
    b: [f32; 2],
    width: f32,
    core: Color,
    halo: Color,
) {
    draw_uv_segment_width(renderer, m, a, b, width + 1.4, halo);
    draw_uv_segment_width(renderer, m, a, b, width, core);
}

fn draw_vector_marker<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    marker: StageAnchorMarker,
    accent: Color,
) {
    let size = if marker.is_handle {
        if marker.selected { 10.0 } else { 8.5 }
    } else if marker.selected {
        12.0
    } else {
        10.0
    };
    let (px, py) = m.map(marker.pos_uv);
    let round = marker.is_handle || marker.smooth;
    let outer_size = size + 2.5;
    let outer_half = outer_size * 0.5;
    let outer_radius = if round { outer_size * 0.5 } else { 2.0 };
    // High-contrast dark outer halo so nodes/handles remain legible on both white and dark canvases.
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(px - outer_half, py - outer_half), Size::new(outer_size, outer_size)),
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: outer_radius.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        Color::from_rgba(0.0, 0.0, 0.0, 0.62),
    );
    let half = size * 0.5;
    let inner_radius = if round { size * 0.5 } else { 1.5 };
    let (fill, border_color, border_width) = if marker.is_handle {
        if marker.selected { (Color::WHITE, accent, 2.0) } else { (accent, Color::WHITE, 1.5) }
    } else if marker.selected {
        (accent, Color::WHITE, 2.0)
    } else {
        (Color::WHITE, accent, 2.0)
    };
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(px - half, py - half), Size::new(size, size)),
            border: Border { color: border_color, width: border_width, radius: inner_radius.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        fill,
    );
}

fn draw_uv_marker<Renderer: CoreRenderer>(
    renderer: &mut Renderer,
    m: &UvMap,
    uv: [f32; 2],
    size: f32,
    selected: bool,
    smooth: bool,
    accent: Color,
) {
    let (px, py) = m.map(uv);
    let half = size * 0.5;
    renderer.fill_quad(
        Quad {
            bounds: Rectangle::new(Point::new(px - half, py - half), Size::new(size, size)),
            border: Border {
                color: if selected { Color::WHITE } else { accent },
                width: 1.5,
                radius: if smooth { (size * 0.5).into() } else { 0.0.into() },
            },
            shadow: Shadow::default(),
            snap: true,
        },
        if selected { accent } else { Color::WHITE },
    );
}

#[derive(Clone, Debug)]
struct TransformQuadProgram {
    quad: StageTransformQuad,
    draw_w: f32,
    draw_h: f32,
    pan: [f32; 2],
    rad: f32,
    mirror_h: bool,
}

#[derive(Clone, Debug)]
struct WarpMeshBuffers {
    vertex_bytes: Vec<u8>,
    index_bytes: Vec<u8>,
    index_count: u32,
}

#[derive(Clone, Debug)]
struct TransformQuadPrimitive {
    quad: StageTransformQuad,
    dst_corners_local: [[f32; 2]; 4],
    warp_mesh: Option<WarpMeshBuffers>,
}

fn build_warp_mesh_buffers(grid: &StageWarpGrid, m: &UvMap, bounds_origin: Point) -> Option<WarpMeshBuffers> {
    let cols = grid.cols as usize;
    let rows = grid.rows as usize;
    let expected = (cols + 1).checked_mul(rows + 1)?;
    if cols == 0 || rows == 0 || grid.pos_doc_uv.len() != expected || grid.src_uv.len() != expected {
        return None;
    }
    let mut vertex_bytes = Vec::with_capacity(expected * 16);
    for (p_uv, s_uv) in grid.pos_doc_uv.iter().zip(grid.src_uv.iter()) {
        let (sx, sy) = m.map(*p_uv);
        let lx = sx - bounds_origin.x;
        let ly = sy - bounds_origin.y;
        for f in [lx, ly, s_uv[0], s_uv[1]] {
            vertex_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }
    let idx_count = cols * rows * 6;
    let mut index_bytes = Vec::with_capacity(idx_count * 4);
    let stride = (cols + 1) as u32;
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let i00 = r * stride + c;
            let i10 = i00 + 1;
            let i01 = i00 + stride;
            let i11 = i01 + 1;
            for idx in [i00, i10, i11, i00, i11, i01] {
                index_bytes.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }
    Some(WarpMeshBuffers { vertex_bytes, index_bytes, index_count: idx_count as u32 })
}

impl<Message> shader::Program<Message> for TransformQuadProgram {
    type State = ();
    type Primitive = TransformQuadPrimitive;

    fn draw(&self, _state: &(), _cursor: mouse::Cursor, bounds: Rectangle) -> Self::Primitive {
        let (sin, cos) = self.rad.sin_cos();
        let m = UvMap {
            cx: bounds.x + bounds.width * 0.5 + self.pan[0],
            cy: bounds.y + bounds.height * 0.5 + self.pan[1],
            draw_w: self.draw_w,
            draw_h: self.draw_h,
            cos,
            sin,
            mirror_h: self.mirror_h,
        };
        let dst_corners_local = self.quad.corners_uv.map(|uv| {
            let (sx, sy) = m.map(uv);
            [sx - bounds.x, sy - bounds.y]
        });
        let warp_mesh = self.quad.warp_grid.as_ref().and_then(|g| build_warp_mesh_buffers(g, &m, bounds.position()));
        TransformQuadPrimitive { quad: self.quad.clone(), dst_corners_local, warp_mesh }
    }
}

struct TransformQuadPipeline {
    pipeline: wgpu::RenderPipeline,
    warp_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    is_srgb: bool,
    cached_source_id: Option<u64>,
    cached_texture_bind_group: Option<wgpu::BindGroup>,
    _cached_texture: Option<wgpu::Texture>,
    warp_vertex_buffer: Option<(wgpu::Buffer, usize)>,
    warp_index_buffer: Option<(wgpu::Buffer, usize)>,
    warp_index_count: u32,
    active_draw: bool,
}

const TRANSFORM_QUAD_WGSL: &str = r#"
struct Uniforms {
    aabb_min_max: vec4<f32>,
    tex_uv_rect: vec4<f32>,
    h_col0: vec4<f32>,
    h_col1: vec4<f32>,
    h_col2: vec4<f32>,
    bounds_size: vec2<f32>,
    opacity: f32,
    nearest: u32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var u_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local_pos: vec2<f32>,
};

struct WarpVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) unit_uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let px = mix(u.aabb_min_max.x, u.aabb_min_max.z, c.x);
    let py = mix(u.aabb_min_max.y, u.aabb_min_max.w, c.y);
    let nx = (px / max(u.bounds_size.x, 1.0)) * 2.0 - 1.0;
    let ny = 1.0 - (py / max(u.bounds_size.y, 1.0)) * 2.0;
    var out: VsOut;
    out.pos = vec4<f32>(nx, ny, 0.0, 1.0);
    out.local_pos = vec2<f32>(px, py);
    return out;
}

@vertex
fn vs_warp_main(@location(0) local_pos: vec2<f32>, @location(1) unit_uv: vec2<f32>) -> WarpVsOut {
    let nx = (local_pos.x / max(u.bounds_size.x, 1.0)) * 2.0 - 1.0;
    let ny = 1.0 - (local_pos.y / max(u.bounds_size.y, 1.0)) * 2.0;
    var out: WarpVsOut;
    out.pos = vec4<f32>(nx, ny, 0.0, 1.0);
    out.unit_uv = unit_uv;
    return out;
}

fn sample_unit_uv(unit_uv: vec2<f32>) -> vec4<f32> {
    if (unit_uv.x < 0.0 || unit_uv.x > 1.0 || unit_uv.y < 0.0 || unit_uv.y > 1.0) {
        discard;
    }
    let tex_uv = mix(u.tex_uv_rect.xy, u.tex_uv_rect.zw, unit_uv);
    let dims_i = vec2<i32>(textureDimensions(u_tex));
    let max_i = dims_i - vec2<i32>(1, 1);
    let px = tex_uv * vec2<f32>(dims_i) - vec2<f32>(0.5, 0.5);

    if (u.nearest != 0u) {
        let coord = clamp(vec2<i32>(round(px)), vec2<i32>(0, 0), max_i);
        let c = textureLoad(u_tex, coord, 0);
        let a = c.a * u.opacity;
        return vec4<f32>(c.rgb * a, a);
    }

    let p0 = vec2<i32>(floor(px));
    let f = px - vec2<f32>(p0);
    let c00 = textureLoad(u_tex, clamp(p0, vec2<i32>(0, 0), max_i), 0);
    let c10 = textureLoad(u_tex, clamp(p0 + vec2<i32>(1, 0), vec2<i32>(0, 0), max_i), 0);
    let c01 = textureLoad(u_tex, clamp(p0 + vec2<i32>(0, 1), vec2<i32>(0, 0), max_i), 0);
    let c11 = textureLoad(u_tex, clamp(p0 + vec2<i32>(1, 1), vec2<i32>(0, 0), max_i), 0);

    let w00 = (1.0 - f.x) * (1.0 - f.y);
    let w10 = f.x * (1.0 - f.y);
    let w01 = (1.0 - f.x) * f.y;
    let w11 = f.x * f.y;

    let prgb = c00.rgb * (c00.a * w00)
        + c10.rgb * (c10.a * w10)
        + c01.rgb * (c01.a * w01)
        + c11.rgb * (c11.a * w11);
    let pa = c00.a * w00 + c10.a * w10 + c01.a * w01 + c11.a * w11;
    return vec4<f32>(prgb * u.opacity, pa * u.opacity);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let q = u.h_col0.xyz * in.local_pos.x + u.h_col1.xyz * in.local_pos.y + u.h_col2.xyz;
    if (q.z <= 1e-6) {
        discard;
    }
    return sample_unit_uv(q.xy / q.z);
}

@fragment
fn fs_warp_main(in: WarpVsOut) -> @location(0) vec4<f32> {
    return sample_unit_uv(in.unit_uv);
}
"#;

impl shader::Pipeline for TransformQuadPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("transform_quad_uniform_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(96),
                },
                count: None,
            }],
        });
        let texture_bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("transform_quad_tex_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("transform_quad_pipeline_layout"),
            bind_group_layouts: &[&uniform_layout, &texture_bind_group_layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("transform_quad_shader"),
            source: wgpu::ShaderSource::Wgsl(TRANSFORM_QUAD_WGSL.into()),
        });
        let targets = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("transform_quad_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &targets,
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let warp_attrs = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 8, shader_location: 1 },
        ];
        let warp_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("transform_warp_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_warp_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &warp_attrs,
                }],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_warp_main"),
                targets: &targets,
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("transform_quad_uniforms"),
            size: 96,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("transform_quad_uniform_bg"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() }],
        });
        Self {
            pipeline,
            warp_pipeline,
            uniform_buffer,
            uniform_bind_group,
            texture_bind_group_layout,
            is_srgb: format.is_srgb(),
            cached_source_id: None,
            cached_texture_bind_group: None,
            _cached_texture: None,
            warp_vertex_buffer: None,
            warp_index_buffer: None,
            warp_index_count: 0,
            active_draw: false,
        }
    }

    fn trim(&mut self) {
        self.active_draw = false;
        self.warp_index_count = 0;
    }
}

/// Computes the 3x3 inverse homography (column-major `[col0, col1, col2]` as `[f32; 4]` with `.w = 0`)
/// mapping widget-local `(x, y, 1)` to unit-square homogeneous `(u*w, v*w, w)` for `corners` `[TL, TR, BR, BL]`.
fn unit_square_to_quad_inverse(corners: [[f32; 2]; 4]) -> Option<[[f32; 4]; 3]> {
    let [p0, p1, p2, p3] = corners;
    let dx1 = f64::from(p1[0] - p2[0]);
    let dx2 = f64::from(p3[0] - p2[0]);
    let sx = f64::from(p0[0] - p1[0] + p2[0] - p3[0]);
    let dy1 = f64::from(p1[1] - p2[1]);
    let dy2 = f64::from(p3[1] - p2[1]);
    let sy = f64::from(p0[1] - p1[1] + p2[1] - p3[1]);

    let (a, b, c, d, e, f, g, h) = if sx.abs() < 1e-6 && sy.abs() < 1e-6 {
        (
            f64::from(p1[0] - p0[0]),
            f64::from(p3[0] - p0[0]),
            f64::from(p0[0]),
            f64::from(p1[1] - p0[1]),
            f64::from(p3[1] - p0[1]),
            f64::from(p0[1]),
            0.0,
            0.0,
        )
    } else {
        let denom = dx1 * dy2 - dx2 * dy1;
        if denom.abs() < 1e-8 {
            return None;
        }
        let g = (sx * dy2 - sy * dx2) / denom;
        let h = (dx1 * sy - dy1 * sx) / denom;
        let a = f64::from(p1[0] - p0[0]) + g * f64::from(p1[0]);
        let b = f64::from(p3[0] - p0[0]) + h * f64::from(p3[0]);
        let c = f64::from(p0[0]);
        let d = f64::from(p1[1] - p0[1]) + g * f64::from(p1[1]);
        let e = f64::from(p3[1] - p0[1]) + h * f64::from(p3[1]);
        let f = f64::from(p0[1]);
        (a, b, c, d, e, f, g, h)
    };
    if 1.0 + g + h <= 1e-5 {
        return None;
    }

    // Invert row-major 3x3 M = [[a, b, c], [d, e, f], [g, h, 1.0]].
    let c00 = e - f * h;
    let c01 = f * g - d;
    let c02 = d * h - e * g;
    let c10 = c * h - b;
    let c11 = a - c * g;
    let c12 = b * g - a * h;
    let c20 = b * f - c * e;
    let c21 = c * d - a * f;
    let c22 = a * e - b * d;
    let det = a * c00 + b * c01 + c * c02;
    if det.abs() < 1e-10 {
        return None;
    }
    let inv_det = 1.0 / det;
    // Column 0 of inv(M), Column 1 of inv(M), Column 2 of inv(M)
    Some([
        [(c00 * inv_det) as f32, (c01 * inv_det) as f32, (c02 * inv_det) as f32, 0.0],
        [(c10 * inv_det) as f32, (c11 * inv_det) as f32, (c12 * inv_det) as f32, 0.0],
        [(c20 * inv_det) as f32, (c21 * inv_det) as f32, (c22 * inv_det) as f32, 0.0],
    ])
}

fn pack_uniforms(
    aabb: [f32; 4],
    tex_uv_rect: [f32; 4],
    cols: [[f32; 4]; 3],
    bounds: Size,
    opacity: f32,
    nearest: bool,
) -> [u8; 96] {
    let mut bytes = [0u8; 96];
    let floats = [
        aabb[0],
        aabb[1],
        aabb[2],
        aabb[3],
        tex_uv_rect[0],
        tex_uv_rect[1],
        tex_uv_rect[2],
        tex_uv_rect[3],
        cols[0][0],
        cols[0][1],
        cols[0][2],
        cols[0][3],
        cols[1][0],
        cols[1][1],
        cols[1][2],
        cols[1][3],
        cols[2][0],
        cols[2][1],
        cols[2][2],
        cols[2][3],
        bounds.width,
        bounds.height,
        opacity,
    ];
    for (i, val) in floats.iter().enumerate() {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&val.to_le_bytes());
    }
    let nearest_u32: u32 = u32::from(nearest);
    bytes[92..96].copy_from_slice(&nearest_u32.to_le_bytes());
    bytes
}

fn ensure_gpu_buffer(
    slot: &mut Option<(wgpu::Buffer, usize)>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    usage: wgpu::BufferUsages,
    label: &str,
    data: &[u8],
) {
    let needed = data.len().max(16);
    if slot.as_ref().is_none_or(|(_, cap)| *cap < needed) {
        let cap = needed.next_power_of_two();
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: cap as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        *slot = Some((buf, cap));
    }
    if let Some((buf, _)) = slot.as_ref() {
        queue.write_buffer(buf, 0, data);
    }
}

impl shader::Primitive for TransformQuadPrimitive {
    type Pipeline = TransformQuadPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        _viewport: &shader::Viewport,
    ) {
        pipeline.active_draw = false;
        pipeline.warp_index_count = 0;
        let w = self.quad.width;
        let h = self.quad.height;
        let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if w == 0 || h == 0 || self.quad.rgba.len() != expected || bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }

        if pipeline.cached_source_id != Some(self.quad.source_id) {
            let format =
                if pipeline.is_srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("transform_quad_source"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &self.quad.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("transform_quad_tex_bg"),
                layout: &pipeline.texture_bind_group_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
            });
            pipeline.cached_source_id = Some(self.quad.source_id);
            pipeline.cached_texture_bind_group = Some(bg);
            pipeline._cached_texture = Some(tex);
        }

        if let Some(warp) = &self.warp_mesh {
            let identity_cols = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
            let uniform_bytes = pack_uniforms(
                [0.0, 0.0, bounds.width, bounds.height],
                self.quad.tex_uv_rect,
                identity_cols,
                bounds.size(),
                self.quad.opacity,
                self.quad.nearest,
            );
            queue.write_buffer(&pipeline.uniform_buffer, 0, &uniform_bytes);
            ensure_gpu_buffer(
                &mut pipeline.warp_vertex_buffer,
                device,
                queue,
                wgpu::BufferUsages::VERTEX,
                "transform_warp_vb",
                &warp.vertex_bytes,
            );
            ensure_gpu_buffer(
                &mut pipeline.warp_index_buffer,
                device,
                queue,
                wgpu::BufferUsages::INDEX,
                "transform_warp_ib",
                &warp.index_bytes,
            );
            pipeline.warp_index_count = warp.index_count;
            pipeline.active_draw = true;
            return;
        }

        let Some(cols) = unit_square_to_quad_inverse(self.dst_corners_local) else {
            return;
        };
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for [cx, cy] in self.dst_corners_local {
            min_x = min_x.min(cx);
            min_y = min_y.min(cy);
            max_x = max_x.max(cx);
            max_y = max_y.max(cy);
        }
        let aabb = [
            (min_x - 2.0).clamp(0.0, bounds.width),
            (min_y - 2.0).clamp(0.0, bounds.height),
            (max_x + 2.0).clamp(0.0, bounds.width),
            (max_y + 2.0).clamp(0.0, bounds.height),
        ];
        if aabb[2] <= aabb[0] || aabb[3] <= aabb[1] {
            return;
        }
        let uniform_bytes =
            pack_uniforms(aabb, self.quad.tex_uv_rect, cols, bounds.size(), self.quad.opacity, self.quad.nearest);
        queue.write_buffer(&pipeline.uniform_buffer, 0, &uniform_bytes);
        pipeline.active_draw = true;
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        if pipeline.active_draw
            && let Some(tex_bg) = &pipeline.cached_texture_bind_group
        {
            if pipeline.warp_index_count > 0
                && let (Some((vb, _)), Some((ib, _))) = (&pipeline.warp_vertex_buffer, &pipeline.warp_index_buffer)
            {
                render_pass.set_pipeline(&pipeline.warp_pipeline);
                render_pass.set_bind_group(0, &pipeline.uniform_bind_group, &[]);
                render_pass.set_bind_group(1, tex_bg, &[]);
                render_pass.set_vertex_buffer(0, vb.slice(..));
                render_pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..pipeline.warp_index_count, 0, 0..1);
            } else {
                render_pass.set_pipeline(&pipeline.pipeline);
                render_pass.set_bind_group(0, &pipeline.uniform_bind_group, &[]);
                render_pass.set_bind_group(1, tex_bg, &[]);
                render_pass.draw(0..6, 0..1);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use iced::{Point, Size};

    use super::{ImageStage, StageCoordSpace, UvMap, unit_square_to_quad_inverse};
    use iced::Rectangle;

    #[test]
    fn unit_square_homography_inverts_quad_corners() {
        let corners = [[20.0, 30.0], [140.0, 45.0], [150.0, 170.0], [10.0, 155.0]];
        let cols_opt = unit_square_to_quad_inverse(corners);
        assert!(cols_opt.is_some());
        if let Some(cols) = cols_opt {
            let expected_uvs = [[0.0_f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            for (corner, exp) in corners.iter().zip(expected_uvs.iter()) {
                let qx = cols[0][0] * corner[0] + cols[1][0] * corner[1] + cols[2][0];
                let qy = cols[0][1] * corner[0] + cols[1][1] * corner[1] + cols[2][1];
                let qz = cols[0][2] * corner[0] + cols[1][2] * corner[1] + cols[2][2];
                assert!(qz > 0.0);
                assert!((qx / qz - exp[0]).abs() < 1e-4);
                assert!((qy / qz - exp[1]).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn uv_round_trips_through_rotation_and_to_doc() {
        for mirror_h in [false, true] {
            for deg in [0.0_f32, 30.0, 90.0, -45.0] {
                let rad = deg.to_radians();
                let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(1000.0, 800.0));
                let stage = ImageStage {
                    overview: iced::advanced::image::Handle::from_rgba(1, 1, vec![0u8; 4]),
                    draw_w: 400.0,
                    draw_h: 200.0,
                    pan: [40.0, -20.0],
                    rad,
                    mirror_h,
                    tiles: Vec::new(),
                    move_quads: Vec::new(),
                    above_quads: Vec::new(),
                    split_view: None,
                };
                let m = UvMap::new(&stage, bounds);
                let space = StageCoordSpace {
                    stage_size: bounds.size(),
                    draw_w: 400.0,
                    draw_h: 200.0,
                    pan: [40.0, -20.0],
                    rad,
                    mirror_h,
                    doc_width: 200,
                    doc_height: 100,
                };
                for uv in [[0.0, 0.0], [1.0, 0.0], [0.25, 0.8], [0.5, 0.5]] {
                    let (x, y) = m.map(uv);
                    let d = space.to_doc(Point::new(x, y));
                    assert!((d[0] - f64::from(uv[0]) * 200.0).abs() < 1e-2, "{mirror_h} {deg} {uv:?} {d:?}");
                    assert!((d[1] - f64::from(uv[1]) * 100.0).abs() < 1e-2, "{mirror_h} {deg} {uv:?} {d:?}");
                }
            }
        }
    }

    #[test]
    fn stage_to_doc_maps_center_and_corners_with_pan_and_zoom() {
        let space = StageCoordSpace {
            stage_size: Size::new(1000.0, 800.0),
            draw_w: 400.0,
            draw_h: 200.0,
            pan: [50.0, -25.0],
            rad: 0.0,
            mirror_h: false,
            doc_width: 200,
            doc_height: 100,
        };
        // Image top-left sits at (500 + 50 - 200, 400 - 25 - 100) = (350, 275).
        let tl = space.to_doc(Point::new(350.0, 275.0));
        assert!((tl[0] - 0.0).abs() < 1e-4);
        assert!((tl[1] - 0.0).abs() < 1e-4);

        let br = space.to_doc(Point::new(750.0, 475.0));
        assert!((br[0] - 200.0).abs() < 1e-4);
        assert!((br[1] - 100.0).abs() < 1e-4);
    }

    #[test]
    fn hides_os_crosshair_when_gpu_brush_cursor_is_active() {
        use super::{InteractiveState, StageOverlay, should_hide_os_cursor_for_brush};
        use iced::mouse;

        let ov_with_brush = StageOverlay {
            brush_cursor: Some(photon_painter_ui_kit::BrushCursorSpec {
                diameter_px: 24.0,
                angle_deg: 0.0,
                roundness: 1.0,
                is_square: false,
            }),
            ..StageOverlay::default()
        };
        assert!(should_hide_os_cursor_for_brush(mouse::Interaction::Crosshair, Some(&ov_with_brush)));
        assert!(!should_hide_os_cursor_for_brush(mouse::Interaction::Grab, Some(&ov_with_brush)));
        assert!(!should_hide_os_cursor_for_brush(mouse::Interaction::Crosshair, None));

        let ov_resize = StageOverlay { brush_resize_anchor_stage: Some([100.0, 100.0]), ..ov_with_brush };
        assert!(!should_hide_os_cursor_for_brush(mouse::Interaction::Crosshair, Some(&ov_resize)));

        let state = InteractiveState::default();
        assert!(state.dragging_scrollbar.is_none());
    }
}
