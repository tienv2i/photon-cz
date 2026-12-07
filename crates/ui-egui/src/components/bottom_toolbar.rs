use photon_cz_ui_kit::{PillActionItem, PillBarSpec};

use crate::kit;
use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::ThemeTokens;

pub fn show(ui: &mut egui::Ui, tokens: ThemeTokens, snap: &UiSnapshot, out_msgs: &mut Vec<UiMessage>) {
    let v = &snap.viewer;
    let actual_active = !v.fit_mode && (v.zoom - 1.0).abs() < 0.01;
    let left_items = [
        PillActionItem::new("viewer.zoom.out", false),
        PillActionItem::new("viewer.zoom.in", false),
        PillActionItem::new("viewer.zoom.fit", v.fit_mode),
        PillActionItem::new("viewer.zoom.actual", actual_active),
    ];
    let right_items = [
        PillActionItem::new("viewer.rotate.left", false),
        PillActionItem::new("viewer.rotate.right", false),
        PillActionItem::danger("viewer.trash"),
    ];
    let spec = PillBarSpec {
        left_items: &left_items,
        prev_id: "viewer.nav.prev",
        orb_id: "viewer.slideshow.toggle",
        orb_active: true,
        next_id: "viewer.nav.next",
        right_items: &right_items,
        divider_before_last_right: true,
    };
    kit::floating_pill_bar(ui, tokens, snap, &spec, out_msgs);
}
