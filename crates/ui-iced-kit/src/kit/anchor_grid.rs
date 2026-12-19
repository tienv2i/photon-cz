//! Compact reference point control shared by form and studio dialogs.
use iced::widget::{button, center, column, container, row, space, text, tooltip};
use iced::{Border, Element};
use photon_painter_engine_ui::DialogChoice;
use photon_painter_ui_kit::SegmentEdge;
use photon_painter_ui_kit::dialog::ANCHOR_CELL_SIZE;

use crate::theme::ThemeTokens;

pub fn anchor_grid<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    options: &[DialogChoice; 9],
    selected: &str,
    enabled: bool,
    on_select: impl Fn(String) -> Message,
) -> Element<'a, Message> {
    let mut grid = column![].spacing(1);
    for choices in options.as_chunks::<3>().0 {
        let mut line = row![].spacing(1);
        for choice in choices {
            let active = selected == choice.value;
            let size = if active { 10.0 } else { 6.0 };
            let dot = container(space().width(size).height(size)).style(move |_| {
                let color = if active {
                    tokens.segment_button_style(button::Status::Active, true, SegmentEdge::Middle).text_color
                } else {
                    tokens.text_muted
                };
                container::Style {
                    background: Some(color.into()),
                    border: Border::default().rounded(size / 2.0),
                    ..Default::default()
                }
            });
            let cell = button(center(dot))
                .width(ANCHOR_CELL_SIZE)
                .height(ANCHOR_CELL_SIZE)
                .padding(0)
                .style(move |_, status| tokens.segment_button_style(status, active, SegmentEdge::Middle))
                .on_press_maybe(enabled.then(|| on_select(choice.value.clone())));
            let tip = container(text(choice.label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
                .padding([4, 8])
                .style(move |_| tokens.panel_style());
            line = line.push(tooltip(cell, tip, tooltip::Position::Right));
        }
        grid = grid.push(line);
    }
    container(grid)
        .padding(1)
        .style(move |_| container::Style { background: Some(tokens.border.into()), ..tokens.segmented_frame_style() })
        .into()
}
