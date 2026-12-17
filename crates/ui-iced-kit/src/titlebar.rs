//! Shared client-side window titlebar and perimeter resize chrome (`L5`, `iced`).
//!
//! Activated automatically on GNOME Wayland sessions (where Mutter omits `xdg-decoration` SSD)
//! so `PhotonCZ Viewer` and `PhotonCZ Painter` stay 100% native Wayland with crisp fractional
//! scaling, GNOME `button-layout` parity, and `DesignTokens`-aligned visuals.

use std::time::{Duration, Instant};

use iced::widget::image::Handle;
use iced::widget::{button, center, column, container, image, mouse_area, row, space, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Task, mouse, window};
use photon_painter_engine_ui::IconId;
use photon_painter_ui_kit::{
    TitlebarDoubleClickAction, WindowChromeConfig, WindowChromeMetrics, WindowControlButton, WindowResizeEdge,
};

use crate::kit::divider;
use crate::pill::vector_icon_widget;
use crate::theme::ThemeTokens;

const DOUBLE_CLICK_MS: u64 = 350;

/// Window chrome interaction events emitted by [`window_titlebar`] and [`wrap_with_window_chrome`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowChromeEvent {
    DragTitlebar,
    DoubleClickTitlebar,
    Minimize,
    ToggleMaximize,
    Close,
    Resize(WindowResizeEdge),
}

/// Executes a [`WindowChromeEvent`] against `window_id`, including 350ms double-click detection
/// on titlebar drags (reliable even when Wayland `xdg_toplevel.move` grabs the first press).
pub fn handle_window_chrome_event<M: 'static>(
    event: WindowChromeEvent,
    config: &WindowChromeConfig,
    last_drag_click: &mut Option<Instant>,
    window_id: window::Id,
) -> Task<M> {
    match event {
        WindowChromeEvent::DragTitlebar => {
            let now = Instant::now();
            if let Some(prev) = *last_drag_click
                && now.duration_since(prev) <= Duration::from_millis(DOUBLE_CLICK_MS)
            {
                *last_drag_click = None;
                return run_double_click_action(config.double_click, window_id);
            }
            *last_drag_click = Some(now);
            window::drag(window_id)
        }
        WindowChromeEvent::DoubleClickTitlebar => {
            *last_drag_click = None;
            run_double_click_action(config.double_click, window_id)
        }
        WindowChromeEvent::Minimize => window::minimize(window_id, true),
        WindowChromeEvent::ToggleMaximize => window::toggle_maximize(window_id),
        WindowChromeEvent::Close => window::close(window_id),
        WindowChromeEvent::Resize(edge) => window::drag_resize(window_id, map_resize_direction(edge)),
    }
}

fn run_double_click_action<M: 'static>(action: TitlebarDoubleClickAction, window_id: window::Id) -> Task<M> {
    match action {
        TitlebarDoubleClickAction::ToggleMaximize => window::toggle_maximize(window_id),
        TitlebarDoubleClickAction::Minimize => window::minimize(window_id, true),
        TitlebarDoubleClickAction::None => Task::none(),
    }
}

const fn map_resize_direction(edge: WindowResizeEdge) -> window::Direction {
    match edge {
        WindowResizeEdge::North => window::Direction::North,
        WindowResizeEdge::South => window::Direction::South,
        WindowResizeEdge::East => window::Direction::East,
        WindowResizeEdge::West => window::Direction::West,
        WindowResizeEdge::NorthEast => window::Direction::NorthEast,
        WindowResizeEdge::SouthEast => window::Direction::SouthEast,
        WindowResizeEdge::NorthWest => window::Direction::NorthWest,
        WindowResizeEdge::SouthWest => window::Direction::SouthWest,
    }
}

