//! Live RGB + Luma 256-bin histogram widget & WGSL tone shader source for Canvas Studio Dialogs (`L5`).

use iced::widget::canvas::{self, Canvas, Geometry, Path};
use iced::widget::container;
use iced::{Background, Border, Color, Element, Length, Point, Rectangle, Theme, mouse};

use crate::theme::ThemeTokens;

/// Embedded WGSL fragment shader for real-time GPU tone, color, and local-mask previews.
pub const STUDIO_TONE_WGSL: &str = include_str!("studio_tone.wgsl");

/// Lightweight 256-bin RGB + Luma histogram data passed to [`studio_histogram_widget`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioHistogramData {
    pub red: [u32; 256],
    pub green: [u32; 256],
    pub blue: [u32; 256],
    pub luma: [u32; 256],
}

impl Default for StudioHistogramData {
    fn default() -> Self {
        Self { red: [0; 256], green: [0; 256], blue: [0; 256], luma: [0; 256] }
    }
}

struct HistogramProgram {
    data: StudioHistogramData,
    grid_color: Color,
    luma_color: Color,
}

impl<Message> canvas::Program<Message> for HistogramProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let w = bounds.width.max(1.0);
        let h = bounds.height.max(1.0);

        // Subtle 1/4 vertical tone zone guides (Blacks | Shadows | Exposure | Highlights | Whites)
        for i in 1..4 {
            let x = w * (i as f32 / 4.0);
            let line = Path::line(Point::new(x, 0.0), Point::new(x, h));
            frame.stroke(&line, canvas::Stroke::default().with_width(1.0).with_color(self.grid_color));
        }

        // Compute peak ignoring extreme 0 and 255 clipping spikes unless all pixels are clipped.
        let peak_inner = (1..255usize)
            .map(|i| self.data.red[i].max(self.data.green[i]).max(self.data.blue[i]).max(self.data.luma[i]))
            .max()
            .unwrap_or(0);
        let peak = if peak_inner > 0 {
            peak_inner as f32
        } else {
            self.data
                .luma
                .iter()
                .chain(self.data.red.iter())
                .chain(self.data.green.iter())
                .chain(self.data.blue.iter())
                .copied()
                .max()
                .unwrap_or(1)
                .max(1) as f32
        };

        let draw_channel = |frame: &mut canvas::Frame, bins: &[u32; 256], color: Color| {
            let path = Path::new(|b| {
                b.move_to(Point::new(0.0, h));
                for (i, &count) in bins.iter().enumerate() {
                    let x = (i as f32 / 255.0) * w;
                    let norm = (count as f32 / peak).clamp(0.0, 1.0).sqrt();
                    b.line_to(Point::new(x, h - norm * (h - 2.0)));
                }
                b.line_to(Point::new(w, h));
                b.close();
            });
            frame.fill(&path, color);
        };

        draw_channel(&mut frame, &self.data.red, Color::from_rgba(0.90, 0.22, 0.22, 0.45));
        draw_channel(&mut frame, &self.data.green, Color::from_rgba(0.18, 0.78, 0.30, 0.45));
        draw_channel(&mut frame, &self.data.blue, Color::from_rgba(0.22, 0.48, 0.94, 0.45));
        draw_channel(&mut frame, &self.data.luma, self.luma_color);

        vec![frame.into_geometry()]
    }
}

/// Renders a compact live RGB + Luma histogram card for Camera Raw's right sidebar header.
pub fn studio_histogram_widget<'a, Message: 'a>(
    tokens: ThemeTokens,
    data: StudioHistogramData,
    height: f32,
) -> Element<'a, Message> {
    let program = HistogramProgram {
        data,
        grid_color: Color { a: 0.22, ..tokens.border },
        luma_color: Color { a: 0.34, ..tokens.text },
    };
    let canvas_el: Element<'a, Message> = Canvas::new(program).width(Length::Fill).height(Length::Fixed(height)).into();
    container(canvas_el)
        .width(Length::Fill)
        .height(Length::Fixed(height + 4.0))
        .padding(2)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.background)),
            border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_sm.into() },
            ..container::Style::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_tone_wgsl_contains_fragment_entry_and_uniforms() {
        assert!(STUDIO_TONE_WGSL.contains("fn fs_main"));
        assert!(STUDIO_TONE_WGSL.contains("StudioToneUniforms"));
        assert!(STUDIO_TONE_WGSL.contains("mask_tex"));
    }

    #[test]
    fn studio_histogram_widget_builds_cleanly() {
        let mut data = StudioHistogramData::default();
        data.red[128] = 40;
        data.green[128] = 60;
        data.blue[128] = 50;
        data.luma[128] = 55;
        let tokens = ThemeTokens::from_mode(photon_painter_engine_ui::UiThemeMode::Dark);
        let _el: Element<'_, ()> = studio_histogram_widget(tokens, data, 72.0);
    }
}
