use egui::{Align, Layout};

use crate::kit;
use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::ThemeTokens;

pub fn show(ui: &mut egui::Ui, tokens: ThemeTokens, snap: &UiSnapshot, out_msgs: &mut Vec<UiMessage>) {
    kit::themed_toolbar("top_toolbar", true, ui, tokens, |ui| {
        ui.horizontal(|ui| {
            kit::action_button(ui, tokens, snap, "viewer.open", false, out_msgs);
            kit::action_button(ui, tokens, snap, "viewer.export", false, out_msgs);
            kit::action_button(ui, tokens, snap, "viewer.print", false, out_msgs);
            kit::action_icon_button(ui, tokens, snap, "viewer.filmstrip.toggle", snap.viewer.filmstrip, out_msgs);
            kit::action_icon_button(ui, tokens, snap, "viewer.fullscreen.toggle", snap.viewer.fullscreen, out_msgs);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                kit::action_button(ui, tokens, snap, "viewer.settings", false, out_msgs);
            });
        });
    });
}
