//! Windows Photo Viewer-inspired bottom pill control bar & shared SSAA vector icons for `iced`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use iced::border::Radius;
use iced::widget::image::Handle;
use iced::widget::{button, center, container, image, row, space, stack, text, tooltip};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow};
use photon_cz_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_cz_ui_kit::{
    ButtonInteractState, ButtonModel, PillBarLayout, PillBarMetrics, PillBarSpec, rasterize_icon_rgba,
    resolve_button_style,
};

use crate::theme::{ThemeTokens, to_iced_color};
use crate::{ControlLookup, KitEvent};

type IconCacheMap = Mutex<HashMap<(u8, u32, u32), Handle>>;
static ICON_HANDLE_CACHE: OnceLock<IconCacheMap> = OnceLock::new();

/// Renders a cached 4x4 supersampled vector [`IconId`] bitmap as a crisp `iced` image widget.
pub fn vector_icon_widget<'a, Message: 'a>(icon: IconId, display_px: f32, color: Color) -> Element<'a, Message> {
    let size_px = (display_px * 2.0).round().clamp(16.0, 96.0) as u32;
    let rgba = to_rgba8(color);
    let key = (icon_tag(icon), size_px, pack_rgba(rgba));
    let cache = ICON_HANDLE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let handle = if let Ok(mut map) = cache.lock() {
        map.entry(key)
            .or_insert_with(|| Handle::from_rgba(size_px, size_px, rasterize_icon_rgba(icon, size_px, rgba)))
            .clone()
    } else {
        Handle::from_rgba(size_px, size_px, rasterize_icon_rgba(icon, size_px, rgba))
    };
    image(handle).width(Length::Fixed(display_px)).height(Length::Fixed(display_px)).into()
}

/// Renders a compact vector-icon action button strictly bound to a registered `control_id`.
pub fn action_icon_button<'a>(
    tokens: ThemeTokens,
    controls: &'a impl ControlLookup,
    window_id: u64,
    control_id: &'a str,
    active: bool,
) -> Element<'a, KitEvent> {
    let model = ButtonModel::from_control(controls.control(control_id), control_id, active);
    let enabled = model.enabled && !controls.is_ui_locked();
    let icon_color = icon_fg(tokens, model.variant, model.active, enabled);
    let inner: Element<'a, KitEvent> = match model.icon {
        Some(ic) => center(vector_icon_widget(ic, 15.0, icon_color)).into(),
        None => center(text("?").size(tokens.raw.font_size_sm).color(icon_color)).into(),
    };
    let mut b = button(inner)
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(26.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, model.variant, model.active));
    if enabled {
        b = b.on_press(KitEvent::TriggerControl { window_id, control_id: model.id });
    }
    wrap_tooltip(tokens, b.into(), model.tooltip, tooltip::Position::Bottom)
}

/// Renders a domain-agnostic floating capsule control bar with protruding central orb.
pub fn floating_pill_bar<'a>(
    tokens: ThemeTokens,
    controls: &'a impl ControlLookup,
    window_id: u64,
    spec: &PillBarSpec<'_>,
) -> Element<'a, KitEvent> {
    let m = PillBarMetrics::default();
    let locked = controls.is_ui_locked();
    let has_div = spec.divider_before_last_right && spec.right_items.len() >= 2;
    let layout = PillBarLayout::compute(m, spec.left_items.len(), spec.right_items.len(), has_div);
    let capsule_w = layout.capsule_width;

    let mut capsule_row = row![].spacing(0).align_y(Alignment::Center);
    for (idx, item) in spec.left_items.iter().enumerate() {
        if idx > 0 {
            capsule_row = capsule_row.push(space::horizontal().width(Length::Fixed(m.item_spacing)));
        }
        capsule_row = capsule_row.push(pill_icon_btn(
            tokens,
            controls,
            window_id,
            item.control_id,
            item.active,
            item.is_danger,
            locked,
            m,
        ));
    }
    if !spec.left_items.is_empty() {
        capsule_row = capsule_row.push(space::horizontal().width(Length::Fixed(m.wing_gap)));
    }

    capsule_row = capsule_row
        .push(nav_wing_btn(tokens, controls, window_id, spec.prev_id, true, locked, m))
        .push(space::horizontal().width(Length::Fixed(layout.center_gap)))
        .push(nav_wing_btn(tokens, controls, window_id, spec.next_id, false, locked, m));

    if !spec.right_items.is_empty() {
        capsule_row = capsule_row.push(space::horizontal().width(Length::Fixed(m.wing_gap)));
    }
    let last_idx = spec.right_items.len().saturating_sub(1);
    for (idx, item) in spec.right_items.iter().enumerate() {
        if idx > 0 {
            if has_div && idx == last_idx {
                capsule_row = capsule_row
                    .push(space::horizontal().width(Length::Fixed(m.div_gap)))
                    .push(
                        container(space::vertical())
                            .width(Length::Fixed(1.0))
                            .height(Length::Fixed(m.divider_height))
                            .style(move |_| tokens.divider_style()),
                    )
                    .push(space::horizontal().width(Length::Fixed(m.div_gap)));
            } else {
                capsule_row = capsule_row.push(space::horizontal().width(Length::Fixed(m.item_spacing)));
            }
        }
        capsule_row = capsule_row.push(pill_icon_btn(
            tokens,
            controls,
            window_id,
            item.control_id,
            item.active,
            item.is_danger,
            locked,
            m,
        ));
    }

    let capsule = container(
        container(capsule_row)
            .width(Length::Fixed(capsule_w))
            .height(Length::Fixed(m.capsule_height))
            .padding(Padding { top: 0.0, bottom: 0.0, left: m.capsule_pad_x, right: m.capsule_pad_x })
            .align_y(Alignment::Center)
            .style(move |_| container::Style {
                background: Some(tokens.surface.into()),
                text_color: Some(tokens.text),
                border: Border {
                    color: tokens.border,
                    width: tokens.raw.border_width,
                    radius: m.capsule_radius.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }),
    )
    .width(Length::Fixed(capsule_w))
    .height(Length::Fixed(m.strip_height))
    .align_y(Alignment::Center);

    let orb = container(
        row![
            space::horizontal().width(Length::Fixed(layout.orb_left)),
            center_orb_btn(tokens, controls, window_id, spec.orb_id, spec.orb_active, locked, m),
        ]
        .spacing(0)
        .align_y(Alignment::Center),
    )
    .width(Length::Fixed(capsule_w))
    .height(Length::Fixed(m.strip_height))
    .align_y(Alignment::Center);

    container(center(stack![capsule, orb].width(Length::Fixed(capsule_w)).height(Length::Fixed(m.strip_height))))
        .width(Length::Fill)
        .height(Length::Fixed(m.strip_height))
        .style(move |_| tokens.canvas_style())
        .into()
}

