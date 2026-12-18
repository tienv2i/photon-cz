//! Brush Preset Popover content & vector brush-tip preview widget (`L5`, iced-only).

use iced::widget::{button, canvas, column, container, row, scrollable, space, text, text_input, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Shadow, Theme, mouse};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::{
    BRUSH_SETTINGS_FLYOUT_ID, BrushPopoverSpec, BrushPresetEntrySpec, BrushTipPreviewSpec, BrushesPanelSpec,
};

use crate::kit::{divider, icon_button_enabled};
use crate::pill::vector_icon_widget;
use crate::scrubber::CompactScrubber;
use crate::studio::StudioEvent;
use crate::theme::{ThemeTokens, to_iced_color};

const TIP_RINGS: usize = 6;
const PREVIEW_ROW_PX: f32 = 26.0;

/// Renders hardness as concentric translucent vector rings around a rotated tip silhouette.
struct TipProgram {
    tip: BrushTipPreviewSpec,
    color: Color,
}

impl<Message> canvas::Program<Message> for TipProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = frame.center();
        let radius = (bounds.width.min(bounds.height) * 0.5 - 1.5).max(1.5);
        let roundness = if self.tip.roundness <= 0.05 { 1.0 } else { self.tip.roundness.clamp(0.15, 1.0) };
        let core = self.tip.hardness.clamp(0.0, 1.0).max(0.12);
        let angle = self.tip.angle_deg.to_radians();
        for index in 0..TIP_RINGS {
            let t = index as f32 / (TIP_RINGS - 1) as f32;
            let fraction = 1.0 - (1.0 - core) * t;
            let ring = Color { a: self.color.a * (0.12 + 0.88 * t * t), ..self.color };
            let path = tip_path(&self.tip.tip_shape, center, radius * fraction, radius * fraction * roundness, angle);
            frame.fill(&path, ring);
        }
        if self.tip.is_eraser {
            let from = Point::new(center.x - radius * 0.34, center.y + radius * 0.34);
            let to = Point::new(center.x + radius * 0.34, center.y - radius * 0.34);
            let stroke = canvas::Stroke::default().with_width(1.3).with_color(Color { a: 0.82, ..self.color });
            frame.stroke(&canvas::Path::line(from, to), stroke);
        }
        vec![frame.into_geometry()]
    }
}

fn closed_path(points: &[Point]) -> canvas::Path {
    canvas::Path::new(|builder| {
        if let Some(first) = points.first() {
            builder.move_to(*first);
            for point in points.iter().skip(1) {
                builder.line_to(*point);
            }
            builder.close();
        }
    })
}

fn radial_points(rotated: impl Fn(f32, f32) -> Point, segments: usize, rx: f32, ry: f32) -> Vec<Point> {
    let step = std::f32::consts::TAU / segments as f32;
    (0..segments)
        .map(|index| {
            let theta = step * index as f32 - std::f32::consts::FRAC_PI_2;
            let magnitude = if segments == 10 && index % 2 == 1 { 0.46 } else { 1.0 };
            rotated(rx * magnitude * theta.cos(), ry * magnitude * theta.sin())
        })
        .collect()
}

/// Builds a crisp round / square / soft-star silhouette with ellipse ratio and rotation applied.
pub(crate) fn tip_path(shape: &str, center: Point, rx: f32, ry: f32, angle: f32) -> canvas::Path {
    let (cos, sin) = (angle.cos(), angle.sin());
    let rotated = |x: f32, y: f32| Point::new(center.x + x * cos - y * sin, center.y + x * sin + y * cos);
    match shape {
        "square" | "block" | "bristle" => closed_path(&[
            rotated(-rx * 0.84, -ry * 0.84),
            rotated(rx * 0.84, -ry * 0.84),
            rotated(rx * 0.84, ry * 0.84),
            rotated(-rx * 0.84, ry * 0.84),
        ]),
        "soft_star" | "star" => closed_path(&radial_points(rotated, 10, rx, ry)),
        _ => closed_path(&radial_points(rotated, 40, rx, ry)),
    }
}

/// Vector tip preview usable at 16–18 px in a trigger and 24–28 px in preset rows.
pub fn brush_tip_preview_widget<'a, Message: 'a>(
    tokens: ThemeTokens,
    tip: &BrushTipPreviewSpec,
    box_size: f32,
) -> Element<'a, Message> {
    let color = if tip.is_eraser { tokens.text_muted } else { tokens.text };
    let size = box_size.clamp(12.0, 48.0);
    canvas(TipProgram { tip: tip.clone(), color }).width(Length::Fixed(size)).height(Length::Fixed(size)).into()
}

