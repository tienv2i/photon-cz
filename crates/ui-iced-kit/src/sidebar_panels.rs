//! Interactive `iced` sidebar panels (`L5`, domain-agnostic):
//! History Jump, Channels (R/G/B/A), Saved Paths, and Navigator (minimap zoom/pan).

use iced::widget::{
    button, center, column, container, image, mouse_area, row, scrollable, slider, space, text, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Theme};
use photon_painter_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_painter_ui_kit::{
    ChannelRowKind, ChannelRowSpec, ChannelsPanelSpec, HistoryPanelSpec, NavigatorPanelSpec, PathsPanelSpec,
    StudioChromeMetrics,
};
use serde_json::json;

use crate::kit::{divider, icon_button_enabled};
use crate::layers_panel::LayerThumbMap;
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
    crate::overlay_safe_tooltip(
        inner,
        container(text(tip.to_string()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
        4.0,
    )
}

/// Interactive History panel with Document Snapshots header and clickable Undo/Redo rows.
pub fn history_panel_body<'a>(tokens: ThemeTokens, history: &'a HistoryPanelSpec) -> Element<'a, StudioEvent> {
    let mut sections = column![].spacing(4).width(Length::Fill);

    // Compact Snapshots section (Krita Snapshots / Photoshop History Snapshots)
    let create_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Plus,
            ButtonVariant::Ghost,
            history.has_doc,
            StudioEvent::RunCommand { command_id: "painter.snapshot.create".to_string(), params: json!({}) },
        ),
        &history.create_snapshot_tooltip,
    );
    let snap_header = row![
        text(history.snapshots_title.clone()).size(11.0).color(tokens.text_muted).wrapping(text::Wrapping::None),
        space::horizontal(),
        create_btn,
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .padding([4, 8])
    .width(Length::Fill);
    sections = sections.push(snap_header);

    if !history.snapshots.is_empty() {
        let mut snap_col = column![].spacing(2).padding([0, 6]).width(Length::Fill);
        for snap in &history.snapshots {
            let sid = snap.id;
            let restore_btn = with_tip(
                tokens,
                button(
                    row![
                        vector_icon_widget(IconId::History, 11.0, tokens.accent),
                        text(snap.name.clone())
                            .size(tokens.raw.font_size_sm)
                            .color(tokens.text)
                            .wrapping(text::Wrapping::None),
                        space::horizontal(),
                        text(format!("{}", snap.layer_count))
                            .size(10.0)
                            .color(tokens.text_muted)
                            .wrapping(text::Wrapping::None),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .width(Length::Fill)
                .padding([3, 6])
                .style(flat_row_style(tokens, false))
                .on_press(StudioEvent::RunCommand {
                    command_id: "painter.snapshot.restore".to_string(),
                    params: json!({ "id": sid }),
                }),
                &history.restore_snapshot_tooltip,
            );
            let row = if snap.pinned {
                row![restore_btn].spacing(2).align_y(Alignment::Center).width(Length::Fill)
            } else {
                let del_btn = with_tip(
                    tokens,
                    icon_button_enabled(
                        tokens,
                        IconId::Close,
                        ButtonVariant::Ghost,
                        true,
                        StudioEvent::RunCommand {
                            command_id: "painter.snapshot.delete".to_string(),
                            params: json!({ "id": sid }),
                        },
                    ),
                    &history.delete_snapshot_tooltip,
                );
                row![restore_btn, del_btn].spacing(2).align_y(Alignment::Center).width(Length::Fill)
            };
            snap_col = snap_col.push(row);
        }
        sections = sections.push(snap_col);
    }
    sections = sections.push(divider(tokens));

    if history.entries.is_empty() {
        sections = sections.push(
            container(text(history.empty_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .padding(tokens.raw.panel_padding())
                .width(Length::Fill),
        );
        return scrollable(sections).width(Length::Fill).height(Length::Fill).into();
    }
    let mut list = column![].spacing(2).padding([4, 6]).width(Length::Fill);
    for entry in history.entries.iter().rev() {
        let idx = entry.index;
        let marker_icon = if entry.is_current { IconId::Check } else { IconId::History };
        let fg = if entry.is_current {
            tokens.text
        } else if entry.is_future {
            tokens.text_muted
        } else {
            tokens.text
        };
        let marker_col = if entry.is_current { tokens.accent } else { tokens.text_muted };
        let row_content = row![
            vector_icon_widget(marker_icon, 11.0, marker_col),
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
    sections = sections.push(list);
    scrollable(sections).width(Length::Fill).height(Length::Fill).into()
}

/// PhotoCraft-style Channels panel (Composite, Color channels, Masks, Alpha/Spot rows + 4 footer icons).
pub fn channels_panel_body<'a>(
    tokens: ThemeTokens,
    channels: &'a ChannelsPanelSpec,
    thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    let mut rows = column![].spacing(2).padding([4, 6]).width(Length::Fill);
    for ch in &channels.channels {
        let thumb = thumbs.and_then(|m| m.get(&ch.id));
        rows = rows.push(channel_row_widget(tokens, channels, ch, thumb));
    }
    let footer = channels_footer(tokens, channels);

    column![scrollable(rows).width(Length::Fill).height(Length::Fill), divider(tokens), footer,]
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn channel_eye_event(ch: &ChannelRowSpec) -> StudioEvent {
    match ch.kind {
        ChannelRowKind::Composite => {
            if ch.visible {
                StudioEvent::RunCommand {
                    command_id: "painter.channels.toggle".to_string(),
                    params: json!({ "channel": "rgb" }),
                }
            } else {
                StudioEvent::RunCommand { command_id: "painter.channels.reset".to_string(), params: json!({}) }
            }
        }
        ChannelRowKind::Color => StudioEvent::RunCommand {
            command_id: "painter.channels.toggle".to_string(),
            params: json!({ "channel": ch.key }),
        },
        ChannelRowKind::Alpha => {
            if let Some(aid) = ch.alpha_id {
                StudioEvent::RunCommand {
                    command_id: "painter.channels.toggle".to_string(),
                    params: json!({ "channel": "alpha", "id": aid }),
                }
            } else {
                StudioEvent::RunCommand {
                    command_id: "painter.channels.toggle".to_string(),
                    params: json!({ "channel": "alpha" }),
                }
            }
        }
        ChannelRowKind::LayerMask => {
            StudioEvent::RunCommand { command_id: "painter.mask.toggle".to_string(), params: json!({}) }
        }
        ChannelRowKind::QuickMask => StudioEvent::ToggleQuickMask,
    }
}

fn channel_thumb_tile<'a>(
    tokens: ThemeTokens,
    ch: &'a ChannelRowSpec,
    thumb: Option<&'a image::Handle>,
) -> Element<'a, StudioEvent> {
    let border_col = if ch.active { tokens.accent } else { tokens.border };
    if let Some(handle) = thumb {
        return container(image(handle.clone()).width(Length::Fixed(24.0)).height(Length::Fixed(24.0)))
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(26.0))
            .padding(1)
            .style(move |_| container::Style {
                background: Some(Background::Color(rgba(tokens.raw.canvas_backdrop))),
                border: Border { color: border_col, width: 1.0, radius: 2.0.into() },
                ..container::Style::default()
            })
            .into();
    }
    let sw = rgba(ch.swatch);
    container(space())
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(26.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(sw)),
            border: Border { color: border_col, width: 1.0, radius: 2.0.into() },
            ..container::Style::default()
        })
        .into()
}

fn channel_row_widget<'a>(
    tokens: ThemeTokens,
    spec: &'a ChannelsPanelSpec,
    ch: &'a ChannelRowSpec,
    thumb: Option<&'a image::Handle>,
) -> Element<'a, StudioEvent> {
    let vis_icon = if ch.visible { IconId::Eye } else { IconId::EyeOff };
    let eye_col = if !spec.has_doc {
        Color { a: 0.4, ..tokens.text_muted }
    } else if ch.visible {
        tokens.text
    } else {
        tokens.text_muted
    };
    let eye_btn = with_tip(
        tokens,
        button(center(vector_icon_widget(vis_icon, 13.0, eye_col)))
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(22.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press_maybe(spec.has_doc.then(|| channel_eye_event(ch))),
        &spec.eye_tooltip,
    );

    let thumb_tile = channel_thumb_tile(tokens, ch, thumb);
    let fg = if !spec.has_doc {
        tokens.text_muted
    } else if ch.active || ch.visible {
        tokens.text
    } else {
        tokens.text_muted
    };
    let mut main_row = row![
        thumb_tile,
        text(ch.label.clone()).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None),
        space::horizontal(),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !ch.shortcut.is_empty() {
        main_row =
            main_row.push(text(ch.shortcut.clone()).size(10.0).color(tokens.text_muted).wrapping(text::Wrapping::None));
    }

    let select_ev = StudioEvent::SelectChannel { target: ch.key.clone(), alpha_id: ch.alpha_id };
    let target_btn = button(main_row)
        .width(Length::Fill)
        .padding([3, 6])
        .style(flat_row_style(tokens, ch.active))
        .on_press_maybe(spec.has_doc.then_some(select_ev));

    let full_row = row![eye_btn, target_btn].spacing(4).align_y(Alignment::Center).width(Length::Fill);
    if ch.kind == ChannelRowKind::Alpha
        && let Some(aid) = ch.alpha_id
    {
        return mouse_area(full_row)
            .on_right_press(StudioEvent::RunCommand {
                command_id: "painter.dialog.channelOptions".to_string(),
                params: json!({ "id": aid }),
            })
            .into();
    }
    full_row.into()
}

