//! Vector feedback during drag, a single engine stroke on release.
use crate::{
    kit::icon_button_enabled,
    studio::{StudioEvent, with_tip},
    theme::ThemeTokens,
};
use iced::widget::{Canvas, canvas, image, row, stack};
use iced::{Alignment, Color, ContentFit, Element, Event, Length, Point, Rectangle, Theme, mouse, touch};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::BrushWorkflowSpec;
use serde_json::json;

pub(crate) fn strip<'a>(
    tokens: ThemeTokens,
    spec: &BrushWorkflowSpec,
    handle: Option<(&image::Handle, bool)>,
    preview: Element<'a, StudioEvent>,
) -> Element<'a, StudioEvent> {
    let base: Element<'a, StudioEvent> = if let Some((h, _)) = handle {
        // A mid-tone paper keeps both light and dark ink visible in either theme.
        iced::widget::container(image(h.clone()).content_fit(ContentFit::Fill).width(Length::Fill).height(Length::Fill))
            .style(move |_| iced::widget::container::Style {
                background: Some(iced::Background::Color(tokens.text_muted)),
                border: iced::Border { radius: tokens.raw.radius_sm.into(), ..Default::default() },
                ..Default::default()
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        preview
    };
    let canvas = stack![base, Canvas::new(Pad(tokens.accent)).width(Length::Fill).height(Length::Fill)]
        .width(Length::Fill)
        .height(Length::Fill);
    let clear = icon_button_enabled(
        tokens,
        IconId::Trash,
        ButtonVariant::Ghost,
        handle.is_some_and(|(_, editable)| editable),
        StudioEvent::RunCommand { command_id: "painter.brush.scratchpad".into(), params: json!({"action":"clear"}) },
    );
    row![with_tip(tokens, canvas, &spec.pad_tip), with_tip(tokens, clear, &spec.clear_tip)]
        .spacing(4)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .into()
}
struct Pad(Color);
fn sample(p: Point, r: Rectangle) -> [f32; 2] {
    [
        ((p.x - r.x) / r.width.max(1.0) * 432.0).clamp(0.0, 431.0),
        ((p.y - r.y) / r.height.max(1.0) * 64.0).clamp(0.0, 63.0),
    ]
}
impl canvas::Program<StudioEvent> for Pad {
    type State = Vec<[f32; 2]>;
    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<StudioEvent>> {
        let pos = match event {
            Event::Touch(
                touch::Event::FingerPressed { position, .. }
                | touch::Event::FingerMoved { position, .. }
                | touch::Event::FingerLifted { position, .. },
            ) => Some(*position),
            _ => cursor.position(),
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                let p = pos.filter(|p| bounds.contains(*p))?;
                state.clear();
                state.push(sample(p, bounds));
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) | Event::Touch(touch::Event::FingerMoved { .. })
                if !state.is_empty() =>
            {
                let p = sample(pos?, bounds);
                if state.len() < 4095 && state.last() != Some(&p) {
                    state.push(p);
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. })
                if !state.is_empty() =>
            {
                if let Some(p) = pos.map(|p| sample(p, bounds))
                    && state.last() != Some(&p)
                {
                    state.push(p);
                }
                let points = std::mem::take(state);
                return Some(
                    canvas::Action::publish(StudioEvent::RunCommand {
                        command_id: "painter.brush.scratchpad".into(),
                        params: json!({"action":"stroke","points":points}),
                    })
                    .and_capture(),
                );
            }
            Event::Window(iced::window::Event::Unfocused) | Event::Touch(touch::Event::FingerLost { .. }) => {
                state.clear();
                return None;
            }
            _ => return None,
        }
        Some(canvas::Action::request_redraw().and_capture())
    }
    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        if state.is_empty() {
            return vec![];
        }
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let point = |[x, y]: [f32; 2]| Point::new(x * bounds.width / 432.0, y * bounds.height / 64.0);
        let path = canvas::Path::new(|p| {
            p.move_to(point(state[0]));
            for &xy in &state[1..] {
                p.line_to(point(xy));
            }
        });
        frame.stroke(&path, canvas::Stroke::default().with_width(2.0).with_color(self.0));
        vec![frame.into_geometry()]
    }
    fn mouse_interaction(&self, _state: &Self::State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Crosshair } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::{Point, Rectangle, sample};
    #[test]
    fn scratchpad_maps_compact_and_normal_widths() {
        for width in [220.0, 432.0] {
            let r = Rectangle { x: 30.0, y: 10.0, width, height: 60.0 };
            assert_eq!(sample(Point::new(30.0 + width / 2.0, 40.0), r), [216.0, 32.0]);
            assert_eq!(sample(Point::new(0.0, 100.0), r), [0.0, 63.0]);
        }
    }
}
