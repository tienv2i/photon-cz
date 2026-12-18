//! Krita-style canvas Pop-up Palette overlay (`L5`, reusable across Painter apps).
//!
//! Displays favorite brush slots, quick color swatches + recent colors + FG/BG swap,
//! compact Size/Opacity scrubbers, and quick canvas view actions (Fit, Rotate, Mirror, Canvas-Only).

use iced::widget::{button, column, container, mouse_area, opaque, pin, row, space, stack, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Size};
use photon_painter_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_painter_ui_kit::PopupPaletteSpec;
use serde_json::json;

use crate::kit::{divider, icon_button_enabled};
use crate::overlay_tooltip::overlay_safe_tooltip;
use crate::scrubber::CompactScrubber;
use crate::studio::StudioEvent;
use crate::theme::{ThemeTokens, to_iced_color};

const PALETTE_W: f32 = 344.0;
const PALETTE_EST_H: f32 = 332.0;
const PALETTE_MARGIN: f32 = 8.0;

const QUICK_SWATCHES: [Rgba8; 12] = [
    Rgba8::rgb(230, 57, 70),
    Rgba8::rgb(244, 140, 6),
    Rgba8::rgb(255, 209, 102),
    Rgba8::rgb(6, 214, 160),
    Rgba8::rgb(17, 138, 178),
    Rgba8::rgb(58, 134, 255),
    Rgba8::rgb(131, 56, 236),
    Rgba8::rgb(255, 0, 110),
    Rgba8::rgb(255, 255, 255),
    Rgba8::rgb(176, 180, 188),
    Rgba8::rgb(82, 86, 94),
    Rgba8::rgb(20, 20, 24),
];

/// Computes the top-left origin for the Pop-up Palette centered near `anchor` and clamped inside `window_size`.
pub fn popup_palette_origin(anchor: Point, size: Size, window_size: Size) -> Point {
    let max_x = (window_size.width - size.width - PALETTE_MARGIN).max(PALETTE_MARGIN);
    let max_y = (window_size.height - size.height - PALETTE_MARGIN).max(PALETTE_MARGIN);
    let x = (anchor.x - size.width * 0.5).clamp(PALETTE_MARGIN, max_x);
    let y = (anchor.y - size.height * 0.5).clamp(PALETTE_MARGIN, max_y);
    Point::new(x, y)
}

/// Renders the Krita-style Pop-up Palette anchored near `anchor` with click-outside dismissal.
pub fn popup_palette_overlay<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    anchor: Point,
    spec: &'a PopupPaletteSpec,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    let pop_w = PALETTE_W.min((window_size.width - PALETTE_MARGIN * 2.0).max(240.0));
    let max_h = (window_size.height - PALETTE_MARGIN * 2.0).max(220.0);
    let est_h = PALETTE_EST_H.min(max_h);
    let origin = popup_palette_origin(anchor, Size::new(pop_w, est_h), window_size);

    let header = build_header(tokens, spec);
    let slots = build_favorite_slots(tokens, spec);
    let swatches = build_color_rows(tokens, spec);
    let scrubbers = build_quick_scrubbers(tokens, spec, pop_w);
    let view_bar = build_view_actions(tokens, spec);

    let card = container(
        column![header, divider(tokens), slots, divider(tokens), swatches, scrubbers, divider(tokens), view_bar,]
            .spacing(6)
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fixed(pop_w))
    .height(Length::Shrink)
    .max_height(max_h)
    .padding(10)
    .style(move |_| tokens.popup_style());

    let dismiss = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(map_event(StudioEvent::CloseBrushPicker))
        .on_right_press(map_event(StudioEvent::CloseBrushPicker));

    stack![base, dismiss, pin(opaque(card).map(map_event)).x(origin.x).y(origin.y)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn build_header<'a>(tokens: ThemeTokens, spec: &'a PopupPaletteSpec) -> Element<'a, StudioEvent> {
    let fg = swatch_chip(tokens, spec.fg_color, 18.0, true, None);
    let bg = swatch_chip(
        tokens,
        spec.bg_color,
        16.0,
        false,
        Some(StudioEvent::RunCommand { command_id: "painter.colors.swap".to_string(), params: json!({}) }),
    );
    let swap_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Swap,
            ButtonVariant::Ghost,
            true,
            StudioEvent::RunCommand { command_id: "painter.colors.swap".to_string(), params: json!({}) },
        ),
        &spec.swap_tooltip,
    );
    let picker_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::ColorPalette,
            ButtonVariant::Ghost,
            true,
            StudioEvent::OpenColorPicker { target_bg: false },
        ),
        &spec.picker_tooltip,
    );
    let close_btn =
        icon_button_enabled(tokens, IconId::Close, ButtonVariant::Ghost, true, StudioEvent::CloseBrushPicker);

    row![
        text(spec.title.clone()).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None),
        space::horizontal(),
        fg,
        bg,
        swap_btn,
        picker_btn,
        close_btn,
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn build_favorite_slots<'a>(tokens: ThemeTokens, spec: &'a PopupPaletteSpec) -> Element<'a, StudioEvent> {
    let mut rows = column![].spacing(4).width(Length::Fill);
    for chunk in spec.slots.chunks(2) {
        let mut r = row![].spacing(4).width(Length::Fill);
        for slot in chunk {
            let active = slot.active;
            let short_name: String = if slot.name.chars().count() > 16 {
                format!("{}…", slot.name.chars().take(15).collect::<String>())
            } else {
                slot.name.clone()
            };
            let label = format!("{short_name} ({:.0})", slot.size_px);
            let id = slot.id.clone();
            let btn = button(
                container(
                    text(label)
                        .size(11.0)
                        .color(if active { tokens.text } else { tokens.text_muted })
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .clip(true),
            )
            .width(Length::FillPortion(1))
            .height(Length::Fixed(24.0))
            .padding([0, 7])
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
                    shadow: Default::default(),
                    snap: false,
                }
            })
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.brushes.select".to_string(),
                params: json!({ "id": id }),
            });
            r = r.push(btn);
        }
        if chunk.len() == 1 {
            r = r.push(space().width(Length::FillPortion(1)));
        }
        rows = rows.push(r);
    }
    rows.into()
}

