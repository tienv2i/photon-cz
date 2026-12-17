//! Pattern C full Color Picker dialog card (`L5`).

use iced::widget::{button, center, column, container, row, scrollable, slider, space, text, text_input, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow};
use photon_painter_engine_ui::Rgba8;
use photon_painter_ui_kit::{ColorPickerChannel, ColorPickerSpec, DialogMetrics, rgb_to_hsv, segment_edge};

use crate::kit::{dialog_button, dialog_footer_strip_resizable, dialog_header_strip, divider};
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

use super::rgba;
use super::widgets::{GradientTarget, hue_bar, sv_box};

fn channel_text(channel: &ColorPickerChannel) -> String {
    if channel.step < 1.0 { format!("{:.2}", channel.value) } else { format!("{:.0}", channel.value) }
}

fn color_chip<'a>(tokens: ThemeTokens, color: Rgba8, size: [f32; 2]) -> Element<'a, StudioEvent> {
    container(space())
        .width(Length::Fixed(size[0]))
        .height(Length::Fixed(size[1]))
        .style(move |_| container::Style {
            background: Some(Background::Color(rgba(color))),
            border: Border { color: tokens.border, width: 1.0, radius: 3.0.into() },
            ..container::Style::default()
        })
        .into()
}

fn channel_row<'a>(tokens: ThemeTokens, channel: &ColorPickerChannel, index: usize) -> Element<'a, StudioEvent> {
    let value = channel.value;
    let min = channel.min;
    let max = channel.max;
    let step = channel.step;
    let slider_widget = slider(min..=max, value, move |v| StudioEvent::SetPickerChannel { index, value: v })
        .step(step)
        .width(Length::Fill);
    let text_value = channel_text(channel);
    let input = text_input("", &text_value)
        .size(tokens.raw.font_size_sm)
        .width(Length::Fixed(58.0))
        .padding([4, 6])
        .style(move |_, status| tokens.input_style(status))
        .on_input(move |s| {
            let parsed = s.trim().parse::<f32>().unwrap_or(value);
            StudioEvent::SetPickerChannel { index, value: parsed.clamp(min, max) }
        });
    row![
        text(channel.label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted).width(Length::Fixed(34.0)),
        slider_widget,
        input,
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn model_row<'a>(tokens: ThemeTokens, spec: &'a ColorPickerSpec) -> Element<'a, StudioEvent> {
    let count = spec.models.len();
    let mut r = row![].spacing(0).width(Length::Fill);
    for (idx, model) in spec.models.iter().enumerate() {
        let id = model.id.clone();
        let active = model.active;
        let edge = segment_edge(idx, count);
        let b = button(center(text(model.label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None)))
            .width(Length::FillPortion(1))
            .height(Length::Fixed(24.0))
            .padding([0, 4])
            .style(move |_, st| tokens.segment_button_style(st, active, edge))
            .on_press(StudioEvent::SetPickerModel(id));
        r = r.push(b);
    }
    container(r).width(Length::Fill).padding(1).clip(true).style(move |_| tokens.segmented_frame_style()).into()
}

fn old_chip<'a>(tokens: ThemeTokens, color: Rgba8, size: [f32; 2]) -> Element<'a, StudioEvent> {
    button(color_chip(tokens, color, size))
        .padding(0)
        .style(move |_, status| button::Style {
            background: (status == button::Status::Hovered)
                .then_some(Background::Color(crate::theme::to_iced_color(tokens.raw.surface_hover))),
            text_color: Color::TRANSPARENT,
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        })
        .on_press(StudioEvent::ResetPicker)
        .into()
}

fn preview_block<'a>(tokens: ThemeTokens, spec: &'a ColorPickerSpec) -> Element<'a, StudioEvent> {
    let old_label = text(spec.labels.old.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted);
    let new_label = text(spec.labels.new.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted);
    let old_chip = old_chip(tokens, spec.opening_color, [56.0, 28.0]);
    let new_chip = color_chip(tokens, spec.color, [56.0, 28.0]);
    column![
        row![
            column![old_label, old_chip].spacing(3).align_x(Alignment::Center),
            column![new_label, new_chip].spacing(3).align_x(Alignment::Center),
        ]
        .spacing(10)
        .align_y(Alignment::End),
        model_row(tokens, spec),
    ]
    .spacing(8)
    .width(Length::Fill)
    .into()
}

