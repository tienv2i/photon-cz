//! Interactive `iced` sidebar panels (`L5`, domain-agnostic):
//! History Jump, Channels (R/G/B/A), Saved Paths, and Navigator (minimap zoom/pan).

use iced::widget::{button, center, column, container, row, scrollable, slider, space, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Theme};
use photon_cz_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_cz_ui_kit::{ChannelsPanelSpec, HistoryPanelSpec, NavigatorPanelSpec, PathsPanelSpec, StudioChromeMetrics};
use serde_json::json;

use crate::kit::{divider, icon_button_enabled};
use crate::pill::vector_icon_widget;
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

fn rgba(c: Rgba8) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a as f32 / 255.0)
}

fn flat_row_style(tokens: ThemeTokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            rgba(tokens.raw.surface_selected)
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            rgba(tokens.raw.surface_hover)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active { tokens.text } else { tokens.text_muted },
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: tokens.raw.radius_sm.into() },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn with_tip<'a>(
    tokens: ThemeTokens,
    inner: impl Into<Element<'a, StudioEvent>>,
    tip: &str,
) -> Element<'a, StudioEvent> {
    if tip.trim().is_empty() {
        return inner.into();
    }
    let m = StudioChromeMetrics::default();
    tooltip(
        inner,
        container(text(tip.to_string()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    )
    .into()
}

/// Interactive History panel with clickable rows that jump directly to any Undo/Redo state.
pub fn history_panel_body<'a>(tokens: ThemeTokens, history: &'a HistoryPanelSpec) -> Element<'a, StudioEvent> {
    if history.entries.is_empty() {
        return container(text(history.empty_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted))
            .padding(tokens.raw.panel_padding())
            .width(Length::Fill)
            .into();
    }
    let mut list = column![].spacing(2).padding([6, 6]).width(Length::Fill);
    for entry in history.entries.iter().rev() {
        let idx = entry.index;
        let marker = if entry.is_current { "●" } else { "○" };
        let fg = if entry.is_current {
            tokens.text
        } else if entry.is_future {
            tokens.text_muted
        } else {
            tokens.text
        };
        let marker_col = if entry.is_current { tokens.accent } else { tokens.text_muted };
        let row_content = row![
            text(marker).size(10.0).color(marker_col).wrapping(text::Wrapping::None),
            text(entry.label.clone()).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None),
            space::horizontal(),
            text(format!("#{idx}")).size(10.0).color(tokens.text_muted).wrapping(text::Wrapping::None),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        let btn = button(row_content)
            .width(Length::Fill)
            .padding([4, 8])
            .style(flat_row_style(tokens, entry.is_current))
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.history.jump".to_string(),
                params: json!({ "index": idx }),
            });
        list = list.push(btn);
    }
    scrollable(list).width(Length::Fill).height(Length::Fill).into()
}

/// Interactive Channels panel toggling R / G / B / A visibility + Reset All.
pub fn channels_panel_body<'a>(tokens: ThemeTokens, channels: &'a ChannelsPanelSpec) -> Element<'a, StudioEvent> {
    let mut rows = column![].spacing(4).padding(tokens.raw.panel_padding()).width(Length::Fill);
    for ch in &channels.channels {
        let key = ch.key.clone();
        let vis = ch.visible;
        let sw = rgba(ch.swatch);
        let badge = container(space()).width(Length::Fixed(14.0)).height(Length::Fixed(14.0)).style(move |_| {
            container::Style {
                background: Some(Background::Color(if vis { sw } else { Color::TRANSPARENT })),
                border: Border { color: sw, width: 1.5, radius: 2.0.into() },
                ..container::Style::default()
            }
        });
        let fg = if vis && channels.has_doc { tokens.text } else { tokens.text_muted };
        let row_content = row![
            badge,
            text(ch.label.clone()).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None),
            space::horizontal(),
            text(if vis { "ON" } else { "OFF" })
                .size(10.0)
                .color(if vis { tokens.accent } else { tokens.text_muted })
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        let mut btn = button(row_content).width(Length::Fill).padding([5, 8]).style(flat_row_style(tokens, vis));
        if channels.has_doc {
            btn = btn.on_press(StudioEvent::RunCommand {
                command_id: "painter.channels.toggle".to_string(),
                params: json!({ "channel": key }),
            });
        }
        rows = rows.push(btn);
    }

    let reset_btn = button(center(
        text(channels.reset_label.clone())
            .size(tokens.raw.font_size_sm)
            .color(if channels.has_doc { tokens.text } else { tokens.text_muted })
            .wrapping(text::Wrapping::None),
    ))
    .width(Length::Fill)
    .padding([5, 8])
    .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
    .on_press_maybe(
        channels
            .has_doc
            .then(|| StudioEvent::RunCommand { command_id: "painter.channels.reset".to_string(), params: json!({}) }),
    );

    column![
        scrollable(rows).width(Length::Fill).height(Length::Fill),
        divider(tokens),
        container(reset_btn).padding(tokens.raw.panel_padding()).width(Length::Fill),
    ]
    .spacing(0)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// Interactive Saved Work Paths panel (Save, Select, Visibility, Fill, Stroke, Make Selection, Delete).