/// Renders the shared GNOME-aware window titlebar (`height = 36px`) honoring GNOME `button-layout`.
pub fn window_titlebar<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    config: &WindowChromeConfig,
    app_icon: Option<Handle>,
    title: String,
    on_event: impl Fn(WindowChromeEvent) -> M + Clone + 'a,
) -> Element<'a, M> {
    let m = WindowChromeMetrics::standard();
    let side_count = config.buttons.left.len().max(config.buttons.right.len()).max(1);
    let side_width = (side_count as f32) * m.button_size + ((side_count.saturating_sub(1)) as f32) * m.button_spacing;

    let left_cluster = build_side_cluster(tokens, m, &config.buttons.left, app_icon.clone(), &on_event);
    let right_cluster = build_side_cluster(
        tokens,
        m,
        &config.buttons.right,
        if config.buttons.left.is_empty() { None } else { app_icon },
        &on_event,
    );

    let title_label = container(text(title).size(m.title_font_size).color(tokens.text).wrapping(text::Wrapping::None))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center)
        .clip(true)
        .padding([0, 8]);

    let drag_zone = mouse_area(title_label).on_press(on_event(WindowChromeEvent::DragTitlebar));

    let bar_row = row![
        container(left_cluster)
            .width(Length::Fixed(side_width))
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Left)
            .align_y(iced::alignment::Vertical::Center),
        drag_zone,
        container(right_cluster)
            .width(Length::Fixed(side_width))
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Center),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(m.titlebar_height))
    .padding([0, m.horizontal_padding as u16])
    .align_y(Alignment::Center);

    container(bar_row)
        .width(Length::Fill)
        .height(Length::Fixed(m.titlebar_height))
        .style(move |_| tokens.toolbar_style())
        .into()
}

fn build_side_cluster<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    m: WindowChromeMetrics,
    buttons: &[WindowControlButton],
    app_icon: Option<Handle>,
    on_event: &(impl Fn(WindowChromeEvent) -> M + Clone + 'a),
) -> Element<'a, M> {
    let mut r = row![].spacing(m.button_spacing).align_y(Alignment::Center);
    if buttons.is_empty() {
        if let Some(handle) = app_icon {
            let badge =
                container(image(handle).width(Length::Fixed(m.app_icon_size)).height(Length::Fixed(m.app_icon_size)))
                    .padding([0, 4]);
            r = r.push(badge);
        }
        return r.into();
    }
    for &btn in buttons {
        r = r.push(window_control_button(tokens, m, btn, on_event));
    }
    r.into()
}

fn window_control_button<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    m: WindowChromeMetrics,
    kind: WindowControlButton,
    on_event: &(impl Fn(WindowChromeEvent) -> M + Clone + 'a),
) -> Element<'a, M> {
    let (icon, event, is_close) = match kind {
        WindowControlButton::Minimize => (IconId::Minimize, WindowChromeEvent::Minimize, false),
        WindowControlButton::Maximize => (IconId::Maximize, WindowChromeEvent::ToggleMaximize, false),
        WindowControlButton::Close => (IconId::Close, WindowChromeEvent::Close, true),
    };
    let radius = m.button_size * 0.5;
    let icon_fg = tokens.text;
    button(center(vector_icon_widget(icon, m.icon_size, icon_fg)))
        .width(Length::Fixed(m.button_size))
        .height(Length::Fixed(m.button_size))
        .padding(0)
        .style(move |_, status| {
            let (bg, txt) = match status {
                button::Status::Hovered => {
                    if is_close {
                        (Some(tokens.danger.into()), Color::WHITE)
                    } else {
                        (Some(tokens.surface_alt.into()), tokens.text)
                    }
                }
                button::Status::Pressed => {
                    if is_close {
                        (Some(tokens.danger.into()), Color::WHITE)
                    } else {
                        (Some(tokens.border.into()), tokens.text)
                    }
                }
                button::Status::Active | button::Status::Disabled => (None, tokens.text_muted),
            };
            button::Style {
                background: bg,
                text_color: txt,
                border: Border { color: Color::TRANSPARENT, width: 0.0, radius: radius.into() },
                ..button::Style::default()
            }
        })
        .on_press(on_event(event))
        .into()
}

/// Renders a compact cluster of client-side window control buttons (minimize/maximize/close)
/// suitable for embedding directly inside a unified MenuBar/titlebar row.
pub fn window_control_cluster<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    buttons: &[WindowControlButton],
    on_event: impl Fn(WindowChromeEvent) -> M + Clone + 'a,
) -> Element<'a, M> {
    let mut m = WindowChromeMetrics::standard();
    m.button_size = 24.0;
    m.icon_size = 11.0;
    m.button_spacing = 4.0;
    let mut r = row![].spacing(m.button_spacing).align_y(Alignment::Center);
    for &btn in buttons {
        r = r.push(window_control_button(tokens, m, btn, &on_event));
    }
    r.into()
}

