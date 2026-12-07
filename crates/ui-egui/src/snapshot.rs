//! Read-only UI + Viewer snapshot extracted from Engine Core and pure intent messages emitted by views.

use std::collections::BTreeMap;

use photon_cz_engine::{ControlStatus, Session, UiState, ViewerState};
use serde_json::Value;

/// Immutable view-model snapshot rendered by `egui` pure components.
#[derive(Clone, Default)]
pub struct UiSnapshot {
    pub ui: UiState,
    pub viewer: ViewerState,
    pub controls: Vec<ControlStatus>,
    pub dialog_field_values: BTreeMap<(u64, String), Value>,
    pub dialog_field_strings: BTreeMap<(u64, String), String>,
}

impl UiSnapshot {
    pub fn from_session(session: &Session) -> Self {
        let ui = session.slot::<UiState>().cloned().unwrap_or_default();
        let viewer = session.slot::<ViewerState>().cloned().unwrap_or_default();
        let controls = ui.control_statuses(session);
        let mut dialog_field_values = BTreeMap::new();
        let mut dialog_field_strings = BTreeMap::new();
        for d in &ui.dialogs {
            for (k, v) in &d.fields {
                let s = match v {
                    Value::String(text) => text.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                dialog_field_values.insert((d.id, k.clone()), v.clone());
                dialog_field_strings.insert((d.id, k.clone()), s);
            }
        }
        Self { ui, viewer, controls, dialog_field_values, dialog_field_strings }
    }

    pub fn control(&self, control_id: &str) -> Option<&ControlStatus> {
        self.controls.iter().find(|c| c.control_id == control_id)
    }

    pub fn is_ui_locked(&self) -> bool {
        !self.ui.dialogs.is_empty()
    }

    pub fn dialog_field_text(&self, dialog_id: u64, field: &str) -> &str {
        self.dialog_field_strings.get(&(dialog_id, field.to_string())).map_or("", String::as_str)
    }

    pub fn dialog_field_bool(&self, dialog_id: u64, field: &str) -> bool {
        self.dialog_field_values.get(&(dialog_id, field.to_string())).and_then(Value::as_bool).unwrap_or(false)
    }
}

/// Pure UI intents emitted by `ui-egui` components to be dispatched by the shell.
#[derive(Debug, Clone)]
pub enum UiMessage {
    TriggerControl { control_id: String },
    RunCommand { control_id: String, command_id: String },
    SelectPlaylist { index: usize },
    OpenContextMenu { pos: [f32; 2] },
    CloseContextMenu,
    CanvasZoomStep { delta: f32, canvas_size: [f32; 2], anchor: Option<[f32; 2]> },
    CanvasPanBy { dx: f32, dy: f32, canvas_size: [f32; 2] },
    DialogFieldChanged { dialog_id: u64, field: String, value: Value },
    DialogButtonPressed { dialog_id: u64, button_id: String },
    DialogLivePreviewToggled { dialog_id: u64, enabled: bool },
    DialogCancel { dialog_id: u64 },
    DismissNotices,
}

impl UiSnapshot {
    /// Formats the native OS window title synchronized with Engine Core state.
    pub fn window_title(&self, backend_tag: &str) -> String {
        match &self.viewer.image {
            Some(img) => format!(
                "PhotonCZ Viewer ({backend_tag}) — {} ({}x{}, {}) | {:.0}% | {:.0}°",
                img.name,
                img.width,
                img.height,
                img.mime_type,
                self.viewer.zoom * 100.0,
                self.viewer.rotation_deg
            ),
            None => format!("PhotonCZ Viewer ({backend_tag})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_cz_engine::{CommandInvocation, Session};
    use serde_json::json;

    use super::UiSnapshot;

    #[test]
    fn ui_snapshot_locks_background_while_modal_dialog_is_open() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = Session::viewer();
        assert!(!UiSnapshot::from_session(&session).is_ui_locked());

        let _ = session
            .execute(CommandInvocation::new("ui.control.trigger", json!({ "control_id": "viewer.settings" })))?;
        assert!(UiSnapshot::from_session(&session).is_ui_locked());

        let _ = session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
        assert!(!UiSnapshot::from_session(&session).is_ui_locked());
        Ok(())
    }
}