/// Room for all seven localized filter chips and the two-column canvas controls.
pub fn brush_picker_width(window_width: f32) -> f32 {
    (window_width - 16.0).clamp(0.0, 448.0)
}

fn quick_scrubber<'a>(
    tokens: ThemeTokens,
    label: &str,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    param: &'static str,
) -> Element<'a, StudioEvent> {
    CompactScrubber::new(
        tokens,
        label.to_string(),
        value_text,
        value,
        range.0,
        range.1,
        range.2,
        0.0,
        true,
        move |next| StudioEvent::RunCommand {
            command_id: "painter.brush.set".to_string(),
            params: serde_json::json!({ param: next }),
        },
    )
    .into()
}

/// Subtle preset row style: quiet `surface_hover` fill plus a `1 px` accent outline when active.
fn preset_row_style(tokens: ThemeTokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if active {
            to_iced_color(tokens.raw.surface_hover)
        } else if hovered {
            to_iced_color(tokens.raw.surface_alt)
        } else {
            Color::TRANSPARENT
        };
        let border = if active {
            Border { color: tokens.accent, width: 1.0, radius: tokens.raw.radius_sm.into() }
        } else {
            Border { color: Color::TRANSPARENT, width: 0.0, radius: tokens.raw.radius_sm.into() }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { tokens.text } else { tokens.text_muted },
            border,
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn preset_row<'a>(tokens: ThemeTokens, preset: &'a BrushPresetEntrySpec) -> Element<'a, StudioEvent> {
    let tip = BrushTipPreviewSpec {
        tip_shape: preset.tip_shape.clone(),
        hardness: (preset.hardness / 100.0).clamp(0.0, 1.0),
        roundness: if preset.roundness <= 0.0 { 1.0 } else { preset.roundness },
        angle_deg: 0.0,
        size_px: preset.size,
        is_eraser: false,
    };
    let check: Element<'a, StudioEvent> = if preset.selected {
        container(vector_icon_widget(IconId::Check, 11.0, tokens.accent))
            .width(Length::Fixed(14.0))
            .align_x(iced::alignment::Horizontal::Center)
            .into()
    } else {
        space().width(Length::Fixed(14.0)).into()
    };
    let name = container(
        text(preset.name.clone()).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None),
    )
    .width(Length::Fill)
    .clip(true);
    let size =
        text(format!("{:.0} px", preset.size)).size(11.0).color(tokens.text_muted).wrapping(text::Wrapping::None);
    let inner = row![check, brush_tip_preview_widget(tokens, &tip, PREVIEW_ROW_PX), name, size]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    button(inner)
        .width(Length::Fill)
        .padding([3, 6])
        .style(preset_row_style(tokens, preset.selected))
        .on_press(StudioEvent::SelectBrushPreset(preset.id.clone()))
        .into()
}

fn group_rows<'a>(
    tokens: ThemeTokens,
    popover: &'a BrushPopoverSpec,
    presets: &'a [BrushPresetEntrySpec],
    builtin: bool,
) -> Vec<Element<'a, StudioEvent>> {
    presets
        .iter()
        .filter(|preset| preset.builtin == builtin && popover.matches_preset(&preset.name))
        .map(|preset| preset_row(tokens, preset))
        .collect()
}

fn group_header<'a>(tokens: ThemeTokens, label: &str) -> Element<'a, StudioEvent> {
    container(text(label.to_string()).size(10.5).color(tokens.text_muted).wrapping(text::Wrapping::None))
        .padding([4, 6])
        .width(Length::Fill)
        .into()
}