pub fn paths_panel_body<'a>(tokens: ThemeTokens, paths: &'a PathsPanelSpec) -> Element<'a, StudioEvent> {
    let mut rows_col = column![].spacing(3).padding([6, 6]).width(Length::Fill);
    if paths.rows.is_empty() {
        rows_col = rows_col.push(
            container(text(paths.empty_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .padding([4, 4]),
        );
    } else {
        for item in &paths.rows {
            let pid = item.id;
            let vis = item.visible;
            let vis_col = if vis { tokens.accent } else { tokens.text_muted };
            let vis_variant = if vis { ButtonVariant::Secondary } else { ButtonVariant::Ghost };
            let vis_btn = with_tip(
                tokens,
                button(center(vector_icon_widget(IconId::QuickMask, 11.0, vis_col)))
                    .width(Length::Fixed(22.0))
                    .height(Length::Fixed(22.0))
                    .padding(0)
                    .style(move |_, st| tokens.button_style(st, vis_variant, vis))
                    .on_press(StudioEvent::RunCommand {
                        command_id: "painter.paths.toggleVisible".to_string(),
                        params: json!({ "id": pid }),
                    }),
                &paths.vis_tooltip,
            );
            let sel_btn = button(
                row![
                    vector_icon_widget(
                        IconId::Paths,
                        12.0,
                        if item.active { tokens.accent } else { tokens.text_muted }
                    ),
                    text(item.name.clone())
                        .size(tokens.raw.font_size_sm)
                        .color(tokens.text)
                        .wrapping(text::Wrapping::None)
                        .width(Length::Fill),
                    text(format!("{}", item.subpath_count))
                        .size(10.0)
                        .color(tokens.text_muted)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([4, 6])
            .style(flat_row_style(tokens, item.active))
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.paths.select".to_string(),
                params: json!({ "id": pid }),
            });
            rows_col = rows_col.push(row![vis_btn, sel_btn].spacing(4).align_y(Alignment::Center).width(Length::Fill));
        }
    }

    let has_active = paths.has_doc && paths.active_path_id.is_some();
    let save_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::NewFile,
            ButtonVariant::Secondary,
            paths.has_doc,
            StudioEvent::RunCommand { command_id: "painter.paths.save".to_string(), params: json!({}) },
        ),
        &paths.save_tooltip,
    );
    let fill_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Fill,
            ButtonVariant::Secondary,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.paths.fill".to_string(), params: json!({}) },
        ),
        &paths.fill_tooltip,
    );
    let stroke_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Pen,
            ButtonVariant::Secondary,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.paths.stroke".to_string(), params: json!({}) },
        ),
        &paths.stroke_tooltip,
    );
    let sel_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Marquee,
            ButtonVariant::Secondary,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.paths.toSelection".to_string(), params: json!({}) },
        ),
        &paths.to_selection_tooltip,
    );
    let del_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Trash,
            if has_active { ButtonVariant::Danger } else { ButtonVariant::Ghost },
            has_active,
            StudioEvent::RunCommand { command_id: "painter.paths.delete".to_string(), params: json!({}) },
        ),
        &paths.delete_tooltip,
    );

    let footer = container(
        row![save_btn, fill_btn, stroke_btn, sel_btn, space::horizontal(), del_btn]
            .spacing(4)
            .align_y(Alignment::Center),
    )
    .padding(tokens.raw.panel_padding())
    .width(Length::Fill)
    .style(move |_| tokens.dialog_header_style());

    column![scrollable(rows_col).width(Length::Fill).height(Length::Fill), divider(tokens), footer]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Interactive Navigator panel with minimap viewport box, zoom slider, and directional pan controls.
