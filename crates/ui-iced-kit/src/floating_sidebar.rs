//! Non-reflowing Right Sidebar overlay (Docked flyout overlay + Floating icon strip & card) (`L5`).

use iced::widget::{button, center, column, container, opaque, row, scrollable, space, stack, text, tooltip};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Size, Vector};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::{RightSidebarSpec, SidebarPanelTab, StudioChromeMetrics};
use serde_json::json;

use crate::kit::divider;
use crate::layers_panel::LayerThumbMap;
use crate::pill::vector_icon_widget;
use crate::studio::{StudioEvent, flyout_panel_card_pub};
use crate::theme::ThemeTokens;

/// Computes clamped `(panel_w, panel_max_h)` for a floating sidebar card so `640×420` never overflows.
#[must_use]
pub fn compute_floating_panel_size(window_size: Size, desired_w: f32) -> (f32, f32) {
    let max_w = (window_size.width - 72.0).max(180.0);
    let max_h = (window_size.height - 96.0).max(160.0);
    (desired_w.min(max_w), max_h)
}

fn find_panel_tab<'a>(spec: &'a RightSidebarSpec, id: &str) -> Option<&'a SidebarPanelTab> {
    if let Some(t) = spec.collapsed_icons.iter().find(|t| t.id == id) {
        return Some(t);
    }
    for grp in &spec.expanded_groups {
        if let Some(t) = grp.tabs.iter().find(|t| t.id == id) {
            return Some(t);
        }
    }
    None
}

fn strip_icon_button<'a>(
    tokens: ThemeTokens,
    icon: IconId,
    label: String,
    active: bool,
    event: StudioEvent,
) -> Element<'a, StudioEvent> {
    let fg = if active { tokens.accent } else { tokens.text_muted };
    let indicator_col = if active { tokens.accent } else { Color::TRANSPARENT };
    let bar =
        container(space()).width(Length::Fixed(2.0)).height(Length::Fixed(16.0)).style(move |_| container::Style {
            background: Some(Background::Color(indicator_col)),
            border: Border { radius: 1.0.into(), ..Border::default() },
            ..container::Style::default()
        });
    let inner = row![bar, center(vector_icon_widget(icon, 15.0, fg))]
        .spacing(0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill);
    let b = button(inner)
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, active))
        .on_press(event);
    tooltip(
        b,
        container(text(label).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding([4, 8])
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Left,
    )
    .into()
}

