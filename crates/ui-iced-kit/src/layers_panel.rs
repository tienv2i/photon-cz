//! PhotoCraft-style Layers Inspector panel (`L5`, domain-agnostic `iced` widget).
//!
//! Features:
//! - Blend mode `pick_list` dropdown + continuous `0–100%` Opacity slider
//! - Collapsible search/filter bar (`IconId::Search`)
//! - Lock (`LockAlpha`, `Lock`) & Arrange (`ArrowUp`, `ArrowDown`, `GroupAdd`, `Ungroup`) strip
//! - Hierarchical layer tree with `IconId::Eye`/`EyeOff`, group expand/collapse chevrons,
//!   color label strips, 26×26 layer thumbnails / kind icons, inline rename input,
//!   clipping mask arrows, mask target badges, `fx` badges, and right-click context menu
//! - PhotoCraft-ordered footer action bar (`fx`, `Mask`, `Adjustment`, `New Group`, `New Layer`, `Trash`)

use std::collections::HashMap;

use iced::widget::{
    button, center, column, container, image, mouse_area, pick_list, row, scrollable, slider, space, text, text_input,
    tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Theme};
use photon_cz_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_cz_ui_kit::{LayerRowSpec, LayersPanelSpec, StudioChromeMetrics};
use serde_json::json;

use crate::kit::{divider, icon_button_enabled};
use crate::pill::vector_icon_widget;
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

/// Map `layer_id -> GPU thumbnail Handle` supplied by the GUI shell (`L6`) to avoid cloning pixels into snapshots.
pub type LayerThumbMap = HashMap<u64, image::Handle>;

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

fn mini_icon_btn<'a>(
    tokens: ThemeTokens,
    icon: IconId,
    active: bool,
    enabled: bool,
    event: StudioEvent,
) -> Element<'a, StudioEvent> {
    let fg = if !enabled {
        tokens.text_muted
    } else if active {
        tokens.accent
    } else {
        tokens.text
    };
    button(center(vector_icon_widget(icon, 12.0, fg)))
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(22.0))
        .padding(0)
        .style(move |_, st| {
            let v = if active { ButtonVariant::Primary } else { ButtonVariant::Secondary };
            tokens.button_style(st, v, active)
        })
        .on_press_maybe(enabled.then_some(event))
        .into()
}

/// Renders the complete PhotoCraft-style Layers inspector panel.
pub fn layers_panel_body<'a>(
    tokens: ThemeTokens,
    layers: &'a LayersPanelSpec,
    thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    let header = layers_header(tokens, layers);
    let mut rows_col = column![].spacing(2).padding([4, 6]).width(Length::Fill);
    for layer_row in &layers.rows {
        let thumb = thumbs.and_then(|m| m.get(&layer_row.id));
        rows_col = rows_col.push(layer_row_widget(tokens, layers, layer_row, thumb));
    }
    let footer = layers_footer(tokens, layers);

    column![
        header,
        divider(tokens),
        scrollable(rows_col).width(Length::Fill).height(Length::Fill),
        divider(tokens),
        footer,
    ]
    .spacing(0)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn layers_header<'a>(tokens: ThemeTokens, layers: &'a LayersPanelSpec) -> Element<'a, StudioEvent> {
    let has_active = layers.active_layer_id.is_some();
    let mut col = column![].spacing(5).width(Length::Fill);

    if layers.show_filter {
        let search_input = text_input(&layers.search_placeholder, &layers.filter_query)
            .on_input(StudioEvent::LayerFilterChanged)
            .size(tokens.raw.font_size_sm)
            .padding([3, 6])
            .width(Length::Fill)
            .style(move |_, st| tokens.input_style(st));
        let clear_btn = icon_button_enabled(
            tokens,
            IconId::Close,
            ButtonVariant::Ghost,
            !layers.filter_query.is_empty(),
            StudioEvent::LayerFilterChanged(String::new()),
        );
        col = col.push(
            row![vector_icon_widget(IconId::Search, 12.0, tokens.text_muted), search_input, clear_btn]
                .spacing(4)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        );
    }

    // Row 1: Blend Mode pick_list + Opacity slider
    let blend_widget: Element<'a, StudioEvent> = if has_active && !layers.blend_options.is_empty() {
        let selected = layers
            .blend_options
            .iter()
            .find(|o| **o == layers.active_blend_label)
            .cloned()
            .or_else(|| Some(layers.active_blend_label.clone()));
        pick_list(layers.blend_options.clone(), selected, StudioEvent::SetLayerBlend)
            .width(Length::FillPortion(6))
            .text_size(tokens.raw.font_size_sm)
            .padding([3, 6])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style())
            .into()
    } else {
        container(
            text(layers.active_blend_label.clone())
                .size(tokens.raw.font_size_sm)
                .color(tokens.text_muted)
                .wrapping(text::Wrapping::None),
        )
        .width(Length::FillPortion(6))
        .padding([3, 6])
        .style(move |_| tokens.panel_style())
        .into()
    };

    let op_slider = slider(0.0_f32..=100.0_f32, f32::from(layers.active_opacity_pct), move |pct| {
        if has_active { StudioEvent::SetLayerOpacity((pct / 100.0).clamp(0.0, 1.0)) } else { StudioEvent::CloseMenu }
    })
    .step(1.0_f32)
    .width(Length::Fill);

    let op_col = row![
        op_slider,
        text(format!("{}%", layers.active_opacity_pct))
            .size(10.0)
            .color(if has_active { tokens.text } else { tokens.text_muted })
            .wrapping(text::Wrapping::None)
            .width(Length::Fixed(30.0)),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::FillPortion(5));

    col = col.push(row![blend_widget, op_col].spacing(6).align_y(Alignment::Center).width(Length::Fill));

    // Row 2: Lock strip + Arrange + Filter toggle
    col = col.push(layers_lock_arrange_strip(tokens, layers, has_active));

    container(col).padding(tokens.raw.panel_padding()).width(Length::Fill).into()
}

