//! Right-sidebar Krita-style Advanced Color Selector Docker (`L5`).

use iced::widget::{button, column, container, pick_list, row, scrollable, slider, space, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow};
use photon_painter_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_painter_ui_kit::{ColorPanelSpec, ColorSelectorMode, GamutMaskPreset, StudioChromeMetrics};
use serde_json::json;

use crate::kit::icon_button_enabled;
use crate::studio::StudioEvent;
use crate::theme::{ThemeTokens, to_iced_color};

use super::rgba;
use super::wheel::color_wheel;
use super::widgets::{GradientTarget, hue_bar, sv_box};

/// Renders the Right Sidebar Color Selector Docker (HSV Color Wheel + Gamut Mask or Classic SV Box + RGB + Recent).
pub fn color_panel_body<'a>(tokens: ThemeTokens, spec: &'a ColorPanelSpec) -> Element<'a, StudioEvent> {
    let fg = spec.fg_color;
    let bg = spec.bg_color;
    let target_bg = spec.target_bg;
    let active = if target_bg { bg } else { fg };
    let hue = spec.hue_deg;

    let mode_and_gamut = build_mode_gamut_bar(tokens, spec);
    let selector: Element<'a, StudioEvent> = match spec.selector_mode {
        ColorSelectorMode::Wheel => {
            color_wheel(spec.hue_deg, spec.sat, spec.val, spec.gamut_mask, GradientTarget::Sidebar { target_bg }, 76.0)
        }
        ColorSelectorMode::Box => column![
            sv_box(spec.hue_deg, spec.sat, spec.val, GradientTarget::Sidebar { target_bg }, 64.0),
            hue_bar(spec.hue_deg, spec.sat, spec.val, GradientTarget::Sidebar { target_bg }),
        ]
        .spacing(4)
        .width(Length::Fill)
        .into(),
    };

    let header_bar = build_fg_bg_bar(tokens, spec, fg, bg, target_bg);

    let r_row =
        rgb_slider_row(tokens, "R", active.r, target_bg, move |r| Rgba8::rgba(r, active.g, active.b, active.a), hue);
    let g_row =
        rgb_slider_row(tokens, "G", active.g, target_bg, move |g| Rgba8::rgba(active.r, g, active.b, active.a), hue);
    let b_row =
        rgb_slider_row(tokens, "B", active.b, target_bg, move |b| Rgba8::rgba(active.r, active.g, b, active.a), hue);

    let mut content = column![mode_and_gamut, selector, header_bar]
        .spacing(2)
        .padding(iced::Padding { top: 3.0, right: 10.0, bottom: 3.0, left: 8.0 })
        .width(Length::Fill);

    if !spec.recent_colors.is_empty() {
        content = content.push(build_chip_strip(tokens, &spec.recent_label, &spec.recent_colors, target_bg));
    }
    if !spec.shade_colors.is_empty() {
        content = content.push(build_chip_strip(tokens, &spec.shade_label, &spec.shade_colors, target_bg));
    }
    if !spec.mixer_colors.is_empty() {
        content = content.push(build_mixer_strip(tokens, spec, target_bg));
    }
    content = content.push(r_row).push(g_row).push(b_row);

    container(scrollable(content).width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn build_mode_gamut_bar<'a>(tokens: ThemeTokens, spec: &'a ColorPanelSpec) -> Element<'a, StudioEvent> {
    let is_wheel = spec.selector_mode == ColorSelectorMode::Wheel;
    let wheel_btn = mode_tab_btn(tokens, &spec.wheel_mode_label, is_wheel, "wheel");
    let box_btn = mode_tab_btn(tokens, &spec.box_mode_label, !is_wheel, "box");

    let gamut_opts = spec.gamut_options.clone();
    let active_gamut = Some(spec.active_gamut_label.clone());
    let gamut_picker = pick_list(gamut_opts.clone(), active_gamut, move |chosen| {
        let idx = gamut_opts.iter().position(|o| *o == chosen).unwrap_or(0);
        let preset = GamutMaskPreset::ALL.get(idx).copied().unwrap_or(GamutMaskPreset::None);
        StudioEvent::RunCommand {
            command_id: "painter.color.setSelector".to_string(),
            params: json!({ "gamut_mask": preset.id() }),
        }
    })
    .text_size(11.0)
    .text_line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(18.0)))
    .padding([3, 6])
    .width(Length::Fill)
    .style(move |_, st| tokens.pick_list_style(st))
    .menu_style(move |_| tokens.pick_menu_style());

    row![wheel_btn, box_btn, gamut_picker].spacing(4).align_y(Alignment::Center).width(Length::Fill).into()
}