fn warning_chip<'a>(tokens: ThemeTokens, label: String, gamut: bool) -> Element<'a, StudioEvent> {
    let (text_color, border_color) =
        if gamut { (tokens.danger, tokens.danger) } else { (tokens.text_muted, tokens.border) };
    button(text(label).size(tokens.raw.font_size_sm).color(text_color))
        .padding([2, 6])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(crate::theme::to_iced_color(if status == button::Status::Hovered {
                tokens.raw.surface_hover
            } else {
                tokens.raw.surface_alt
            }))),
            text_color,
            border: Border { color: border_color, width: 1.0, radius: 3.0.into() },
            shadow: Shadow::default(),
            snap: true,
        })
        .on_press(StudioEvent::SnapPickerWarning { gamut })
        .into()
}

fn warnings_block<'a>(tokens: ThemeTokens, spec: &'a ColorPickerSpec) -> Option<Element<'a, StudioEvent>> {
    let mut items: Vec<Element<'a, StudioEvent>> = Vec::new();
    if spec.out_of_gamut {
        items.push(warning_chip(tokens, spec.labels.out_of_gamut.clone(), true));
    }
    if spec.not_web_safe {
        items.push(warning_chip(tokens, spec.labels.not_web_safe.clone(), false));
    }
    if items.is_empty() {
        return None;
    }
    let mut r = row![].spacing(6).align_y(Alignment::Center);
    for item in items {
        r = r.push(item);
    }
    Some(r.into())
}

const SWATCH_GRID_COLS: usize = 10;

fn recent_block<'a>(tokens: ThemeTokens, spec: &'a ColorPickerSpec) -> Option<Element<'a, StudioEvent>> {
    if spec.recent.is_empty() {
        return None;
    }
    let mut grid = column![].spacing(4);
    for chunk in spec.recent.chunks(SWATCH_GRID_COLS) {
        let mut r = row![].spacing(4).align_y(Alignment::Center);
        for color in chunk {
            let c = *color;
            let chip = button(space())
                .width(Length::Fixed(18.0))
                .height(Length::Fixed(18.0))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(rgba(c))),
                    text_color: Color::TRANSPARENT,
                    border: Border { color: tokens.border, width: 1.0, radius: 2.0.into() },
                    shadow: Shadow::default(),
                    snap: true,
                })
                .on_press(StudioEvent::SetPickerRgba { color: c, hue_deg: None });
            r = r.push(chip);
        }
        grid = grid.push(r);
    }
    Some(
        column![text(spec.labels.recent.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted), grid]
            .spacing(4)
            .width(Length::Fill)
            .into(),
    )
}

fn swatch_chip<'a>(tokens: ThemeTokens, name: String, color: Rgba8) -> Element<'a, StudioEvent> {
    let chip = button(space())
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
        .padding(0)
        .style(move |_, _| button::Style {
            background: Some(Background::Color(rgba(color))),
            text_color: Color::TRANSPARENT,
            border: Border { color: tokens.border, width: 1.0, radius: 2.0.into() },
            shadow: Shadow::default(),
            snap: true,
        })
        .on_press(StudioEvent::SelectPickerSwatch(color));
    tooltip(
        chip,
        container(text(name).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    )
    .gap(4)
    .into()
}

fn swatches_block<'a>(tokens: ThemeTokens, spec: &'a ColorPickerSpec) -> Option<Element<'a, StudioEvent>> {
    if spec.swatches.is_empty() {
        return None;
    }
    let mut grid = column![].spacing(4);
    for chunk in spec.swatches.chunks(SWATCH_GRID_COLS) {
        let mut r = row![].spacing(4).align_y(Alignment::Center);
        for swatch in chunk {
            r = r.push(swatch_chip(tokens, swatch.name.clone(), swatch.color));
        }
        grid = grid.push(r);
    }
    let list =
        container(scrollable(grid).width(Length::Fill).height(Length::Shrink)).max_height(66.0).width(Length::Fill);
    Some(
        column![text(spec.labels.swatches.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted), list]
            .spacing(4)
            .width(Length::Fill)
            .into(),
    )
}

fn v_divider<'a>(tokens: ThemeTokens) -> Element<'a, StudioEvent> {
    container(space::vertical())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| tokens.divider_style())
        .into()
}

