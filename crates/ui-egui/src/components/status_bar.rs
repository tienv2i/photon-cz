use egui::{Align, Layout};

use crate::kit;
use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::ThemeTokens;

pub fn show(ui: &mut egui::Ui, tokens: ThemeTokens, snap: &UiSnapshot, _out_msgs: &mut Vec<UiMessage>) {
    let (left, right) = snap.viewer.status_bar_summary(&snap.ui.tr("viewer.status.bar_idle"));
    kit::themed_toolbar("status_bar", false, ui, tokens, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(left).size(tokens.raw.font_size_sm).color(tokens.text_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(egui::RichText::new(right).size(tokens.raw.font_size_sm).color(tokens.text_muted));
            });
        });
    });
}
