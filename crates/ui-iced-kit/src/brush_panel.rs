//! Photoshop-style floating 2-column Brush Studio panel (`F5`, `L5`, non-modal overlay).
//!
//! Renders `[Brush Settings | Brushes]` in a `~480×440 px` floating overlay anchored beside the
//! Right Sidebar without blocking canvas painting, with scrollable left-column sections (toggle checkboxes),
//! roomy right-column single-section controls, and a full-width live sine-wave stroke preview.

use iced::widget::{button, center, column, container, opaque, row, scrollable, space, stack, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Size, Vector};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::{BrushDynamicsUiSpec, BrushPanelTab, BrushSettingsSection, BrushesPanelSpec};
use serde_json::json;

use crate::brush_settings_controls::{command_scrubber, command_toggle, tip_picker};
use crate::brush_settings_preview::stroke_canvas;
use crate::kit::{divider, icon_button_enabled};
use crate::pill::vector_icon_widget;
use crate::studio::{StudioEvent, brushes_panel_body_pub};
use crate::theme::{ThemeTokens, to_iced_color};

const DESIRED_PANEL_W: f32 = 480.0;
const DESIRED_PANEL_H: f32 = 440.0;
const LEFT_COL_W: f32 = 156.0;
const PREVIEW_H: f32 = 68.0;

/// Computes clamped `(width, height)` for the floating Brush Studio panel on any window size (`1080p` down to `640×420`).
#[must_use]
pub fn compute_brush_panel_size(window_size: Size) -> (f32, f32) {
    let max_w = (window_size.width - 48.0).max(280.0);
    let max_h = (window_size.height - 84.0).max(220.0);
    (DESIRED_PANEL_W.min(max_w), DESIRED_PANEL_H.min(max_h))
}

/// Float over the dock only when the space between the rail and dock cannot fit the card.
pub fn workspace_inset(size: Size, sidebar: &photon_painter_ui_kit::RightSidebarSpec) -> f32 {
    let m = photon_painter_ui_kit::StudioChromeMetrics::default();
    let dock = if !sidebar.visible {
        0.0
    } else if sidebar.floating {
        m.right_icon_strip_width
    } else {
        m.right_panel_width + m.right_icon_strip_width + 2.0
    };
    let available = size.width - compute_brush_panel_size(size).0 - m.tool_rail_2col_width - 8.0;
    if available >= dock + 12.0 { dock + 12.0 } else { 12.0 }
}

fn effective_preview_dynamics(d: &BrushDynamicsUiSpec) -> BrushDynamicsUiSpec {
    let mut eff = d.clone();
    if !eff.taper_enabled {
        eff.taper_start = 0.0;
        eff.taper_end = 0.0;
        eff.taper_opacity = false;
    }
    if !eff.shape_dynamics_enabled {
        eff.size_jitter = 0.0;
        eff.angle_jitter = 0.0;
        eff.roundness_jitter = 0.0;
    }
    if !eff.scattering_enabled {
        eff.scatter = 0.0;
        eff.scatter_count = 1;
    }
    if !eff.color_dynamics_enabled {
        eff.fg_bg_jitter = 0.0;
        eff.hue_jitter = 0.0;
    }
    if !eff.transfer_enabled {
        eff.opacity_jitter = 0.0;
    }
    eff
}

/// Renders the non-modal Photoshop-style floating Brush Studio panel on top of `base`
/// (blocking pointer clicks on the panel itself via `opaque`, while keeping canvas painting unobstructed).
#[allow(clippy::too_many_arguments)]
pub fn floating_brush_panel_overlay<'a, Message: 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    brushes: &'a BrushesPanelSpec,
    active_tab: BrushPanelTab,
    active_section: BrushSettingsSection,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    floating_brush_panel_overlay_with_right_inset(
        tokens,
        base,
        brushes,
        active_tab,
        active_section,
        window_size,
        None,
        12.0,
        map_event,
    )
}