/// Overlays either the non-reflowing Docked flyout card or the full Floating Right Sidebar
/// (floating icon strip + active floating panel card) on top of `base` with zero canvas reflow.
#[allow(clippy::too_many_arguments)]
pub fn right_sidebar_overlay<'a, Message: 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    spec: &'a RightSidebarSpec,
    layer_thumbs: Option<&'a LayerThumbMap>,
    channel_thumbs: Option<&'a LayerThumbMap>,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    if !spec.visible {
        return base;
    }
    let m = StudioChromeMetrics::default();

    if !spec.floating {
        let Some(fid) = spec.active_flyout_id.as_deref() else {
            return base;
        };
        if fid == photon_painter_ui_kit::BRUSH_SETTINGS_FLYOUT_ID || fid == photon_painter_ui_kit::BRUSHES_FLYOUT_ID {
            return base;
        }
        let Some(tab) = find_panel_tab(spec, fid) else {
            return base;
        };
        let (fly_w, fly_max_h) = compute_floating_panel_size(window_size, m.right_flyout_width);
        let card: Element<'a, StudioEvent> = opaque(
            container(flyout_panel_card_pub(tokens, tab, layer_thumbs, channel_thumbs))
                .width(Length::Fixed(fly_w))
                .height(Length::Fill)
                .max_height(fly_max_h)
                .style(move |_| floating_card_style(tokens)),
        );
        let positioned = container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Top)
            .padding(Padding { top: 4.0, right: 4.0, bottom: 4.0, left: 4.0 });
        return stack![base, Element::from(positioned).map(map_event)].width(Length::Fill).height(Length::Fill).into();
    }

    // Floating mode: build a compact vertical floating icon strip (all group tabs + non-duplicate flyouts + Pin/Dock).
    let mut strip_col = column![].spacing(4).align_x(Alignment::Center);
    let mut group_tab_ids = std::collections::BTreeSet::new();
    for grp in &spec.expanded_groups {
        for tab in &grp.tabs {
            group_tab_ids.insert(tab.id.as_str());
            let is_open = spec.active_flyout_id.as_deref() == Some(tab.id.as_str());
            strip_col = strip_col.push(strip_icon_button(
                tokens,
                tab.icon,
                tab.label.clone(),
                is_open,
                StudioEvent::ToggleSidebarFlyout(tab.id.clone()),
            ));
        }
    }
    let extra_icons: Vec<&SidebarPanelTab> =
        spec.collapsed_icons.iter().filter(|t| !group_tab_ids.contains(t.id.as_str())).collect();
    if !spec.expanded_groups.is_empty() && !extra_icons.is_empty() {
        strip_col = strip_col.push(divider(tokens));
    }
    for icon_tab in extra_icons {
        let is_open = spec.active_flyout_id.as_deref() == Some(icon_tab.id.as_str());
        strip_col = strip_col.push(strip_icon_button(
            tokens,
            icon_tab.icon,
            icon_tab.label.clone(),
            is_open,
            StudioEvent::ToggleSidebarFlyout(icon_tab.id.clone()),
        ));
    }
    strip_col = strip_col.push(divider(tokens));
    strip_col = strip_col.push(strip_icon_button(
        tokens,
        IconId::Lock,
        spec.pin_tooltip.clone(),
        spec.pinned,
        StudioEvent::RunCommand { command_id: "painter.view.toggleSidebarPinned".to_string(), params: json!({}) },
    ));
    strip_col = strip_col.push(strip_icon_button(
        tokens,
        IconId::Filmstrip,
        spec.toggle_floating_tooltip.clone(),
        true,
        StudioEvent::RunCommand { command_id: "painter.view.toggleSidebarFloating".to_string(), params: json!({}) },
    ));

    let (_, strip_max_h) = compute_floating_panel_size(window_size, m.right_icon_strip_width);
    let strip_scroll = scrollable(strip_col)
        .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(2).scroller_width(2)))
        .width(Length::Fill)
        .height(Length::Shrink);
    let strip_card: Element<'a, StudioEvent> = opaque(
        container(strip_scroll)
            .width(Length::Fixed(m.right_icon_strip_width))
            .max_height(strip_max_h)
            .padding([6, 4])
            .style(move |_| floating_card_style(tokens)),
    );

    let mut overlay_row = row![].spacing(6).align_y(Alignment::Start);
    if let Some(fid) = spec.active_flyout_id.as_deref()
        && fid != photon_painter_ui_kit::BRUSH_SETTINGS_FLYOUT_ID
        && fid != photon_painter_ui_kit::BRUSHES_FLYOUT_ID
        && let Some(tab) = find_panel_tab(spec, fid)
    {
        let (card_w, card_max_h) = compute_floating_panel_size(window_size, m.right_panel_width);
        let card: Element<'a, StudioEvent> = opaque(
            container(flyout_panel_card_pub(tokens, tab, layer_thumbs, channel_thumbs))
                .width(Length::Fixed(card_w))
                .height(Length::Fixed(card_max_h))
                .style(move |_| floating_card_style(tokens)),
        );
        overlay_row = overlay_row.push(card);
    }
    overlay_row = overlay_row.push(strip_card);

    let positioned = container(overlay_row)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .align_y(iced::alignment::Vertical::Top)
        .padding(Padding { top: 8.0, right: 8.0, bottom: 8.0, left: 8.0 });

    stack![base, Element::from(positioned).map(map_event)].width(Length::Fill).height(Length::Fill).into()
}

fn floating_card_style(tokens: ThemeTokens) -> container::Style {
    container::Style {
        background: Some(Background::Color(tokens.surface)),
        border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_md.into() },
        shadow: Shadow { color: Color { a: 0.28, ..Color::BLACK }, offset: Vector::new(0.0, 4.0), blur_radius: 12.0 },
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_panel_size_clamps_on_compact_640x420_window() {
        let (w_hd, h_hd) = compute_floating_panel_size(Size::new(1920.0, 1080.0), 280.0);
        assert_eq!(w_hd, 280.0);
        assert_eq!(h_hd, 984.0);

        let (w_sm, h_sm) = compute_floating_panel_size(Size::new(640.0, 420.0), 280.0);
        assert_eq!(w_sm, 280.0);
        assert_eq!(h_sm, 324.0);

        let (w_tiny, _) = compute_floating_panel_size(Size::new(300.0, 420.0), 280.0);
        assert_eq!(w_tiny, 228.0);
    }
}
