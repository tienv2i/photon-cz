//! Dedicated Brush Settings panel (`L5`, iced-only): grouped Tip / Taper / Dynamics sections
//! around the shared live sine-wave stroke preview.

use iced::widget::{column, container, scrollable, text};
use iced::{Background, Border, Element, Length};
use photon_painter_ui_kit::BrushDynamicsUiSpec;

use crate::brush_settings_controls::{command_scrubber, command_toggle, pair, section, tip_picker};
use crate::brush_settings_preview::stroke_canvas;
use crate::studio::StudioEvent;
use crate::theme::{ThemeTokens, to_iced_color};

const PREVIEW_HEIGHT_PX: f32 = 60.0;

/// Live sine-wave preview (`60 px` tall) on a subtle `surface_alt` board with a `1 px` hairline border.
pub fn brush_stroke_preview<'a>(tokens: ThemeTokens, d: &BrushDynamicsUiSpec) -> Element<'a, StudioEvent> {
    let board = container(stroke_canvas(d, tokens.text))
        .width(Length::Fill)
        .height(Length::Fixed(PREVIEW_HEIGHT_PX))
        .style(move |_| container::Style {
            background: Some(Background::Color(to_iced_color(tokens.raw.surface_alt))),
            text_color: Some(tokens.text),
            border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_sm.into() },
            ..container::Style::default()
        });
    let label = text(d.preview_label.clone()).size(10.5).color(tokens.text_muted).wrapping(text::Wrapping::None);
    column![label, board].spacing(4).width(Length::Fill).into()
}

/// Grouped Brush Settings body: sticky preview above a scrollable Tip/Taper/Dynamics section list.
pub fn brush_settings_panel_body<'a>(tokens: ThemeTokens, d: &BrushDynamicsUiSpec) -> Element<'a, StudioEvent> {
    let tip = section(
        tokens,
        &d.section_tip_label,
        vec![
            pair(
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
            ),
            tip_picker(tokens, d),
            command_scrubber(
                tokens,
                &d.spacing_label,
                format!("{:.0}%", d.spacing_pct),
                d.spacing_pct,
                (1.0, 200.0, 1.0),
                "spacing",
                100.0,
            ),
            pair(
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
            ),
            command_toggle(tokens, &d.follow_dir_label, d.follow_direction, "follow_direction"),
        ],
    );
    let taper = section(
        tokens,
        &d.section_taper_label,
        vec![
            pair(
                command_scrubber(
                    tokens,
                    &d.taper_start_label,
                    format!("{:.0} px", d.taper_start),
                    d.taper_start,
                    (0.0, 200.0, 1.0),
                    "taper_start",
                    1.0,
                ),
                command_scrubber(
                    tokens,
                    &d.taper_end_label,
                    format!("{:.0} px", d.taper_end),
                    d.taper_end,
                    (0.0, 200.0, 1.0),
                    "taper_end",
                    1.0,
                ),
            ),
            command_scrubber(
                tokens,
                &d.taper_tip_size_label,
                format!("{:.0}%", d.taper_tip_size_pct),
                d.taper_tip_size_pct,
                (0.0, 100.0, 1.0),
                "taper_tip_size",
                100.0,
            ),
            command_toggle(tokens, &d.taper_opacity_label, d.taper_opacity, "taper_opacity"),
        ],
    );
    let shape = section(
        tokens,
        &d.section_shape_label,
        vec![
            pair(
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
                    format!("{:.0}%", d.angle_jitter),
                    d.angle_jitter,
                    (0.0, 100.0, 1.0),
                    "angle_jitter",
                    1.0,
                ),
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
    );
    let scattering = section(
        tokens,
        &d.section_scatter_label,
        vec![pair(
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
                format!("{}", d.scatter_count.max(1)),
                f32::from(d.scatter_count.max(1)),
                (1.0, 16.0, 1.0),
                "scatter_count",
                1.0,
            ),
        )],
    );
    let color = section(
        tokens,
        &d.section_color_label,
        vec![
            pair(
                command_scrubber(
                    tokens,
                    &d.opacity_label,
                    format!("{:.0}%", d.opacity),
                    d.opacity,
                    (0.0, 100.0, 1.0),
                    "opacity",
                    1.0,
                ),
                command_scrubber(
                    tokens,
                    &d.flow_label,
                    format!("{:.0}%", d.flow),
                    d.flow,
                    (1.0, 100.0, 1.0),
                    "flow",
                    1.0,
                ),
            ),
            pair(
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
                    &d.hue_jitter_label,
                    format!("{:.0}%", d.hue_jitter),
                    d.hue_jitter,
                    (0.0, 100.0, 1.0),
                    "hue_jitter",
                    1.0,
                ),
            ),
            command_scrubber(
                tokens,
                &d.fg_bg_jitter_label,
                format!("{:.0}%", d.fg_bg_jitter),
                d.fg_bg_jitter,
                (0.0, 100.0, 1.0),
                "fg_bg_jitter",
                1.0,
            ),
            command_toggle(tokens, &d.catch_up_label, d.catch_up, "catch_up"),
        ],
    );
    let sections = column![tip, taper, shape, scattering, color].spacing(6).width(Length::Fill);
    let scroll =
        scrollable(container(sections).padding([4, 8]).width(Length::Fill)).width(Length::Fill).height(Length::Fill);
    column![container(brush_stroke_preview(tokens, d)).padding([6, 8]).width(Length::Fill), scroll]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
