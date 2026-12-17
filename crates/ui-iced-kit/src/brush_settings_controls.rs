//! Small control builders shared by the dedicated Brush Settings panel.

use iced::widget::{column, container, pick_list, row, text};
use iced::{Alignment, Element, Length};
use photon_painter_ui_kit::BrushDynamicsUiSpec;
use serde_json::json;

use crate::kit::toggle_control;
use crate::scrubber::CompactScrubber;
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

pub(super) fn command_scrubber<'a>(
    tokens: ThemeTokens,
    label: &str,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    param: &'static str,
    scale_div: f32,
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
            params: json!({ (param): next / scale_div }),
        },
    )
    .into()
}

pub(super) fn command_toggle<'a>(
    tokens: ThemeTokens,
    label: &str,
    checked: bool,
    param: &'static str,
) -> Element<'a, StudioEvent> {
    toggle_control(tokens, checked, label.to_string(), true, move |next| StudioEvent::RunCommand {
        command_id: "painter.brush.set".to_string(),
        params: json!({ (param): next }),
    })
}

pub(super) fn section<'a>(
    tokens: ThemeTokens,
    title: &str,
    rows: Vec<Element<'a, StudioEvent>>,
) -> Element<'a, StudioEvent> {
    let mut col = column![].spacing(4).width(Length::Fill);
    if !title.trim().is_empty() {
        col = col.push(text(title.to_string()).size(10.5).color(tokens.text_muted).wrapping(text::Wrapping::None));
    }
    for row in rows {
        col = col.push(row);
    }
    container(col).padding([4, 0]).width(Length::Fill).into()
}

pub(super) fn pair<'a>(left: Element<'a, StudioEvent>, right: Element<'a, StudioEvent>) -> Element<'a, StudioEvent> {
    row![left, right].spacing(4).width(Length::Fill).align_y(Alignment::Center).into()
}

pub(super) fn tip_picker<'a>(tokens: ThemeTokens, d: &BrushDynamicsUiSpec) -> Element<'a, StudioEvent> {
    let options = d.tip_options.clone();
    let labels: Vec<String> = options.iter().map(|(_, label)| label.clone()).collect();
    let selected = options
        .iter()
        .find(|(key, _)| key == &d.tip_shape)
        .map(|(_, label)| label.clone())
        .or_else(|| labels.first().cloned());
    let pick = pick_list(labels, selected, move |chosen| {
        let key = options
            .iter()
            .find(|(_, label)| label == &chosen)
            .map_or_else(|| "round".to_string(), |(key, _)| key.clone());
        StudioEvent::RunCommand { command_id: "painter.brush.set".to_string(), params: json!({ "tip_shape": key }) }
    })
    .width(Length::Fill)
    .text_size(11.5)
    .padding([3, 7])
    .style(move |_, status| tokens.pick_list_style(status))
    .menu_style(move |_| tokens.pick_menu_style());
    row![text(d.tip_label.clone()).size(11.0).color(tokens.text_muted).wrapping(text::Wrapping::None), pick]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}