fn channels_footer<'a>(tokens: ThemeTokens, channels: &'a ChannelsPanelSpec) -> Element<'a, StudioEvent> {
    let has_doc = channels.has_doc;
    let load_ev = if let Some(active_alpha) =
        channels.channels.iter().find(|c| c.kind == ChannelRowKind::Alpha && c.active).and_then(|c| c.alpha_id)
    {
        StudioEvent::RunCommand {
            command_id: "painter.select.load_from_channel".to_string(),
            params: json!({ "id": active_alpha }),
        }
    } else {
        StudioEvent::RunCommand {
            command_id: "painter.select.load_from_channel".to_string(),
            params: json!({ "source": "composite" }),
        }
    };
    let load_btn = with_tip(
        tokens,
        icon_button_enabled(tokens, IconId::Marquee, ButtonVariant::Ghost, has_doc, load_ev),
        &channels.load_selection_tooltip,
    );
    let save_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::LayerMask,
            ButtonVariant::Ghost,
            has_doc && channels.has_selection,
            StudioEvent::RunCommand { command_id: "painter.select.save_to_channel".to_string(), params: json!({}) },
        ),
        &channels.save_selection_tooltip,
    );
    let new_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::NewFile,
            ButtonVariant::Ghost,
            has_doc,
            StudioEvent::RunCommand { command_id: "painter.channels.new".to_string(), params: json!({}) },
        ),
        &channels.new_channel_tooltip,
    );
    let delete_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Trash,
            ButtonVariant::Ghost,
            has_doc && channels.has_active_alpha,
            StudioEvent::RunCommand { command_id: "painter.channels.delete".to_string(), params: json!({}) },
        ),
        &channels.delete_channel_tooltip,
    );
    let reset_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::ResetColors,
            ButtonVariant::Ghost,
            has_doc,
            StudioEvent::RunCommand { command_id: "painter.channels.reset".to_string(), params: json!({}) },
        ),
        &channels.reset_tooltip,
    );

    container(
        row![load_btn, save_btn, new_btn, delete_btn, space::horizontal(), reset_btn]
            .spacing(4)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .padding([4, 8])
    .width(Length::Fill)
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
            ButtonVariant::Ghost,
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
            ButtonVariant::Ghost,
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
            ButtonVariant::Ghost,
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
            ButtonVariant::Ghost,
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

    let avail_x = (thumb_w - vp_w).max(0.0);
    let avail_y = (thumb_h - vp_h).max(0.0);
    let pan_frac_x = (0.5 - nav.pan[0] / (doc_w * nav.zoom.max(0.1)).max(1.0)).clamp(0.0, 1.0);
    let pan_frac_y = (0.5 - nav.pan[1] / (doc_h * nav.zoom.max(0.1)).max(1.0)).clamp(0.0, 1.0);
    let vp_left = avail_x * pan_frac_x;
    let vp_top = avail_y * pan_frac_y;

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
    let doc_thumb = container(vp_box)
        .width(Length::Fixed(thumb_w))
        .height(Length::Fixed(thumb_h))
        .padding(iced::Padding { top: vp_top, right: 0.0, bottom: 0.0, left: vp_left })
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.surface)),
            border: Border { color: tokens.border, width: 1.0, radius: 2.0.into() },
            ..container::Style::default()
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
                ButtonVariant::Ghost,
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
                ButtonVariant::Ghost,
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
    let pan_btn = |icon: IconId, dx: f32, dy: f32| {
        let icon_color = if has_doc { tokens.text } else { tokens.text_muted };
        button(center(vector_icon_widget(icon, 12.0, icon_color)))
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(22.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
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
            ButtonVariant::Ghost,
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
            ButtonVariant::Ghost,
            has_doc,
            StudioEvent::RunCommand {
                command_id: "painter.view.zoomReset".to_string(),
                params: json!({ "fit": false }),
            },
        ),
        &nav.zoom_actual_tooltip,
    );

    let pan_row = row![
        pan_btn(IconId::ChevronLeft, pan_step, 0.0),
        pan_btn(IconId::ArrowUp, 0.0, pan_step),
        pan_btn(IconId::ArrowDown, 0.0, -pan_step),
        pan_btn(IconId::ChevronRight, -pan_step, 0.0),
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
