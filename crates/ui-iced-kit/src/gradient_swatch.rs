//! Multi-stop gradient swatch widget rendered over a crisp transparency checkerboard (`L5`).

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::Tree;
use iced::advanced::{Renderer as _, Widget};
use iced::{Border, Color, Element, Length, Rectangle, Size, Theme, mouse};
use photon_painter_ui_kit::GradientSwatchStopSpec;

use crate::theme::{ThemeTokens, to_iced_color};

/// Renders a horizontal multi-stop gradient preview bar over a 5 px transparency checkerboard.
pub fn gradient_swatch_widget<'a, Message: 'a>(
    tokens: ThemeTokens,
    stops: Vec<GradientSwatchStopSpec>,
    reverse: bool,
    width: Length,
    height: f32,
    radius: f32,
) -> Element<'a, Message> {
    GradientSwatchBar { tokens, stops, reverse, width, height: height.max(8.0), radius }.into()
}

struct GradientSwatchBar {
    tokens: ThemeTokens,
    stops: Vec<GradientSwatchStopSpec>,
    reverse: bool,
    width: Length,
    height: f32,
    radius: f32,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for GradientSwatchBar {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Fixed(self.height))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, self.width, Length::Fixed(self.height))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return;
        }
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };

        renderer.with_layer(clip, |r| {
            // 1. Transparency checkerboard background (5 px tiles).
            let light = Color::from_rgb8(212, 214, 218);
            let dark = Color::from_rgb8(164, 168, 174);
            let cell = 5.0_f32;
            let cols = (bounds.width / cell).ceil() as usize;
            let rows = (bounds.height / cell).ceil() as usize;
            for row in 0..rows {
                for col in 0..cols {
                    let c = if (row + col) % 2 == 0 { light } else { dark };
                    r.fill_quad(
                        Quad {
                            bounds: Rectangle {
                                x: bounds.x + col as f32 * cell,
                                y: bounds.y + row as f32 * cell,
                                width: cell,
                                height: cell,
                            },
                            border: Border::default(),
                            ..Quad::default()
                        },
                        c,
                    );
                }
            }

            // 2. Smooth vertical gradient strips (up to 64 strips, 1 strip per ~2 px).
            let strips = ((bounds.width / 2.0).ceil() as usize).clamp(8, 64);
            let step_w = bounds.width / strips as f32;
            for i in 0..strips {
                let t = if strips <= 1 { 0.0 } else { (i as f32 + 0.5) / strips as f32 };
                let sample = GradientSwatchStopSpec::sample(&self.stops, t, self.reverse);
                if sample.a == 0 {
                    continue;
                }
                let x = bounds.x + i as f32 * step_w;
                let w = if i + 1 == strips { (bounds.x + bounds.width - x).max(0.0) } else { step_w + 0.5 };
                r.fill_quad(
                    Quad {
                        bounds: Rectangle { x, y: bounds.y, width: w, height: bounds.height },
                        border: Border::default(),
                        ..Quad::default()
                    },
                    to_iced_color(sample),
                );
            }

            // 3. Subtle hairline border matching DesignTokens.
            r.fill_quad(
                Quad {
                    bounds,
                    border: Border { color: self.tokens.border, width: 1.0, radius: self.radius.into() },
                    ..Quad::default()
                },
                Color::TRANSPARENT,
            );
        });
    }
}

impl<'a, Message: 'a> From<GradientSwatchBar> for Element<'a, Message> {
    fn from(w: GradientSwatchBar) -> Self {
        Element::new(w)
    }
}