/// Renders the two-column full Color Picker dialog card (`Pattern C`).
pub fn color_picker_dialog_card<'a>(
    tokens: ThemeTokens,
    spec: &'a ColorPickerSpec,
    resizable_height: bool,
    max_card_height: Option<f32>,
) -> Element<'a, crate::KitEvent> {
    let metrics = DialogMetrics::from_tokens(&tokens.raw);
    let header = dialog_header_strip(
        tokens,
        metrics,
        spec.title.clone(),
        crate::KitEvent::DialogButtonPressed {
            window_id: 1,
            dialog_id: spec.dialog_id,
            button_id: "cancel".to_string(),
        },
    );

    let [computed_hue, sat, val] = rgb_to_hsv(spec.color);
    let hue_deg = if sat <= 0.001 || val <= 0.001 { spec.hue_deg } else { computed_hue };
    let hex_input = text_input("", spec.hex.as_str())
        .size(tokens.raw.font_size_sm)
        .width(Length::Fill)
        .padding([4, 6])
        .style(move |_, status| tokens.input_style(status))
        .on_input(StudioEvent::SetPickerHex);

    let screen_picker_btn = tooltip(
        button(center(crate::kit::vector_icon_widget(photon_painter_engine_ui::IconId::Eyedropper, 14.0, tokens.text)))
            .width(Length::Fixed(24.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, photon_painter_engine_ui::ButtonVariant::Ghost, false))
            .on_press(StudioEvent::PickScreenColor),
        container(text(spec.labels.pick_screen.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    )
    .gap(4);

    let left = column![
        sv_box(hue_deg, sat, val, GradientTarget::Picker, 176.0),
        hue_bar(hue_deg, sat, val, GradientTarget::Picker),
        row![
            text(spec.labels.hex.clone())
                .size(tokens.raw.font_size_sm)
                .color(tokens.text_muted)
                .width(Length::Fixed(34.0)),
            hex_input,
            screen_picker_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(8)
    .width(Length::Fixed(208.0));

    let mut right = column![preview_block(tokens, spec)].spacing(8).width(Length::Fill);
    for (index, channel) in spec.channels.iter().enumerate() {
        right = right.push(channel_row(tokens, channel, index));
    }
    if let Some(warnings) = warnings_block(tokens, spec) {
        right = right.push(warnings);
    }
    right = right.push(crate::kit::toggle_control(
        tokens,
        spec.only_web_colors,
        spec.labels.only_web.clone(),
        true,
        StudioEvent::TogglePickerOnlyWeb,
    ));
    if let Some(recent) = recent_block(tokens, spec) {
        right = right.push(recent);
    }
    if let Some(swatches) = swatches_block(tokens, spec) {
        right = right.push(swatches);
    }

    let body_height = if resizable_height { Length::Fill } else { Length::Shrink };
    let body_inner: Element<'_, StudioEvent> = container(
        row![left, v_divider(tokens), right].spacing(metrics.body_padding).width(Length::Fill).height(Length::Shrink),
    )
    .padding(metrics.body_padding as u16)
    .width(Length::Fill)
    .into();
    let mut body_box = container(scrollable(body_inner)).width(Length::Fill).height(body_height);
    if !resizable_height {
        let cap_h = max_card_height.unwrap_or(metrics.max_height);
        body_box = body_box.max_height(metrics.body_max_height(cap_h, false));
    }
    let body: Element<'_, StudioEvent> = body_box.into();

    let mut footer_row = row![].spacing(metrics.footer_spacing).align_y(Alignment::Center);
    for btn in &spec.left_buttons {
        footer_row =
            footer_row.push(dialog_button(tokens, 1, spec.dialog_id, btn.id.clone(), btn.label.clone(), btn.variant));
    }
    footer_row = footer_row.push(space::horizontal());
    for btn in &spec.right_buttons {
        footer_row =
            footer_row.push(dialog_button(tokens, 1, spec.dialog_id, btn.id.clone(), btn.label.clone(), btn.variant));
    }
    let footer = dialog_footer_strip_resizable(tokens, metrics, footer_row);

    let card = column![header, divider(tokens), body.map(crate::KitEvent::Picker), divider(tokens), footer]
        .width(Length::Fill)
        .height(body_height);
    container(card)
        .width(Length::Fill)
        .height(body_height)
        .padding(1)
        .clip(true)
        .style(move |_| tokens.dialog_style())
        .into()
}
