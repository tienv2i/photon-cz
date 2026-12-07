//! Shared modal dialog metrics & view-model builder (`L4`, zero GUI).

use photon_cz_engine_ui::{ButtonVariant, DesignTokens, DialogButtonSlot, DialogFieldKind, DialogState, UiState};
use serde_json::Value;

/// Standardized layout dimensions for centered modal dialogs across `ui-iced` and `ui-egui`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialogMetrics {
    pub card_width: f32,
    pub min_width: f32,
    pub min_height: f32,
    pub max_width: f32,
    pub max_height: f32,
    pub resize_grip_size: f32,
    pub inline_label_width: f32,
    pub header_padding: [f32; 2],
    pub body_padding: f32,
    pub footer_padding: [f32; 2],
    pub section_spacing: f32,
    pub field_spacing: f32,
    pub footer_spacing: f32,
    pub border_width: f32,
    pub radius: f32,
    pub title_font_size: f32,
    pub label_font_size: f32,
    pub input_padding: [f32; 2],
}

impl DialogMetrics {
    pub const fn from_tokens(tokens: &DesignTokens) -> Self {
        Self {
            card_width: 528.0,
            min_width: 380.0,
            min_height: 220.0,
            max_width: tokens.dialog_max_width,
            max_height: 680.0,
            resize_grip_size: 14.0,
            inline_label_width: 204.0,
            header_padding: [14.0, 9.0],
            body_padding: 14.0,
            footer_padding: [14.0, 10.0],
            section_spacing: 10.0,
            field_spacing: 4.0,
            footer_spacing: 8.0,
            border_width: 1.0,
            radius: tokens.radius_md,
            title_font_size: tokens.font_size_lg,
            label_font_size: tokens.font_size_sm,
            input_padding: [8.0, 6.0],
        }
    }

    /// Clamps a resizable modal dialog `(width, height)` cleanly inside available viewport bounds.
    pub fn clamp_size(self, avail: [f32; 2], desired: [f32; 2]) -> [f32; 2] {
        let cap_w = (avail[0] - 24.0).max(self.min_width).min(self.max_width);
        let cap_h = (avail[1] - 24.0).max(self.min_height).min(self.max_height);
        [desired[0].clamp(self.min_width, cap_w), desired[1].clamp(self.min_height, cap_h)]
    }

    /// Clamps a dragged dialog center offset `(dx, dy)` inside available viewport bounds.
    pub fn clamp_offset(self, avail: [f32; 2], card_size: [f32; 2], offset: [f32; 2]) -> [f32; 2] {
        let max_dx = ((avail[0] - card_size[0] - 32.0) * 0.5).max(0.0);
        let max_dy = ((avail[1] - card_size[1]) * 0.5).max(0.0);
        [offset[0].clamp(-max_dx, max_dx), offset[1].clamp(-max_dy, max_dy)]
    }
}

/// Resolved dialog field ready for pure UI rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogFieldModel {
    pub key: String,
    pub label: String,
    pub kind: DialogFieldKind,
    pub disabled: bool,
    pub text_value: String,
    pub bool_value: bool,
    pub number_value: f64,
}

impl DialogFieldModel {
    /// Returns `true` when the control should sit on the same horizontal row as its label:
    /// toggles and segmented groups with `<= 2` options or `3` concise (`<= 14` chars) options.
    pub fn is_inline_row(&self) -> bool {
        match &self.kind {
            DialogFieldKind::Toggle => true,
            DialogFieldKind::Select { options } => {
                options.len() <= 2 || (options.len() == 3 && options.iter().all(|o| o.chars().count() <= 14))
            }
            _ => false,
        }
    }
}

/// Resolved footer action button in a modal dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogButtonModel {
    pub id: String,
    pub label: String,
    pub variant: ButtonVariant,
    pub slot: DialogButtonSlot,
}

/// Resolved tab entry in a tabbed modal dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogTabModel {
    pub id: String,
    pub label: String,
    pub active: bool,
}

/// Complete domain-agnostic modal dialog model consumed identically by `ui-iced` and `ui-egui`.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogViewModel {
    pub id: u64,
    pub title: String,
    pub tabs: Vec<DialogTabModel>,
    pub active_tab: Option<String>,
    pub fields: Vec<DialogFieldModel>,
    pub error: Option<String>,
    pub show_live_preview: bool,
    pub live_preview: bool,
    pub live_preview_label: String,
    pub left_buttons: Vec<DialogButtonModel>,
    pub right_buttons: Vec<DialogButtonModel>,
}

impl DialogViewModel {
    /// Builds a localized, ready-to-render dialog model from engine `UiState`.
    pub fn from_active(ui: &UiState) -> Option<Self> {
        let dialog = ui.dialogs.last()?;
        Some(Self::from_dialog(ui, dialog))
    }