/// Renders the non-modal floating Brush Studio panel with an explicit right inset (to sit beside
/// a floating icon strip without overlapping it).
#[allow(clippy::too_many_arguments)]
pub fn floating_brush_panel_overlay_with_right_inset<'a, Message: 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    brushes: &'a BrushesPanelSpec,
    active_tab: BrushPanelTab,
    active_section: BrushSettingsSection,
    window_size: Size,
    scratch: Option<(&'a iced::widget::image::Handle, bool)>,
    right_inset: f32,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    let (panel_w, panel_h) = compute_brush_panel_size(window_size);
    let d = &brushes.dynamics;

    let header = panel_tab_header(tokens, d, active_tab);
    let body: Element<'a, StudioEvent> = match active_tab {
        BrushPanelTab::Settings => brush_settings_two_col(tokens, brushes, active_section, scratch),
        BrushPanelTab::Presets => container(brushes_panel_body_pub(tokens, brushes))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([6, 8])
            .into(),
    };

    let card: Element<'a, StudioEvent> = opaque(
        container(column![header, divider(tokens), body].spacing(0).width(Length::Fill).height(Length::Fill))
            .width(Length::Fixed(panel_w))
            .height(Length::Fixed(panel_h))
            .clip(true)
            .style(move |_| container::Style {
                background: Some(Background::Color(tokens.surface)),
                border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_md.into() },
                shadow: Shadow {
                    color: Color { a: 0.30, ..Color::BLACK },
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 14.0,
                },
                ..container::Style::default()
            }),
    );

    let positioned = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .align_y(iced::alignment::Vertical::Top)
        .padding(Padding { top: 8.0, right: right_inset, bottom: 8.0, left: 8.0 });

    stack![base, Element::from(positioned).map(map_event)].width(Length::Fill).height(Length::Fill).into()
}

fn panel_tab_header<'a>(
    tokens: ThemeTokens,
    d: &BrushDynamicsUiSpec,
    active_tab: BrushPanelTab,
) -> Element<'a, StudioEvent> {
    let tab_btn = |label: String, tab: BrushPanelTab| -> Element<'a, StudioEvent> {
        let is_active = active_tab == tab;
        let fg = if is_active { tokens.text } else { tokens.text_muted };
        let line_col = if is_active { tokens.accent } else { Color::TRANSPARENT };
        let underline = container(space()).width(Length::Fill).height(Length::Fixed(2.0)).style(move |_| {
            container::Style { background: Some(Background::Color(line_col)), ..container::Style::default() }
        });
        let inner = column![
            container(text(label).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None))
                .height(Length::Fill)
                .padding([0, 12])
                .align_y(Alignment::Center),
            underline,
        ]
        .spacing(0)
        .height(Length::Fill);
        button(inner)
            .height(Length::Fill)
            .padding(0)
            .style(move |_, st| {
                let bg = if is_active {
                    tokens.surface
                } else if matches!(st, button::Status::Hovered | button::Status::Pressed) {
                    to_iced_color(tokens.raw.surface_hover)
                } else {
                    Color::TRANSPARENT
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: fg,
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                }
            })
            .on_press(StudioEvent::SelectBrushPanelTab(tab))
            .into()
    };

    let close_btn =
        icon_button_enabled(tokens, IconId::Close, ButtonVariant::Ghost, true, StudioEvent::CloseBrushPanel);
    container(
        row![
            tab_btn(d.tab_settings_label.clone(), BrushPanelTab::Settings),
            tab_btn(d.tab_presets_label.clone(), BrushPanelTab::Presets),
            space::horizontal(),
            close_btn,
        ]
        .spacing(2)
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(30.0))
    .padding([0, 6])
    .style(move |_| tokens.dialog_header_style())
    .into()
}

fn brush_settings_two_col<'a>(
    tokens: ThemeTokens,
    brushes: &'a BrushesPanelSpec,
    active_section: BrushSettingsSection,
    scratch: Option<(&'a iced::widget::image::Handle, bool)>,
) -> Element<'a, StudioEvent> {
    let d = &brushes.dynamics;
    let mut left_list = column![].spacing(2).padding([6, 4]).width(Length::Fill);
    for &sec in &BrushSettingsSection::ALL {
        left_list = left_list.push(section_nav_row(tokens, d, sec, sec == active_section));
    }
    let left_col = container(scrollable(left_list).width(Length::Fill).height(Length::Fill))
        .width(Length::Fixed(LEFT_COL_W))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(to_iced_color(tokens.raw.surface_alt))),
            ..container::Style::default()
        });

    let v_sep = container(space()).width(Length::Fixed(1.0)).height(Length::Fill).style(move |_| container::Style {
        background: Some(Background::Color(tokens.border)),
        ..container::Style::default()
    });

    let right_controls = section_detail_controls(tokens, d, active_section);
    let right_controls =
        container(right_controls).padding(Padding { right: 12.0, ..Default::default() }).width(Length::Fill);
    let right_col = container(scrollable(right_controls).width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([8, 10]);

    let top_two_col = row![left_col, v_sep, right_col].spacing(0).width(Length::Fill).height(Length::Fill);

    let eff = effective_preview_dynamics(d);
    let preview_strip =
        container(crate::scratchpad::strip(tokens, &brushes.workflow, scratch, stroke_canvas(&eff, tokens.text)))
            .width(Length::Fill)
            .height(Length::Fixed(PREVIEW_H))
            .padding([4, 8])
            .style(move |_| container::Style {
                background: Some(Background::Color(to_iced_color(tokens.raw.surface_alt))),
                text_color: Some(tokens.text),
                ..container::Style::default()
            });

    column![top_two_col, divider(tokens), preview_strip].spacing(0).width(Length::Fill).height(Length::Fill).into()
}

