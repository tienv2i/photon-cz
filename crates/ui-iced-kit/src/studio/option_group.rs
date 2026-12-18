use super::{
    Alignment, ButtonVariant, Element, IconId, Length, OptionControlSpec, OptionsBarSpec, StudioEvent, ThemeTokens,
    button, column, container, json, option_control_widget, row, scrollable, space, text, vector_icon_widget,
};

pub(super) fn group_tip(controls: &[OptionControlSpec]) -> String {
    let Some(OptionControlSpec::Dropdown { tooltip, selected, options, .. }) = controls.first() else {
        return String::new();
    };
    options
        .iter()
        .find(|(key, _)| key == selected)
        .map_or_else(|| tooltip.clone(), |(_, label)| format!("{label} · {tooltip}"))
}

/// Render choices directly so switching modes never requires a nested dropdown.
pub fn option_group_content<'a>(
    tokens: ThemeTokens,
    bar: &'a OptionsBarSpec,
    group: &str,
) -> Option<Element<'a, StudioEvent>> {
    let controls = bar.controls.iter().find_map(|c| match c {
        OptionControlSpec::OptionGroup { id, controls, enabled: true, .. } if id == group => Some(controls),
        _ => None,
    })?;
    let mut list = column![].spacing(4);
    let mut actions = row![].spacing(4);
    for control in controls {
        match control {
            OptionControlSpec::Dropdown { selected, options, command_id, param_key, enabled, .. } => {
                for (key, label) in options {
                    let checked = key == selected;
                    let mark: Element<'a, StudioEvent> = if checked {
                        vector_icon_widget(IconId::Check, 14.0, tokens.accent)
                    } else {
                        space().width(14).into()
                    };
                    let item = button(
                        row![mark, text(label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None)]
                            .spacing(8)
                            .height(Length::Fill)
                            .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .height(24)
                    .padding([0, 6])
                    .style(move |_, status| tokens.button_style(status, ButtonVariant::Ghost, checked))
                    .on_press_maybe(enabled.then(|| StudioEvent::RunCommand {
                        command_id: command_id.clone(),
                        params: json!({(param_key):key}),
                    }));
                    list = list.push(item);
                }
            }
            OptionControlSpec::IconAction { .. } => actions = actions.push(option_control_widget(tokens, control)),
            _ => list = list.push(option_control_widget(tokens, control)),
        }
    }
    Some(scrollable(container(list.push(actions)).width(Length::Fill)).height(Length::Shrink).into())
}
