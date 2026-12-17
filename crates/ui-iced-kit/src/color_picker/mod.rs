//! Shared `iced` color widgets: sidebar quick picker, swatches, and the full picker dialog (`L5`).

use iced::Color;
use photon_painter_engine_ui::Rgba8;

mod dialog_card;
mod panel;
mod swatches;
mod wheel;
mod widgets;

pub use dialog_card::color_picker_dialog_card;
pub use panel::color_panel_body;
pub use swatches::swatches_panel_body;

pub(super) fn rgba(c: Rgba8) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a as f32 / 255.0)
}