fn section_nav_row<'a>(
    tokens: ThemeTokens,
    d: &BrushDynamicsUiSpec,
    sec: BrushSettingsSection,
    selected: bool,
) -> Element<'a, StudioEvent> {
    let (label, toggle_info): (&str, Option<(&'static str, bool)>) = match sec {
        BrushSettingsSection::Material => (&d.material.section, None),
        BrushSettingsSection::Pressure => (&d.material.pressure, None),
        BrushSettingsSection::TipShape => (&d.sec_tip_label, None),
        BrushSettingsSection::Taper => (&d.sec_taper_label, Some(("taper_enabled", d.taper_enabled))),
        BrushSettingsSection::ShapeDynamics => {
            (&d.sec_shape_label, Some(("shape_dynamics_enabled", d.shape_dynamics_enabled)))
        }
        BrushSettingsSection::Scattering => (&d.sec_scatter_label, Some(("scattering_enabled", d.scattering_enabled))),
        BrushSettingsSection::ColorDynamics => {
            (&d.sec_color_label, Some(("color_dynamics_enabled", d.color_dynamics_enabled)))
        }
        BrushSettingsSection::Transfer => (&d.sec_transfer_label, Some(("transfer_enabled", d.transfer_enabled))),
        BrushSettingsSection::Smoothing => (&d.sec_smoothing_label, Some(("smoothing_enabled", d.smoothing_enabled))),
    };

    let check_el: Element<'a, StudioEvent> = if let Some((key, enabled)) = toggle_info {
        let icon_el: Element<'a, StudioEvent> = if enabled {
            vector_icon_widget(IconId::Check, 11.0, tokens.accent)
        } else {
            space().width(11).height(11).into()
        };
        let box_bg = if enabled { to_iced_color(tokens.raw.surface_selected) } else { tokens.surface };
        let box_border = if enabled { tokens.accent } else { tokens.border };
        button(center(icon_el))
            .width(Length::Fixed(16.0))
            .height(Length::Fixed(16.0))
            .padding(0)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(box_bg)),
                text_color: tokens.text,
                border: Border { color: box_border, width: 1.0, radius: 3.0.into() },
                shadow: Shadow::default(),
                snap: true,
            })
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.brush.set".to_string(),
                params: json!({ key: !enabled }),
            })
            .into()
    } else {
        space().width(16).height(16).into()
    };

    let fg = if selected { tokens.text } else { tokens.text_muted };
    let label_btn = button(
        container(text(label.to_string()).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None))
            .width(Length::Fill)
            .clip(true)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(26.0))
    .padding([0, 6])
    .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, selected))
    .on_press(StudioEvent::SelectBrushSection(sec));

    row![check_el, label_btn].spacing(4).align_y(Alignment::Center).width(Length::Fill).into()
}