    /// Builds a localized, ready-to-render dialog model from a specific [`DialogState`].
    pub fn from_dialog(ui: &UiState, dialog: &DialogState) -> Self {
        let title = dialog.resolved_title(&ui.i18n, ui.locale);
        let active_tab = dialog
            .active_tab
            .as_ref()
            .filter(|id| dialog.tabs.iter().any(|t| &t.id == *id))
            .cloned()
            .or_else(|| dialog.tabs.first().map(|t| t.id.clone()));
        let tabs: Vec<DialogTabModel> = dialog
            .tabs
            .iter()
            .map(|t| DialogTabModel {
                id: t.id.clone(),
                label: t.resolved_label(&ui.i18n, ui.locale),
                active: active_tab.as_deref() == Some(t.id.as_str()),
            })
            .collect();
        let active_tab_fields: Option<&[String]> =
            active_tab.as_deref().and_then(|id| dialog.tabs.iter().find(|t| t.id == id)).map(|t| t.fields.as_slice());
        let specs = dialog.resolved_fields(&ui.i18n, ui.locale);
        let fields = specs
            .into_iter()
            .filter(|spec| active_tab_fields.is_none_or(|allowed| allowed.iter().any(|k| k == &spec.key)))
            .map(|spec| {
                let raw = dialog.fields.get(&spec.key);
                let text_value = match raw {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                };
                let bool_value = raw.and_then(Value::as_bool).unwrap_or(false);
                let default_num = match spec.kind {
                    DialogFieldKind::Number { min, .. } => min,
                    _ => 0.0,
                };
                let number_value = raw
                    .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
                    .unwrap_or(default_num);
                DialogFieldModel {
                    key: spec.key,
                    label: spec.label,
                    kind: spec.kind,
                    disabled: spec.disabled,
                    text_value,
                    bool_value,
                    number_value,
                }
            })
            .collect();

        let error = dialog.error.as_ref().map(|e| format!("{}: {e}", ui.tr("ui.error.prefix")));
        let mut left_buttons = Vec::new();
        let mut right_buttons = Vec::new();
        for b in &dialog.buttons {
            let model = DialogButtonModel {
                id: b.id.clone(),
                label: b.resolved_label(&ui.i18n, ui.locale),
                variant: b.variant,
                slot: b.slot,
            };
            match b.slot {
                DialogButtonSlot::Left => left_buttons.push(model),
                DialogButtonSlot::Right => right_buttons.push(model),
            }
        }

        Self {
            id: dialog.id,
            title,
            tabs,
            active_tab,
            fields,
            error,
            show_live_preview: dialog.show_live_preview,
            live_preview: dialog.live_preview,
            live_preview_label: ui.tr("ui.button.live_preview"),
            left_buttons,
            right_buttons,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_cz_engine_core::Session;
    use photon_cz_engine_core::registry::Install;

    #[test]
    fn dialog_view_model_resolves_localized_fields_footer_slots_and_live_preview()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut install = Install::new();
        photon_cz_engine_ui::register(&mut install);
        let mut session = Session::from_install(install);

        let _ = session.execute(photon_cz_engine_core::CommandInvocation::new(
            "ui.locale.set",
            serde_json::json!({ "locale": "vi" }),
        ))?;
        let _ =
            session.execute(photon_cz_engine_core::CommandInvocation::new("settings.open", serde_json::json!({})))?;

        let ui = session.slot::<UiState>()?;
        let vm = DialogViewModel::from_active(ui);
        assert!(vm.is_some());
        if let Some(model) = vm {
            assert_eq!(model.title, "Cài đặt");
            assert_eq!(model.tabs.len(), 2);
            assert_eq!(model.tabs[0].id, "general");
            assert_eq!(model.tabs[0].label, "Chung");
            assert!(model.tabs[0].active);
            assert_eq!(model.tabs[1].id, "debug");
            assert_eq!(model.tabs[1].label, "Debug");
            assert!(!model.tabs[1].active);
            assert_eq!(model.fields.len(), 8);
            assert!(
                model.fields.iter().filter(|f| f.key == "theme").all(DialogFieldModel::is_inline_row),
                "3 concise options (dark/light/high_contrast) should sit inline with label"
            );
            assert!(
                model.fields.iter().filter(|f| f.key == "auto_hide_toolbar").all(DialogFieldModel::is_inline_row),
                "toggle fields should sit inline with label"
            );
            assert!(model.show_live_preview);
            assert!(model.live_preview);
            assert_eq!(model.live_preview_label, "Xem trước");
            assert_eq!(model.left_buttons.len(), 1);
            assert_eq!(model.left_buttons[0].label, "Đặt lại");
            assert_eq!(model.right_buttons.len(), 2);
            assert_eq!(model.right_buttons[0].label, "OK");
            assert_eq!(model.right_buttons[1].label, "Huỷ");
        }
        Ok(())
    }

    #[test]
    fn settings_debug_tab_exposes_ime_text_input() -> Result<(), Box<dyn std::error::Error>> {
        let mut install = Install::new();
        photon_cz_engine_ui::register(&mut install);
        let mut session = Session::from_install(install);

        let _ = session.execute(photon_cz_engine_core::CommandInvocation::new(
            "ui.locale.set",
            serde_json::json!({ "locale": "vi" }),
        ))?;
        let _ =
            session.execute(photon_cz_engine_core::CommandInvocation::new("settings.open", serde_json::json!({})))?;
        let _ = session.execute(photon_cz_engine_core::CommandInvocation::new(
            "ui.dialog.setField",
            serde_json::json!({ "field": photon_cz_engine_ui::DIALOG_TAB_FIELD_KEY, "value": "debug" }),
        ))?;
        let _ = session.execute(photon_cz_engine_core::CommandInvocation::new(
            "ui.dialog.setField",
            serde_json::json!({ "field": "debug_ime_input", "value": "Tiếng Việt có dấu" }),
        ))?;

        let ui = session.slot::<UiState>()?;
        let dbg_vm = DialogViewModel::from_active(ui);
        assert!(dbg_vm.is_some());
        if let Some(model) = dbg_vm {
            assert_eq!(model.active_tab.as_deref(), Some("debug"));
            assert!(model.tabs[1].active);
            assert_eq!(model.fields.len(), 1);
            assert_eq!(model.fields[0].key, "debug_ime_input");
            assert_eq!(model.fields[0].label, "Ô nhập kiểm tra IME");
            assert_eq!(model.fields[0].text_value, "Tiếng Việt có dấu");
        }
        Ok(())
    }
}
