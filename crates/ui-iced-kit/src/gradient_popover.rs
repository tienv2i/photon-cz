//! Categorized Gradient Preset Popover content widget (`L5`, `toolbar_popover_overlay` consumer).

use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Border, Color, Element, Length};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::GradientPopoverSpec;
use serde_json::json;

use crate::gradient_swatch::gradient_swatch_widget;
use crate::pill::vector_icon_widget;
use crate::studio::StudioEvent;
use crate::theme::{ThemeTokens, to_iced_color};

/// Fixed popover width for the Gradient Preset Popover.
pub const GRADIENT_POPOVER_WIDTH: f32 = 304.0;

/// Computes the scrollable preset list height inside a clamped toolbar popover card.
#[must_use]
pub fn gradient_popover_list_height(max_popover_h: f32) -> f32 {
    (max_popover_h - 84.0).clamp(96.0, 320.0)
}

/// Renders the interior of the Gradient Preset Popover (search + grouped swatch grid + footer).
pub fn gradient_popover_content<'a>(
    tokens: ThemeTokens,
    spec: &'a GradientPopoverSpec,
    max_list_h: f32,
) -> Element<'a, StudioEvent> {
    let query = spec.search_query.trim().to_ascii_lowercase();

    let search = text_input(&spec.search_placeholder, &spec.search_query)
        .on_input(StudioEvent::GradientPopoverSearch)
        .size(tokens.raw.font_size_sm)
        .padding([4, 8])
        .width(Length::Fill)
        .style(move |_, status| tokens.input_style(status));

    let mut categories: Vec<(&str, &str)> = Vec::new();
    for preset in &spec.presets {
        if !query.is_empty()
            && !preset.name.to_ascii_lowercase().contains(&query)
            && !preset.category_label.to_ascii_lowercase().contains(&query)
        {
            continue;
        }
        if !categories.iter().any(|(id, _)| *id == preset.category_id.as_str()) {
            categories.push((preset.category_id.as_str(), preset.category_label.as_str()));
        }
    }

    let mut body = column![].spacing(8).width(Length::Fill);
    for (cat_id, cat_label) in categories {
        body = body.push(
            text(cat_label.to_string())
                .size(tokens.raw.font_size_sm)
                .color(tokens.text_muted)
                .wrapping(text::Wrapping::None),
        );

        let matching: Vec<_> = spec
            .presets
            .iter()
            .filter(|p| {
                p.category_id == cat_id
                    && (query.is_empty()
                        || p.name.to_ascii_lowercase().contains(&query)
                        || p.category_label.to_ascii_lowercase().contains(&query))
            })
            .collect();

        for chunk in matching.chunks(4) {
            let mut grid_row = row![].spacing(6).width(Length::Fill).align_y(Alignment::Center);
            for preset in chunk {
                let swatch = gradient_swatch_widget(
                    tokens,
                    preset.stops.clone(),
                    spec.reverse,
                    Length::Fill,
                    22.0,
                    tokens.raw.radius_sm,
                );
                let is_active = preset.active;
                let border_c = if is_active { tokens.accent } else { Color::TRANSPARENT };
                let btn = button(container(swatch).width(Length::Fill).height(Length::Fixed(24.0)).padding(1).style(
                    move |_| container::Style {
                        border: Border {
                            color: border_c,
                            width: if is_active { 1.5 } else { 0.0 },
                            radius: tokens.raw.radius_sm.into(),
                        },
                        ..container::Style::default()
                    },
                ))
                .width(Length::FillPortion(1))
                .padding(0)
                .style(move |_, status| button::Style {
                    background: match status {
                        button::Status::Hovered => Some(to_iced_color(tokens.raw.surface_hover).into()),
                        _ => None,
                    },
                    border: Border { radius: tokens.raw.radius_sm.into(), ..Border::default() },
                    ..button::Style::default()
                })
                .on_press(StudioEvent::RunCommand {
                    command_id: "painter.gradient.preset.select".to_string(),
                    params: json!({ "id": preset.id }),
                });
                grid_row = grid_row.push(btn);
            }
            for _ in chunk.len()..4 {
                grid_row = grid_row.push(container(text("")).width(Length::FillPortion(1)));
            }
            body = body.push(grid_row);
        }
    }

    let list_scroll = scrollable(container(body).width(Length::Fill).padding([2, 4]))
        .height(Length::Shrink)
        .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(6).scroller_width(4)));
    let clamped_list = container(list_scroll).width(Length::Fill).max_height(max_list_h);

    let new_btn = button(
        row![
            vector_icon_widget(IconId::Plus, 12.0, tokens.text),
            text(spec.new_preset_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([4, 8])
    .style(move |_, status| tokens.button_style(status, ButtonVariant::Ghost, false))
    .on_press(StudioEvent::RunCommand { command_id: "painter.gradient.preset.save".to_string(), params: json!({}) });

    let manage_btn =
        button(text(spec.manage_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .padding([4, 10])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Secondary, false))
            .on_press(StudioEvent::OpenGradientEditor);

    let footer = row![new_btn, container(text("")).width(Length::Fill), manage_btn]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    column![search, clamped_list, footer].spacing(8).width(Length::Fill).into()
}