fn layers_lock_arrange_strip<'a>(
    tokens: ThemeTokens,
    layers: &'a LayersPanelSpec,
    has_active: bool,
) -> Element<'a, StudioEvent> {
    let lock_alpha_btn = with_tip(
        tokens,
        mini_icon_btn(
            tokens,
            IconId::LockAlpha,
            layers.active_lock_alpha,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.layer.toggleLockAlpha".to_string(), params: json!({}) },
        ),
        &layers.lock_alpha_tooltip,
    );
    let lock_btn = with_tip(
        tokens,
        mini_icon_btn(
            tokens,
            IconId::Lock,
            layers.active_locked,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.layer.toggleLock".to_string(), params: json!({}) },
        ),
        &layers.lock_tooltip,
    );
    let up_btn = with_tip(
        tokens,
        mini_icon_btn(
            tokens,
            IconId::ArrowUp,
            false,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.reorder".to_string(),
                params: json!({ "direction": "up" }),
            },
        ),
        &layers.move_up_tooltip,
    );
    let down_btn = with_tip(
        tokens,
        mini_icon_btn(
            tokens,
            IconId::ArrowDown,
            false,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.reorder".to_string(),
                params: json!({ "direction": "down" }),
            },
        ),
        &layers.move_down_tooltip,
    );
    let grp_btn = with_tip(
        tokens,
        mini_icon_btn(
            tokens,
            IconId::GroupAdd,
            false,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.layer.group".to_string(), params: json!({}) },
        ),
        &layers.group_tooltip,
    );
    let ungrp_btn = with_tip(
        tokens,
        mini_icon_btn(
            tokens,
            IconId::Ungroup,
            false,
            has_active && layers.active_can_ungroup,
            StudioEvent::RunCommand { command_id: "painter.layer.ungroup".to_string(), params: json!({}) },
        ),
        &layers.ungroup_tooltip,
    );
    let filter_btn = with_tip(
        tokens,
        mini_icon_btn(tokens, IconId::Search, layers.show_filter, true, StudioEvent::ToggleLayerFilter),
        &layers.filter_tooltip,
    );

    row![
        text(layers.lock_label.clone()).size(10.0).color(tokens.text_muted).wrapping(text::Wrapping::None),
        lock_alpha_btn,
        lock_btn,
        space::horizontal(),
        up_btn,
        down_btn,
        grp_btn,
        ungrp_btn,
        filter_btn,
    ]
    .spacing(3)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn layer_row_widget<'a>(
    tokens: ThemeTokens,
    layers: &'a LayersPanelSpec,
    item: &'a LayerRowSpec,
    thumb: Option<&'a image::Handle>,
) -> Element<'a, StudioEvent> {
    let lid = item.id;
    let vis_icon = if item.visible { IconId::Eye } else { IconId::EyeOff };
    let vis_color = if item.visible { tokens.text } else { tokens.text_muted };
    let vis_btn = with_tip(
        tokens,
        button(center(vector_icon_widget(vis_icon, 12.0, vis_color)))
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(flat_row_style(tokens, false))
            .on_press(StudioEvent::ToggleLayerVisibility(lid)),
        &layers.visibility_tooltip,
    );

    let mut row_items = row![].spacing(3).align_y(Alignment::Center).width(Length::Fill);

    // Optional PhotoCraft color label strip on the left edge
    if let Some(tag_rgba) = item.label_color {
        let tag_col = rgba(tag_rgba);
        row_items =
            row_items.push(container(space()).width(Length::Fixed(3.0)).height(Length::Fixed(28.0)).style(move |_| {
                container::Style {
                    background: Some(Background::Color(tag_col)),
                    border: Border { radius: 1.5.into(), ..Border::default() },
                    ..container::Style::default()
                }
            }));
    }

    row_items = row_items.push(vis_btn);

    if item.depth > 0 {
        row_items = row_items.push(space::horizontal().width(Length::Fixed(f32::from(item.depth) * 12.0)));
    }
    if item.clip_to_below {
        row_items = row_items.push(vector_icon_widget(IconId::ClippingMask, 11.0, tokens.accent));
    }
    if item.is_group {
        let chev = if item.expanded { IconId::ChevronDown } else { IconId::ChevronRight };
        let expand_btn = button(center(vector_icon_widget(chev, 10.0, tokens.text_muted)))
            .width(Length::Fixed(16.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(flat_row_style(tokens, false))
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.layer.setExpanded".to_string(),
                params: json!({ "id": lid }),
            });
        row_items = row_items.push(expand_btn);
    }

    // 26x26 Layer Thumbnail / Kind Preview
    row_items = row_items.push(layer_thumbnail_tile(tokens, item, thumb));

    // Name / Inline Rename
    let content_focused = item.active && !item.editing_mask;
    let is_renaming = layers.renaming_layer_id == Some(lid);
    let center_el: Element<'a, StudioEvent> = if is_renaming {
        text_input(&item.name, &layers.rename_draft)
            .on_input(StudioEvent::LayerRenameChanged)
            .on_submit(StudioEvent::LayerRenameCommit)
            .size(tokens.raw.font_size_sm)
            .padding([3, 6])
            .width(Length::Fill)
            .style(move |_, st| tokens.input_style(st))
            .into()
    } else {
        let name_fg = if item.visible { tokens.text } else { tokens.text_muted };
        let name_widget: Element<'a, StudioEvent> = if item.is_clipping_base {
            let line_col = name_fg;
            column![
                text(item.name.clone()).size(tokens.raw.font_size_sm).color(name_fg).wrapping(text::Wrapping::None),
                container(space()).width(Length::Fill).height(Length::Fixed(1.0)).style(move |_| container::Style {
                    background: Some(Background::Color(line_col)),
                    ..container::Style::default()
                }),
            ]
            .spacing(0)
            .into()
        } else {
            text(item.name.clone()).size(tokens.raw.font_size_sm).color(name_fg).wrapping(text::Wrapping::None).into()
        };
        let label_col = column![
            name_widget,
            text(format!("{} · {}%", item.blend_label, item.opacity_pct))
                .size(10.0)
                .color(tokens.text_muted)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(1)
        .width(Length::Fill);

        let full_tip = format!("{} ({} · {}%)", item.name, item.blend_label, item.opacity_pct);
        let select_btn = button(container(label_col).width(Length::Fill).clip(true).padding([2, 5]))
            .width(Length::Fill)
            .padding(0)
            .style(flat_row_style(tokens, content_focused))
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.layer.select".to_string(),
                params: json!({ "id": lid, "target": "content" }),
            });
        with_tip(tokens, select_btn, &full_tip)
    };
    row_items = row_items.push(center_el);

    // Status badges (Mask, Lock Alpha, Lock, fx)
    if item.has_mask {
        let mask_focused = item.active && item.editing_mask;
        let mask_col = if item.mask_enabled { tokens.text } else { tokens.text_muted };
        let mask_btn = button(center(vector_icon_widget(IconId::LayerMask, 12.0, mask_col)))
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(22.0))
            .padding(0)
            .style(move |_, st| {
                let v = if mask_focused { ButtonVariant::Primary } else { ButtonVariant::Secondary };
                tokens.button_style(st, v, mask_focused)
            })
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.mask.setTarget".to_string(),
                params: json!({ "id": lid, "target": "mask" }),
            });
        row_items = row_items.push(mask_btn);
    }
    if item.lock_alpha {
        row_items = row_items.push(with_tip(
            tokens,
            mini_icon_btn(
                tokens,
                IconId::LockAlpha,
                true,
                true,
                StudioEvent::RunCommand {
                    command_id: "painter.layer.toggleLockAlpha".to_string(),
                    params: json!({ "id": lid }),
                },
            ),
            &layers.lock_alpha_tooltip,
        ));
    }
    if item.locked {
        row_items = row_items.push(with_tip(
            tokens,
            mini_icon_btn(
                tokens,
                IconId::Lock,
                true,
                true,
                StudioEvent::RunCommand {
                    command_id: "painter.layer.toggleLock".to_string(),
                    params: json!({ "id": lid }),
                },
            ),
            &layers.lock_tooltip,
        ));
    }
    if item.has_effects {
        let fx_badge = button(center(vector_icon_widget(IconId::Effects, 12.0, tokens.accent)))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(22.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.effectsDialog.open".to_string(),
                params: json!({ "id": lid }),
            });
        row_items = row_items.push(fx_badge);
    }

    let row_box = container(row_items).width(Length::Fill).padding([1, 2]).style(move |_| {
        if item.active {
            container::Style {
                background: Some(Background::Color(rgba(tokens.raw.surface_selected))),
                border: Border { color: Color::TRANSPARENT, width: 0.0, radius: tokens.raw.radius_sm.into() },
                ..container::Style::default()
            }
        } else {
            container::Style::default()
        }
    });

    mouse_area(row_box).on_right_press(StudioEvent::OpenLayerContextMenu(lid)).into()
}