fn build_color_rows<'a>(tokens: ThemeTokens, spec: &'a PopupPaletteSpec) -> Element<'a, StudioEvent> {
    let mut quick_row = row![].spacing(4).align_y(Alignment::Center).width(Length::Fill);
    for c in QUICK_SWATCHES {
        let active = c.r == spec.fg_color.r && c.g == spec.fg_color.g && c.b == spec.fg_color.b;
        quick_row = quick_row.push(swatch_chip(
            tokens,
            c,
            20.0,
            active,
            Some(StudioEvent::RunCommand {
                command_id: "painter.colors.set".to_string(),
                params: json!({ "color": [c.r, c.g, c.b, c.a], "target": "fg" }),
            }),
        ));
    }
    let mut col = column![quick_row].spacing(5).width(Length::Fill);
    if !spec.recent_colors.is_empty() {
        let mut recent_row =
            row![text(spec.recent_label.clone()).size(10.5).color(tokens.text_muted).wrapping(text::Wrapping::None),]
                .spacing(4)
                .align_y(Alignment::Center)
                .width(Length::Fill);
        for &c in spec.recent_colors.iter().take(8) {
            let active = c.r == spec.fg_color.r && c.g == spec.fg_color.g && c.b == spec.fg_color.b;
            recent_row = recent_row.push(swatch_chip(
                tokens,
                c,
                18.0,
                active,
                Some(StudioEvent::RunCommand {
                    command_id: "painter.colors.set".to_string(),
                    params: json!({ "color": [c.r, c.g, c.b, c.a], "target": "fg" }),
                }),
            ));
        }
        col = col.push(recent_row);
    }
    col.into()
}

fn build_quick_scrubbers<'a>(tokens: ThemeTokens, spec: &'a PopupPaletteSpec, pop_w: f32) -> Element<'a, StudioEvent> {
    let half_w = ((pop_w - 26.0) * 0.5).max(100.0);
    let size_scrubber = CompactScrubber::new(
        tokens,
        spec.size_label.clone(),
        format!("{:.0} px", spec.brush_size),
        spec.brush_size,
        1.0,
        1000.0,
        1.0,
        half_w,
        true,
        move |v| StudioEvent::RunCommand { command_id: "painter.brush.set".to_string(), params: json!({ "size": v }) },
    );
    let op_scrubber = CompactScrubber::new(
        tokens,
        spec.opacity_label.clone(),
        format!("{:.0}%", spec.brush_opacity),
        spec.brush_opacity,
        1.0,
        100.0,
        1.0,
        half_w,
        true,
        move |v| StudioEvent::RunCommand {
            command_id: "painter.brush.set".to_string(),
            params: json!({ "opacity": v }),
        },
    );
    row![size_scrubber, op_scrubber].spacing(6).width(Length::Fill).into()
}

