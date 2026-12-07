use iced::widget::{row, space};
use iced::{Alignment, Element};
use photon_cz_ui_iced_kit::kit::{action_button, action_icon_button, themed_toolbar};
use photon_cz_ui_iced_kit::theme::ThemeTokens;

use crate::snapshot::{UiMessage, UiSnapshot};

pub fn view<'a>(tokens: ThemeTokens, snap: &'a UiSnapshot, window_id: u64) -> Element<'a, UiMessage> {
    let bar = row![
        action_button(tokens, snap, window_id, "viewer.open", false),
        action_button(tokens, snap, window_id, "viewer.export", false),
        action_button(tokens, snap, window_id, "viewer.print", false),
        action_icon_button(tokens, snap, window_id, "viewer.filmstrip.toggle", snap.viewer.filmstrip),
        action_icon_button(tokens, snap, window_id, "viewer.fullscreen.toggle", snap.viewer.fullscreen),
        space::horizontal(),
        action_button(tokens, snap, window_id, "viewer.settings", false),
    ]
    .spacing(tokens.raw.button_spacing)
    .align_y(Alignment::Center);

    themed_toolbar(tokens, bar).map(UiMessage::Kit)
}
