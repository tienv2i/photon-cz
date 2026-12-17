//! Right-sidebar quick HSV color panel (`L5`).

use iced::widget::{button, column, container, row, slider, space, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow};
use photon_painter_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_painter_ui_kit::{ColorPanelSpec, StudioChromeMetrics};

use crate::kit::icon_button_enabled;
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

use super::rgba;
use super::widgets::{GradientTarget, hue_bar, sv_box};

/// Renders an interactive HSV square + Hue bar + RGB sliders panel for the Right Sidebar.
pub fn color_panel_body<'a>(tokens: ThemeTokens, spec: &'a ColorPanelSpec) -> Element<'a, StudioEvent> {
    let fg = spec.fg_color;
    let bg = spec.bg_color;
    let target_bg = spec.target_bg;
    let active = if target_bg { bg } else { fg };
    let hue = spec.hue_deg;

    let fg_border = if !target_bg { tokens.accent } else { tokens.border };
    let fg_bw = if !target_bg { 2.0 } else { 1.0 };
    let bg_border = if target_bg { tokens.accent } else { tokens.border };
    let bg_bw = if target_bg { 2.0 } else { 1.0 };
    let tip_pad = StudioChromeMetrics::default().tooltip_padding;

    let fg_chip = tooltip(
        button(space())
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(18.0))
            .padding(0)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(rgba(fg))),
                text_color: Color::TRANSPARENT,
                border: Border { color: fg_border, width: fg_bw, radius: 2.0.into() },
                shadow: Shadow::default(),
                snap: true,
            })
            .on_press(StudioEvent::OpenColorPicker { target_bg: false }),
        container(text(spec.fg_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );
    let bg_chip = tooltip(
        button(space())
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(16.0))
            .padding(0)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(rgba(bg))),
                text_color: Color::TRANSPARENT,
                border: Border { color: bg_border, width: bg_bw, radius: 2.0.into() },
                shadow: Shadow::default(),
                snap: true,
            })
            .on_press(StudioEvent::OpenColorPicker { target_bg: true }),
        container(text(spec.bg_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );

    let swap_btn = tooltip(
        icon_button_enabled(tokens, IconId::Swap, ButtonVariant::Ghost, true, StudioEvent::SwapColors),
        container(text(spec.swap_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );

    let header_bar = row![
        fg_chip,
        swap_btn,
        bg_chip,
        space::horizontal(),
        text(spec.hex_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let r_row =
        rgb_slider_row(tokens, "R", active.r, target_bg, move |r| Rgba8::rgba(r, active.g, active.b, active.a), hue);
    let g_row =
        rgb_slider_row(tokens, "G", active.g, target_bg, move |g| Rgba8::rgba(active.r, g, active.b, active.a), hue);
    let b_row =
        rgb_slider_row(tokens, "B", active.b, target_bg, move |b| Rgba8::rgba(active.r, active.g, b, active.a), hue);

    let content = column![
        sv_box(spec.hue_deg, spec.sat, spec.val, GradientTarget::Sidebar { target_bg }, 64.0),
        hue_bar(spec.hue_deg, spec.sat, spec.val, GradientTarget::Sidebar { target_bg }),
        header_bar,
        r_row,
        g_row,
        b_row,
    ]
    .spacing(5)
    .padding(iced::Padding { top: 8.0, right: 12.0, bottom: 8.0, left: 8.0 })
    .width(Length::Fill);

    container(content).width(Length::Fill).height(Length::Fill).into()
}

fn rgb_slider_row<'a>(
    tokens: ThemeTokens,
    label: &'static str,
    val: u8,
    target_bg: bool,
    build: impl Fn(u8) -> Rgba8 + 'a,
    hue: f32,
) -> Element<'a, StudioEvent> {
    let s = slider(0..=255, val, move |next| StudioEvent::SetColorRgba {
        target_bg,
        color: build(next),
        hue_deg: Some(hue),
    })
    .step(1u8)
    .width(Length::Fill);
    row![
        text(label).size(11.0).color(tokens.text_muted).width(Length::Fixed(14.0)),
        s,
        text(val.to_string()).size(11.0).color(tokens.text).width(Length::Fixed(26.0)),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}