pub fn navigator_panel_body<'a>(tokens: ThemeTokens, nav: &'a NavigatorPanelSpec) -> Element<'a, StudioEvent> {
    let has_doc = nav.has_doc;
    let map_w = 212.0_f32;
    let map_h = 120.0_f32;
    let doc_w = nav.doc_width.max(1) as f32;
    let doc_h = nav.doc_height.max(1) as f32;
    let aspect = (doc_w / doc_h).clamp(0.25, 4.0);
    let (thumb_w, thumb_h) = if aspect >= map_w / map_h {
        (map_w - 16.0, ((map_w - 16.0) / aspect).max(20.0))
    } else {
        (((map_h - 16.0) * aspect).max(20.0), map_h - 16.0)
    };
    let vp_scale = (1.0 / nav.zoom.max(0.25)).clamp(0.15, 1.0);
    let vp_w = (thumb_w * vp_scale).max(12.0);
    let vp_h = (thumb_h * vp_scale).max(10.0);

    let vp_box =
        container(space()).width(Length::Fixed(vp_w)).height(Length::Fixed(vp_h)).style(move |_| container::Style {
            background: Some(Background::Color(Color::from_rgba(
                tokens.accent.r,
                tokens.accent.g,
                tokens.accent.b,
                0.14,
            ))),
            border: Border { color: tokens.accent, width: 1.5, radius: 1.0.into() },
            ..container::Style::default()
        });
    let doc_thumb =
        container(center(vp_box)).width(Length::Fixed(thumb_w)).height(Length::Fixed(thumb_h)).style(move |_| {
            container::Style {
                background: Some(Background::Color(tokens.surface)),
                border: Border { color: tokens.border, width: 1.0, radius: 2.0.into() },
                ..container::Style::default()
            }
        });
    let minimap = container(center(doc_thumb)).width(Length::Fill).height(Length::Fixed(map_h)).style(move |_| {
        container::Style {
            background: Some(Background::Color(rgba(tokens.raw.canvas_backdrop))),
            border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_sm.into() },
            ..container::Style::default()
        }
    });

    let zoom_slider = slider(0.1_f32..=8.0_f32, nav.zoom.clamp(0.1, 8.0), move |z| {
        if has_doc {
            StudioEvent::RunCommand { command_id: "painter.view.zoomSet".to_string(), params: json!({ "zoom": z }) }
        } else {
            StudioEvent::CloseMenu
        }
    })
    .step(0.05_f32)
    .width(Length::Fill);

    let zoom_row = row![
        with_tip(
            tokens,
            icon_button_enabled(
                tokens,
                IconId::ZoomOut,
                ButtonVariant::Secondary,
                has_doc,
                StudioEvent::RunCommand {
                    command_id: "painter.view.zoomStep".to_string(),
                    params: json!({ "delta": -120.0 }),
                },
            ),
            &nav.zoom_out_tooltip,
        ),
        zoom_slider,
        with_tip(
            tokens,
            icon_button_enabled(
                tokens,
                IconId::ZoomIn,
                ButtonVariant::Secondary,
                has_doc,
                StudioEvent::RunCommand {
                    command_id: "painter.view.zoomStep".to_string(),
                    params: json!({ "delta": 120.0 }),
                },
            ),
            &nav.zoom_in_tooltip,
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let pan_step = 80.0_f32;
    let pan_btn = |lbl: &'static str, dx: f32, dy: f32| {
        button(center(text(lbl).size(11.0).color(if has_doc { tokens.text } else { tokens.text_muted })))
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(22.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
            .on_press_maybe(has_doc.then(|| StudioEvent::RunCommand {
                command_id: "painter.view.pan".to_string(),
                params: json!({ "dx": dx, "dy": dy }),
            }))
    };
    let center_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::ZoomFit,
            ButtonVariant::Secondary,
            has_doc,
            StudioEvent::RunCommand {
                command_id: "painter.view.zoomReset".to_string(),
                params: json!({ "fit": true }),
            },
        ),
        &nav.center_tooltip,
    );
    let actual_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::ZoomActual,
            ButtonVariant::Secondary,
            has_doc,
            StudioEvent::RunCommand {
                command_id: "painter.view.zoomReset".to_string(),
                params: json!({ "fit": false }),
            },
        ),
        &nav.zoom_actual_tooltip,
    );

    let pan_row = row![
        pan_btn("←", pan_step, 0.0),
        pan_btn("↑", 0.0, pan_step),
        pan_btn("↓", 0.0, -pan_step),
        pan_btn("→", -pan_step, 0.0),
        space::horizontal(),
        center_btn,
        actual_btn,
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let info = row![
        text(format!("{} × {} px", nav.doc_width, nav.doc_height))
            .size(11.0)
            .color(tokens.text_muted)
            .wrapping(text::Wrapping::None),
        space::horizontal(),
        text(nav.zoom_label.clone()).size(11.0).color(tokens.text).wrapping(text::Wrapping::None),
    ]
    .align_y(Alignment::Center);

    container(column![minimap, info, zoom_row, pan_row].spacing(8).width(Length::Fill))
        .padding(tokens.raw.panel_padding())
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