/// Renders the Brush Popover body: quick scalars, filter field, grouped preset list and empty state.
pub fn brush_popover_content<'a>(
    tokens: ThemeTokens,
    brushes: &'a BrushesPanelSpec,
    popover: &'a BrushPopoverSpec,
    max_list_height: f32,
) -> Element<'a, StudioEvent> {
    let dynamics = &brushes.dynamics;
    let settings: Element<'a, StudioEvent> = icon_button_enabled(
        tokens,
        IconId::Settings,
        ButtonVariant::Ghost,
        true,
        StudioEvent::ToggleSidebarFlyout(BRUSH_SETTINGS_FLYOUT_ID.to_string()),
    );
    let settings_tip =
        container(text(popover.settings_tooltip.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(6)
            .style(move |_| tokens.panel_style());
    let quick_row = row![
        quick_scrubber(
            tokens,
            &dynamics.size_label,
            format!("{:.0} px", dynamics.size),
            dynamics.size,
            (1.0, 1000.0, 1.0),
            "size",
        ),
        quick_scrubber(
            tokens,
            &dynamics.hardness_label,
            format!("{:.0}%", dynamics.hardness),
            dynamics.hardness,
            (0.0, 100.0, 1.0),
            "hardness",
        ),
        crate::overlay_safe_tooltip(settings, settings_tip, tooltip::Position::Bottom, 4.0),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let search = text_input(&popover.search_placeholder, &popover.search_query)
        .on_input(StudioEvent::SetBrushPopoverFilter)
        .size(tokens.raw.font_size_sm)
        .padding([3, 6])
        .width(Length::Fill)
        .style(move |_, status| tokens.input_style(status));
    let clear = icon_button_enabled(
        tokens,
        IconId::Close,
        ButtonVariant::Ghost,
        !popover.search_query.is_empty(),
        StudioEvent::SetBrushPopoverFilter(String::new()),
    );
    let search_row = row![vector_icon_widget(IconId::Search, 12.0, tokens.text_muted), search, clear]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let builtin_rows = group_rows(tokens, popover, &brushes.presets, true);
    let custom_rows = group_rows(tokens, popover, &brushes.presets, false);
    let has_builtin = !builtin_rows.is_empty();
    let has_custom = !custom_rows.is_empty();
    let mut list = column![].spacing(1).width(Length::Fill);
    if has_builtin {
        list = list.push(group_header(tokens, &popover.group_builtin_label));
    }
    for row in builtin_rows {
        list = list.push(row);
    }
    if has_custom {
        if has_builtin {
            list = list.push(container(divider(tokens)).padding([2, 6]));
        }
        list = list.push(group_header(tokens, &popover.group_custom_label));
        for row in custom_rows {
            list = list.push(row);
        }
    }
    if !has_builtin && !has_custom {
        list = list.push(
            container(text(popover.no_matches_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .padding([10, 6])
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Center),
        );
    }
    let list_scroll = container(
        scrollable(list)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4),
            ))
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height(max_list_height)
    .clip(true);

    let tag_bar = brush_tag_chips_bar(tokens, &brushes.active_tag, &brushes.tag_chips);
    container(column![quick_row, search_row, tag_bar, divider(tokens), list_scroll].spacing(6).width(Length::Fill))
        .width(Length::Fill)
        .into()
}

/// Horizontal scrollable row of localized Krita-style brush tag filter chips (`All`, `Favorites`, `Sketch`, ...).
pub fn brush_tag_chips_bar<'a>(
    tokens: ThemeTokens,
    active_tag: &str,
    chips: &'a [(String, String)],
) -> Element<'a, StudioEvent> {
    if chips.is_empty() {
        return space().width(Length::Shrink).height(Length::Fixed(0.0)).into();
    }
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    for (id, label) in chips {
        let active = active_tag.eq_ignore_ascii_case(id);
        let tag_id = id.clone();
        let chip = button(
            text(label.clone())
                .size(10.5)
                .color(if active { tokens.text } else { tokens.text_muted })
                .wrapping(text::Wrapping::None),
        )
        .height(Length::Fixed(22.0))
        .padding([2, 8])
        .style(move |_, status| {
            let bg = if active {
                to_iced_color(tokens.raw.surface_selected)
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                to_iced_color(tokens.raw.surface_hover)
            } else {
                tokens.surface_alt
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: tokens.text,
                border: Border {
                    color: if active { tokens.accent } else { tokens.border },
                    width: 1.0,
                    radius: tokens.raw.radius_sm.into(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        })
        .on_press(StudioEvent::RunCommand {
            command_id: "painter.brushes.setTagFilter".to_string(),
            params: serde_json::json!({ "tag": tag_id }),
        });
        r = r.push(chip);
    }
    scrollable(r)
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(3).margin(0).scroller_width(3)))
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn brush_picker_fits_filters_and_keeps_a_window_margin() {
        for w in [640.0, 1440.0, 1920.0] {
            assert_eq!(super::brush_picker_width(w), 448.0)
        }
        assert_eq!(super::brush_picker_width(360.0), 344.0);
    }
}