fn mode_tab_btn<'a>(
    tokens: ThemeTokens,
    label: &'a str,
    active: bool,
    mode_id: &'static str,
) -> Element<'a, StudioEvent> {
    button(
        text(label)
            .size(11.0)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .color(if active { tokens.text } else { tokens.text_muted })
            .wrapping(text::Wrapping::None),
    )
    .height(Length::Fixed(24.0))
    .padding([0, 7])
    .style(move |_, st| {
        let bg = if active {
            to_iced_color(tokens.raw.surface_selected)
        } else if matches!(st, button::Status::Hovered | button::Status::Pressed) {
            to_iced_color(tokens.raw.surface_hover)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { tokens.text } else { tokens.text_muted },
            border: Border {
                color: if active { tokens.accent } else { tokens.border },
                width: 1.0,
                radius: tokens.raw.radius_sm.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    })
    .on_press(StudioEvent::RunCommand {
        command_id: "painter.color.setSelector".to_string(),
        params: json!({ "mode": mode_id }),
    })
    .into()
}

fn build_fg_bg_bar<'a>(
    tokens: ThemeTokens,
    spec: &'a ColorPanelSpec,
    fg: Rgba8,
    bg: Rgba8,
    target_bg: bool,
) -> Element<'a, StudioEvent> {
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

    row![
        fg_chip,
        swap_btn,
        bg_chip,
        space::horizontal(),
        text(spec.hex_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

fn color_chip_btn<'a>(tokens: ThemeTokens, c: Rgba8, target_bg: bool) -> Element<'a, StudioEvent> {
    button(space())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .padding(0)
        .style(move |_, st| {
            let hovered = matches!(st, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(rgba(c))),
                text_color: Color::TRANSPARENT,
                border: Border {
                    color: if hovered { tokens.accent } else { tokens.border },
                    width: if hovered { 1.5 } else { 1.0 },
                    radius: 2.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .on_press(StudioEvent::SetColorRgba { target_bg, color: c, hue_deg: None })
        .into()
}

fn build_chip_strip<'a>(
    tokens: ThemeTokens,
    label: &str,
    colors: &[Rgba8],
    target_bg: bool,
) -> Element<'a, StudioEvent> {
    let mut swatches = row![
        text(label.to_string())
            .size(10.5)
            .color(tokens.text_muted)
            .wrapping(text::Wrapping::None)
            .width(Length::Fixed(46.0))
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    for &c in colors.iter().take(8) {
        swatches = swatches.push(color_chip_btn(tokens, c, target_bg));
    }
    swatches.into()
}

fn build_mixer_strip<'a>(tokens: ThemeTokens, spec: &'a ColorPanelSpec, target_bg: bool) -> Element<'a, StudioEvent> {
    let next_mode = if spec.pigment_mix { "rgb" } else { "pigment" };
    let mode_btn =
        button(text(spec.mixer_mode_label.clone()).size(9.5).color(tokens.text).wrapping(text::Wrapping::None))
            .padding([1, 5])
            .style(move |_, st| tokens.button_style(st, photon_painter_engine_ui::ButtonVariant::Secondary, false))
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.eyedrop.set".to_string(),
                params: serde_json::json!({ "mix_mode": next_mode }),
            });
    let mut r = row![
        text(spec.mixer_label.clone())
            .size(10.5)
            .color(tokens.text_muted)
            .wrapping(text::Wrapping::None)
            .width(Length::Fixed(46.0)),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    for &c in spec.mixer_colors.iter().take(7) {
        r = r.push(color_chip_btn(tokens, c, target_bg));
    }
    r = r.push(mode_btn);
    r.into()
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