fn layer_thumbnail_tile<'a>(
    tokens: ThemeTokens,
    item: &'a LayerRowSpec,
    thumb: Option<&'a image::Handle>,
) -> Element<'a, StudioEvent> {
    let border_col = if item.active { tokens.accent } else { tokens.border };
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
    if let Some(sw) = item.fill_swatch {
        let fill_col = rgba(sw);
        return container(space())
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(26.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(fill_col)),
                border: Border { color: border_col, width: 1.0, radius: 2.0.into() },
                ..container::Style::default()
            })
            .into();
    }
    let icon_col = if item.is_group { tokens.accent } else { tokens.text_muted };
    container(center(vector_icon_widget(item.kind_icon, 13.0, icon_col)))
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(26.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.surface)),
            border: Border { color: border_col, width: 1.0, radius: 2.0.into() },
            ..container::Style::default()
        })
        .into()
}

fn layers_footer<'a>(tokens: ThemeTokens, layers: &'a LayersPanelSpec) -> Element<'a, StudioEvent> {
    let has_active = layers.active_layer_id.is_some();
    let fx_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Effects,
            ButtonVariant::Secondary,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.effectsDialog.open".to_string(), params: json!({}) },
        ),
        &layers.effects_tooltip,
    );
    let mask_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::LayerMask,
            if layers.active_has_mask { ButtonVariant::Primary } else { ButtonVariant::Secondary },
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.mask.add".to_string(),
                params: json!({ "mode": "reveal_all" }),
            },
        ),
        &layers.add_mask_tooltip,
    );
    let clip_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::ClippingMask,
            if layers.active_clipped { ButtonVariant::Primary } else { ButtonVariant::Secondary },
            has_active,
            StudioEvent::RunCommand { command_id: "painter.layer.toggleClippingMask".to_string(), params: json!({}) },
        ),
        &layers.toggle_clip_tooltip,
    );
    let adj_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Adjustments,
            ButtonVariant::Secondary,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.addAdjustment".to_string(),
                params: json!({ "kind": "brightness_contrast" }),
            },
        ),
        &layers.add_adjustment_tooltip,
    );
    let new_group_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Folder,
            ButtonVariant::Secondary,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.layer.addGroup".to_string(), params: json!({}) },
        ),
        &layers.new_group_tooltip,
    );
    let add_btn = with_tip(
        tokens,
        icon_button_enabled(tokens, IconId::NewFile, ButtonVariant::Secondary, true, StudioEvent::AddLayer),
        &layers.add_label,
    );
    let del_raw = match layers.active_layer_id {
        Some(id) if layers.can_delete => {
            icon_button_enabled(tokens, IconId::Trash, ButtonVariant::Danger, true, StudioEvent::DeleteLayer(id))
        }
        _ => icon_button_enabled(tokens, IconId::Trash, ButtonVariant::Ghost, false, StudioEvent::AddLayer),
    };
    let del_btn = with_tip(tokens, del_raw, &layers.delete_label);

    container(
        row![fx_btn, mask_btn, clip_btn, adj_btn, new_group_btn, add_btn, space::horizontal(), del_btn]
            .spacing(3)
            .align_y(Alignment::Center),
    )
    .padding(tokens.raw.panel_padding())
    .width(Length::Fill)
    .style(move |_| tokens.dialog_header_style())
    .into()
}