/// Wraps `content` in the shared `1px` perimeter frame and 8-direction Wayland resize grab strips
/// without adding a separate top titlebar (used when window controls are merged into the MenuBar).
pub fn wrap_with_window_frame<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    config: &WindowChromeConfig,
    fullscreen: bool,
    content: Element<'a, M>,
    on_event: impl Fn(WindowChromeEvent) -> M + Clone + 'a,
) -> Element<'a, M> {
    if !config.custom_titlebar || fullscreen {
        return content;
    }
    let m = WindowChromeMetrics::standard();
    let framed = container(content).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
        background: Some(tokens.background.into()),
        border: Border { color: tokens.border, width: 1.0, radius: 0.0.into() },
        ..container::Style::default()
    });
    let resize_layer = resize_perimeter_overlay(m.resize_border, &on_event);
    stack![framed, resize_layer].width(Length::Fill).height(Length::Fill).into()
}

/// Wraps `content` in the shared custom window titlebar, `1px` perimeter frame, and 8-direction
/// Wayland resize grab strips when `config.custom_titlebar && !fullscreen`.
pub fn wrap_with_window_chrome<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    config: &WindowChromeConfig,
    app_icon: Option<Handle>,
    title: String,
    fullscreen: bool,
    content: Element<'a, M>,
    on_event: impl Fn(WindowChromeEvent) -> M + Clone + 'a,
) -> Element<'a, M> {
    if !config.custom_titlebar || fullscreen {
        return content;
    }
    let titlebar = window_titlebar(tokens, config, app_icon, title, on_event.clone());
    let body = column![titlebar, divider(tokens), content].width(Length::Fill).height(Length::Fill);
    wrap_with_window_frame(tokens, config, fullscreen, body.into(), on_event)
}

fn resize_perimeter_overlay<'a, M: Clone + 'a>(
    border: f32,
    on_event: &(impl Fn(WindowChromeEvent) -> M + Clone + 'a),
) -> Element<'a, M> {
    let top_h = (border - 1.0).max(3.0);
    let corner = |edge: WindowResizeEdge, w: f32, h: f32, cursor: mouse::Interaction| -> Element<'a, M> {
        mouse_area(space().width(Length::Fixed(w)).height(Length::Fixed(h)))
            .on_press(on_event(WindowChromeEvent::Resize(edge)))
            .interaction(cursor)
            .into()
    };
    let h_edge = |edge: WindowResizeEdge, h: f32| -> Element<'a, M> {
        mouse_area(space().width(Length::Fill).height(Length::Fixed(h)))
            .on_press(on_event(WindowChromeEvent::Resize(edge)))
            .interaction(mouse::Interaction::ResizingVertically)
            .into()
    };
    let v_edge = |edge: WindowResizeEdge, w: f32| -> Element<'a, M> {
        mouse_area(space().width(Length::Fixed(w)).height(Length::Fill))
            .on_press(on_event(WindowChromeEvent::Resize(edge)))
            .interaction(mouse::Interaction::ResizingHorizontally)
            .into()
    };

    let top_row = row![
        corner(WindowResizeEdge::NorthWest, border + 3.0, top_h, mouse::Interaction::ResizingDiagonallyDown),
        h_edge(WindowResizeEdge::North, top_h),
        corner(WindowResizeEdge::NorthEast, border + 3.0, top_h, mouse::Interaction::ResizingDiagonallyUp),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(top_h));

    let mid_row = row![
        v_edge(WindowResizeEdge::West, border),
        space().width(Length::Fill).height(Length::Fill),
        v_edge(WindowResizeEdge::East, border),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    let bot_row = row![
        corner(WindowResizeEdge::SouthWest, border + 3.0, border, mouse::Interaction::ResizingDiagonallyUp),
        h_edge(WindowResizeEdge::South, border),
        corner(WindowResizeEdge::SouthEast, border + 3.0, border, mouse::Interaction::ResizingDiagonallyDown),
    ]
    .width(Length::Fill)
    .height(Length::Fixed(border));

    column![top_row, mid_row, bot_row].width(Length::Fill).height(Length::Fill).into()
}
