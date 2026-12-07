use iced::widget::{column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length};
use photon_cz_ui_iced_kit::KitEvent;
use photon_cz_ui_iced_kit::kit::{
    dialog_button, dialog_field_row, dialog_footer_strip, dialog_header_strip, dialog_resize_grip, dialog_tab_strip,
    divider, toggle_control,
};
use photon_cz_ui_iced_kit::theme::ThemeTokens;
use photon_cz_ui_kit::{DialogMetrics, DialogViewModel};

use crate::snapshot::{UiMessage, UiSnapshot};

pub fn view<'a>(tokens: ThemeTokens, snap: &'a UiSnapshot, window_id: u64) -> Option<Element<'a, UiMessage>> {
    let model = DialogViewModel::from_active(&snap.ui)?;
    let metrics = DialogMetrics::from_tokens(&tokens.raw);
    let resizable_height = snap.dialog_size.is_some();

    let header = dialog_header_strip(
        tokens,
        metrics,
        model.title,
        KitEvent::DialogButtonPressed { window_id, dialog_id: model.id, button_id: "cancel".to_string() },
    )
    .map(UiMessage::Kit);

    let mut body = column![].spacing(metrics.section_spacing);
    for field in model.fields {
        let label = field.label.clone();
        let inline = field.is_inline_row();
        let is_toggle = matches!(field.kind, photon_cz_engine::DialogFieldKind::Toggle);
        let control = dialog_field_row(tokens, window_id, model.id, field, metrics).map(UiMessage::Kit);
        if inline {
            let mut r = row![
                container(text(label).size(metrics.label_font_size).color(tokens.text_muted))
                    .width(Length::Fixed(metrics.inline_label_width)),
            ]
            .spacing(10)
            .width(Length::Fill)
            .align_y(Alignment::Center);
            if is_toggle {
                r = r.push(space::horizontal());
            }
            body = body.push(r.push(control));
        } else if label.trim().is_empty() {
            body = body.push(control);
        } else {
            body = body.push(
                column![text(label).size(metrics.label_font_size).color(tokens.text_muted), control]
                    .spacing(metrics.field_spacing),
            );
        }
    }
    if let Some(err) = model.error {
        body = body.push(text(err).size(metrics.label_font_size).color(tokens.danger));
    }
    let body_scroll = container(scrollable(container(body).padding(metrics.body_padding as u16).width(Length::Fill)))
        .width(Length::Fill)
        .height(if resizable_height { Length::Fill } else { Length::Shrink });

    let mut footer_row = row![].spacing(metrics.footer_spacing).align_y(Alignment::Center);
    for btn in model.left_buttons {
        footer_row = footer_row
            .push(dialog_button(tokens, window_id, model.id, btn.id, btn.label, btn.variant).map(UiMessage::Kit));
    }
    if model.show_live_preview {
        footer_row = footer_row.push(toggle_control(
            tokens,
            model.live_preview,
            model.live_preview_label,
            true,
            move |enabled| UiMessage::DialogLivePreviewToggled { window_id, dialog_id: model.id, enabled },
        ));
    }
    footer_row = footer_row.push(space::horizontal());
    for btn in model.right_buttons {
        footer_row = footer_row
            .push(dialog_button(tokens, window_id, model.id, btn.id, btn.label, btn.variant).map(UiMessage::Kit));
    }
    let grip_overlay =
        iced::widget::container(dialog_resize_grip(tokens, metrics.resize_grip_size).map(UiMessage::Kit))
            .width(Length::Fill)
            .height(Length::Shrink)
            .align_x(iced::alignment::Horizontal::Right)
            .padding(iced::Padding { top: 0.0, right: 3.0, bottom: 3.0, left: 0.0 });
    let footer_bar = dialog_footer_strip(tokens, metrics, footer_row);
    let footer = iced::widget::stack![
        footer_bar,
        iced::widget::column![space::vertical(), grip_overlay].width(Length::Fill).height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Shrink);

    let mut card = column![header, divider(tokens)];
    if !model.tabs.is_empty() {
        card = card
            .push(dialog_tab_strip(tokens, metrics, window_id, model.id, &model.tabs).map(UiMessage::Kit))
            .push(divider(tokens));
    }
    let card = card
        .push(body_scroll)
        .push(divider(tokens))
        .push(footer)
        .width(Length::Fill)
        .height(if resizable_height { Length::Fill } else { Length::Shrink });
    Some(
        container(card)
            .width(Length::Fill)
            .height(if resizable_height { Length::Fill } else { Length::Shrink })
            .padding(1)
            .clip(true)
            .style(move |_| tokens.dialog_style())
            .into(),
    )
}
