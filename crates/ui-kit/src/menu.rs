//! Shared context-menu specifications & geometry metrics (`L4`, zero GUI).

use photon_painter_engine_ui::{Locale, UiState};

/// Localized context-menu action or separator entry rendered identically across `ui-egui` and `ui-iced`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuEntry {
    Item { id: String, label: String, shortcut: &'static str, command_id: &'static str, enabled: bool },
    Separator,
}

/// Standardized popup menu geometry & layout metrics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextMenuMetrics {
    pub width: f32,
    pub item_height: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub radius: f32,
}

impl Default for ContextMenuMetrics {
    fn default() -> Self {
        Self { width: 236.0, item_height: 26.0, pad_x: 8.0, pad_y: 4.0, radius: 6.0 }
    }
}

/// Builds the synchronized right-click canvas context menu (matching `photon-viewer` actions).
pub fn build_canvas_context_menu(ui: &UiState, has_image: bool, has_playlist_nav: bool) -> Vec<ContextMenuEntry> {
    let tr = |key: &str| ui.i18n.tr(ui.locale, key);
    let _locale: Locale = ui.locale;
    vec![
        item("ctx-open", tr("viewer.ctx.open"), "Ctrl+O", "viewer.openRequest", true),
        item("ctx-export", tr("viewer.ctx.export"), "Ctrl+Shift+E", "viewer.export", has_image),
        item("ctx-print", tr("viewer.ctx.print"), "Ctrl+P", "viewer.print", has_image),
        ContextMenuEntry::Separator,
        item("ctx-zoom-in", tr("viewer.ctx.zoom_in"), "+", "viewer.zoom.in", has_image),
        item("ctx-zoom-out", tr("viewer.ctx.zoom_out"), "-", "viewer.zoom.out", has_image),
        item("ctx-zoom-actual", tr("viewer.ctx.zoom_actual"), "1", "viewer.zoom.actual", has_image),
        item("ctx-zoom-fit", tr("viewer.ctx.zoom_fit"), "0", "viewer.zoom.fit", has_image),
        ContextMenuEntry::Separator,
        item("ctx-prev", tr("viewer.ctx.prev"), "Left", "viewer.nav.prev", has_playlist_nav),
        item("ctx-next", tr("viewer.ctx.next"), "Right", "viewer.nav.next", has_playlist_nav),
        item("ctx-rot-r", tr("viewer.ctx.rotate_right"), "R", "viewer.rotate.right", has_image),
        item("ctx-rot-l", tr("viewer.ctx.rotate_left"), "L", "viewer.rotate.left", has_image),
        item("ctx-rot-0", tr("viewer.ctx.rotate_reset"), "", "viewer.rotate.reset", has_image),
        ContextMenuEntry::Separator,
        item("ctx-copy-path", tr("viewer.ctx.copy_path"), "Ctrl+Shift+C", "viewer.copyPath", has_image),
        item("ctx-filmstrip", tr("viewer.ctx.filmstrip"), "F", "viewer.filmstrip.toggle", true),
        item("ctx-fullscreen", tr("viewer.ctx.fullscreen"), "F11", "viewer.fullscreen.toggle", true),
        ContextMenuEntry::Separator,
        item("ctx-trash", tr("viewer.ctx.trash"), "Del", "viewer.trash", has_image),
        item("ctx-settings", tr("viewer.ctx.settings"), "Ctrl+,", "settings.open", true),
    ]
}

fn item(id: &str, label: String, shortcut: &'static str, command_id: &'static str, enabled: bool) -> ContextMenuEntry {
    ContextMenuEntry::Item { id: id.to_string(), label, shortcut, command_id, enabled }
}

/// Computes a content-fitted width for [`ContextMenuEntry`] items, clamped to `[180, 420]` and viewport.
#[must_use]
pub fn compute_context_entries_width(entries: &[ContextMenuEntry], font_size: f32, window_w: f32) -> f32 {
    let rows: Vec<(&str, &str, bool)> = entries
        .iter()
        .filter_map(|e| match e {
            ContextMenuEntry::Item { label, shortcut, .. } => Some((label.as_str(), *shortcut, false)),
            ContextMenuEntry::Separator => None,
        })
        .collect();
    crate::menu_bar::compute_menu_rows_width(
        &rows,
        font_size,
        crate::menu_bar::MENU_WIDTH_MIN_PX,
        crate::menu_bar::MENU_WIDTH_MAX_PX,
        window_w,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_entries_width_fits_long_labels_and_clamps_to_viewport() {
        let entries = vec![
            item("a", "Sao chép đường dẫn tệp ảnh hiện tại".to_string(), "Ctrl+Shift+C", "viewer.copyPath", true),
            ContextMenuEntry::Separator,
        ];
        let w = compute_context_entries_width(&entries, 12.0, 1280.0);
        assert!(w > 260.0 && w <= crate::menu_bar::MENU_WIDTH_MAX_PX, "unexpected width {w}");
        let narrow = compute_context_entries_width(&entries, 12.0, 220.0);
        assert_eq!(narrow, 204.0);
    }
}