#[allow(clippy::too_many_arguments)]
fn pill_icon_btn<'a>(
    tokens: ThemeTokens,
    controls: &'a impl ControlLookup,
    window_id: u64,
    control_id: &str,
    active: bool,
    is_danger: bool,
    locked: bool,
    m: PillBarMetrics,
) -> Element<'a, KitEvent> {
    let model = ButtonModel::from_control(controls.control(control_id), control_id, active);
    let enabled = model.enabled && !locked;
    let variant = if is_danger {
        ButtonVariant::Danger
    } else if active {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Ghost
    };
    let fg = if is_danger {
        if enabled { tokens.danger } else { tokens.text_muted }
    } else {
        icon_fg(tokens, variant, active, enabled)
    };
    let body: Element<'a, KitEvent> = match model.icon {
        Some(ic) => center(vector_icon_widget(ic, m.icon_draw_px, fg)).into(),
        None => center(text("?").size(tokens.raw.font_size_sm).color(fg)).into(),
    };
    let mut b = button(body)
        .width(Length::Fixed(m.icon_btn_size))
        .height(Length::Fixed(m.icon_btn_size))
        .padding(0)
        .style(move |_, st| pill_btn_style(tokens, st, variant, active, is_danger, m.icon_btn_size * 0.5));
    if enabled {
        b = b.on_press(KitEvent::TriggerControl { window_id, control_id: model.id });
    }
    wrap_tooltip(tokens, b.into(), model.tooltip, tooltip::Position::Top)
}

fn nav_wing_btn<'a>(
    tokens: ThemeTokens,
    controls: &'a impl ControlLookup,
    window_id: u64,
    control_id: &str,
    is_left: bool,
    locked: bool,
    m: PillBarMetrics,
) -> Element<'a, KitEvent> {
    let model = ButtonModel::from_control(controls.control(control_id), control_id, false);
    let enabled = model.enabled && !locked;
    let fg = icon_fg(tokens, ButtonVariant::Secondary, false, enabled);
    let body: Element<'a, KitEvent> = match model.icon {
        Some(ic) => center(vector_icon_widget(ic, m.icon_draw_px, fg)).into(),
        None => center(text("?").size(tokens.raw.font_size_sm).color(fg)).into(),
    };
    let wing_pad =
        if is_left { Padding { right: 4.0, ..Padding::ZERO } } else { Padding { left: 4.0, ..Padding::ZERO } };
    let r = m.nav_wing_radius;
    let radius = if is_left {
        Radius { top_left: r, bottom_left: r, top_right: 0.0, bottom_right: 0.0 }
    } else {
        Radius { top_left: 0.0, bottom_left: 0.0, top_right: r, bottom_right: r }
    };
    let mut b = button(body)
        .width(Length::Fixed(m.nav_wing_width))
        .height(Length::Fixed(m.nav_wing_height))
        .padding(wing_pad)
        .style(move |_, st| {
            let mut style = tokens.button_style(st, ButtonVariant::Secondary, false);
            style.border.radius = radius;
            style
        });
    if enabled {
        b = b.on_press(KitEvent::TriggerControl { window_id, control_id: model.id });
    }
    wrap_tooltip(tokens, b.into(), model.tooltip, tooltip::Position::Top)
}

