//! Quick slots and current-session brush history.
use crate::{
    brush_popover::brush_tip_preview_widget,
    pill::vector_icon_widget,
    studio::{StudioEvent, with_tip},
    theme::ThemeTokens,
};
use iced::widget::{button, center, column, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Length};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::BrushWorkflowSpec;
use serde_json::json;

pub(crate) fn strip<'a>(tokens: ThemeTokens, spec: &'a BrushWorkflowSpec) -> Element<'a, StudioEvent> {
    let mut slots = row![].spacing(0).width(Length::Fill);
    for (idx, name) in spec.slots.iter().enumerate() {
        let digit = ((idx + 1) % 10).to_string();
        let hint = spec.slot_tip.replace("{n}", &digit);
        let hint = name.as_ref().map_or_else(|| hint.clone(), |v| format!("{v} · {hint}"));
        let event = |action: &str| StudioEvent::RunCommand {
            command_id: "painter.brushes.slot".into(),
            params: json!({"slot":idx+1,"action":action}),
        };
        let key = button(center(text(digit).size(tokens.raw.font_size_sm)))
            .padding(0)
            .height(24)
            .width(Length::FillPortion(1))
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press_maybe(name.is_some().then(|| event("select")));
        slots = slots.push(with_tip(tokens, mouse_area(key).on_right_press(event("assign")), &hint));
    }
    let mut recent =
        row![with_tip(tokens, vector_icon_widget(IconId::History, 14.0, tokens.text_muted), &spec.recent_tip)]
            .spacing(2)
            .align_y(Alignment::Center);
    for (i, (id, name, tip)) in spec.recent.iter().enumerate() {
        let b = button(center(brush_tip_preview_widget(tokens, tip, 18.0)))
            .padding(0)
            .height(24)
            .width(24)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, i == 0))
            .on_press(StudioEvent::SelectBrushPreset(id.clone()));
        recent = recent.push(with_tip(tokens, b, name));
    }
    let mut controls = row![
        scrollable(recent)
            .direction(scrollable::Direction::Horizontal(Default::default()))
            .width(Length::Fill)
            .height(24)
    ]
    .align_y(Alignment::Center);
    for (icon, action, hint) in [
        (IconId::Save, "save", &spec.save_tip),
        (IconId::RotateReset, "reset", &spec.reset_tip),
        (IconId::Lock, "remember", &spec.remember_tip),
    ] {
        let active = action == "remember" && spec.remember;
        let params =
            if action == "remember" { json!({"action":action,"enabled":!active}) } else { json!({"action":action}) };
        let b = button(center(vector_icon_widget(icon, 14.0, if active { tokens.accent } else { tokens.text })))
            .padding(0)
            .width(24)
            .height(24)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, active))
            .on_press(StudioEvent::RunCommand { command_id: "painter.brushes.tweaks".into(), params });
        controls = controls.push(with_tip(tokens, b, hint));
    }
    column![slots, controls].spacing(2).width(Length::Fill).into()
}
