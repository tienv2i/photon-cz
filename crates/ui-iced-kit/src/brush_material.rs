//! F5 brush material and fixed-knot pressure editor. Drags stay local until release.
use crate::{
    kit::icon_button_enabled,
    studio::{StudioEvent, with_tip},
    theme::ThemeTokens,
};
use iced::widget::{Canvas, button, canvas, column, container, row, space, text};
use iced::{Alignment, Element, Event, Length, Point, Rectangle, Theme, mouse, touch};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::BrushMaterialSpec;
use serde_json::{Value, json};

fn edit(params: Value) -> StudioEvent {
    StudioEvent::RunCommand { command_id: "painter.brush.material".into(), params }
}

pub(crate) fn controls<'a>(tokens: ThemeTokens, m: &BrushMaterialSpec) -> Element<'a, StudioEvent> {
    let mut items = column![].spacing(8).width(Length::Fill);
    for (i, (target, mode)) in [("tip", "grayscale"), ("tip", "rgba"), ("pattern", "grayscale")].into_iter().enumerate()
    {
        let action = |icon, enabled, msg, tip: &str| {
            with_tip(tokens, icon_button_enabled(tokens, icon, ButtonVariant::Ghost, enabled, msg), tip)
        };
        let sample = StudioEvent::RunCommand {
            command_id: "painter.brush.image".into(),
            params: json!({"target":target,"source":"sample","mode":mode}),
        };
        let clear = StudioEvent::RunCommand {
            command_id: "painter.brush.image".into(),
            params: json!({"target":target,"source":"clear"}),
        };
        let import = StudioEvent::ImportBrushImage { target, mode, title: format!("{} · {}", m.load, m.images[i]) };
        let color = if m.loaded[i] { tokens.accent } else { tokens.text };
        items = items.push(
            row![
                text(m.images[i].clone()).size(tokens.raw.font_size_sm).color(color).wrapping(text::Wrapping::None),
                space::horizontal(),
                action(IconId::FolderOpen, true, import, &m.load),
                action(IconId::Eyedropper, true, sample, &m.sample),
                action(IconId::RotateReset, m.loaded[i], clear, &m.reset)
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    for (key, (label, value)) in ["texture", "wet", "dual"].into_iter().zip(&m.amounts) {
        let mut choices = row![].spacing(0);
        for n in 0..=4 {
            let amount = n as f32 * 0.25;
            let selected = (*value - amount).abs() < 0.001;
            choices = choices.push(
                button(text(format!("{}%", n * 25)).size(tokens.raw.font_size_sm).center())
                    .height(24)
                    .width(Length::Fill)
                    .padding(0)
                    .style(move |_, s| tokens.button_style(s, ButtonVariant::Ghost, selected))
                    .on_press(edit(json!({(key):amount}))),
            );
        }
        items = items.push(
            column![
                text(format!("{label}  {:.0}%", value * 100.0)).size(tokens.raw.font_size_sm).color(tokens.text),
                container(choices).width(Length::Fill).style(move |_| tokens.panel_style())
            ]
            .spacing(2),
        );
    }
    items.into()
}

pub(crate) fn curves<'a>(tokens: ThemeTokens, m: &BrushMaterialSpec) -> Element<'a, StudioEvent> {
    let mut items = column![].spacing(8).width(Length::Fill);
    for (key, (name, curve)) in ["size", "opacity", "flow", "spacing"].into_iter().zip(&m.curves) {
        let reset = icon_button_enabled(
            tokens,
            IconId::RotateReset,
            ButtonVariant::Ghost,
            curve.is_some(),
            edit(json!({"attribute":key,"curve":null})),
        );
        let title = row![
            text(name.clone()).size(tokens.raw.font_size_sm).color(if curve.is_some() {
                tokens.accent
            } else {
                tokens.text
            }),
            space::horizontal(),
            with_tip(tokens, reset, &m.reset)
        ]
        .align_y(Alignment::Center);
        let graph = Canvas::new(Graph {
            tokens,
            key,
            values: curve.unwrap_or([0.0, 0.25, 0.5, 0.75, 1.0]),
            enabled: curve.is_some(),
        })
        .width(Length::Fill)
        .height(48);
        items = items.push(column![title, with_tip(tokens, graph, &m.curve_tip)]);
    }
    items.into()
}

struct Graph {
    tokens: ThemeTokens,
    key: &'static str,
    values: [f32; 5],
    enabled: bool,
}
const PAD: f32 = 6.0;
fn coordinates(point: Point, r: Rectangle) -> (usize, f32) {
    let x = ((point.x - r.x - PAD) / (r.width - 2.0 * PAD).max(1.0)).clamp(0.0, 1.0);
    let y = ((point.y - r.y - PAD) / (r.height - 2.0 * PAD).max(1.0)).clamp(0.0, 1.0);
    ((x * 4.0).round() as usize, 1.0 - y)
}
impl canvas::Program<StudioEvent> for Graph {
    type State = Option<(usize, f32)>;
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
                *state = Some(coordinates(pos.filter(|p| bounds.contains(*p))?, bounds));
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) | Event::Touch(touch::Event::FingerMoved { .. }) => {
                state.as_mut()?.1 = coordinates(pos?, bounds).1;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                let (index, value) = state.take()?;
                let mut values = self.values;
                values[index] = value;
                return Some(canvas::Action::publish(edit(json!({"attribute":self.key,"curve":values}))).and_capture());
            }
            Event::Window(iced::window::Event::Unfocused) | Event::Touch(touch::Event::FingerLost { .. }) => {
                state.take()?;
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
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.tokens.surface_alt);
        let mut values = self.values;
        if let Some((i, v)) = *state {
            values[i] = v
        }
        let point = |i: usize, v: f32| {
            Point::new(
                PAD + i as f32 * 0.25 * (bounds.width - 2.0 * PAD),
                PAD + (1.0 - v) * (bounds.height - 2.0 * PAD),
            )
        };
        let color = if self.enabled || state.is_some() { self.tokens.accent } else { self.tokens.text_muted };
        for (i, v) in values.into_iter().enumerate() {
            let p = point(i, v);
            frame.stroke(
                &canvas::Path::line(point(i, 0.0), point(i, 1.0)),
                canvas::Stroke::default().with_color(self.tokens.border),
            );
            if i > 0 {
                frame.stroke(
                    &canvas::Path::line(point(i - 1, values[i - 1]), p),
                    canvas::Stroke::default().with_color(color).with_width(2.0),
                )
            }
            frame.fill(&canvas::Path::circle(p, 4.0), color);
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::coordinates;
    use iced::{Point, Rectangle, Size};
    #[test]
    fn pressure_knots_round_and_clamp_on_compact_and_normal_panels() {
        for w in [190.0, 300.0] {
            let r = Rectangle::new(Point::new(4.0, 10.0), Size::new(w, 72.0));
            assert_eq!(coordinates(Point::new(4.0, 3.0), r), (0, 1.0));
            assert_eq!(coordinates(r.center(), r), (2, 0.5));
            assert_eq!(coordinates(Point::new(w, 95.0), r), (4, 0.0));
        }
    }
}