fn center_orb_btn<'a>(
    tokens: ThemeTokens,
    controls: &'a impl ControlLookup,
    window_id: u64,
    orb_id: &str,
    orb_active: bool,
    locked: bool,
    m: PillBarMetrics,
) -> Element<'a, KitEvent> {
    let model = ButtonModel::from_control(controls.control(orb_id), orb_id, orb_active);
    let enabled = model.enabled && !locked;
    let fg = icon_fg(tokens, ButtonVariant::Primary, true, enabled);
    let body: Element<'a, KitEvent> = match model.icon {
        Some(ic) => center(vector_icon_widget(ic, m.orb_icon_px, fg)).into(),
        None => center(text("?").size(tokens.raw.font_size_md).color(fg)).into(),
    };
    let mut b = button(body).width(Length::Fixed(m.orb_size)).height(Length::Fixed(m.orb_size)).padding(0).style(
        move |_, st| {
            let mut style = tokens.button_style(st, ButtonVariant::Primary, true);
            style.border = Border { color: tokens.surface, width: 2.0, radius: (m.orb_size * 0.5).into() };
            style
        },
    );
    if enabled {
        b = b.on_press(KitEvent::TriggerControl { window_id, control_id: model.id });
    }
    wrap_tooltip(tokens, b.into(), model.tooltip, tooltip::Position::Top)
}

fn wrap_tooltip<'a, Message: 'a>(
    tokens: ThemeTokens,
    elem: Element<'a, Message>,
    tip: Option<String>,
    pos: tooltip::Position,
) -> Element<'a, Message> {
    if let Some(t) = tip {
        tooltip(
            elem,
            container(text(t).size(tokens.raw.font_size_sm)).padding(6).style(move |_| tokens.panel_style()),
            pos,
        )
        .into()
    } else {
        elem
    }
}

fn pill_btn_style(
    tokens: ThemeTokens,
    status: button::Status,
    variant: ButtonVariant,
    active: bool,
    is_danger: bool,
    radius: f32,
) -> button::Style {
    let interact = match status {
        button::Status::Active => ButtonInteractState::Normal,
        button::Status::Hovered => ButtonInteractState::Hovered,
        button::Status::Pressed => ButtonInteractState::Pressed,
        button::Status::Disabled => ButtonInteractState::Disabled,
    };
    if is_danger && matches!(interact, ButtonInteractState::Normal | ButtonInteractState::Disabled) {
        return button::Style {
            background: None,
            text_color: if matches!(interact, ButtonInteractState::Disabled) {
                tokens.text_muted
            } else {
                tokens.danger
            },
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: radius.into() },
            shadow: Shadow::default(),
            snap: true,
        };
    }
    let resolved = resolve_button_style(&tokens.raw, variant, active, interact);
    let bg = if resolved.background.a > 0 { Some(to_iced_color(resolved.background).into()) } else { None };
    button::Style {
        background: bg,
        text_color: to_iced_color(resolved.text_color),
        border: Border {
            color: to_iced_color(resolved.border_color),
            width: resolved.border_width,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn icon_fg(tokens: ThemeTokens, variant: ButtonVariant, active: bool, enabled: bool) -> Color {
    let state = if enabled { ButtonInteractState::Normal } else { ButtonInteractState::Disabled };
    to_iced_color(resolve_button_style(&tokens.raw, variant, active, state).text_color)
}

fn to_rgba8(c: Color) -> Rgba8 {
    Rgba8::rgba(
        (c.r * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.g * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.b * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.a * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn pack_rgba(c: Rgba8) -> u32 {
    u32::from_be_bytes([c.r, c.g, c.b, c.a])
}

const fn icon_tag(icon: IconId) -> u8 {
    match icon {
        IconId::Open => 1,
        IconId::Export => 2,
        IconId::Print => 3,
        IconId::Help => 4,
        IconId::ZoomIn => 5,
        IconId::ZoomOut => 6,
        IconId::ZoomActual => 7,
        IconId::ZoomFit => 8,
        IconId::Prev => 9,
        IconId::Play => 10,
        IconId::Pause => 11,
        IconId::Next => 12,
        IconId::RotateRight => 13,
        IconId::RotateLeft => 14,
        IconId::RotateReset => 15,
        IconId::Filmstrip => 16,
        IconId::Fullscreen => 17,
        IconId::Settings => 18,
        IconId::ChevronLeft => 19,
        IconId::ChevronRight => 20,
        IconId::Minimize => 21,
        IconId::Maximize => 22,
        IconId::Close => 23,
        IconId::Trash => 24,
    }
}
