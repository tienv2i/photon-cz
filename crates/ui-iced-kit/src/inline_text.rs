//! Shared IME-friendly multi-line on-canvas inline text editor card (`L5`, `ui-iced-kit`).

use iced::widget::{button, column, container, opaque, row, space, text, text_editor};
use iced::{Alignment, Border, Color, Element, Length, Shadow, Vector, keyboard};
use photon_painter_engine_ui::ButtonVariant;
use photon_painter_ui_kit::InlineTextOverlaySpec;

use crate::ThemeTokens;

/// Renders a floating IME-friendly multi-line inline text editing box with Commit / Cancel controls.
pub fn inline_text_editor_card<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    spec: &InlineTextOverlaySpec,
    content: &'a text_editor::Content,
    on_action: impl Fn(text_editor::Action) -> M + 'a,
    on_commit: M,
    on_cancel: M,
) -> Element<'a, M> {
    let editor = text_editor(content)
        .placeholder(spec.placeholder.clone())
        .on_action(on_action)
        .key_binding(|key_press| {
            let is_ctrl_enter = key_press.modifiers.command()
                && matches!(key_press.key, keyboard::Key::Named(keyboard::key::Named::Enter));
            let is_escape = matches!(key_press.key, keyboard::Key::Named(keyboard::key::Named::Escape));
            if is_ctrl_enter || is_escape { None } else { text_editor::Binding::from_key_press(key_press) }
        })
        .height(Length::Fixed(92.0))
        .padding([6, 8])
        .size(tokens.raw.font_size_md)
        .style(move |_, status| tokens.text_editor_style(status));

    let cancel_btn =
        button(text(spec.cancel_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .padding([3, 10])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Secondary, false))
            .on_press(on_cancel);

    let commit_btn =
        button(text(spec.commit_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .padding([3, 10])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Primary, false))
            .on_press(on_commit);

    let hint_size = (tokens.raw.font_size_sm - 1.0).max(10.0);
    let footer = row![
        text(spec.hint_label.clone()).size(hint_size).color(tokens.text_muted),
        space::horizontal(),
        cancel_btn,
        commit_btn,
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let card = container(column![editor, footer].spacing(6)).width(Length::Fill).max_width(300.0).padding(8).style(
        move |_| container::Style {
            background: Some(tokens.surface.into()),
            border: Border { color: tokens.accent, width: 1.0, radius: tokens.raw.radius_md.into() },
            shadow: Shadow {
                color: Color { a: 0.35, ..Color::BLACK },
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..container::Style::default()
        },
    );

    opaque(card)
}
