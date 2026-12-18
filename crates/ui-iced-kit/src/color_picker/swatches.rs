//! Studio swatches palette panel (`L5`).

use iced::widget::{button, column, container, row, scrollable, space, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::{StudioChromeMetrics, SwatchesPanelSpec};

use crate::pill::vector_icon_widget;
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

use super::rgba;

/// Renders an interactive Studio Swatches grid + `+ Save FG` toolbar button.
pub fn swatches_panel_body<'a>(tokens: ThemeTokens, spec: &'a SwatchesPanelSpec) -> Element<'a, StudioEvent> {
    let fg = spec.active_fg;
    let preview =
        container(space()).width(Length::Fixed(18.0)).height(Length::Fixed(16.0)).style(move |_| container::Style {
            background: Some(Background::Color(rgba(fg))),
            border: Border { color: tokens.border, width: 1.0, radius: 2.0.into() },
            ..container::Style::default()
        });
    let tip_pad = StudioChromeMetrics::default().tooltip_padding;
    let add_btn = tooltip(
        button(
            row![
                vector_icon_widget(IconId::NewFile, 12.0, tokens.text),
                text(spec.add_current_label.clone()).size(tokens.raw.font_size_sm),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding(tokens.raw.chip_padding())
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
        .on_press(StudioEvent::AddSwatch),
        container(text(spec.add_current_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );

    let icon_btn = |icon: IconId, tip: &str, ev: StudioEvent| {
        tooltip(
            button(vector_icon_widget(icon, 13.0, tokens.text))
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(24.0))
                .padding(5)
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
                .on_press(ev),
            container(text(tip.to_string()).size(tokens.raw.font_size_sm).color(tokens.text))
                .padding(tip_pad)
                .style(move |_| tokens.panel_style()),
            tooltip::Position::Top,
        )
    };
    let import_btn =
        icon_btn(IconId::FolderOpen, &spec.import_tooltip, StudioEvent::ImportSwatches(spec.import_tooltip.clone()));
    let export_btn =
        icon_btn(IconId::Save, &spec.export_tooltip, StudioEvent::ExportSwatches(spec.export_tooltip.clone()));
    let head =
        row![preview, space::horizontal(), import_btn, export_btn, add_btn].spacing(4).align_y(Alignment::Center);

    let mut grid = column![].spacing(4);
    for chunk in spec.swatches.chunks(7) {
        let mut r = row![].spacing(4);
        for item in chunk {
            let c = item.color;
            let active = c == spec.active_fg;
            let border_color = if active { tokens.accent } else { tokens.border };
            let border_w = if active { 2.0 } else { 1.0 };
            let chip = tooltip(
                button(space())
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(20.0))
                    .padding(0)
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(rgba(c))),
                        text_color: Color::TRANSPARENT,
                        border: Border { color: border_color, width: border_w, radius: 2.0.into() },
                        shadow: Shadow::default(),
                        snap: true,
                    })
                    .on_press(StudioEvent::SelectSwatch(c)),
                container(text(item.name.clone()).size(11.0).color(tokens.text))
                    .padding(tip_pad)
                    .style(move |_| tokens.panel_style()),
                tooltip::Position::Top,
            );
            r = r.push(chip);
        }
        grid = grid.push(r);
    }

    let body = column![head, scrollable(grid).width(Length::Fill).height(Length::Fill)]
        .spacing(6)
        .padding(iced::Padding { top: 8.0, right: 12.0, bottom: 8.0, left: 8.0 })
        .width(Length::Fill)
        .height(Length::Fill);

    body.into()
}