fn build_view_actions<'a>(tokens: ThemeTokens, spec: &'a PopupPaletteSpec) -> Element<'a, StudioEvent> {
    let fit = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::ZoomFit,
            ButtonVariant::Ghost,
            true,
            StudioEvent::RunCommand {
                command_id: "painter.view.zoomReset".to_string(),
                params: json!({ "fit": true }),
            },
        ),
        &spec.fit_zoom_tooltip,
    );
    let rot_l = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::RotateLeft,
            ButtonVariant::Ghost,
            true,
            StudioEvent::RunCommand {
                command_id: "painter.view.rotate".to_string(),
                params: json!({ "delta_deg": -15.0 }),
            },
        ),
        &spec.rotate_left_tooltip,
    );
    let rot_0 = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::RotateReset,
            ButtonVariant::Ghost,
            true,
            StudioEvent::RunCommand { command_id: "painter.view.rotate.reset".to_string(), params: json!({}) },
        ),
        &spec.rotate_reset_tooltip,
    );
    let rot_r = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::RotateRight,
            ButtonVariant::Ghost,
            true,
            StudioEvent::RunCommand {
                command_id: "painter.view.rotate".to_string(),
                params: json!({ "delta_deg": 15.0 }),
            },
        ),
        &spec.rotate_right_tooltip,
    );
    let mirror = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::MirrorHorizontal,
            if spec.mirror_h { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
            true,
            StudioEvent::RunCommand { command_id: "painter.view.toggleMirror".to_string(), params: json!({}) },
        ),
        &spec.mirror_h_tooltip,
    );
    let canvas_only = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Fullscreen,
            if spec.canvas_only { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
            true,
            StudioEvent::RunCommand { command_id: "painter.view.canvasOnly".to_string(), params: json!({}) },
        ),
        &spec.canvas_only_tooltip,
    );
    row![fit, rot_l, rot_0, rot_r, space::horizontal(), mirror, canvas_only]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

fn swatch_chip<'a>(
    tokens: ThemeTokens,
    color: Rgba8,
    size: f32,
    active: bool,
    on_press: Option<StudioEvent>,
) -> Element<'a, StudioEvent> {
    let fill = to_iced_color(color);
    let border_col = if active { tokens.accent } else { Color::from_rgba(0.0, 0.0, 0.0, 0.35) };
    let border_w = if active { 2.0 } else { 1.0 };
    let mut b = button(space().width(Length::Fill).height(Length::Fill))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .padding(0)
        .style(move |_, _| button::Style {
            background: Some(Background::Color(fill)),
            text_color: tokens.text,
            border: Border { color: border_col, width: border_w, radius: tokens.raw.radius_sm.into() },
            shadow: Default::default(),
            snap: false,
        });
    if let Some(ev) = on_press {
        b = b.on_press(ev);
    }
    b.into()
}

fn with_tip<'a>(
    tokens: ThemeTokens,
    content: impl Into<Element<'a, StudioEvent>>,
    tip: &str,
) -> Element<'a, StudioEvent> {
    if tip.is_empty() {
        return content.into();
    }
    let tip_box = container(text(tip.to_string()).size(11.0).color(tokens.text))
        .padding([3, 6])
        .style(move |_| tokens.popup_style());
    overlay_safe_tooltip(content.into(), tip_box, tooltip::Position::Bottom, 6.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_palette_clamps_cleanly_inside_640x420_window() {
        let win = Size::new(640.0, 420.0);
        let pop = Size::new(PALETTE_W, PALETTE_EST_H);

        let tl = popup_palette_origin(Point::new(10.0, 10.0), pop, win);
        assert!(tl.x >= PALETTE_MARGIN && tl.y >= PALETTE_MARGIN);
        assert!(tl.x + pop.width <= win.width - PALETTE_MARGIN + 0.5);
        assert!(tl.y + pop.height <= win.height - PALETTE_MARGIN + 0.5);

        let br = popup_palette_origin(Point::new(635.0, 415.0), pop, win);
        assert!(br.x >= PALETTE_MARGIN && br.y >= PALETTE_MARGIN);
        assert!(br.x + pop.width <= win.width - PALETTE_MARGIN + 0.5);
        assert!(br.y + pop.height <= win.height - PALETTE_MARGIN + 0.5);
    }
}
