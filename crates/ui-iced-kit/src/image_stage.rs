//! Hard-clipped, un-clamped `iced` viewport stage widget for overview + rotated LOD tiles.
//!
//! Draws overview and LOD tiles via `image::Renderer::draw_image` strictly clipped to the
//! canvas bounds (`renderer.with_layer` + `clip_bounds`), preventing zoomed images from ever
//! bleeding over toolbars or being shrunk by `Pin` layout limits while panning.

use iced::advanced::image::{self, Handle, Image as RenderImage, Renderer as ImageRenderer};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad, Renderer as CoreRenderer};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::{Border, Color, Element, Length, Point, Radians, Rectangle, Shadow, Size, Theme, mouse};

/// Coordinate mapping parameters between widget-local pixels and canvas document pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageCoordSpace {
    pub stage_size: Size,
    pub draw_w: f32,
    pub draw_h: f32,
    pub pan: [f32; 2],
    pub rad: f32,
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
        let u = (ux + self.draw_w * 0.5) / self.draw_w.max(1e-3);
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
}

/// Pointer event carrying both document-space and stage-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StagePointerEvent {
    pub kind: StagePointerKind,
    pub doc_pos: [f64; 2],
    pub stage_pos: Point,
    pub stage_size: Size,
}

pub struct TileQuad {
    pub handle: Handle,
    pub rel_x: f32,
    pub rel_y: f32,
    pub width: f32,
    pub height: f32,
}

pub struct ImageStage {
    pub overview: Handle,
    pub draw_w: f32,
    pub draw_h: f32,
    pub pan: [f32; 2],
    pub rad: f32,
    pub tiles: Vec<TileQuad>,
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
        let img_x = bounds.x + (bounds.width - self.draw_w) * 0.5 + self.pan[0];
        let img_y = bounds.y + (bounds.height - self.draw_h) * 0.5 + self.pan[1];

        renderer.with_layer(clip, |renderer| {
            let ov_bounds = Rectangle::new(Point::new(img_x, img_y), Size::new(self.draw_w, self.draw_h));
            renderer.draw_image(
                RenderImage {
                    handle: self.overview.clone(),
                    border_radius: Default::default(),
                    filter_method: image::FilterMethod::Linear,
                    rotation: Radians(self.rad),
                    opacity: 1.0,
                    snap: true,
                },
                ov_bounds,
                clip,
            );

            for tile in &self.tiles {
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
                        rotation: Radians(self.rad),
                        opacity: 1.0,
                        snap: true,
                    },
                    tb,
                    clip,
                );
            }
        });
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

/// Non-destructive canvas overlay rendered over [`InteractiveImageStage`] (selections, marquee/crop drag).
#[derive(Clone, Debug, Default)]
pub struct StageOverlay {
    /// Active selection contour image (`doc_width x doc_height` RGBA8).
    pub selection_outline: Option<Handle>,
    /// Live rubber-band box in normalized image UVs `[u0, v0, u1, v1]`.
    pub preview_rect_uv: Option<[f32; 4]>,
    /// Live Lasso polyline points in normalized image UVs `[u, v]`.
    pub preview_poly_uv: Vec<[f32; 2]>,
    /// Highlight color for rubber-band borders.
    pub accent: Option<Color>,
}

#[derive(Default)]
struct InteractiveState {
    pressed: Option<mouse::Button>,
    last_stage_pos: Point,
}

/// Interactive wrapper around [`ImageStage`] translating mouse/wheel events into exact document coords.
pub struct InteractiveImageStage<'a, Message> {
    pub stage: ImageStage,
    pub doc_width: u32,
    pub doc_height: u32,
    pub interaction: mouse::Interaction,
    pub overlay: Option<StageOverlay>,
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
            doc_width: self.doc_width,
            doc_height: self.doc_height,
        }
        .to_doc(local)
    }
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for InteractiveImageStage<'_, Message>
where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<InteractiveState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(InteractiveState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        <ImageStage as Widget<Message, Theme, Renderer>>::layout(&mut self.stage, tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        <ImageStage as Widget<Message, Theme, Renderer>>::draw(
            &self.stage,
            tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if let Some(overlay) = &self.overlay {
            let bounds = layout.bounds();
            let Some(clip) = bounds.intersection(viewport) else {
                return;
            };
            draw_stage_overlay(renderer, &self.stage, overlay, bounds, clip);
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { self.interaction } else { mouse::Interaction::default() }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let iced::Event::Mouse(mouse_ev) = event else {
            return;
        };
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<InteractiveState>();
        let stage_size = bounds.size();

        match mouse_ev {
            mouse::Event::ButtonPressed(btn) => {
                if let Some(local) = cursor.position_in(bounds) {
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
                if state.pressed.is_some() {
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

fn draw_stage_overlay<Renderer>(
    renderer: &mut Renderer,
    stage: &ImageStage,
    overlay: &StageOverlay,
    bounds: Rectangle,
    clip: Rectangle,
) where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    let img_x = bounds.x + (bounds.width - stage.draw_w) * 0.5 + stage.pan[0];
    let img_y = bounds.y + (bounds.height - stage.draw_h) * 0.5 + stage.pan[1];
    let img_bounds = Rectangle::new(Point::new(img_x, img_y), Size::new(stage.draw_w, stage.draw_h));
    let border_col = overlay.accent.unwrap_or_else(|| Color::from_rgb(0.35, 0.68, 1.0));

    renderer.with_layer(clip, |renderer| {
        if let Some(sel_handle) = &overlay.selection_outline {
            renderer.draw_image(
                RenderImage {
                    handle: sel_handle.clone(),
                    border_radius: Default::default(),
                    filter_method: image::FilterMethod::Nearest,
                    rotation: Radians(stage.rad),
                    opacity: 1.0,
                    snap: true,
                },
                img_bounds,
                clip,
            );
        }
        if let Some([u0, v0, u1, v1]) = overlay.preview_rect_uv {
            let rx0 = img_x + u0.min(u1) * stage.draw_w;
            let ry0 = img_y + v0.min(v1) * stage.draw_h;
            let rw = (u1 - u0).abs() * stage.draw_w;
            let rh = (v1 - v0).abs() * stage.draw_h;
            renderer.fill_quad(
                Quad {
                    bounds: Rectangle::new(Point::new(rx0, ry0), Size::new(rw.max(1.0), rh.max(1.0))),
                    border: Border { color: border_col, width: 1.5, radius: 0.0.into() },
                    shadow: Shadow::default(),
                    snap: true,
                },
                Color::from_rgba(border_col.r, border_col.g, border_col.b, 0.10),
            );
        }
        for &[u, v] in &overlay.preview_poly_uv {
            let px = img_x + u * stage.draw_w;
            let py = img_y + v * stage.draw_h;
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
    });
}

#[cfg(test)]
mod tests {
    use iced::{Point, Size};

    use super::StageCoordSpace;

    #[test]
    fn stage_to_doc_maps_center_and_corners_with_pan_and_zoom() {
        let space = StageCoordSpace {
            stage_size: Size::new(1000.0, 800.0),
            draw_w: 400.0,
            draw_h: 200.0,
            pan: [50.0, -25.0],
            rad: 0.0,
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
}