fn section_detail_controls<'a>(
    tokens: ThemeTokens,
    d: &BrushDynamicsUiSpec,
    sec: BrushSettingsSection,
) -> Element<'a, StudioEvent> {
    let items: Vec<Element<'a, StudioEvent>> = match sec {
        BrushSettingsSection::Material => return crate::brush_material::controls(tokens, &d.material),
        BrushSettingsSection::Pressure => return crate::brush_material::curves(tokens, &d.material),
        BrushSettingsSection::TipShape => vec![
            tip_picker(tokens, d),
            command_scrubber(
                tokens,
                &d.size_label,
                format!("{:.0} px", d.size),
                d.size,
                (1.0, 1000.0, 1.0),
                "size",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.hardness_label,
                format!("{:.0}%", d.hardness),
                d.hardness,
                (0.0, 100.0, 1.0),
                "hardness",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.spacing_label,
                format!("{:.0}%", d.spacing_pct),
                d.spacing_pct,
                (1.0, 200.0, 1.0),
                "spacing",
                100.0,
            ),
            command_scrubber(
                tokens,
                &d.angle_label,
                format!("{:.0}°", d.angle_deg),
                d.angle_deg,
                (-180.0, 180.0, 1.0),
                "angle_deg",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.roundness_label,
                format!("{:.0}%", d.roundness_pct),
                d.roundness_pct,
                (10.0, 100.0, 1.0),
                "roundness",
                100.0,
            ),
            command_toggle(tokens, &d.follow_dir_label, d.follow_direction, "follow_direction"),
        ],
        BrushSettingsSection::Taper => vec![
            command_scrubber(
                tokens,
                &d.taper_start_label,
                format!("{:.0} px", d.taper_start),
                d.taper_start,
                (0.0, 200.0, 2.0),
                "taper_start",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.taper_end_label,
                format!("{:.0} px", d.taper_end),
                d.taper_end,
                (0.0, 200.0, 2.0),
                "taper_end",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.taper_tip_size_label,
                format!("{:.0}%", d.taper_tip_size_pct),
                d.taper_tip_size_pct,
                (0.0, 100.0, 2.0),
                "taper_tip_size",
                100.0,
            ),
            command_toggle(tokens, &d.taper_opacity_label, d.taper_opacity, "taper_opacity"),
        ],
        BrushSettingsSection::ShapeDynamics => vec![
            command_scrubber(
                tokens,
                &d.size_jitter_label,
                format!("{:.0}%", d.size_jitter),
                d.size_jitter,
                (0.0, 100.0, 1.0),
                "size_jitter",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.angle_jitter_label,
                format!("{:.0}°", d.angle_jitter),
                d.angle_jitter,
                (0.0, 360.0, 2.0),
                "angle_jitter",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.roundness_jitter_label,
                format!("{:.0}%", d.roundness_jitter),
                d.roundness_jitter,
                (0.0, 100.0, 1.0),
                "roundness_jitter",
                1.0,
            ),
        ],
        BrushSettingsSection::Scattering => vec![
            command_scrubber(
                tokens,
                &d.scatter_label,
                format!("{:.0}%", d.scatter),
                d.scatter,
                (0.0, 100.0, 1.0),
                "scatter",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.scatter_count_label,
                format!("{}", d.scatter_count),
                f32::from(d.scatter_count),
                (1.0, 16.0, 1.0),
                "scatter_count",
                1.0,
            ),
        ],
        BrushSettingsSection::ColorDynamics => vec![
            command_scrubber(
                tokens,
                &d.fg_bg_jitter_label,
                format!("{:.0}%", d.fg_bg_jitter),
                d.fg_bg_jitter,
                (0.0, 100.0, 1.0),
                "fg_bg_jitter",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.hue_jitter_label,
                format!("{:.0}°", d.hue_jitter),
                d.hue_jitter,
                (0.0, 180.0, 2.0),
                "hue_jitter",
                1.0,
            ),
        ],
        BrushSettingsSection::Transfer => vec![
            command_scrubber(
                tokens,
                &d.opacity_jitter_label,
                format!("{:.0}%", d.opacity_jitter),
                d.opacity_jitter,
                (0.0, 100.0, 1.0),
                "opacity_jitter",
                1.0,
            ),
            command_scrubber(
                tokens,
                &d.smudge_label,
                format!("{:.0}%", d.smudge),
                d.smudge,
                (0.0, 100.0, 1.0),
                "smudge_length",
                1.0,
            ),
            command_scrubber(tokens, &d.flow_label, format!("{:.0}%", d.flow), d.flow, (1.0, 100.0, 1.0), "flow", 1.0),
        ],
        BrushSettingsSection::Smoothing => vec![
            command_scrubber(
                tokens,
                &d.smoothing_label,
                format!("{:.0}%", d.smoothing),
                d.smoothing,
                (0.0, 100.0, 1.0),
                "smoothing",
                1.0,
            ),
            command_toggle(tokens, &d.catch_up_label, d.catch_up, "catch_up"),
        ],
    };

    let mut col = column![].spacing(8).width(Length::Fill);
    for item in items {
        col = col.push(item);
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_panel_can_overlap_the_dock_on_compact_windows() {
        let sidebar = photon_painter_ui_kit::RightSidebarSpec {
            visible: true,
            workspace_label: String::new(),
            expanded_groups: vec![],
            collapsed_icons: vec![],
            active_flyout_id: None,
            floating: false,
            pinned: false,
            toggle_floating_tooltip: String::new(),
            pin_tooltip: String::new(),
        };
        let compact = Size::new(640.0, 420.0);
        assert!(workspace_inset(compact, &sidebar) + compute_brush_panel_size(compact).0 + 8.0 <= compact.width);
        assert!(
            workspace_inset(Size::new(1400.0, 900.0), &sidebar)
                > photon_painter_ui_kit::StudioChromeMetrics::default().right_panel_width
        );
    }
    #[test]
    fn brush_panel_size_fits_1080p_and_clamps_640x420() {
        assert_eq!(compute_brush_panel_size(Size::new(1920.0, 1080.0)), (480.0, 440.0));
        let (w_sm, h_sm) = compute_brush_panel_size(Size::new(640.0, 420.0));
        assert_eq!(w_sm, 480.0);
        assert_eq!(h_sm, 336.0);
    }
}
